//! Strongly-typed host scene mutation protocol shared across Hermes/JSI and Web bridges.
//! Decodes both the compact positional JSON array wire format used by `shared/scene.js`
//! (`["create", id, kind, name, data]`, ...) and strict tagged JSON objects
//! (`{"op":"create", ...}`) into [`Mutation`] before applying batches transactionally.
use serde_json::{Map, Value};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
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
}

fn field<'a>(arr: &'a [Value], index: usize) -> Result<&'a Value, String> {
    arr.get(index)
        .ok_or_else(|| format!("missing field #{index}"))
}

fn id(arr: &[Value], index: usize) -> Result<u64, String> {
    field(arr, index)?
        .as_u64()
        .ok_or_else(|| format!("field #{index} is not a node id"))
}

fn string<'a>(arr: &'a [Value], index: usize) -> Result<&'a str, String> {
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
                "event" => Ok(Self::Event {
                    id: id(a, 1)?,
                    event: string(a, 2)?.to_owned(),
                    enabled: field(a, 3)?
                        .as_bool()
                        .ok_or_else(|| "invalid event toggle".to_owned())?,
                }),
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
                "event" => Ok(Self::Event {
                    id: obj_u64(obj, "id")?,
                    event: obj_str(obj, "event")?.to_owned(),
                    enabled: obj
                        .get("enabled")
                        .and_then(Value::as_bool)
                        .ok_or_else(|| "missing or invalid 'enabled' bool".to_owned())?,
                }),
                op => Err(format!("unsupported mutation {op}")),
            };
        }

        Err("mutation must be JSON array or tagged object".to_owned())
    }
}

#[derive(Clone, Debug)]
struct Node {
    kind: String,
    name: String,
    data: String,
    attrs: Map<String, Value>,
    parent: Option<u64>,
    children: Vec<u64>,
}

#[derive(Clone, Debug, Default)]
pub struct Scene {
    nodes: BTreeMap<u64, Node>,
    root: Option<u64>,
    operations: usize,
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
        // No half-applied visible batch on malformed bridge input.
        let mut candidate = self.clone();
        for mutation in batch {
            candidate.apply(mutation)?;
        }
        *self = candidate;
        Ok(())
    }

    fn apply(&mut self, mutation: &Mutation) -> Result<(), String> {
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
                self.nodes.insert(
                    *id,
                    Node {
                        kind: kind.clone(),
                        name: name.clone(),
                        data: text.clone(),
                        attrs: Map::new(),
                        parent: None,
                        children: vec![],
                    },
                );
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
                    self.nodes
                        .get_mut(&old_parent)
                        .unwrap()
                        .children
                        .retain(|v| *v != child);
                }
                let siblings = &mut self.nodes.get_mut(&parent).unwrap().children;
                let position = match before {
                    None => siblings.len(),
                    Some(anchor) => siblings
                        .iter()
                        .position(|v| *v == anchor)
                        .ok_or_else(|| format!("anchor vanished {anchor}"))?,
                };
                siblings.insert(position, child);
                self.nodes.get_mut(&child).unwrap().parent = Some(parent);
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
                    self.nodes
                        .get_mut(&p)
                        .unwrap()
                        .children
                        .retain(|v| *v != child);
                    self.nodes.get_mut(&child).unwrap().parent = None;
                }
            }
            Mutation::Text { id, value } => {
                let target = *id;
                let node = self
                    .nodes
                    .get_mut(&target)
                    .ok_or_else(|| format!("text missing node {target}"))?;
                if node.kind != "text" && node.kind != "comment" {
                    return Err(format!("text target type invalid {target}"));
                }
                node.data = value.clone();
            }
            Mutation::Attribute { id, key, value } => {
                let target = *id;
                let attrs = &mut self
                    .nodes
                    .get_mut(&target)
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
            Mutation::Event {
                id,
                event: _event_name,
                enabled: _enabled,
            } => {
                let target = *id;
                if !self.nodes.contains_key(&target) {
                    return Err(format!("event target missing {target}"));
                }
                // Event callbacks remain in Hermes; only serializable toggle crosses JSI.
            }
        }
        self.operations += 1;
        Ok(())
    }

    pub fn operations(&self) -> usize {
        self.operations
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    fn snapshot_node(&self, id: u64) -> Result<Value, String> {
        let node = self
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
        let id = self.root.ok_or("no root fragment")?;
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
/// per iteration so host `Scene` and GPUI `Render` costs can be compared fairly at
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
}
