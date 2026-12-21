//! Spec: docs/specs/scene-and-host.md (CON-PRESENTATION-MOUNT).
//! A shared identifier is an opt-in, not a cross-application lookup key.
//! Only the trusted compositor can resolve a live mount and its exact Scene.

use super::RuneView;
use cavetto_motion::{LayoutSnapshot, RectValue};
use cavetto_scene_mutation::Scene;

/// Resolve a local node against one immutable surface. Never allow the caller
/// to choose an arbitrary endpoint string or smuggle high bits in the node ID.
pub(super) fn resolve(
    composed: &Scene,
    provider: &Scene,
    namespace: u16,
    local_id: u64,
    shared_id: &str,
) -> Option<(u64, String)> {
    let local = u32::try_from(local_id).ok()?;
    let owner = if namespace == 0 {
        composed
    } else {
        composed.mounted_motion().get(&namespace)?
    };
    if !owner.same_snapshot(provider) || shared_id.trim().is_empty() {
        return None;
    }
    let id = (u64::from(namespace) << 32) | u64::from(local);
    let node = composed.node(id)?;
    let declared = node
        .attrs
        .get("sharedId")
        .or_else(|| node.attrs.get("shared_id"))?;
    if declared.as_str()? != shared_id {
        return None;
    }
    Some((id, composed.motion_element_id(id, node)))
}

pub(super) fn snapshot(
    element_id: String,
    [x, y, width, height]: [f32; 4],
) -> Option<LayoutSnapshot> {
    if width <= 0. || height <= 0. || ![x, y, width, height].iter().all(|n| n.is_finite()) {
        return None;
    }
    // Only geometry crosses the boundary. The overlay owns its own appearance.
    Some(LayoutSnapshot {
        element_id,
        rect: RectValue {
            x,
            y,
            width,
            height,
        },
        opacity: 1.,
        corner_radii: [0.; 4],
        visible: true,
        z_index: 0,
        virtualized_index: None,
    })
}

impl RuneView {
    /// Read shared geometry from the most recent actual draw. The host
    /// supplies the exact provider Scene and namespace of an authorized mount.
    /// Namespace zero addresses the current root itself.
    pub fn shared_layout(
        &self,
        provider: &Scene,
        namespace: u16,
        local_id: u64,
        shared_id: &str,
    ) -> Option<LayoutSnapshot> {
        let (id, endpoint) = resolve(&self.scene, provider, namespace, local_id, shared_id)?;
        let host = self.shared.0.lock();
        if self.generation != host.generation
            || host.painted_generation != host.generation
            || host.painted_scene_rev != self.scene.revision()
            || !self.scene.same_snapshot(&host.scene)
            || !self.scene.same_snapshot(host.painted_scene.as_ref()?)
        {
            return None;
        }
        // Require a non-empty visible intersection, then return the original
        // rectangle, so a partly clipped card does not change size mid-flight.
        host.painted_bounds
            .get(&id)
            .filter(|b| b.width > 0. && b.height > 0.)?;
        let b = host.local_bounds_by_node.get(&id)?;
        snapshot(endpoint, [b.x, b.y, b.width, b.height])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn panel(name: &str) -> Scene {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "panel", ""]),
                json!(["attr", 2, "id", name]),
                json!(["attr", 2, "sharedId", "article"]),
                json!(["insert", 1, 2, null]),
            ])
            .unwrap();
        scene
    }

    #[test]
    fn equal_names_and_revisions_cannot_alias_private_geometry() {
        let mut shell = panel("slot-a");
        shell
            .apply_batch(&[
                json!(["create", 3, "element", "panel", ""]),
                json!(["attr", 3, "id", "slot-b"]),
                json!(["insert", 1, 3, null]),
            ])
            .unwrap();
        let mut a = panel("card");
        let b = panel("card");
        let composed = shell
            .mount_surfaces(&[("slot-a", &a, 1), ("slot-b", &b, 2)], 10)
            .unwrap();
        let get =
            |provider: &Scene, ns, id, shared: &str| resolve(&composed, provider, ns, id, shared);
        assert_eq!(get(&a, 1, 2, "article").unwrap().1, "@surface/1/card");
        assert_eq!(get(&b, 2, 2, "article").unwrap().1, "@surface/2/card");
        assert!(get(&b, 1, 2, "article").is_none());
        assert!(get(&a, 2, 2, "article").is_none());
        assert!(get(&a, 1, 2, "private").is_none());
        assert!(get(&composed, 0, (1_u64 << 32) | 2, "article").is_none());
        assert!(get(&a, 1, (2_u64 << 32) | 2, "article").is_none());
        a.apply_batch(&[json!(["attr", 2, "label", "later"])])
            .unwrap();
        assert!(get(&a, 1, 2, "article").is_none());
        assert!(snapshot("card".into(), [0., 0., f32::INFINITY, 1.]).is_none());
    }
}
