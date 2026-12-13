//! Compose one provider into a shell without changing either private Scene.
use super::Scene;
use std::sync::Arc;

impl Scene {
    /// Local node numbers are u32 in this composition. The host assigns the
    /// high bits, retaining exact JS integer representation across the bridge.
    /// The slot is a leaf owned by the shell. Only mounted nodes are published.
    pub fn mount_surface(
        &self,
        slot: &str,
        provider: &Self,
        namespace: u16,
        revision: u64,
    ) -> Result<Self, String> {
        if namespace == 0 || self.nodes().keys().any(|id| *id > u32::MAX as u64) {
            return Err("invalid surface namespace or shell node ID".into());
        }
        if provider.motion_seq() != 0 {
            return Err("provider motion tracks require scoped track IDs".into());
        }
        let slot = self.find_by_public_id(slot).ok_or("missing surface slot")?;
        let root = provider.root_id().ok_or("missing provider root")?;
        let prefix = u64::from(namespace) << 32;
        // Stage a private revision just like Scene::apply_batch. The original
        // shell remains available to in-flight frames and event handlers.
        let mut result = (*self.data).clone();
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
        result.revision = revision;
        result.recompute_diagnostics();
        Ok(Self { data: Arc::new(result) })
    }
}

/// A browser sends the same group of private batches to GPUI and its Dev
/// bridge. Publish only after the entire group and its mount have succeeded.
#[derive(Clone, Default)]
pub struct WebSurfaces([Scene; 4]);

impl WebSurfaces {
    pub fn commit(&mut self, output: &mut Scene, packet: &serde_json::Value) -> Result<(), String> {
        if let Some(single) = packet.as_array() {
            return output.apply_batch(single);
        }
        let active = packet
            .get("active")
            .and_then(serde_json::Value::as_u64)
            .filter(|index| (1..=3).contains(index))
            .ok_or("invalid active surface")?;
        let changes = packet
            .get("surfaces")
            .and_then(serde_json::Value::as_array)
            .filter(|list| list.len() == self.0.len())
            .ok_or("expected four surfaces")?;
        let mut next = self.clone();
        for (scene, updates) in next.0.iter_mut().zip(changes) {
            for batch in updates.as_array().ok_or("invalid surface updates")? {
                scene.apply_batch(batch.as_array().ok_or("invalid local batch")?)?;
            }
        }
        *output = next.0[0].mount_surface(
            "app-surface",
            &next.0[active as usize],
            active as u16,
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
        let view = shell.mount_surface("slot", &app, 3, 7).unwrap();
        assert!(!view.same_snapshot(&shell));
        assert!(Arc::ptr_eq(&shell.nodes()[&1], &view.nodes()[&1]));
        let id = (3u64 << 32) | 2;
        assert_eq!(view.node(id).unwrap().parent, Some(2));
        assert_eq!(view.revision(), 7);
        assert!(view.has_listener(id, "click"));
        assert!(!view.has_listener(2, "click"));
        assert!(shell.node(2).unwrap().children.is_empty());
        assert_eq!(app.node(2).unwrap().parent, Some(1));
        assert!(shell.mount_surface("slot", &app, 0, 8).is_err());
        assert!(shell.mount_surface("missing", &app, 1, 8).is_err());
    }
}
