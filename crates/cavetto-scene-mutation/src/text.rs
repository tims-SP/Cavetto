//! Spec: docs/specs/scene-and-host.md. Text interpolation and selection must
//! agree on which anonymous children may be shaped together without losing
//! a semantic owner, input listener or independently observable geometry.
use super::{
    contract::{parse_with_text_context, LayoutProps, OverlaySpec, StyleRecipe, VisualProps},
    HostDiagnostic, Mutation, NodeCategory, Scene, SceneData, SceneNode,
};

impl SceneData {
    fn fragment(&self, parent: u64, id: u64) -> Option<&str> {
        let child = self.nodes.get(&id)?;
        if !self.same_surface(parent, id)
            || child.parent != Some(parent)
            || !child.attrs.is_empty()
            || !child.children.is_empty()
            || !child.listeners.is_empty()
        {
            return None;
        }
        match child.kind.as_str() {
            "text" => Some(&child.data),
            "comment" => Some(""),
            _ => None,
        }
    }

    fn supports_selection(&self, node: &SceneNode) -> bool {
        node.kind == "element"
            && NodeCategory::from_node(&node.kind, &node.name) == NodeCategory::Text
            && node
                .children
                .iter()
                .all(|&id| self.fragment(node.id, id).is_some())
    }

    // Recompute when reparenting, adding metadata or listening on a text
    // fragment. Editing its string alone cannot affect support.
    pub(super) fn changes_text_context(&self, mutation: &Mutation) -> bool {
        let selectable = |id: u64| {
            self.nodes
                .get(&id)
                .is_some_and(|n| n.attrs.contains_key("selectable"))
        };
        let owner = |id: &u64| self.nodes.get(id).and_then(|n| n.parent);
        // A fragment must be a leaf. Moving a descendant can change that
        // condition for both the old and new fragment in a single insert.
        let children_changed = |id| {
            self.nodes.get(&id).is_some_and(|n| {
                n.attrs.contains_key("selectable")
                    || matches!(n.kind.as_str(), "text" | "comment")
                        && n.parent.is_some_and(selectable)
            })
        };
        match mutation {
            Mutation::Insert { parent, id, .. } => {
                children_changed(*parent) || owner(id).is_some_and(children_changed)
            }
            Mutation::Remove { id, .. } => owner(id).is_some_and(children_changed),
            Mutation::Attribute { id, .. }
            | Mutation::Event { id, .. }
            | Mutation::EventV2 { id, .. } => owner(id).is_some_and(selectable),
            _ => false,
        }
    }

    pub(super) fn parse_node_layout(
        &self,
        node: &SceneNode,
        public_id: Option<&str>,
        diagnostics: &mut Vec<HostDiagnostic>,
    ) -> (LayoutProps, VisualProps, Option<OverlaySpec>, StyleRecipe) {
        let plain = node
            .attrs
            .contains_key("selectable")
            .then(|| self.supports_selection(node));
        parse_with_text_context(node.id, public_id, &node.attrs, diagnostics, plain)
    }
}

impl Scene {
    /// Join only anonymous text and comment children in the same surface.
    /// Empty elements still use their own text or label attribute.
    pub fn plain_text_children(&self, id: u64) -> Option<String> {
        let parent = self.node(id)?;
        if parent.children.is_empty() {
            return None;
        }
        parent
            .children
            .iter()
            .map(|&child| self.data.fragment(id, child))
            .collect()
    }

    /// Project an existing node from this snapshot with its actual child
    /// context. Diagnostic inspection need not recompute the entire Scene.
    pub fn parse_node_layout(
        &self,
        node: &SceneNode,
        diagnostics: &mut Vec<HostDiagnostic>,
    ) -> (LayoutProps, VisualProps, Option<OverlaySpec>, StyleRecipe) {
        self.data.parse_node_layout(node, None, diagnostics)
    }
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
        assert_eq!(scene.plain_text_children(1).as_deref(), Some("Read "));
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
            assert!(explicit.plain_text_children(1).is_none());
        }
    }
    #[test]
    fn selection_diagnostics_follow_live_text_children_without_losing_the_last_drawable_text() {
        use crate::contract::{parse_layout_and_visual, DiagnosticCode};
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "label", ""]),
                json!(["attr", 2, "id", "copy"]),
                json!(["attr", 2, "selectable", true]),
                json!(["insert", 1, 2, null]),
                json!(["create", 3, "text", "", "标题  "]),
                json!(["insert", 2, 3, null]),
                json!(["create", 4, "element", "button", ""]),
                json!(["insert", 1, 4, null]),
            ])
            .unwrap();
        let check = |scene: &Scene, id, code: Option<DiagnosticCode>| {
            let node = scene.node(id).unwrap();
            let mut diags = Vec::new();
            let _ = scene.parse_node_layout(node, &mut diags);
            for issues in [scene.diagnostics(), diags.as_slice()] {
                let found = issues
                    .iter()
                    .filter(|d| d.target == "selectable" && d.scene_node_id == Some(id))
                    .map(|d| &d.code)
                    .collect::<Vec<_>>();
                assert_eq!(found, code.iter().collect::<Vec<_>>());
            }
        };
        check(&scene, 2, None);
        let mut nested = scene.clone();
        nested
            .apply_batch(&[
                json!(["create", 5, "comment", "", ""]),
                json!(["insert", 2, 5, null]),
            ])
            .unwrap();
        for fragment in [3, 5] {
            nested
                .apply_batch(&[json!(["insert", fragment, 4, null])])
                .unwrap();
            assert!(nested.plain_text_children(2).is_none());
            check(&nested, 2, Some(DiagnosticCode::UnsupportedProperty));
            nested
                .apply_batch(&[json!(["insert", 1, 4, null])])
                .unwrap();
            assert_eq!(nested.plain_text_children(2).as_deref(), Some("标题  "));
            check(&nested, 2, None);
        }
        let mut raw = Vec::new();
        let _ = parse_layout_and_visual(2, None, &scene.node(2).unwrap().attrs, &mut raw);
        assert_eq!(raw.len(), 1);
        assert_eq!(raw[0].code, DiagnosticCode::UnsupportedProperty);
        scene
            .apply_batch(&[json!(["attr", 4, "selectable", true])])
            .unwrap();
        check(&scene, 4, Some(DiagnosticCode::UnsupportedProperty));
        scene
            .apply_batch(&[json!(["attr", 2, "selectable", "yes"])])
            .unwrap();
        check(&scene, 2, Some(DiagnosticCode::InvalidPropertyType));
        assert_eq!(scene.plain_text_children(2).as_deref(), Some("标题  "));
        scene
            .apply_batch(&[
                json!(["attr", 2, "selectable", true]),
                json!(["insert", 2, 4, null]),
            ])
            .unwrap();
        check(&scene, 2, Some(DiagnosticCode::UnsupportedProperty));
        scene.apply_batch(&[json!(["insert", 1, 4, null])]).unwrap();
        check(&scene, 2, None);
        scene
            .apply_batch(&[json!(["event", 3, "click", true])])
            .unwrap();
        check(&scene, 2, Some(DiagnosticCode::UnsupportedProperty));
        scene
            .apply_batch(&[json!(["event", 3, "click", false])])
            .unwrap();
        check(&scene, 2, None);
        assert_eq!(scene.text_content(2), "标题  ");
    }
}
