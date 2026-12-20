//! Solid may emit a separate text node for every interpolation. Let Rune
//! shape and wrap a plain text run once, under its owner's stable key.

use cavetto_scene_mutation::{Scene, SceneNode};

pub(super) fn plain(scene: &Scene, owner: &SceneNode) -> Option<String> {
    if owner.children.is_empty() {
        return None;
    }
    let mut text = String::new();
    for &id in &owner.children {
        let child = scene.node(id)?;
        // Preserve layout, hit testing, semantic identity and source bounds
        // for every explicitly authored child, including nested spans.
        if !scene.same_surface(owner.id, id)
            || !child.attrs.is_empty()
            || !child.children.is_empty()
            || !child.listeners.is_empty()
        {
            return None;
        }
        match child.kind.as_str() {
            "text" => text.push_str(&child.data),
            "comment" => {}
            _ => return None,
        }
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn preserves_explicit_ownership_and_controls_inside_text() {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "element", "label", ""]),
                json!(["create", 2, "text", "", "Read "]),
                json!(["insert", 1, 2, null]),
            ])
            .unwrap();
        assert_eq!(
            plain(&scene, scene.node(1).unwrap()).as_deref(),
            Some("Read ")
        );
        for change in [
            vec![json!(["attr", 2, "id", "select-target"])],
            vec![json!(["attr", 2, "color", "#ffeedd"])],
            vec![json!(["event", 2, "click", true])],
            vec![
                json!(["create", 3, "element", "span", ""]),
                json!(["insert", 1, 3, null]),
            ],
        ] {
            let mut explicit = scene.clone();
            explicit.apply_batch(&change).unwrap();
            assert!(plain(&explicit, explicit.node(1).unwrap()).is_none());
        }
    }
}
