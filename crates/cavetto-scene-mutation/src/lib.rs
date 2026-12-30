//! Spec: docs/specs/runtime-and-core.md, docs/specs/scene-and-host.md, docs/specs/rune-backend.md (CON-PRESENTATION-MOUNT, CON-SCENE-MUTATION, CON-GCP-SEMANTICS, CTR-APP-ECOSYSTEM-ARCH, CTR-HOST-CONTRACT-0.1)
//! Strongly-typed host scene mutation protocol shared across native and Web bridges.
//! Decodes both the compact positional JSON array wire format used by `shared/scene.js`
//! (`["create", id, kind, name, data]`, ...) and strict tagged JSON objects
//! (`{"op":"create", ...}`) into [`Mutation`] before applying batches transactionally.
pub mod contract;
mod edit;
mod motion;
mod surface;
mod text;
pub mod ui_backend;
pub use surface::WebSurfaces;

#[cfg(test)]
use contract::parse_layout_and_visual;
use contract::{
    extract_public_id, BoundsRect, DiagnosticCode, DiagnosticSeverity,
    EventPhase, GcpElement, GcpStates, HostDiagnostic, ListenerRegistration, MotionOp,
    NodeCategory,
};
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// A trimmed prefix makes even the surviving commands unsafe to replay.
/// A cursor ahead of the producer instead indicates an older scene snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MotionGap {
    pub cursor: u64,
    pub first_available: u64,
    pub latest: u64,
}

pub type MotionEvent<'a> = (u64, Option<u64>, &'a MotionOp);

#[derive(Debug, Clone, PartialEq)]
pub enum Mutation {
    Create {
        id: u64,
        kind: String,
        name: String,
        text: String,
    },
    Insert {
        parent: u64,
        id: u64,
        before: Option<u64>,
    },
    Remove {
        parent: Option<u64>,
        id: u64,
    },
    Text {
        id: u64,
        value: String,
    },
    Attribute {
        id: u64,
        key: String,
        value: Option<Value>,
    },
    Event {
        id: u64,
        event: String,
        enabled: bool,
    },
    EventV2 {
        id: u64,
        event: String,
        enabled: bool,
        listener_id: Option<String>,
        generation: Option<u64>,
        phase: EventPhase,
    },
    Motion {
        id: Option<u64>,
        command: MotionOp,
    },
}

fn field(arr: &[Value], index: usize) -> Result<&Value, String> {
    arr.get(index)
        .ok_or_else(|| format!("missing field #{index}"))
}

fn id(arr: &[Value], index: usize) -> Result<u64, String> {
    field(arr, index)?
        .as_u64()
        .ok_or_else(|| format!("field #{index} is not a node id"))
}

fn string(arr: &[Value], index: usize) -> Result<&str, String> {
    field(arr, index)?
        .as_str()
        .ok_or_else(|| format!("field #{index} is not a string"))
}

fn obj_u64(obj: &Map<String, Value>, key: &str) -> Result<u64, String> {
    obj.get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("missing or invalid integer field '{key}'"))
}

fn obj_str<'a>(obj: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    obj.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing or invalid string field '{key}'"))
}

impl Mutation {
    pub fn from_json(value: &Value) -> Result<Self, String> {
        if let Some(a) = value.as_array() {
            return match string(a, 0)? {
                "create" => Ok(Self::Create {
                    id: id(a, 1)?,
                    kind: string(a, 2)?.to_owned(),
                    name: string(a, 3)?.to_owned(),
                    text: string(a, 4)?.to_owned(),
                }),
                "insert" => {
                    let before_val = field(a, 3)?;
                    let before = if before_val.is_null() {
                        None
                    } else {
                        Some(
                            before_val
                                .as_u64()
                                .ok_or_else(|| "field #3 is not a node id or null".to_owned())?,
                        )
                    };
                    Ok(Self::Insert {
                        parent: id(a, 1)?,
                        id: id(a, 2)?,
                        before,
                    })
                }
                "remove" => Ok(Self::Remove {
                    parent: Some(id(a, 1)?),
                    id: id(a, 2)?,
                }),
                "text" => Ok(Self::Text {
                    id: id(a, 1)?,
                    value: string(a, 2)?.to_owned(),
                }),
                "attr" => {
                    let v = field(a, 3)?;
                    Ok(Self::Attribute {
                        id: id(a, 1)?,
                        key: string(a, 2)?.to_owned(),
                        value: if v.is_null() { None } else { Some(v.clone()) },
                    })
                }
                "event" => {
                    let enabled = field(a, 3)?
                        .as_bool()
                        .ok_or_else(|| "invalid event toggle".to_owned())?;
                    if a.len() > 4 {
                        let meta = field(a, 4)?;
                        let listener_id = meta.get("listenerId").and_then(Value::as_str).map(str::to_string);
                        let generation = meta.get("generation").and_then(Value::as_u64);
                        let phase = match meta.get("phase").and_then(Value::as_str) {
                            Some("capture") => EventPhase::Capture,
                            Some("bubble") => EventPhase::Bubble,
                            _ => EventPhase::Target,
                        };
                        Ok(Self::EventV2 {
                            id: id(a, 1)?,
                            event: string(a, 2)?.to_owned(),
                            enabled,
                            listener_id,
                            generation,
                            phase,
                        })
                    } else {
                        Ok(Self::Event {
                            id: id(a, 1)?,
                            event: string(a, 2)?.to_owned(),
                            enabled,
                        })
                    }
                }
                "motion" => {
                    let target_id = match field(a, 1)? {
                        Value::Null => None,
                        v => Some(v.as_u64().ok_or_else(|| "field #1 must be node id or null".to_owned())?),
                    };
                    let cmd: MotionOp = serde_json::from_value(field(a, 2)?.clone())
                        .map_err(|e| format!("invalid motion command: {e}"))?;
                    Ok(Self::Motion {
                        id: target_id,
                        command: cmd,
                    })
                }
                op => Err(format!("unsupported mutation {op}")),
            };
        }

        if let Some(obj) = value.as_object() {
            return match obj_str(obj, "op")? {
                "create" => Ok(Self::Create {
                    id: obj_u64(obj, "id")?,
                    kind: obj_str(obj, "kind")?.to_owned(),
                    name: obj.get("name").and_then(Value::as_str).unwrap_or("").to_owned(),
                    text: obj.get("text").and_then(Value::as_str).unwrap_or("").to_owned(),
                }),
                "insert" => {
                    let before = match obj.get("before") {
                        None | Some(Value::Null) => None,
                        Some(v) => Some(
                            v.as_u64()
                                .ok_or_else(|| "invalid 'before' node id".to_owned())?,
                        ),
                    };
                    Ok(Self::Insert {
                        parent: obj_u64(obj, "parent")?,
                        id: obj_u64(obj, "id")?,
                        before,
                    })
                }
                "remove" => {
                    let parent = match obj.get("parent") {
                        None | Some(Value::Null) => None,
                        Some(v) => Some(
                            v.as_u64()
                                .ok_or_else(|| "invalid 'parent' node id".to_owned())?,
                        ),
                    };
                    Ok(Self::Remove {
                        parent,
                        id: obj_u64(obj, "id")?,
                    })
                }
                "text" => Ok(Self::Text {
                    id: obj_u64(obj, "id")?,
                    value: obj_str(obj, "value")?.to_owned(),
                }),
                "attr" | "attribute" => {
                    let v = obj.get("value");
                    Ok(Self::Attribute {
                        id: obj_u64(obj, "id")?,
                        key: obj_str(obj, "key")?.to_owned(),
                        value: match v {
                            None | Some(Value::Null) => None,
                            Some(val) => Some(val.clone()),
                        },
                    })
                }
                "event" => {
                    let enabled = obj
                        .get("enabled")
                        .and_then(Value::as_bool)
                        .ok_or_else(|| "missing or invalid 'enabled' bool".to_owned())?;
                    if obj.contains_key("listenerId") || obj.contains_key("generation") || obj.contains_key("phase") {
                        let phase = match obj.get("phase").and_then(Value::as_str) {
                            Some("capture") => EventPhase::Capture,
                            Some("bubble") => EventPhase::Bubble,
                            _ => EventPhase::Target,
                        };
                        Ok(Self::EventV2 {
                            id: obj_u64(obj, "id")?,
                            event: obj_str(obj, "event")?.to_owned(),
                            enabled,
                            listener_id: obj.get("listenerId").and_then(Value::as_str).map(str::to_string),
                            generation: obj.get("generation").and_then(Value::as_u64),
                            phase,
                        })
                    } else {
                        Ok(Self::Event {
                            id: obj_u64(obj, "id")?,
                            event: obj_str(obj, "event")?.to_owned(),
                            enabled,
                        })
                    }
                }
                "motion" => {
                    let target_id = match obj.get("id") {
                        None | Some(Value::Null) => None,
                        Some(v) => Some(v.as_u64().ok_or_else(|| "invalid integer field 'id'".to_owned())?),
                    };
                    let cmd_val = obj.get("command").ok_or_else(|| "missing 'command'".to_owned())?;
                    let cmd: MotionOp = serde_json::from_value(cmd_val.clone())
                        .map_err(|e| format!("invalid motion command: {e}"))?;
                    Ok(Self::Motion {
                        id: target_id,
                        command: cmd,
                    })
                }
                op => Err(format!("unsupported mutation {op}")),
            };
        }

        Err("mutation must be JSON array or tagged object".to_owned())
    }
}

#[derive(Clone, Debug)]
pub struct SceneNode {
    pub id: u64,
    pub kind: String,
    pub name: String,
    pub data: String,
    pub attrs: Map<String, Value>,
    pub parent: Option<u64>,
    pub children: Vec<u64>,
    pub listeners: BTreeMap<String, ListenerRegistration>,
}

impl SceneNode {
    /// An editable element can retain native editor state without a listener.
    pub fn is_text_field(&self) -> bool {
        self.kind == "element" && matches!(self.name.as_str(), "input" | "textarea")
    }

    fn is_toggle(&self) -> bool {
        matches!(
            contract::NodeCategory::from_node(&self.kind, &self.name),
            contract::NodeCategory::Checkbox | contract::NodeCategory::Switch
        )
    }

    /// Text displayed for a label, preserving its original attribute type.
    pub fn label_text(&self) -> Option<Cow<'_, str>> {
        match self.attrs.get("label")? {
            Value::String(text) => Some(Cow::Borrowed(text)),
            Value::Number(value) => Some(Cow::Owned(value.to_string())),
            _ => None,
        }
    }

    /// Explicit names take precedence over the visible label. Hosts may
    /// still derive a name from children when neither attribute is present.
    pub fn accessible_name(&self) -> Option<Cow<'_, str>> {
        match self.attrs.get("name") {
            Some(value) => value.as_str().map(Cow::Borrowed),
            None => self.label_text(),
        }
    }
}

/// A complete immutable revision. Cloning for Host publication, paint or
/// a callback only retains this revision. Mutations stage a private candidate.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    data: Arc<SceneData>,
}

/// A host-local producer identity. Retaining this token keeps no scene nodes,
/// listeners or motion history alive when a mounted application is hidden.
#[derive(Clone, Debug)]
pub struct SceneProducer(Arc<()>);

impl SceneProducer {
    pub fn owns(&self, scene: &Scene) -> bool {
        Arc::ptr_eq(&self.0, &scene.data.producer)
    }
}

#[derive(Clone, Debug, Default)]
struct SceneData {
    // Host-private identity survives immutable revisions and surface projection
    // but never crosses serialization or a fresh producer/listener registration.
    producer: Arc<()>,
    input_bindings: BTreeMap<u64, Arc<()>>,
    drag_bindings: BTreeMap<u64, Arc<()>>,
    context_bindings: BTreeMap<u64, Arc<()>>,
    nodes: BTreeMap<u64, Arc<SceneNode>>,
    root: Option<u64>,
    operations: usize,
    revision: u64,
    next_motion_seq: u64,
    requires_root_motion: bool,
    mounted_motion: BTreeMap<u16, Scene>,
    motion_policy: Option<cavetto_motion::ReduceMotionPolicy>,
    motion_log: Vec<(u64, Option<u64>, Arc<MotionOp>)>,
    motion_tracks: BTreeMap<String, (Option<u64>, cavetto_motion::MotionTrackDescriptor)>,
    // Requested clip targets may outlive the latest descriptor when its
    // replacement fails admission. These are candidates, never grants.
    clip_requests: BTreeMap<(u64, String), BTreeSet<String>>,
    // Explicit numeric owner, or a public-name reference from a global command.
    motion_elements: BTreeMap<String, Option<u64>>,
    motion_groups: motion::GroupOwners,
    diagnostics: Vec<HostDiagnostic>,
}

impl Scene {
    pub fn apply_batch(&mut self, batch: &[Value]) -> Result<(), String> {
        let mut decoded = Vec::with_capacity(batch.len());
        for raw in batch {
            decoded.push(Mutation::from_json(raw)?);
        }
        self.apply_mutations(&decoded)
    }

    pub fn apply_mutations(&mut self, batch: &[Mutation]) -> Result<(), String> {
        if batch.is_empty() {
            return Ok(());
        }
        // No half-applied visible batch on malformed bridge input.
        let mut candidate = (*self.data).clone();
        let mut removed_candidates: Vec<u64> = Vec::new();
        let mut renamed_motion = BTreeMap::new();
        let mut needs_diag_recompute = false;
        let mut changed_attrs = BTreeSet::new();
        for mutation in batch {
            if !needs_diag_recompute {
                match mutation {
                    Mutation::Create { .. } => needs_diag_recompute = true,
                    Mutation::Attribute { key, .. }
                        if contract::PUBLIC_ID_KEYS.contains(&key.as_str()) =>
                    {
                        needs_diag_recompute = true;
                    }
                    _ if candidate.changes_text_context(mutation) => needs_diag_recompute = true,
                    Mutation::Attribute { id, key, .. } => {
                        // Ordinary typing updates a value and its acknowledgement.
                        // Only the slider contract validates the value itself.
                        if key != "inputEpoch"
                            && (key != "value"
                                || candidate.nodes.get(id).is_some_and(|n| contract::is_slider(&n.attrs)))
                        {
                            changed_attrs.insert(*id);
                        }
                    }
                    _ => {}
                }
            }
            if let Mutation::Remove { id, .. } = mutation {
                removed_candidates.push(*id);
            }
            self.data.note_motion_rename(mutation, &mut renamed_motion);
            candidate.apply(mutation)?;
        }
        let mut detached_names = BTreeMap::new();
        let mut pruned = false;
        for id in removed_candidates {
            if candidate
                .nodes
                .get(&id)
                .is_some_and(|n| n.parent.is_none() && Some(n.id) != candidate.root)
            {
                needs_diag_recompute = true;
                candidate.prune_detached_subtree(id, &mut detached_names);
                pruned = true;
            }
        }
        if pruned || !renamed_motion.is_empty() {
            candidate.prune_motion(&detached_names, renamed_motion, batch);
        }
        if candidate.next_motion_seq != self.data.next_motion_seq && !candidate.clip_requests.is_empty() {
            candidate.project_clip_declarations(batch, &self.data);
        }
        candidate.revision += 1;
        if needs_diag_recompute {
            candidate.recompute_diagnostics();
        } else if !changed_attrs.is_empty() {
            candidate.refresh_attributes(&changed_attrs);
        }
        self.data = Arc::new(candidate);
        Ok(())
    }

    /// Immutable revisions and surface projections of the same root share
    /// a producer. A new VM starts an independent command sequence.
    pub fn producer(&self) -> SceneProducer {
        SceneProducer(self.data.producer.clone())
    }

    pub fn same_producer(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.data.producer, &other.data.producer)
    }

    /// The revision number alone is local to one producer. Different roots
    /// and different branches can both have revision 1.
    pub fn same_snapshot(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.data, &other.data)
    }
}

impl SceneData {
    fn same_surface(&self, first: u64, second: u64) -> bool {
        self.mounted_motion.is_empty() || first >> 32 == second >> 32
    }

    fn push_motion_log(&mut self, node_id: Option<u64>, op: MotionOp) -> u64 {
        // Root-only commands must never enter a provider's presentation.
        // Remember this even when the original command leaves the bounded log.
        self.requires_root_motion |= match &op {
            MotionOp::RegisterIdentity { identity, .. } => identity.shared_id.is_some(),
            MotionOp::SubmitTrack { track } => track.group_id.is_some() || track.identity.shared_id.is_some(),
            MotionOp::ControlTrack { .. }
            | MotionOp::ControlAcceptedClip { .. }
            | MotionOp::EvictAcceptedClip { .. }
            | MotionOp::EvictElement { .. } => false,
            _ => true,
        };
        self.next_motion_seq += 1;
        let seq = self.next_motion_seq;
        self.motion_log.push((seq, node_id, Arc::new(op)));
        if self.motion_log.len() > 4096 {
            let excess = self.motion_log.len() - 2048;
            self.motion_log.drain(0..excess);
        }
        seq
    }

    fn prune_detached_subtree(&mut self, root_id: u64, detached: &mut BTreeMap<String, u64>) {
        let mut stack = vec![root_id];
        while let Some(id) = stack.pop() {
            if let Some(node) = self.nodes.remove(&id) {
                self.input_bindings.remove(&id);
                self.drag_bindings.remove(&id);
                self.context_bindings.remove(&id);
                if let Some(group_id) = self.motion_groups.unbind(id) {
                    self.push_motion_log(Some(id), MotionOp::RetireGroup { group_id });
                }
                for &child in &node.children {
                    if self.nodes.get(&child).is_some_and(|c| c.parent == Some(id)) {
                        stack.push(child);
                    }
                }
                if !self.motion_elements.is_empty() {
                    if let Some(name) = extract_public_id(&node.attrs) {
                        if self.motion_elements.get(&name) == Some(&None) {
                            detached.insert(name, id);
                        }
                    }
                }
            }
        }
    }

    fn node_mut(&mut self, id: u64) -> Option<&mut SceneNode> {
        self.nodes.get_mut(&id).map(Arc::make_mut)
    }

    fn apply(&mut self, mutation: &Mutation) -> Result<(), String> {
        match mutation {
            Mutation::Event { id, event, enabled }
            | Mutation::EventV2 { id, event, enabled, .. }
                if matches!(event.as_str(), "drag" | "contextmenu") =>
            {
                // Rebinding a menu must not retire a separate primary click.
                let bindings = if event == "drag" {
                    &mut self.drag_bindings
                } else {
                    &mut self.context_bindings
                };
                if *enabled {
                    bindings.insert(*id, Arc::new(()));
                } else {
                    bindings.remove(id);
                }
            }
            Mutation::Event { id, event, enabled }
            | Mutation::EventV2 {
                id, event, enabled, ..
            } if event == "input"
                || (matches!(event.as_str(), "click" | "change")
                    && self.nodes.get(id).is_some_and(|node| {
                        node.is_toggle()
                            || (event == "click"
                                && matches!(
                                    contract::NodeCategory::from_node(&node.kind, &node.name),
                                    contract::NodeCategory::Button
                                        | contract::NodeCategory::CustomPaint
                                        | contract::NodeCategory::Image
                                        | contract::NodeCategory::Text
                                        | contract::NodeCategory::Container
                                        | contract::NodeCategory::Row
                                        | contract::NodeCategory::Column
                                        | contract::NodeCategory::Scroll
                                        | contract::NodeCategory::VirtualList
                                ))
                    })) =>
            {
                // Detaching a field listener starts a fresh local edit session.
                // A toggle can still have a click fallback after losing change.
                let local = self
                    .nodes
                    .get(id)
                    .filter(|n| n.is_text_field() || n.is_toggle());
                if *enabled || local.is_some_and(|n| n.listeners.contains_key(event)) {
                    self.input_bindings.insert(*id, Arc::new(()));
                } else if local.is_none() {
                    self.input_bindings.remove(id);
                }
            }
            Mutation::Remove { id, .. } | Mutation::Insert { id, .. } => {
                // Reordering a local editor among siblings keeps its draft.
                // Existing listener and drag identities still retire on moves.
                if let Some(binding) = self.input_bindings.get_mut(id) {
                    let reorder = matches!(mutation, Mutation::Insert { parent, .. }
                    if self.nodes.get(id).is_some_and(|node| {
                        node.parent == Some(*parent)
                            && node.is_text_field()
                            && !node.listeners.contains_key("input")
                    }));
                    if !reorder {
                        *binding = Arc::new(());
                    }
                }
                if let Some(binding) = self.drag_bindings.get_mut(id) {
                    *binding = Arc::new(());
                }
                if let Some(binding) = self.context_bindings.get_mut(id) {
                    *binding = Arc::new(());
                }
            }
            _ => {}
        }
        match mutation {
            Mutation::Create {
                id,
                kind,
                name,
                text,
            } => {
                if self.nodes.contains_key(id) {
                    return Err(format!("duplicate create id={id}"));
                }
                if !matches!(kind.as_str(), "fragment" | "element" | "text" | "comment") {
                    return Err(format!("unsupported kind={kind}"));
                }
                if kind == "fragment" && self.root.is_none() {
                    self.root = Some(*id);
                }
                let node = SceneNode {
                    id: *id,
                    kind: kind.clone(),
                    name: name.clone(),
                    data: text.clone(),
                    attrs: Map::new(),
                    parent: None,
                    children: vec![],
                    listeners: BTreeMap::new(),
                };
                if node.is_text_field() {
                    self.input_bindings.insert(*id, Arc::new(()));
                }
                self.nodes.insert(*id, Arc::new(node));
            }
            Mutation::Insert { parent, id, before } => {
                let parent = *parent;
                let child = *id;
                let before = *before;
                if !self.nodes.contains_key(&parent) || !self.nodes.contains_key(&child) {
                    return Err(format!("missing parent/child in insert {parent}/{child}"));
                }
                if Some(child) == before && self.nodes[&child].parent == Some(parent) {
                    self.operations += 1;
                    return Ok(());
                }
                if parent == child {
                    return Err("self-parenting".to_owned());
                }
                if let Some(anchor) = before {
                    if self.nodes.get(&anchor).and_then(|n| n.parent) != Some(parent) {
                        return Err(format!("invalid insert anchor {anchor}"));
                    }
                }
                let mut ancestor = Some(parent);
                while let Some(value) = ancestor {
                    if value == child {
                        return Err(format!("parenting cycle {child}"));
                    }
                    ancestor = self.nodes.get(&value).and_then(|n| n.parent);
                }
                if let Some(old_parent) = self.nodes[&child].parent {
                    self.node_mut(old_parent)
                        .unwrap()
                        .children
                        .retain(|v| *v != child);
                }
                let siblings = &mut self.node_mut(parent).unwrap().children;
                let position = match before {
                    None => siblings.len(),
                    Some(anchor) => siblings
                        .iter()
                        .position(|v| *v == anchor)
                        .ok_or_else(|| format!("anchor vanished {anchor}"))?,
                };
                siblings.insert(position, child);
                self.node_mut(child).unwrap().parent = Some(parent);
            }
            Mutation::Remove { parent, id } => {
                let child = *id;
                let actual_parent = self
                    .nodes
                    .get(&child)
                    .ok_or_else(|| format!("missing node {child}"))?
                    .parent;
                let expected_parent = match (parent, actual_parent) {
                    (Some(p), Some(a)) if *p == a => Some(a),
                    (Some(p), _) => return Err(format!("remove parent mismatch {p}/{child}")),
                    (None, actual) => actual,
                };
                if let Some(p) = expected_parent {
                    self.node_mut(p).unwrap().children.retain(|v| *v != child);
                    self.node_mut(child).unwrap().parent = None;
                }
            }
            Mutation::Text { id, value } => {
                let target = *id;
                let node = self
                    .node_mut(target)
                    .ok_or_else(|| format!("text missing node {target}"))?;
                if node.kind != "text" && node.kind != "comment" {
                    return Err(format!("text target type invalid {target}"));
                }
                node.data = value.clone();
            }
            Mutation::Attribute { id, key, value } => {
                if matches!(key.as_str(), "id" | "testId" | "testid" | "sharedId")
                    && value
                        .as_ref()
                        .and_then(Value::as_str)
                        .is_some_and(surface::reserved)
                {
                    return Err("the @surface/ prefix is reserved for host identifiers".into());
                }
                let target = *id;
                let attrs = &mut self
                    .node_mut(target)
                    .ok_or_else(|| format!("attribute missing node {target}"))?
                    .attrs;
                match value {
                    None => {
                        attrs.remove(key);
                    }
                    Some(val) => {
                        attrs.insert(key.clone(), val.clone());
                    }
                }
            }
            Mutation::Event { id, event, enabled } => {
                let node = self
                    .node_mut(*id)
                    .ok_or_else(|| format!("event target missing {id}"))?;
                if *enabled {
                    node.listeners.insert(
                        event.clone(),
                        ListenerRegistration {
                            event: event.clone(),
                            enabled: true,
                            listener_id: None,
                            generation: None,
                            phase: EventPhase::Target,
                        },
                    );
                } else {
                    node.listeners.remove(event);
                }
            }
            Mutation::EventV2 {
                id,
                event,
                enabled,
                listener_id,
                generation,
                phase,
            } => {
                let node = self
                    .node_mut(*id)
                    .ok_or_else(|| format!("event target missing {id}"))?;
                if *enabled {
                    node.listeners.insert(
                        event.clone(),
                        ListenerRegistration {
                            event: event.clone(),
                            enabled: true,
                            listener_id: listener_id.clone(),
                            generation: *generation,
                            phase: *phase,
                        },
                    );
                } else {
                    node.listeners.remove(event);
                }
            }
            Mutation::Motion { id, command } => self.apply_motion(*id, command)?,
        }
        self.operations += 1;
        Ok(())
    }

    fn recompute_diagnostics(&mut self) {
        let mut diags = Vec::new();
        let mut seen_public_ids: BTreeMap<String, u64> = BTreeMap::new();
        for node in self.nodes.values() {
            let public_id = extract_public_id(&node.attrs);
            if let Some(pid) = &public_id {
                if let Some(prev) = seen_public_ids.insert(pid.clone(), node.id) {
                    diags.push(HostDiagnostic {
                        code: DiagnosticCode::DuplicatePublicId,
                        severity: DiagnosticSeverity::Warning,
                        scene_node_id: Some(node.id),
                        public_id: Some(pid.clone()),
                        target: pid.clone(),
                        explanation: format!("duplicate public id '{pid}' (first on node {prev})"),
                    });
                }
            }
            self.diagnose_node(node, public_id, &mut diags);
        }
        self.diagnostics = diags;
    }

    // Attribute-only batches can change several related properties (for example,
    // a slider's role and range). Parse the final node once, never the whole tree.
    fn refresh_attributes(&mut self, changed: &BTreeSet<u64>) {
        let mut diags = std::mem::take(&mut self.diagnostics);
        // Changes to public IDs always take the full path. Keep the cross-node
        // warning before that node's local diagnostics, as on a fresh parse.
        diags.retain(|d| {
            d.code == DiagnosticCode::DuplicatePublicId
                || !d.scene_node_id.is_some_and(|id| changed.contains(&id))
        });
        let retained = diags.len();
        for id in changed {
            let node = &self.nodes[id];
            self.diagnose_node(node, extract_public_id(&node.attrs), &mut diags);
        }
        if retained > 0 && diags.len() > retained {
            diags.sort_by_key(|d| d.scene_node_id);
        }
        self.diagnostics = diags;
    }

    fn diagnose_node(
        &self,
        node: &SceneNode,
        public_id: Option<String>,
        diags: &mut Vec<HostDiagnostic>,
    ) {
        let cat = NodeCategory::from_node(&node.kind, &node.name);
        if cat == NodeCategory::Unsupported {
            diags.push(HostDiagnostic {
                code: DiagnosticCode::UnsupportedElement,
                severity: DiagnosticSeverity::Warning,
                scene_node_id: Some(node.id),
                public_id: public_id.clone(),
                target: node.name.clone(),
                explanation: format!(
                    "element '{}' (kind='{}') is not in Host Contract v0.1",
                    node.name, node.kind
                ),
            });
        }
        if cat == NodeCategory::Image && !node.attrs.contains_key("src") {
            diags.push(HostDiagnostic {
                code: DiagnosticCode::MissingImageSource,
                severity: DiagnosticSeverity::Warning,
                scene_node_id: Some(node.id),
                public_id: public_id.clone(),
                target: "src".into(),
                explanation: "image element missing required 'src' attribute".into(),
            });
        }
        let _ = self.parse_node_layout(node, public_id.as_deref(), diags);
    }
}

impl Scene {
    pub fn revision(&self) -> u64 {
        self.data.revision
    }

    pub fn operations(&self) -> usize {
        self.data.operations
    }

    pub fn node_count(&self) -> usize {
        self.data.nodes.len()
    }

    pub fn root_id(&self) -> Option<u64> {
        self.data.root
    }

    pub fn node(&self, id: u64) -> Option<&SceneNode> {
        self.data.nodes.get(&id).map(Arc::as_ref)
    }

    pub fn nodes(&self) -> &BTreeMap<u64, Arc<SceneNode>> {
        &self.data.nodes
    }

    pub fn diagnostics(&self) -> &[HostDiagnostic] {
        &self.data.diagnostics
    }

    pub fn motion_seq(&self) -> u64 {
        self.data.next_motion_seq
    }

    /// Accessibility policy survives compaction even if animations must be cancelled.
    pub fn motion_policy(&self) -> Option<cavetto_motion::ReduceMotionPolicy> {
        self.data.motion_policy
    }

    pub fn motion_events_since(&self, since_seq: u64) -> Result<Vec<MotionEvent<'_>>, MotionGap> {
        let latest = self.motion_seq();
        let log = &self.data.motion_log;
        // The log appends exactly one command per sequence and trims prefixes.
        let base = latest - log.len() as u64;
        if !(base..=latest).contains(&since_seq) {
            return Err(MotionGap {
                cursor: since_seq,
                first_available: base + 1,
                latest,
            });
        }
        Ok(log[(since_seq - base) as usize..]
            .iter()
            .map(|(seq, nid, op)| (*seq, *nid, op.as_ref()))
            .collect())
    }

    /// Requested descriptors for this immutable Scene. A renderer can still
    /// reject a request. Only its MotionDomain knows the admitted tracks.
    pub fn motion_tracks(&self) -> &BTreeMap<String, (Option<u64>, cavetto_motion::MotionTrackDescriptor)> {
        &self.data.motion_tracks
    }

    pub fn has_listener(&self, id: u64, event: &str) -> bool {
        self.data.nodes
            .get(&id)
            .and_then(|n| n.listeners.get(event))
            .is_some_and(|reg| reg.enabled)
    }

    /// Only composition assigns the high bits of a node id to an owner.
    /// A standalone application's ids do not carry that convention.
    /// This only compares ownership. Callers must also check that both nodes
    /// exist and are attached in the active generation before using them.
    pub fn same_surface(&self, first: u64, second: u64) -> bool {
        self.data.same_surface(first, second)
    }

    /// Is a *logical* input target attached and enabled, with the listener
    /// on its active path? A layout or hit test is a separate requirement.
    pub fn input_path(&self, target: u64, listener: u64) -> bool {
        if !self.same_surface(target, listener) {
            return false;
        }
        let mut cursor = Some(target);
        let mut found = false;
        while let Some(id) = cursor {
            let Some(node) = self.node(id) else { return false };
            if ["hidden", "disabled"].iter().any(|name| {
                node.attrs.get(*name).is_some_and(|v| v == true || v == "true")
            }) || node.attrs.get("display").is_some_and(|v| v == "none")
                || node.attrs.get("open").is_some_and(|v| v == false)
            {
                return false;
            }
            found |= id == listener;
            if self.root_id() == Some(id) {
                return found;
            }
            cursor = node.parent;
        }
        false
    }

    /// Validate at the final owner before serializing a host callback.
    /// Older packets without origin metadata retain their listener semantics.
    pub fn accepts_host_event(&self, event: &contract::HostEvent) -> bool {
        event.scene_revision == self.revision()
            && self.has_listener(event.target_node_id, &event.event_type)
            && event.public_id.as_ref().is_none_or(|public_id| {
                self.node(event.target_node_id)
                    .and_then(|node| contract::extract_public_id(&node.attrs))
                    .as_ref() == Some(public_id)
            })
            && event.origin_node_id.is_none_or(|origin| {
                event.phase == contract::EventPhase::Bubble && origin != event.target_node_id
            })
            && self.input_path(event.origin_node_id.unwrap_or(event.target_node_id), event.target_node_id)
    }

    pub fn text_content(&self, id: u64) -> String {
        let Some(node) = self.data.nodes.get(&id) else {
            return String::new();
        };
        if node.kind == "text" {
            return node.data.clone();
        }
        node.children
            .iter()
            .map(|c| self.text_content(*c))
            .collect::<Vec<_>>()
            .join("")
    }

    pub fn find_by_public_id(&self, public_id: &str) -> Option<u64> {
        let root = self.data.root?;
        self.find_by_public_id_in(root, public_id)
    }

    fn find_by_public_id_in(&self, id: u64, public_id: &str) -> Option<u64> {
        let node = self.data.nodes.get(&id)?;
        if extract_public_id(&node.attrs).as_deref() == Some(public_id) {
            return Some(id);
        }
        for &child in &node.children {
            if let Some(found) = self.find_by_public_id_in(child, public_id) {
                return Some(found);
            }
        }
        None
    }

    pub fn to_gcp_element(
        &self,
        id: u64,
        parent_public_id: Option<&str>,
        bounds_map: &BTreeMap<u64, BoundsRect>,
        focused_node: Option<u64>,
    ) -> Result<GcpElement, String> {
        let node = self.data
            .nodes
            .get(&id)
            .ok_or_else(|| format!("gcp missing node {id}"))?;
        let pub_id = extract_public_id(&node.attrs);
        let cat = NodeCategory::from_node(&node.kind, &node.name);
        let effective_id = pub_id
            .clone()
            .unwrap_or_else(|| format!("node-{}", node.id));
        let role = node
            .attrs
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or_else(|| cat.default_role())
            .to_string();
        let mut name = node.accessible_name().map(Cow::into_owned);
        if name.is_none() && matches!(cat, NodeCategory::Button | NodeCategory::Text) {
            let txt = self.text_content(id);
            if !txt.trim().is_empty() {
                name = Some(txt);
            }
        }
        let disabled = node.attrs.get("disabled").and_then(Value::as_bool).unwrap_or(false);
        let hidden = node.attrs.get("hidden").and_then(Value::as_bool).unwrap_or(false)
            || node.attrs.get("display").and_then(Value::as_str) == Some("none");
        let states = GcpStates {
            enabled: Some(!disabled),
            focused: focused_node.map(|f| f == node.id),
            visible: Some(!hidden),
            selected: node.attrs.get("selected").and_then(Value::as_bool),
            checked: node.attrs.get("checked").and_then(Value::as_bool),
            expanded: node.attrs.get("expanded").and_then(Value::as_bool),
            busy: node.attrs.get("busy").and_then(Value::as_bool),
            required: node.attrs.get("required").and_then(Value::as_bool),
            read_only: node.attrs.get("readOnly").and_then(Value::as_bool),
            invalid: node.attrs.get("invalid").and_then(Value::as_bool),
        };
        let mut actions: Vec<String> = node.listeners.keys().cloned().collect();
        if cat == NodeCategory::Button && !actions.iter().any(|a| a == "click") {
            actions.push("click".to_string());
        }
        if matches!(cat, NodeCategory::Input | NodeCategory::Textarea)
            && !actions.iter().any(|a| a == "input")
        {
            actions.push("input".to_string());
        }
        let mut children = Vec::new();
        for &cid in &node.children {
            if let Some(c) = self.data.nodes.get(&cid) {
                if c.kind == "comment" {
                    continue;
                }
                children.push(self.to_gcp_element(
                    cid,
                    Some(effective_id.as_str()),
                    bounds_map,
                    focused_node,
                )?);
            }
        }
        Ok(GcpElement {
            id: effective_id,
            instance_id: Some(format!("scene:{}:rev:{}", node.id, self.data.revision)),
            parent_id: parent_public_id.map(str::to_string),
            role,
            name,
            description: node
                .attrs
                .get("description")
                .and_then(Value::as_str)
                .map(str::to_string),
            value: node.attrs.get("value").cloned(),
            states,
            actions,
            bounds: bounds_map.get(&node.id).cloned(),
            children,
        })
    }

    pub fn to_gcp_snapshot(
        &self,
        app_id: &str,
        app_instance_id: &str,
        window_id: &str,
        window_instance_id: &str,
        event_stream_id: &str,
        event_sequence: u64,
        captured_at_monotonic_ns: u64,
        bounds_map: &BTreeMap<u64, BoundsRect>,
        focused_node: Option<u64>,
    ) -> Result<Value, String> {
        let root_id = self.data.root.ok_or("no root fragment")?;
        let root_el = self.to_gcp_element(root_id, None, bounds_map, focused_node)?;
        Ok(serde_json::json!({
            "protocolVersion": "0.1",
            "application": {
                "id": app_id,
                "instanceId": app_instance_id
            },
            "window": {
                "id": window_id,
                "instanceId": window_instance_id
            },
            "revision": self.data.revision,
            "eventStreamId": event_stream_id,
            "eventSequence": event_sequence,
            "capturedAtMonotonicNs": captured_at_monotonic_ns.to_string(),
            "root": root_el
        }))
    }

    fn snapshot_node(&self, id: u64) -> Result<Value, String> {
        let node = self.data
            .nodes
            .get(&id)
            .ok_or_else(|| format!("snapshot missing {id}"))?;
        let mut result = Map::new();
        result.insert("type".into(), Value::String(node.kind.clone()));
        if node.kind == "element" {
            result.insert("name".into(), Value::String(node.name.clone()));
            let attrs = node
                .attrs
                .iter()
                .filter(|(key, _)| !key.to_ascii_lowercase().starts_with("on"))
                .map(|(key, val)| (key.clone(), val.clone()))
                .collect();
            result.insert("attrs".into(), Value::Object(attrs));
        }
        if node.kind == "text" {
            result.insert("text".into(), Value::String(node.data.clone()));
        }
        if !node.children.is_empty() {
            let children = node
                .children
                .iter()
                .map(|child| self.snapshot_node(*child))
                .collect::<Result<Vec<_>, _>>()?;
            result.insert("children".into(), Value::Array(children));
        }
        Ok(Value::Object(result))
    }

    pub fn snapshot(&self) -> Result<Value, String> {
        let id = self.data.root.ok_or("no root fragment")?;
        self.snapshot_node(id)
    }
}

/// Builds a framework-agnostic 48-row baseline `Scene` using exact identical typed
/// mutations for matched-mutation control benchmarks across Svelte and Solid.
pub fn matched_control_init() -> Vec<Mutation> {
    let mut ops = vec![
        Mutation::Create { id: 1, kind: "fragment".into(), name: String::new(), text: String::new() },
        Mutation::Create { id: 2, kind: "element".into(), name: "panel".into(), text: String::new() },
        Mutation::Attribute { id: 2, key: "id".into(), value: Some(Value::String("app".into())) },
        Mutation::Attribute { id: 2, key: "theme".into(), value: Some(Value::String("light".into())) },
        Mutation::Insert { parent: 1, id: 2, before: None },
        Mutation::Create { id: 3, kind: "element".into(), name: "label".into(), text: String::new() },
        Mutation::Attribute { id: 3, key: "id".into(), value: Some(Value::String("counter".into())) },
        Mutation::Create { id: 4, kind: "text".into(), name: String::new(), text: "Count: 256".into() },
        Mutation::Insert { parent: 3, id: 4, before: None },
        Mutation::Insert { parent: 2, id: 3, before: None },
        Mutation::Create { id: 5, kind: "element".into(), name: "button".into(), text: String::new() },
        Mutation::Attribute { id: 5, key: "id".into(), value: Some(Value::String("event-button".into())) },
        Mutation::Create { id: 6, kind: "text".into(), name: String::new(), text: "Clicks: 1000".into() },
        Mutation::Insert { parent: 5, id: 6, before: None },
        Mutation::Insert { parent: 2, id: 5, before: None },
        Mutation::Create { id: 7, kind: "element".into(), name: "list".into(), text: String::new() },
        Mutation::Attribute { id: 7, key: "id".into(), value: Some(Value::String("tracks".into())) },
        Mutation::Insert { parent: 2, id: 7, before: None },
    ];
    for idx in 0..48u64 {
        let row_id = 100 + idx * 2;
        let text_id = row_id + 1;
        let track_num = 40 + idx;
        ops.push(Mutation::Create { id: row_id, kind: "element".into(), name: "row".into(), text: String::new() });
        ops.push(Mutation::Attribute {
            id: row_id,
            key: "id".into(),
            value: Some(Value::String(format!("track-{track_num}"))),
        });
        ops.push(Mutation::Create {
            id: text_id,
            kind: "text".into(),
            name: String::new(),
            text: format!("Track {track_num}"),
        });
        ops.push(Mutation::Insert { parent: row_id, id: text_id, before: None });
        ops.push(Mutation::Insert { parent: 7, id: row_id, before: None });
    }
    ops
}

/// Emits an identical 4-op typed mutation batch (Attribute + Text + Remove + Insert)
/// per iteration so host `Scene` and Host rendering costs can be compared fairly at
/// equal mutation volume.
pub fn matched_control_batch(iteration: usize) -> Vec<Mutation> {
    let theme = if iteration % 2 == 1 { "dark" } else { "light" };
    let tail_row = 100 + ((iteration as u64) % 48) * 2;
    vec![
        Mutation::Attribute {
            id: 2,
            key: "theme".into(),
            value: Some(Value::String(theme.into())),
        },
        Mutation::Text {
            id: 6,
            value: format!("Clicks: {}", 1000 + iteration),
        },
        Mutation::Remove {
            parent: Some(7),
            id: tail_row,
        },
        Mutation::Insert {
            parent: 7,
            id: tail_row,
            before: None,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn move_and_rollback() {
        let mut scene = Scene::default();
        scene
            .apply_batch(
                json!([
                  ["create",1,"fragment","",""],["create",2,"element","list",""],
                  ["create",3,"text","","A"],["create",4,"text","","B"],
                  ["insert",1,2,null],["insert",2,3,null],["insert",2,4,null],
                  ["remove",2,4],["insert",2,4,3]
                ])
                .as_array()
                .unwrap(),
            )
            .unwrap();
        assert_eq!(
            scene.snapshot().unwrap()["children"][0]["children"][0]["text"],
            "B"
        );
        let previous = scene.snapshot().unwrap();
        assert!(
            scene
                .apply_batch(json!([["insert", 4, 2, null]]).as_array().unwrap())
                .is_err()
        );
        assert_eq!(previous, scene.snapshot().unwrap());
    }

    #[test]
    fn structured_object_batch_and_rollback() {
        let mut scene = Scene::default();
        scene
            .apply_batch(
                json!([
                    {"op": "create", "id": 1, "kind": "fragment", "name": "", "text": ""},
                    {"op": "create", "id": 2, "kind": "element", "name": "panel", "text": ""},
                    {"op": "create", "id": 3, "kind": "text", "name": "", "text": "Hello"},
                    {"op": "attr", "id": 2, "key": "id", "value": "app"},
                    {"op": "insert", "parent": 1, "id": 2, "before": null},
                    {"op": "insert", "parent": 2, "id": 3, "before": null},
                    {"op": "event", "id": 2, "event": "click", "enabled": true}
                ])
                .as_array()
                .unwrap(),
            )
            .unwrap();
        assert_eq!(scene.operations(), 7);
        assert_eq!(
            scene.snapshot().unwrap()["children"][0]["attrs"]["id"],
            "app"
        );
        assert_eq!(
            scene.snapshot().unwrap()["children"][0]["children"][0]["text"],
            "Hello"
        );

        let before = scene.snapshot().unwrap();
        let err_batch = json!([
            {"op": "text", "id": 3, "value": "Changed"},
            {"op": "insert", "parent": 3, "id": 2, "before": null}
        ]);
        assert!(scene.apply_batch(err_batch.as_array().unwrap()).is_err());
        assert_eq!(before, scene.snapshot().unwrap());
    }

    #[test]
    fn direct_typed_mutations() {
        let mut scene = Scene::default();
        scene
            .apply_mutations(&[
                Mutation::Create {
                    id: 1,
                    kind: "fragment".into(),
                    name: String::new(),
                    text: String::new(),
                },
                Mutation::Create {
                    id: 2,
                    kind: "text".into(),
                    name: String::new(),
                    text: "Hi".into(),
                },
                Mutation::Insert {
                    parent: 1,
                    id: 2,
                    before: None,
                },
                Mutation::Text {
                    id: 2,
                    value: "Aligned".into(),
                },
            ])
            .unwrap();
        assert_eq!(scene.operations(), 4);
        assert_eq!(scene.snapshot().unwrap()["children"][0]["text"], "Aligned");
    }

    #[test]
    fn create_validation_duplicate_and_invalid_kind() {
        let mut scene = Scene::default();
        scene
            .apply_mutations(&[Mutation::Create {
                id: 1,
                kind: "fragment".into(),
                name: String::new(),
                text: String::new(),
            }])
            .unwrap();
        assert!(scene
            .apply_mutations(&[Mutation::Create {
                id: 1,
                kind: "element".into(),
                name: "div".into(),
                text: String::new(),
            }])
            .is_err());
        assert!(scene
            .apply_mutations(&[Mutation::Create {
                id: 2,
                kind: "svg-magic".into(),
                name: "x".into(),
                text: String::new(),
            }])
            .is_err());
        assert_eq!(scene.node_count(), 1);
    }

    #[test]
    fn insert_cycle_anchor_and_cross_parent_move() {
        let mut scene = Scene::default();
        scene
            .apply_mutations(&[
                Mutation::Create { id: 1, kind: "fragment".into(), name: String::new(), text: String::new() },
                Mutation::Create { id: 2, kind: "element".into(), name: "a".into(), text: String::new() },
                Mutation::Create { id: 3, kind: "element".into(), name: "b".into(), text: String::new() },
                Mutation::Create { id: 4, kind: "element".into(), name: "c".into(), text: String::new() },
                Mutation::Create { id: 5, kind: "text".into(), name: String::new(), text: "x".into() },
                Mutation::Insert { parent: 1, id: 2, before: None },
                Mutation::Insert { parent: 1, id: 3, before: None },
                Mutation::Insert { parent: 2, id: 4, before: None },
                Mutation::Insert { parent: 3, id: 5, before: None },
            ])
            .unwrap();

        // Self-parenting & ancestor cycle must fail
        assert!(scene.apply_mutations(&[Mutation::Insert { parent: 2, id: 2, before: None }]).is_err());
        assert!(scene.apply_mutations(&[Mutation::Insert { parent: 4, id: 2, before: None }]).is_err());
        // Anchor in wrong parent must fail
        assert!(scene.apply_mutations(&[Mutation::Insert { parent: 2, id: 5, before: Some(5) }]).is_err());
        // Self-anchor no-op keeps tree intact
        scene.apply_mutations(&[Mutation::Insert { parent: 2, id: 4, before: Some(4) }]).unwrap();
        // Cross-parent move before anchor works cleanly
        scene.apply_mutations(&[Mutation::Insert { parent: 2, id: 5, before: Some(4) }]).unwrap();
        let snap = scene.snapshot().unwrap();
        assert_eq!(snap["children"][0]["children"][0]["text"], "x");
        assert_eq!(snap["children"][0]["children"][1]["name"], "c");
        assert!(snap["children"][1].get("children").is_none());
    }

    #[test]
    fn remove_text_attribute_and_event_edge_cases() {
        let mut scene = Scene::default();
        scene
            .apply_mutations(&[
                Mutation::Create { id: 1, kind: "fragment".into(), name: String::new(), text: String::new() },
                Mutation::Create { id: 2, kind: "element".into(), name: "btn".into(), text: String::new() },
                Mutation::Create { id: 3, kind: "text".into(), name: String::new(), text: "ok".into() },
                Mutation::Insert { parent: 1, id: 2, before: None },
                Mutation::Insert { parent: 2, id: 3, before: None },
            ])
            .unwrap();

        // Remove: parent mismatch fails; removing unparented root node is safe no-op
        assert!(scene.apply_mutations(&[Mutation::Remove { parent: Some(1), id: 3 }]).is_err());
        scene.apply_mutations(&[Mutation::Remove { parent: None, id: 1 }]).unwrap();
        // Text on element fails
        assert!(scene.apply_mutations(&[Mutation::Text { id: 2, value: "bad".into() }]).is_err());
        // Event on missing node fails; toggle on valid node succeeds
        assert!(scene.apply_mutations(&[Mutation::Event { id: 99, event: "click".into(), enabled: true }]).is_err());
        scene.apply_mutations(&[
            Mutation::Event { id: 2, event: "click".into(), enabled: true },
            Mutation::Event { id: 2, event: "click".into(), enabled: false },
            Mutation::Attribute { id: 2, key: "theme".into(), value: Some(json!("dark")) },
            Mutation::Attribute { id: 2, key: "theme".into(), value: Some(json!("light")) },
            Mutation::Attribute { id: 2, key: "onclick".into(), value: Some(json!("[function]")) },
        ]).unwrap();
        let snap = scene.snapshot().unwrap();
        assert_eq!(snap["children"][0]["attrs"]["theme"], "light");
        assert!(snap["children"][0]["attrs"].get("onclick").is_none());
        // Delete attribute via None
        scene.apply_mutations(&[Mutation::Attribute { id: 2, key: "theme".into(), value: None }]).unwrap();
        assert!(scene.snapshot().unwrap()["children"][0]["attrs"].get("theme").is_none());
    }

    #[test]
    fn mid_batch_failure_rolls_back_operations_count_and_decoder_equivalence() {
        let arr_batch = json!([
            ["create", 1, "fragment", "", ""],
            ["create", 2, "element", "panel", ""],
            ["create", 3, "text", "", "alpha"],
            ["insert", 1, 2, null],
            ["insert", 2, 3, null],
            ["attr", 2, "k", "v"],
            ["text", 3, "beta"],
            ["event", 2, "click", true],
            ["remove", 2, 3]
        ]);
        let obj_batch = json!([
            {"op": "create", "id": 1, "kind": "fragment", "name": "", "text": ""},
            {"op": "create", "id": 2, "kind": "element", "name": "panel", "text": ""},
            {"op": "create", "id": 3, "kind": "text", "name": "", "text": "alpha"},
            {"op": "insert", "parent": 1, "id": 2, "before": null},
            {"op": "insert", "parent": 2, "id": 3, "before": null},
            {"op": "attr", "id": 2, "key": "k", "value": "v"},
            {"op": "text", "id": 3, "value": "beta"},
            {"op": "event", "id": 2, "event": "click", "enabled": true},
            {"op": "remove", "parent": 2, "id": 3}
        ]);
        let mut s_arr = Scene::default();
        let mut s_obj = Scene::default();
        s_arr.apply_batch(arr_batch.as_array().unwrap()).unwrap();
        s_obj.apply_batch(obj_batch.as_array().unwrap()).unwrap();
        assert_eq!(s_arr.operations(), s_obj.operations());
        assert_eq!(s_arr.snapshot().unwrap(), s_obj.snapshot().unwrap());

        let ops_before = s_arr.operations();
        let snap_before = s_arr.snapshot().unwrap();
        let bad_batch = json!([
            ["attr", 2, "k", "mutated"],
            ["insert", 2, 3, null],
            ["text", 2, "boom-on-element"]
        ]);
        assert!(s_arr.apply_batch(bad_batch.as_array().unwrap()).is_err());
        assert_eq!(s_arr.operations(), ops_before);
        assert_eq!(s_arr.snapshot().unwrap(), snap_before);
    }

    #[test]
    fn matched_control_workload_is_deterministic() {
        let mut scene = Scene::default();
        scene.apply_mutations(&matched_control_init()).unwrap();
        let init_ops = scene.operations();
        assert_eq!(init_ops, 18 + 48 * 5);
        for i in 1..=10 {
            scene.apply_mutations(&matched_control_batch(i)).unwrap();
        }
        assert_eq!(scene.operations(), init_ops + 40);
        assert_eq!(scene.snapshot().unwrap()["children"][0]["attrs"]["theme"], "light");
    }

    #[test]
    fn malformed_json_inputs_are_rejected_without_side_effects() {
        let bad_cases = vec![
            json!(42),
            json!("create"),
            json!([]),
            json!(["create", 1, "element"]),
            json!(["create", "not-an-id", "element", "div", ""]),
            json!(["insert", 1, 2, "bad-anchor"]),
            json!(["remove", 1]),
            json!(["text", 2, 123]),
            json!(["attr", 2, 99, "v"]),
            json!(["event", 2, "click", "yes"]),
            json!(["unknown_op", 1]),
            json!({"op": "create", "kind": "element"}),
            json!({"op": "insert", "parent": 1, "id": 2, "before": "bad"}),
            json!({"op": "remove", "parent": "bad", "id": 2}),
            json!({"op": "text", "id": 2, "value": 99}),
            json!({"op": "attr", "id": 2}),
            json!({"op": "event", "id": 2, "event": "click", "enabled": 1}),
            json!({"op": "bogus"}),
        ];
        for bad in bad_cases {
            assert!(
                Mutation::from_json(&bad).is_err(),
                "expected malformed mutation to fail: {bad}"
            );
        }
    }

    #[test]
    fn deep_nested_tree_boundary_attrs_and_adversarial_rollback() {
        let mut scene = Scene::default();
        let mut init = vec![
            Mutation::Create { id: 1, kind: "fragment".into(), name: String::new(), text: String::new() },
        ];
        // Depth-32 linear chain of elements + leaf text node
        for depth in 2..=33u64 {
            init.push(Mutation::Create {
                id: depth,
                kind: "element".into(),
                name: "box".into(),
                text: String::new(),
            });
            init.push(Mutation::Insert { parent: depth - 1, id: depth, before: None });
        }
        init.push(Mutation::Create {
            id: 34,
            kind: "text".into(),
            name: String::new(),
            text: String::new(), // empty string text boundary
        });
        init.push(Mutation::Insert { parent: 33, id: 34, before: None });
        init.push(Mutation::Attribute {
            id: 33,
            key: "".into(),
            value: Some(json!("empty-key-allowed")),
        });
        init.push(Mutation::Attribute {
            id: 33,
            key: "nonexistent".into(),
            value: None, // deleting absent key is an idempotent no-op
        });
        scene.apply_mutations(&init).unwrap();
        assert_eq!(scene.node_count(), 34);

        // Verify comment nodes also accept Text updates
        scene
            .apply_mutations(&[
                Mutation::Create { id: 35, kind: "comment".into(), name: String::new(), text: "c1".into() },
                Mutation::Insert { parent: 2, id: 35, before: None },
                Mutation::Text { id: 35, value: "c2".into() },
            ])
            .unwrap();

        // Failing batch after structural insert/remove/attr/text must roll back every field and op count
        let snap_before = scene.snapshot().unwrap();
        let ops_before = scene.operations();
        let failing = vec![
            Mutation::Attribute { id: 2, key: "theme".into(), value: Some(json!("dark")) },
            Mutation::Text { id: 34, value: "mutated-leaf".into() },
            Mutation::Remove { parent: Some(2), id: 35 },
            Mutation::Insert { parent: 33, id: 2, before: None }, // deep ancestor cycle!
        ];
        assert!(scene.apply_mutations(&failing).is_err());
        assert_eq!(scene.operations(), ops_before);
        assert_eq!(scene.snapshot().unwrap(), snap_before);
    }

    #[test]
    fn numeric_labels_reach_observation_without_overriding_names() {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "element", "checkbox", ""]),
                json!(["attr", 1, "label", 0]),
            ])
            .unwrap();
        let name = |scene: &Scene| {
            scene
                .to_gcp_element(1, None, &BTreeMap::new(), None)
                .unwrap()
                .name
        };
        assert_eq!(name(&scene).as_deref(), Some("0"));
        assert_eq!(scene.node(1).unwrap().attrs["label"], 0);
        scene
            .apply_batch(&[json!(["attr", 1, "label", -2.5])])
            .unwrap();
        assert_eq!(name(&scene).as_deref(), Some("-2.5"));
        scene
            .apply_batch(&[json!(["attr", 1, "name", "Keep"])])
            .unwrap();
        assert_eq!(name(&scene).as_deref(), Some("Keep"));
    }

    #[test]
    fn incremental_attribute_diagnostics_match_one_atomic_publication() {
        let mut history = vec![
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "image", ""]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "element", "row", ""]),
            json!(["insert", 1, 3, null]),
            json!(["attr", 3, "id", "target"]),
        ];
        let mut live = Scene::default();
        live.apply_batch(&history).unwrap();
        for batch in [
            vec![json!(["attr", 2, "src", "image"]), json!(["attr", 3, "role", "slider"])],
            vec![json!(["attr", 2, "testid", "target"])],
            vec![
                json!(["attr", 3, "min", 0]),
                json!(["attr", 3, "max", 10]),
                json!(["attr", 3, "value", 5]),
                json!(["attr", 3, "step", 1]),
            ],
            vec![json!(["attr", 3, "value", 11])],
            vec![json!(["attr", 3, "value", 3])],
            vec![json!(["attr", 2, "src", null]), json!(["attr", 3, "width", "bad"])],
            vec![json!(["attr", 3, "step", 0]), json!(["attr", 3, "unexpected", 1])],
            vec![json!(["attr", 3, "width", 120]), json!(["attr", 3, "unexpected", null])],
            vec![json!(["attr", 2, "testid", null])],
        ] {
            live.apply_batch(&batch).unwrap();
            history.extend(batch);
            let mut fresh = Scene::default();
            fresh.apply_batch(&history).unwrap();
            assert_eq!(live.diagnostics(), fresh.diagnostics());
        }
    }

    #[test]
    fn p0_contract_revision_diagnostics_event_v2_animation_and_gcp_projection() {
        let mut scene = Scene::default();
        assert_eq!(scene.revision(), 0);
        scene
            .apply_batch(
                json!([
                    ["create", 1, "fragment", "", ""],
                    ["create", 2, "element", "button", ""],
                    ["attr", 2, "id", "save-btn"],
                    ["attr", 2, "background", "#829D89"],
                    ["attr", 2, "width", "120px"],
                    ["event", 2, "click", true, {"listenerId": "l-1", "generation": 1, "phase": "bubble"}],
                    ["motion", 2, {
                        "op": "submit_track",
                        "track": {
                            "track_id": "press",
                            "identity": {"scene_id": "main", "element_id": "save-btn"},
                            "channel": "opacity",
                            "driver": {"kind": "tween", "duration_ms": 120, "easing": "ease_out"},
                            "from": {"kind": "scalar", "value": 1.0},
                            "to": {"kind": "scalar", "value": 0.8}
                        }
                    }],
                    ["create", 3, "text", "", "Save"],
                    ["insert", 2, 3, null],
                    ["insert", 1, 2, null],
                    ["create", 4, "element", "unknown-widget", ""],
                    ["attr", 4, "id", "save-btn"],
                    ["attr", 4, "color", "not-a-color"],
                    ["insert", 1, 4, null]
                ])
                .as_array()
                .unwrap(),
            )
            .unwrap();
        assert_eq!(scene.revision(), 1);
        assert!(scene.has_listener(2, "click"));
        assert_eq!(scene.motion_tracks().len(), 1);
        assert_eq!(scene.motion_seq(), 1);
        assert!(scene.diagnostics().iter().any(|d| d.code == DiagnosticCode::UnsupportedElement));
        assert!(scene.diagnostics().iter().any(|d| d.code == DiagnosticCode::DuplicatePublicId));
        assert!(scene.diagnostics().iter().any(|d| d.code == DiagnosticCode::InvalidColor));

        let gcp = scene
            .to_gcp_snapshot(
                "settings-demo",
                "proc-1:gen-1",
                "main-window",
                "win-1",
                "stream-1",
                42,
                1000,
                &BTreeMap::new(),
                Some(2),
            )
            .unwrap();
        assert_eq!(gcp["protocolVersion"], "0.1");
        assert_eq!(gcp["revision"], 1);
        let btn = &gcp["root"]["children"][0];
        assert_eq!(btn["id"], "save-btn");
        assert_eq!(btn["role"], "button");
        assert_eq!(btn["name"], "Save");
        assert_eq!(btn["states"]["focused"], true);
    }

    #[test]
    fn aspect_ratio_tracks_only_finite_positive_layout_values() {
        let mut scene = Scene::default();
        scene.apply_batch(&[json!(["create", 1, "element", "panel", ""])]).unwrap();
        for (value, expected) in [
            (json!(16.0 / 9.0), Some(16.0 / 9.0)),
            (json!(0.5), Some(0.5)),
            (json!(0), None),
            (json!(-1), None),
            (json!(1e-100), None),
            (json!(1e100), None),
            (json!("1.5"), None),
            (json!(true), None),
            (json!(2), Some(2.0)),
            (json!(null), None),
        ] {
            scene.apply_batch(&[json!(["attr", 1, "aspectRatio", value])]).unwrap();
            let attrs = &scene.node(1).unwrap().attrs;
            let (layout, ..) = parse_layout_and_visual(1, None, attrs, &mut Vec::new());
            assert_eq!(layout.aspect_ratio, expected, "input {value}");
        }
    }

    #[test]
    fn rendering_p0_gradient_shadow_path_spring_and_focus_props_parse_cleanly() {
        let mut scene = Scene::default();
        scene
            .apply_batch(
                json!([
                    ["create", 1, "fragment", "", ""],
                    ["create", 2, "element", "panel", ""],
                    ["attr", 2, "id", "hero-panel"],
                    ["attr", 2, "flexWrap", true],
                    ["attr", 2, "gradient", {"angle": 135, "colors": ["#272926", "#829D89"]}],
                    ["attr", 2, "boxShadow", {"color": "rgba(0,0,0,0.4)", "offsetY": 8, "blurRadius": 20}],
                    ["attr", 2, "textRenderingMode", "grayscale"],
                    ["attr", 2, "cornerRadii", [12.0, 0.0, 8.0, 4.0]],
                    ["attr", 2, "focusable", true],
                    ["attr", 2, "tabIndex", 0],
                    ["attr", 2, "focusUp", "header-btn"],
                    ["motion", 2, {
                        "op": "submit_track",
                        "track": {
                            "track_id": "spring-w",
                            "identity": {"scene_id": "main", "element_id": "hero-panel"},
                            "channel": "width",
                            "driver": {"kind": "spring", "preset": {"preset": "raw", "stiffness": 220.0, "damping": 22.0, "mass": 1.0}},
                            "from": {"kind": "scalar", "value": 160.0},
                            "to": {"kind": "scalar", "value": 280.0}
                        }
                    }],
                    ["create", 3, "element", "custom_paint", ""],
                    ["attr", 3, "paintCommands", [
                        {"kind": "path", "fill": false, "stroke_width": 2.0, "color": {"r": 0.51, "g": 0.62, "b": 0.54, "a": 1.0},
                         "line_cap": "round", "line_join": "round", "miter_limit": 6.0, "dash": [4.0, 2.0],
                         "fill_rule": "nonzero", "ops": [
                            {"op": "move_to", "x": 4.0, "y": 24.0},
                            {"op": "curve_to", "x": 44.0, "y": 8.0, "cx": 24.0, "cy": 2.0},
                            {"op": "cubic_to", "x": 64.0, "y": 20.0, "cp1x": 48.0, "cp1y": 0.0, "cp2x": 58.0, "cp2y": 30.0}
                        ]}
                    ]],
                    ["insert", 2, 3, null],
                    ["create", 4, "element", "panel", ""],
                    ["attr", 4, "radialGradient", {"colors": ["#272926", "#829D89"]}],
                    ["insert", 1, 2, null],
                    ["insert", 1, 4, null]
                ])
                .as_array()
                .unwrap(),
            )
            .unwrap();

        let n2 = scene.node(2).unwrap();
        let mut diags = Vec::new();
        let (layout, visual, _overlay, _recipe) =
            parse_layout_and_visual(2, Some("hero-panel"), &n2.attrs, &mut diags);
        assert_eq!(layout.flex_wrap, Some(true));
        assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");
        assert!(visual.gradient.is_some());
        assert_eq!(visual.box_shadow.as_ref().map(|v| v.len()), Some(1));
        assert_eq!(visual.corner_radii, Some([12.0, 0.0, 8.0, 4.0]));
        assert_eq!(
            visual.text_rendering_mode,
            Some(contract::TextRenderingModeProp::Grayscale)
        );
        let focus = contract::parse_focus_props(&n2.attrs);
        assert_eq!(focus.focusable, Some(true));
        assert_eq!(focus.tab_index, Some(0));
        assert_eq!(focus.focus_up.as_deref(), Some("header-btn"));

        let n3 = scene.node(3).unwrap();
        let cmds: Vec<contract::PaintCommand> =
            serde_json::from_value(n3.attrs["paintCommands"].clone()).unwrap();
        match &cmds[0] {
            contract::PaintCommand::Path {
                ops, line_cap, line_join, miter_limit, dash, fill_rule, ..
            } => {
                assert_eq!(*line_cap, Some(contract::StrokeLineCap::Round));
                assert_eq!(*line_join, Some(contract::StrokeLineJoin::Round));
                assert_eq!(*miter_limit, Some(6.0));
                assert_eq!(dash, &vec![4.0, 2.0]);
                assert_eq!(*fill_rule, Some(contract::PathFillRule::NonZero));
                assert!(ops.iter().any(|op| matches!(op, contract::PathOp::CubicTo { .. })));
            }
            other => panic!("expected path command, got {other:?}"),
        }

        assert!(
            scene
                .diagnostics()
                .iter()
                .any(|d| d.code == DiagnosticCode::UnsupportedProperty && d.target == "radialGradient")
        );
    }

    #[test]
    fn detaching_non_motion_nodes_skips_evict_log_while_motion_nodes_emit_and_cap() {
        let mut scene = Scene::default();
        scene
            .apply_batch(
                json!([
                    ["create", 1, "fragment", "", ""],
                    ["create", 2, "element", "row", ""],
                    ["attr", 2, "id", "plain-row-1"],
                    ["insert", 1, 2, null],
                    ["create", 3, "element", "panel", ""],
                    ["attr", 3, "id", "motion-card-1"],
                    ["insert", 1, 3, null],
                    ["motion", 3, {
                        "op": "register_identity",
                        "identity": {"scene_id": "main", "element_id": "motion-card-1"}
                    }]
                ])
                .as_array()
                .unwrap(),
            )
            .unwrap();
        assert_eq!(scene.motion_events_since(0).unwrap().len(), 1);

        // Detaching plain row must not emit EvictElement
        scene
            .apply_batch(json!([["remove", 1, 2]]).as_array().unwrap())
            .unwrap();
        assert_eq!(scene.motion_events_since(0).unwrap().len(), 1);

        // Detaching motion-registered card must emit EvictElement
        scene
            .apply_batch(json!([["remove", 1, 3]]).as_array().unwrap())
            .unwrap();
        let events = scene.motion_events_since(0).unwrap();
        assert_eq!(events.len(), 2);
        assert!(matches!(
            events[1].2,
            MotionOp::EvictElement { ref element_id, .. } if element_id == "motion-card-1"
        ));
    }

    #[test]
    fn g1_to_g5_compositor_transform_blur_and_diagnostics_parse_cleanly() {
        let mut scene = Scene::default();
        scene
            .apply_batch(
                json!([
                    ["create", 1, "fragment", "", ""],
                    ["create", 2, "element", "panel", ""],
                    ["attr", 2, "id", "compositor-card"],
                    ["attr", 2, "groupOpacity", 0.5],
                    ["attr", 2, "blendMode", "multiply"],
                    ["attr", 2, "transform2d", {
                        "translateX": 12.0,
                        "translateY": -8.0,
                        "scaleX": 2.0,
                        "scaleY": 1.5,
                        "rotateDeg": 45.0,
                        "skewXDeg": 5.0
                    }],
                    ["attr", 2, "transformOrigin", [0.25, 0.75]],
                    ["attr", 2, "contentBlur", 6.0],
                    ["attr", 2, "backdropBlur", 14.0],
                    ["attr", 2, "backdropTint", "rgba(39, 41, 38, 0.45)"],
                    ["insert", 1, 2, null],
                    ["create", 3, "element", "panel", ""],
                    ["attr", 3, "id", "unsupported-transforms"],
                    ["attr", 3, "transform", "rotate(45deg)"],
                    ["attr", 3, "blurAlgorithm", "gaussian"],
                    ["attr", 3, "transform3d", {"rotateX": 30.0, "perspective": 600.0}],
                    ["insert", 1, 3, null]
                ])
                .as_array()
                .unwrap(),
            )
            .unwrap();

        let n2 = scene.node(2).unwrap();
        let mut diags2 = Vec::new();
        let (_layout2, visual2, _overlay2, _recipe2) =
            parse_layout_and_visual(2, Some("compositor-card"), &n2.attrs, &mut diags2);
        assert!(diags2.is_empty(), "unexpected diagnostics on node 2: {diags2:?}");
        assert_eq!(visual2.group_opacity, Some(0.5));
        assert_eq!(visual2.blend_mode, Some(contract::BlendModeProp::Multiply));
        assert_eq!(visual2.content_blur, Some(6.0));
        assert_eq!(visual2.backdrop_blur, Some(14.0));
        assert!(visual2.backdrop_tint.is_some());
        let tf = visual2.transform_2d.expect("transform_2d parsed");
        assert!((tf.translate_x - 12.0).abs() < 1e-4);
        assert!((tf.translate_y + 8.0).abs() < 1e-4);
        assert!((tf.scale_x - 2.0).abs() < 1e-4);
        assert!((tf.scale_y - 1.5).abs() < 1e-4);
        assert!((tf.rotate_deg - 45.0).abs() < 1e-4);
        assert!((tf.skew_x_deg - 5.0).abs() < 1e-4);
        assert!((tf.origin_x - 0.25).abs() < 1e-4);
        assert!((tf.origin_y - 0.75).abs() < 1e-4);
        assert!(!tf.origin_is_pixels);

        let n3 = scene.node(3).unwrap();
        let mut diags3 = Vec::new();
        let _ = parse_layout_and_visual(3, Some("unsupported-transforms"), &n3.attrs, &mut diags3);
        assert_eq!(diags3.len(), 3, "expected 3 unsupported diagnostics: {diags3:?}");
        assert!(diags3.iter().any(|d| d.target == "blurAlgorithm"));
        assert!(diags3
            .iter()
            .all(|d| d.code == contract::DiagnosticCode::UnsupportedProperty));
    }
}


