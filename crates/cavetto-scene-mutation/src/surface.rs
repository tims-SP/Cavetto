//! Compose providers into a shell without changing either private Scene.
use super::Scene;
use std::sync::Arc;

/// Only the host assigns this prefix when mounting a provider. Validate
/// references as well as definitions, before a command can enter the log.
pub(super) fn reserved(id: &str) -> bool {
    id.starts_with("@surface/")
}

pub(super) fn addresses_surface(op: &super::MotionOp) -> bool {
    use super::MotionOp;
    let identity = |id: &cavetto_motion::MotionIdentity| {
        reserved(&id.element_id)
            || reserved(&id.scene_id)
            || id.scope_id.as_deref().is_some_and(reserved)
            || id.shared_id.as_deref().is_some_and(reserved)
    };
    match op {
        MotionOp::RegisterIdentity { identity: id, .. } => identity(id),
        MotionOp::SubmitTrack { track } => {
            reserved(&track.track_id)
                || identity(&track.identity)
                || track.group_id.as_deref().is_some_and(reserved)
                || matches!(&track.driver, cavetto_motion::DriverKind::GestureDriven { gesture_id }
                    if reserved(gesture_id))
        }
        MotionOp::ControlTrack { track_id, .. } | MotionOp::ControlAcceptedClip { track_id, .. } => {
            reserved(track_id)
        }
        MotionOp::EvictElement { element_id, .. }
        | MotionOp::EvictAcceptedClip { element_id, .. } => reserved(element_id),
        MotionOp::RetireGroup { group_id } => reserved(group_id),
        MotionOp::RegisterGroup { group } => {
            reserved(&group.group_id)
                || group
                    .track_ids
                    .iter()
                    .chain(&group.child_groups)
                    .any(|id| reserved(id))
        }
        MotionOp::StateMachine {
            machine,
            machine_id,
            ..
        } => {
            machine_id.as_deref().is_some_and(reserved)
                || machine.as_ref().is_some_and(|machine| {
                    reserved(&machine.machine_id)
                        || machine
                            .transitions
                            .iter()
                            .flat_map(|transition| &transition.motion_ids)
                            .any(|id| reserved(id))
                })
        }
        MotionOp::SharedTransition {
            session_id,
            shared_id,
            source_element_id,
            target_element_id,
            ..
        } => [session_id, shared_id, source_element_id, target_element_id]
            .into_iter()
            .any(|id| reserved(id)),
        MotionOp::UpdateEnvironment { .. } => false,
    }
}

impl Scene {
    pub fn mounted_motion(&self) -> &std::collections::BTreeMap<u16, Scene> {
        &self.data.mounted_motion
    }

    /// Public query selectors stay unchanged. Motion resolves private element
    /// IDs in the same host-assigned namespace as their input targets.
    pub fn motion_element_id(&self, id: u64, node: &super::SceneNode) -> String {
        let namespace = (id >> 32) as u16;
        let scoped =
            id >> 32 == u64::from(namespace) && self.data.mounted_motion.contains_key(&namespace);
        let local = if scoped { id & u64::from(u32::MAX) } else { id };
        let name = super::contract::extract_public_id(&node.attrs)
            .unwrap_or_else(|| format!("node-{local}"));
        if scoped {
            format!("@surface/{namespace}/{name}")
        } else {
            name
        }
    }

    /// Resolve a local numeric or public reference in the requester's mounted
    /// surface. Shell and sibling applications may legitimately reuse IDs.
    /// Never accept a pre-composed namespace supplied by application code.
    pub fn resolve_surface_target(
        &self,
        requester: u64,
        local_id: Option<u64>,
        public_id: Option<&str>,
    ) -> Option<u64> {
        self.surface_node(requester, local_id, public_id)
            .filter(|id| *id != requester)
    }

    /// Is this the only attached control with the given public ID in its
    /// own surface and revision? A direct control can be a child of the
    /// Shell slot itself. This checks identity, not trust or visibility.
    pub fn matches_surface_control(&self, target: u64, public_id: &str, revision: u64) -> bool {
        revision == self.revision()
            && self.surface_node(target, None, Some(public_id)) == Some(target)
    }

    fn surface_node(
        &self,
        requester: u64,
        local_id: Option<u64>,
        public_id: Option<&str>,
    ) -> Option<u64> {
        let numeric = match (local_id, public_id) {
            (Some(id), None) if self.data.mounted_motion.is_empty() => Some(id),
            (Some(id), None) if u32::try_from(id).is_ok() => {
                Some((requester & !u64::from(u32::MAX)) | id)
            }
            (None, Some(name)) if !name.trim().is_empty() => None,
            _ => return None,
        };
        let root = self.root_id()?;
        let mut pending = vec![root];
        let mut attached = false;
        let mut found = None;
        while let Some(id) = pending.pop() {
            let node = self.node(id)?;
            if self.same_surface(requester, id) {
                attached |= id == requester;
                let matches = match numeric {
                    Some(target) => target == id,
                    None => super::contract::extract_public_id(&node.attrs).as_deref() == public_id,
                };
                if matches && found.replace(id).is_some() {
                    return None;
                }
            } else if !self.same_surface(root, id) {
                // A provider cannot contain further mounted surfaces.
                continue;
            }
            pending.extend(&node.children);
        }
        found.filter(|_| attached)
    }

    /// Local node numbers are u32 in this composition. The host assigns the
    /// high bits, retaining exact JS integer representation across the bridge.
    /// The slot is a leaf owned by the shell. Only mounted nodes are published.
    pub fn mount_surfaces(
        &self,
        mounts: &[(&str, &Self, u16)],
        revision: u64,
    ) -> Result<Self, String> {
        if self
            .nodes()
            .last_key_value()
            .is_some_and(|(id, _)| *id > u32::MAX as u64)
        {
            return Err("invalid surface namespace or shell node ID".into());
        }
        // Clone the shell index once. Every slot resolves against the unmodified
        // shell, so a provider cannot shadow a later mount with its public ID.
        let mut result = (*self.data).clone();
        let mut namespaces = std::collections::BTreeSet::new();
        let mut slots = std::collections::BTreeSet::new();
        for &(slot, provider, namespace) in mounts {
            if namespace == 0 || !namespaces.insert(namespace) {
                return Err("invalid or repeated surface namespace".into());
            }
            if provider.data.requires_root_motion || !provider.data.mounted_motion.is_empty() {
                return Err("unsupported root motion in provider".into());
            }
            // Keep the private bounded log by reference. The Host consumes
            // its own cursor, even when intermediate publications coalesce.
            result.mounted_motion.insert(namespace, provider.clone());
            let slot = self.find_by_public_id(slot).ok_or("missing surface slot")?;
            let root = provider.root_id().ok_or("missing provider root")?;
            let prefix = u64::from(namespace) << 32;
            if !slots.insert(slot) {
                return Err("repeated surface slot".into());
            }
            let mount = result.node_mut(slot).ok_or("invalid surface slot")?;
            if !mount.children.is_empty() {
                return Err("surface slot is occupied".into());
            }
            let children = &provider.node(root).ok_or("invalid provider root")?.children;
            mount.children.extend(children.iter().map(|id| prefix | id));
            let mut pending = children.clone();
            while let Some(local) = pending.pop() {
                let mut node = provider
                    .node(local)
                    .ok_or("invalid provider child")?
                    .clone();
                if local > u32::MAX as u64 || result.nodes.contains_key(&(prefix | local)) {
                    return Err("invalid or repeated provider node ID".into());
                }
                node.id = prefix | local;
                if let Some(binding) = provider.data.input_bindings.get(&local) {
                    result.input_bindings.insert(node.id, binding.clone());
                }
                if let Some(binding) = provider.data.drag_bindings.get(&local) {
                    result.drag_bindings.insert(node.id, binding.clone());
                }
                if let Some(binding) = provider.data.context_bindings.get(&local) {
                    result.context_bindings.insert(node.id, binding.clone());
                }
                node.parent = match node.parent {
                    Some(id) if id == root => Some(slot),
                    Some(id) => Some(prefix | id),
                    None => return Err("missing provider parent".into()),
                };
                pending.extend_from_slice(&node.children);
                for id in &mut node.children {
                    *id |= prefix;
                }
                result.nodes.insert(node.id, Arc::new(node));
            }
        }
        result.revision = revision;
        result.recompute_diagnostics();
        Ok(Self {
            data: Arc::new(result),
        })
    }
}

/// A browser sends the same group of private batches to Rune and its Dev
/// bridge. Publish only after the entire group and its mount have succeeded.
#[derive(Clone, Default)]
pub struct WebSurfaces(Vec<Scene>);

impl WebSurfaces {
    pub fn commit(&mut self, output: &mut Scene, packet: &serde_json::Value) -> Result<(), String> {
        if let Some(single) = packet.as_array() {
            return output.apply_batch(single);
        }
        let changes = packet
            .get("surfaces")
            .and_then(serde_json::Value::as_array)
            .filter(|list| !list.is_empty() && list.len() <= usize::from(u16::MAX) + 1)
            .ok_or("invalid surface set")?;
        // Management pages have no published provider. Only the trusted
        // workspace coordinator sends a grouped packet. A Worker sends
        // ordinary local batch arrays and cannot hide other applications.
        let shell_only = match packet.get("shellOnly") {
            None | Some(serde_json::Value::Bool(false)) => false,
            Some(serde_json::Value::Bool(true)) => true,
            _ => return Err("invalid shellOnly marker".into()),
        };
        let mounts_spec: Vec<(String, usize)> = if shell_only {
            if packet["active"].as_u64() != Some(0)
                || !packet["mounts"].as_array().is_some_and(Vec::is_empty)
            {
                return Err("invalid shell-only publication".into());
            }
            Vec::new()
        } else if let Some(mounts) = packet.get("mounts") {
            let explicit = mounts.as_array().ok_or("invalid surface mounts")?;
            if explicit.is_empty() {
                return Err("empty surface mounts".into());
            }
            let mut parsed = Vec::with_capacity(explicit.len());
            for item in explicit {
                let slot = item
                    .get("slot")
                    .and_then(serde_json::Value::as_str)
                    .filter(|s| !s.is_empty())
                    .ok_or("invalid mount slot")?;
                let index = item
                    .get("surface")
                    .and_then(serde_json::Value::as_u64)
                    .filter(|i| (1..=u64::from(u16::MAX)).contains(i))
                    .ok_or("invalid mount surface index")? as usize;
                if index >= changes.len() {
                    return Err("mount surface index out of bounds".into());
                }
                parsed.push((slot.to_string(), index));
            }
            parsed
        } else {
            let active = packet
                .get("active")
                .and_then(serde_json::Value::as_u64)
                .filter(|index| (1..=u64::from(u16::MAX)).contains(index))
                .ok_or("invalid active surface")? as usize;
            if active >= changes.len() {
                return Err("invalid surface set or active index".into());
            }
            vec![("app-surface".to_string(), active)]
        };
        // Namespace assignments are stable until a generation reset.
        let mut next = if self.0.is_empty() {
            Self((0..changes.len()).map(|_| Scene::default()).collect())
        } else if changes.len() == self.0.len() {
            self.clone()
        } else {
            return Err("surface set changed without reset".into());
        };
        // Only the workspace coordinator sends a grouped packet. A new
        // Shell VM starts its local node IDs at one again. Stage that private
        // root on the clone and preserve all provider namespaces and state.
        match packet.get("replaceShell") {
            None | Some(serde_json::Value::Bool(false)) => {}
            Some(serde_json::Value::Bool(true)) if !self.0.is_empty() => {
                next.0[0] = Scene::default();
            }
            _ => return Err("invalid shell replacement".into()),
        }
        for (scene, updates) in next.0.iter_mut().zip(changes) {
            for batch in updates.as_array().ok_or("invalid surface updates")? {
                scene.apply_batch(batch.as_array().ok_or("invalid local batch")?)?;
            }
        }
        if next.0[0].root_id().is_none() {
            return Err("missing shell root".into());
        }
        let mount_refs: Vec<(&str, &Scene, u16)> = mounts_spec
            .iter()
            .map(|(slot, idx)| (slot.as_str(), &next.0[*idx], *idx as u16))
            .collect();
        *output = next.0[0].mount_surfaces(
            &mount_refs,
            output
                .revision()
                .checked_add(1)
                .ok_or("revision exhausted")?,
        )?;
        *self = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn overlay_references_are_local_unique_and_bound_to_the_published_scene() {
        let mut shell = Scene::default();
        shell
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "button", ""]),
                json!(["attr", 2, "id", "open"]),
                json!(["insert", 1, 2, null]),
                json!(["create", 3, "element", "column", ""]),
                json!(["attr", 3, "id", "page"]),
                json!(["insert", 1, 3, null]),
                json!(["create", 4, "element", "column", ""]),
                json!(["attr", 4, "id", "aside"]),
                json!(["insert", 1, 4, null]),
            ])
            .unwrap();
        let provider = |button: u64| {
            let mut app = Scene::default();
            app.apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", button, "element", "button", ""]),
                json!(["attr", button, "id", "open"]),
                json!(["insert", 1, button, null]),
                json!(["create", 3, "element", "overlay_scope", ""]),
                json!(["insert", 1, 3, null]),
                json!(["create", 4, "element", "button", ""]),
                json!(["attr", 4, "id", "open"]),
            ])
            .unwrap();
            app
        };
        let mut page = provider(2);
        let pair = shell
            .mount_surfaces(&[("page", &page, 3), ("aside", &page, 5)], 4)
            .unwrap();
        let prefix = 3u64 << 32;
        let request = prefix | 3;
        // Directly attached provider buttons have a Shell parent. Their
        // identity is local to the target, never inherited from the slot.
        let control = prefix | 2;
        assert_eq!(pair.node(control).unwrap().parent, Some(3));
        assert!(pair.matches_surface_control(control, "open", 4));
        assert!(pair.matches_surface_control((5u64 << 32) | 2, "open", 4));
        assert!(pair.matches_surface_control(2, "open", 4));
        assert!(!pair.matches_surface_control(control, "open", 3));
        assert!(!pair.matches_surface_control(control, "page", 4));
        assert!(!pair.matches_surface_control(request, "open", 4));
        assert!(!pair.matches_surface_control((8u64 << 32) | 2, "open", 4));
        assert!(!page.matches_surface_control(4, "open", page.revision()));
        assert!(page.matches_surface_control(2, "open", page.revision()));
        assert_eq!(pair.resolve_surface_target(control, None, Some("open")), None);
        assert_eq!(pair.resolve_surface_target(control, Some(2), None), None);
        assert_eq!(pair.resolve_surface_target(3, None, Some("open")), Some(2));
        assert_eq!(
            pair.resolve_surface_target(request, Some(2), None),
            Some(prefix | 2)
        );
        assert_eq!(
            pair.resolve_surface_target(request, None, Some("open")),
            Some(prefix | 2)
        );
        assert_eq!(
            pair.resolve_surface_target(request, Some((5u64 << 32) | 2), None),
            None
        );
        assert_eq!(
            pair.resolve_surface_target(request, None, Some("aside")),
            None
        );
        assert_eq!(page.resolve_surface_target(4, None, Some("open")), None);
        assert_eq!(page.resolve_surface_target(3, Some(4), None), None);
        assert_eq!(page.resolve_surface_target(3, Some(3), None), None);
        page.apply_batch(&[json!(["insert", 1, 4, null])]).unwrap();
        let duplicate = shell.mount_surfaces(&[("page", &page, 3)], 5).unwrap();
        assert!(!duplicate.matches_surface_control(control, "open", 5));
        assert!(!duplicate.matches_surface_control(prefix | 4, "open", 5));
        assert_eq!(
            duplicate.resolve_surface_target(request, None, Some("open")),
            None
        );
        assert_eq!(
            shell.resolve_surface_target(request, None, Some("open")),
            None
        );
        let replacement = shell
            .mount_surfaces(&[("page", &provider(6), 3)], 6)
            .unwrap();
        assert!(!replacement.matches_surface_control(control, "open", 6));
        assert!(replacement.matches_surface_control(prefix | 6, "open", 6));
        assert_eq!(
            replacement.resolve_surface_target(request, Some(2), None),
            None
        );
        assert_eq!(
            replacement.resolve_surface_target(request, None, Some("open")),
            Some(prefix | 6)
        );
    }

    #[test]
    fn a_local_batch_cannot_name_or_control_host_surface_tracks() {
        let mut scene = Scene::default();
        let private = "@surface/1/indicator";
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "column", ""]),
                json!(["insert", 1, 2, null]),
                json!(["attr", 2, "id", "local/@surface/1/indicator"]),
                json!(["attr", 2, "label", private]),
            ])
            .unwrap();
        let before = scene.clone();
        let track = |id: &str, target: &str| {
            json!({"op":"submit_track", "track":{
                "track_id":id, "identity":{"scene_id":"main", "element_id":target},
                "channel":"width", "driver":{"kind":"tween","duration_ms":180},
                "from":{"kind":"scalar","value":0.0}, "to":{"kind":"scalar","value":34.0}
            }})
        };
        let machine = |id: &str| {
            json!({"op":"state_machine","machine":{
                "machine_id":"m","current_state":"a","states":["a","b"],
                "transitions":[{"from_state":"a","event":"go","to_state":"b",
                                "motion_ids":["other",id]}]
            }})
        };
        let group = |id: &str| {
            json!({"op":"register_group","group":{
                "group_id":"g","kind":{"kind":"parallel"},"track_ids":["other",id]
            }})
        };
        for op in [
            track(private, "bar"),
            track("track", private),
            json!({"op":"control_track","track_id":private,"action":"cancel"}),
            json!({"op":"register_identity","identity":{"scene_id":"main","element_id":private}}),
            json!({"op":"evict_element","element_id":private,"reason":"rebind"}),
            json!({"op":"shared_transition","session_id":"s","shared_id":"shared",
                   "source_element_id":"source","target_element_id":private}),
            machine(private),
            group(private),
        ] {
            let message = scene
                .apply_batch(&[json!(["attr", 2, "id", "new"]), json!(["motion", 2, op])])
                .unwrap_err();
            assert!(message.contains("@surface/"), "{op}: {message}");
            assert!(scene.same_snapshot(&before));
        }
        for key in ["id", "testId", "testid", "sharedId"] {
            assert!(scene
                .apply_batch(&[json!(["attr", 2, key, private])])
                .is_err());
            assert!(scene.same_snapshot(&before));
        }
        scene
            .apply_batch(&[
                json!(["motion", 2, track("local", "reader")]),
                json!(["motion", null, group("local")]),
                json!(["motion", null, machine("local")]),
            ])
            .unwrap();
        assert_eq!(scene.motion_seq(), 3);
    }

    #[test]
    fn a_broken_web_commit_cannot_replace_a_visible_or_private_scene() {
        let mut sources = WebSurfaces::default();
        let mut published = Scene::default();
        let first = json!({"active":1, "surfaces":[
            [[["create",1,"fragment","",""],["create",2,"element","column",""],
              ["attr",2,"id","app-surface"],["insert",1,2,null]]],
            [[["create",1,"fragment","",""]]], [], []
        ]});
        sources.commit(&mut published, &first).unwrap();
        let visible = published.clone();
        let mut smaller = first.clone();
        smaller["surfaces"].as_array_mut().unwrap().truncate(2);
        assert!(sources.commit(&mut published, &smaller).is_err());
        assert!(published.same_snapshot(&visible));
        let mut fresh = WebSurfaces::default();
        fresh.commit(&mut Scene::default(), &smaller).unwrap();
        smaller["active"] = json!(2);
        assert!(fresh.commit(&mut Scene::default(), &smaller).is_err());
        let bad = json!({"active":2,"surfaces":[
            [[["attr",2,"id","lost"]]], [], [], []
        ]});
        assert!(sources.commit(&mut published, &bad).is_err());
        assert!(published.same_snapshot(&visible));
        assert_eq!(published.revision(), 1);
        let next = json!({"active":1,"surfaces":[[],[],[],[]]});
        sources.commit(&mut published, &next).unwrap();
        assert!(!published.same_snapshot(&visible));
        assert_eq!(published.revision(), 2);
        assert!(published.find_by_public_id("app-surface").is_some());
    }

    #[test]
    fn management_pages_unmount_and_recover_the_same_private_surface() {
        let mut sources = WebSurfaces::default();
        let mut published = Scene::default();
        let first = json!({"active":1,"surfaces":[
            [[["create",1,"fragment","",""], ["create",2,"element","column",""],
              ["attr",2,"id","app-surface"], ["insert",1,2,null]]],
            [[["create",1,"fragment","",""], ["create",2,"element","button",""],
              ["attr",2,"id","reader"], ["event",2,"click",true], ["insert",1,2,null]]]
        ]});
        sources.commit(&mut published, &first).unwrap();
        let visible = published.clone();
        let application = sources.0[1].clone();
        let private_button = (1u64 << 32) | 2;
        let hide = json!({"shellOnly":true,"active":0,"mounts":[],"surfaces":[[],[]]});
        for (field, value) in [
            ("shellOnly", json!(false)),
            ("shellOnly", json!("true")),
            ("active", json!(1)),
            ("mounts", json!(null)),
            ("mounts", json!([{"slot":"app-surface","surface":1}])),
            ("replaceShell", json!(true)),
        ] {
            let mut invalid = hide.clone();
            invalid[field] = value;
            assert!(sources.commit(&mut published, &invalid).is_err());
            assert!(published.same_snapshot(&visible));
        }
        sources.commit(&mut published, &hide).unwrap();
        assert!(published.node(private_button).is_none());
        assert!(published.mounted_motion().is_empty());
        assert!(sources.0[1].same_snapshot(&application));
        sources
            .commit(&mut published, &json!({"active":1,"surfaces":[[], []]}))
            .unwrap();
        assert!(published.has_listener(private_button, "click"));
        assert!(published.mounted_motion()[&1].same_producer(&application));
    }

    #[test]
    fn web_shell_replacement_is_atomic_and_preserves_private_providers() {
        let mut sources = WebSurfaces::default();
        let mut published = Scene::default();
        let first = json!({"active":1,"surfaces":[
            [[["create",1,"fragment","",""], ["create",2,"element","column",""],
              ["attr",2,"id","app-surface"], ["insert",1,2,null]]],
            [[["create",1,"fragment","",""], ["create",2,"element","button",""],
              ["attr",2,"id","reader"], ["event",2,"click",true], ["insert",1,2,null]]]
        ]});
        let mut replacement = json!({"replaceShell":true, "active":1,"surfaces":[
            [[["create",1,"fragment","",""], ["create",2,"element","row",""],
              ["attr",2,"id","deck"], ["insert",1,2,null]],
             [["create",3,"element","column",""], ["attr",3,"id","app-surface"],
              ["insert",2,3,null]]], []
        ]});
        assert!(sources.commit(&mut published, &replacement).is_err());
        sources.commit(&mut published, &first).unwrap();
        let previous = published.clone();
        let private = sources.0.clone();
        assert!(!private[0].same_producer(&private[1]));
        assert!(previous.same_producer(&private[0]));
        for flag in [json!(false), json!("true"), json!(null)] {
            let mut invalid = replacement.clone();
            invalid["replaceShell"] = flag;
            assert!(sources.commit(&mut published, &invalid).is_err());
        }
        let mut invalid = replacement.clone();
        invalid["surfaces"][0][1] = json!([]);
        invalid["surfaces"][1] = json!([[["attr", 2, "id", "lost"]]]);
        assert!(sources.commit(&mut published, &invalid).is_err());
        assert!(published.same_snapshot(&previous));
        assert!(sources.0[0].same_snapshot(&private[0]));
        assert!(sources.0[1].same_snapshot(&private[1]));

        sources.commit(&mut published, &replacement).unwrap();
        assert_eq!(published.revision(), 2);
        assert!(!published.same_producer(&previous));
        assert!(published.mounted_motion()[&1].same_producer(&private[1]));
        assert_eq!(published.find_by_public_id("deck"), Some(2));
        let button = (1u64 << 32) | 2;
        assert_eq!(published.find_by_public_id("reader"), Some(button));
        assert_eq!(published.node(button).unwrap().parent, Some(3));
        assert!(published.has_listener(button, "click"));
        assert!(sources.0[1].same_snapshot(&private[1]));
        replacement["surfaces"][0] = first["surfaces"][0].clone();
        sources.commit(&mut published, &replacement).unwrap();
        assert_eq!(published.revision(), 3);
        assert!(published.find_by_public_id("deck").is_none());
        assert_eq!(published.node(button).unwrap().parent, Some(2));
    }

    #[test]
    fn overlapping_ids_do_not_share_input_or_mutate_the_provider() {
        let mut shell = Scene::default();
        shell
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "column", ""]),
                json!(["attr", 2, "id", "slot"]),
                json!(["insert", 1, 2, null]),
            ])
            .unwrap();
        let mut app = Scene::default();
        app.apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "button", ""]),
            json!(["event", 2, "click", true]),
            json!(["insert", 1, 2, null]),
        ])
        .unwrap();
        shell
            .apply_batch(&[
                json!(["create", 3, "element", "column", "", ""]),
                json!(["attr", 3, "id", "other"]),
                json!(["insert", 1, 3, null]),
            ])
            .unwrap();
        let pair = shell
            .mount_surfaces(&[("slot", &app, 3), ("other", &app, 5)], 6)
            .unwrap();
        assert!(pair.has_listener((3u64 << 32) | 2, "click"));
        assert!(pair.has_listener((5u64 << 32) | 2, "click"));
        assert!(shell
            .mount_surfaces(&[("slot", &app, 1), ("other", &app, 1)], 7)
            .is_err());
        assert!(shell
            .mount_surfaces(&[("slot", &app, 1), ("slot", &app, 2)], 7)
            .is_err());
        let view = shell.mount_surfaces(&[("slot", &app, 3)], 7).unwrap();
        assert!(!view.has_listener((5u64 << 32) | 2, "click"));
        assert!(pair.has_listener((5u64 << 32) | 2, "click"));
        assert!(!view.same_snapshot(&shell));
        assert!(Arc::ptr_eq(&shell.nodes()[&1], &view.nodes()[&1]));
        let id = (3u64 << 32) | 2;
        assert_eq!(view.node(id).unwrap().parent, Some(2));
        assert_eq!(view.revision(), 7);
        assert!(view.has_listener(id, "click"));
        assert!(!view.has_listener(2, "click"));
        assert!(shell.node(2).unwrap().children.is_empty());
        assert_eq!(app.node(2).unwrap().parent, Some(1));
        assert!(shell.mount_surfaces(&[("slot", &app, 0)], 8).is_err());
        assert!(shell.mount_surfaces(&[("missing", &app, 1)], 8).is_err());
    }

    #[test]
    fn web_surfaces_supports_multi_slot_concurrent_mounts_and_rejects_bad_mounts() {
        let mut sources = WebSurfaces::default();
        let mut published = Scene::default();
        let packet = json!({
            "mounts": [
                {"slot": "app-surface", "surface": 1},
                {"slot": "aux-surface", "surface": 2}
            ],
            "surfaces": [
                [[
                    ["create", 1, "fragment", "", ""],
                    ["create", 2, "element", "row", ""],
                    ["insert", 1, 2, null],
                    ["create", 3, "element", "column", ""],
                    ["attr", 3, "id", "app-surface"],
                    ["insert", 2, 3, null],
                    ["create", 4, "element", "column", ""],
                    ["attr", 4, "id", "aux-surface"],
                    ["insert", 2, 4, null]
                ]],
                [[
                    ["create", 1, "fragment", "", ""],
                    ["create", 2, "element", "button", ""],
                    ["attr", 2, "id", "reader-btn"],
                    ["event", 2, "click", true],
                    ["insert", 1, 2, null]
                ]],
                [[
                    ["create", 1, "fragment", "", ""],
                    ["create", 2, "element", "button", ""],
                    ["attr", 2, "id", "board-btn"],
                    ["event", 2, "click", true],
                    ["insert", 1, 2, null]
                ]]
            ]
        });
        sources.commit(&mut published, &packet).unwrap();
        assert_eq!(
            published.find_by_public_id("reader-btn"),
            Some((1u64 << 32) | 2)
        );
        assert_eq!(
            published.find_by_public_id("board-btn"),
            Some((2u64 << 32) | 2)
        );
        assert!(published.has_listener((1u64 << 32) | 2, "click"));
        assert!(published.has_listener((2u64 << 32) | 2, "click"));

        // Duplicate namespace mount fails atomically without altering published scene.
        let bad = json!({
            "mounts": [
                {"slot": "app-surface", "surface": 1},
                {"slot": "aux-surface", "surface": 1}
            ],
            "surfaces": [[], [["attr", 2, "label", "mutated"]], []]
        });
        assert!(sources.commit(&mut published, &bad).is_err());
        assert_eq!(
            published.node((1u64 << 32) | 2).unwrap().attrs.get("label"),
            None
        );
    }
}
