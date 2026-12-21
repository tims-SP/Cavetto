//! Spec: docs/specs/runtime-and-core.md (CON-WASI-WORKER, CTR-SPIDERMONKEY-RUNTIME)
//! Bind one Rune page on the UI thread to independent SpiderMonkey WASI Workers.
//! Worker commands and native input share the same immutable Scene publications.

#[cfg(target_arch = "wasm32")]
mod motion;

#[cfg(target_arch = "wasm32")]
mod page;

pub fn web_host_wasm_target_triple() -> &'static str {
    "wasm32-unknown-unknown"
}

pub fn web_ui_backend_identity() -> cavetto_scene_mutation::ui_backend::UiBackendIdentity {
    cavetto_scene_mutation::ui_backend::UiBackendIdentity {
        backend_id: "rune".into(),
        implementation: "cavetto-rune-web-host".into(),
        backend_label: "web-rune-wasm32".into(),
        supports_offscreen_capture: false,
        supports_window_loop: true,
        platform_os: "web".into(),
    }
}

/// The page may position a native media plane only where the current Rune
/// frame painted a unique, explicitly named provider surface. Local bounds
/// keep the video's scale fixed while the clip scrolls. Browser planes cannot
/// interleave with a Rune overlay, so the overlay always wins.
#[cfg(any(target_arch = "wasm32", test))]
fn media_slots(host: &cavetto_scene_mutation::ui_backend::UiHostState) -> Vec<serde_json::Value> {
    use cavetto_scene_mutation::contract::NodeCategory;
    let scene = &host.scene;
    let providers = scene.mounted_motion();
    if providers.is_empty()
        || host.painted_generation != host.generation
        || !host
            .painted_scene
            .as_ref()
            .is_some_and(|drawn| drawn.same_snapshot(scene))
    {
        return vec![];
    }
    let mut slots = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for (&id, clip) in &host.painted_bounds {
        let Some(node) = scene.node(id) else {
            continue;
        };
        match NodeCategory::from_node(&node.kind, &node.name) {
            NodeCategory::OverlayScope => return vec![],
            NodeCategory::Surface => {}
            _ => continue,
        }
        let surface = (id >> 32) as u16;
        let Some(name) = node
            .attrs
            .get("surfaceId")
            .and_then(serde_json::Value::as_str)
        else {
            continue;
        };
        let Some(bounds) = host.local_bounds_by_node.get(&id) else {
            continue;
        };
        // Unique public-ID checks walk the attached tree. Limit repeated
        // lookups to one slot per mounted provider on this page.
        if !providers.contains_key(&surface) || !seen.insert(surface) {
            return vec![];
        }
        if name.len() <= 256 && scene.matches_surface_control(id, name, scene.revision()) {
            slots.push(serde_json::json!({
                "node":id, "surface":surface, "surfaceId":name, "bounds":bounds, "clip":clip,
            }));
        }
    }
    slots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_plane_uses_the_painted_owner_and_fails_closed_on_ambiguity_or_overlay() {
        use cavetto_scene_mutation::{contract::BoundsRect, ui_backend::UiHostState, Scene};
        use serde_json::json;
        let mut shell = Scene::default();
        shell
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "column", ""]),
                json!(["attr", 2, "id", "slot"]),
                json!(["insert", 1, 2, null]),
                json!(["create", 3, "element", "dialog", ""]),
                json!(["insert", 1, 3, null]),
            ])
            .unwrap();
        let mut app = Scene::default();
        app.apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "media_surface", ""]),
            json!(["attr", 2, "id", "out"]),
            json!(["attr", 2, "surfaceId", "out"]),
            json!(["insert", 1, 2, null]),
        ])
        .unwrap();
        let scene = shell.mount_surfaces(&[("slot", &app, 7)], 4).unwrap();
        let mut host = UiHostState {
            scene,
            ..Default::default()
        };
        let rect = BoundsRect {
            x: 1.,
            y: 5.,
            width: 100.,
            height: 90.,
            coordinate_space: "window-logical".into(),
            scale_factor: Some(2.),
        };
        let id = (7u64 << 32) | 2;
        host.local_bounds_by_node.insert(id, rect.clone());
        host.painted_bounds.insert(
            id,
            BoundsRect {
                y: 25.,
                height: 70.,
                ..rect.clone()
            },
        );
        assert!(media_slots(&host).is_empty());
        host.painted_scene = Some(host.scene.clone());
        let slots = media_slots(&host);
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0]["surface"], 7);
        assert_eq!(slots[0]["bounds"]["height"], 90.);
        assert_eq!(slots[0]["clip"]["height"], 70.);
        host.painted_bounds.insert(3, rect);
        assert!(media_slots(&host).is_empty());
        host.painted_bounds.remove(&3);
        host.generation += 1;
        assert!(media_slots(&host).is_empty());
        host.painted_generation = host.generation;
        app.apply_batch(&[
            json!(["create", 3, "element", "panel", ""]),
            json!(["attr", 3, "id", "out"]),
            json!(["insert", 1, 3, null]),
        ])
        .unwrap();
        host.scene = shell.mount_surfaces(&[("slot", &app, 7)], 5).unwrap();
        host.painted_scene = Some(host.scene.clone());
        assert!(media_slots(&host).is_empty());
    }

    #[test]
    fn host_reports_wasm_target_triple_and_backend_identity() {
        assert_eq!(web_host_wasm_target_triple(), "wasm32-unknown-unknown");
        let id = web_ui_backend_identity();
        assert_eq!(id.backend_id, "rune");
        assert!(id.supports_window_loop);
        assert_eq!(id.platform_os, "web");
        assert!(!id.supports_offscreen_capture);
    }
}
