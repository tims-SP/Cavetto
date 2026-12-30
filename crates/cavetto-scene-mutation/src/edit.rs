//! Continue captured native input across compatible scene revisions.
//! Revision checks on RPC, snapshots and recorded input remain exact.

use super::{
    contract::{extract_public_id, EventPhase, HostEvent, NodeCategory},
    Scene,
};
use serde_json::Value;
use std::sync::Arc;

// Allocate and retain the same listener identity for every container that
// can carry a primary press. Context-menu gestures have a separate binding.
fn click_container(kind: NodeCategory) -> bool {
    matches!(
        kind,
        NodeCategory::Container
            | NodeCategory::Row
            | NodeCategory::Column
            | NodeCategory::List
            | NodeCategory::Divider
            | NodeCategory::Spacer
            | NodeCategory::Surface
            | NodeCategory::Scroll
            | NodeCategory::VirtualList
            | NodeCategory::OverlayScope
    )
}

pub(super) fn tracks_click(node: &super::SceneNode) -> bool {
    let kind = NodeCategory::from_node(&node.kind, &node.name);
    click_container(kind)
        || matches!(
            kind,
            NodeCategory::Button
                | NodeCategory::CustomPaint
                | NodeCategory::Image
                | NodeCategory::Text
        )
}

impl Scene {
    /// Whether a field is still connected to the exact same input listener.
    /// Numeric node IDs may be reused across mounts or after a rebind.
    pub fn same_input_binding(&self, other: &Self, id: u64) -> bool {
        self.has_listener(id, "input")
            && other.has_listener(id, "input")
            && self.same_binding(other, id)
    }

    // Mount identity extends through the outer slot even though input
    // listeners only bubble within the field's own surface.
    fn same_editor_path(&self, other: &Self, id: u64) -> bool {
        let mut cursor = Some(id);
        while let Some(node_id) = cursor {
            let (Some(a), Some(b)) = (self.node(node_id), other.node(node_id)) else {
                return false;
            };
            if a.parent != b.parent
                || a.kind != b.kind
                || a.name != b.name
                || extract_public_id(&a.attrs) != extract_public_id(&b.attrs)
                || self.same_surface(id, node_id) != other.same_surface(id, node_id)
            {
                return false;
            }
            if self.root_id() == Some(node_id) || other.root_id() == Some(node_id) {
                return self.root_id() == other.root_id();
            }
            cursor = a.parent;
        }
        false
    }

    /// The same mounted editor, including local-only text fields. This is an
    /// identity check for retaining drafts and undo, never a dispatch permit.
    pub fn same_editor_mount(&self, other: &Self, id: u64) -> bool {
        self.same_binding(other, id)
            && self.same_editor_path(other, id)
            && self.node(id).zip(other.node(id)).is_some_and(|(a, b)| {
                a.is_text_field()
                    && b.is_text_field()
                    && a.listeners.get("input") == b.listeners.get("input")
            })
    }

    /// A clickable button on the same mount. This checks identity only.
    /// The caller must also check generation, visibility and focus policy.
    /// It never permits replaying or retargeting a click.
    pub fn same_button_binding(&self, other: &Self, id: u64) -> bool {
        self.same_click_binding(other, id, NodeCategory::Button)
    }

    /// A secondary gesture belongs to the original direct menu listener.
    /// Buttons need not also register a primary click.
    pub fn same_context_binding(&self, other: &Self, id: u64) -> bool {
        self.same_producer(other)
            && self
                .data
                .context_bindings
                .get(&id)
                .zip(other.data.context_bindings.get(&id))
                .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
    }

    /// Keep a canvas press across repaint only for the original click listener.
    pub fn same_canvas_binding(&self, other: &Self, id: u64) -> bool {
        self.same_click_binding(other, id, NodeCategory::CustomPaint)
    }

    /// Compare image or text click identity. Listening text keeps its own layout.
    pub fn same_leaf_binding(&self, other: &Self, id: u64) -> bool {
        self.same_click_binding(other, id, NodeCategory::Image)
            || self.same_click_binding(other, id, NodeCategory::Text)
    }

    /// A container may repaint or scroll during a held pointer gesture.
    /// Keep that gesture only while the original listener remains mounted.
    pub fn same_container_binding(&self, other: &Self, id: u64) -> bool {
        let Some(node) = self.node(id) else {
            return false;
        };
        let kind = NodeCategory::from_node(&node.kind, &node.name);
        click_container(kind) && self.same_click_binding(other, id, kind)
    }

    fn same_click_binding(&self, other: &Self, id: u64, kind: NodeCategory) -> bool {
        let matches = |scene: &Scene| {
            scene.has_listener(id, "click")
                && scene.node(id).is_some_and(|node| {
                    NodeCategory::from_node(&node.kind, &node.name) == kind
                })
        };
        matches(self) && matches(other) && self.same_binding(other, id)
    }

    /// A held toggle press cannot invert a replacement control or a value
    /// the application has changed since the user started the gesture.
    pub fn same_toggle_binding(&self, other: &Self, id: u64) -> bool {
        self.same_binding(other, id)
            && (self.has_listener(id, "change") || self.has_listener(id, "click"))
            && self.node(id).zip(other.node(id)).is_some_and(|(a, b)| {
                a.is_toggle()
                    && b.is_toggle()
                    && a.name == b.name
                    && a.attrs.get("checked") == b.attrs.get("checked")
            })
    }

    fn same_binding(&self, other: &Self, id: u64) -> bool {
        Arc::ptr_eq(&self.data.producer, &other.data.producer)
            && self
                .data
                .input_bindings
                .get(&id)
                .zip(other.data.input_bindings.get(&id))
                .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
    }

    /// Compare the original capture binding without granting a new capture.
    pub fn same_drag_binding(&self, origin: &Self, id: u64) -> bool {
        if !self.same_producer(origin)
            || !self.input_path(id, id)
            || !origin.input_path(id, id)
            || !self.has_listener(id, "drag")
        {
            return false;
        }
        let mut cursor = Some(id);
        while let Some(node_id) = cursor {
            let (Some(before), Some(now)) = (origin.node(node_id), self.node(node_id)) else {
                return false;
            };
            if before.parent != now.parent
                || before.kind != now.kind
                || before.name != now.name
                || extract_public_id(&before.attrs) != extract_public_id(&now.attrs)
                || (node_id == id && before.attrs.get("data-drag-axis") != now.attrs.get("data-drag-axis"))
            {
                return false;
            }
            if self.same_surface(id, node_id) {
                if before.listeners.get("drag") != now.listeners.get("drag") {
                    return false;
                }
                if self.has_listener(node_id, "drag")
                    && !self.data.drag_bindings.get(&node_id).zip(origin.data.drag_bindings.get(&node_id))
                        .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
                {
                    return false;
                }
            }
            cursor = now.parent;
        }
        true
    }

    /// Resolve a trusted native input chain after earlier input may have
    /// published a Scene. Control requests and replay use exact revisions.
    pub fn accept_native_input(&self, origin: &Self, events: &mut [HostEvent]) -> bool {
        if events.first().is_some_and(|event| event.event_type == "drag") {
            return self.accept_captured_drag(origin, events);
        }
        self.accept_local_edit(origin, events)
    }

    fn accept_captured_drag(&self, origin: &Self, events: &mut [HostEvent]) -> bool {
        let Some(first) = events.first() else {
            return false;
        };
        let id = first.target_node_id;
        if first.phase != EventPhase::Target
            || first.origin_node_id.is_some()
            || origin.revision() > self.revision()
            || !self.same_drag_binding(origin, id)
        {
            return false;
        }

        let mut route = events.iter();
        let mut cursor = Some(id);
        while let Some(node_id) = cursor.filter(|&node_id| self.same_surface(id, node_id)) {
            let Some(now) = self.node(node_id) else {
                return false;
            };
            if self.has_listener(node_id, "drag") {
                let Some(event) = route.next() else {
                    return false;
                };
                let bubbling = node_id != id;
                let expected = if bubbling { EventPhase::Bubble } else { EventPhase::Target };
                if !origin.accepts_host_event(event)
                    || event.target_node_id != node_id
                    || event.origin_node_id != bubbling.then_some(id)
                    || event.phase != expected
                    || event.event_type != "drag"
                    || !event.pointer_capture
                    || event.window_id != first.window_id
                    || event.value != first.value
                {
                    return false;
                }
            }
            cursor = now.parent;
        }
        if route.next().is_some() {
            return false;
        }
        for event in events {
            event.scene_revision = self.revision();
        }
        true
    }

    /// Update an intact local edit chain to this revision only while it still
    /// addresses the same mounted field and listeners. No other event may move.
    /// Callers must also reject a changed host generation before dispatching.
    pub fn accept_local_edit(&self, origin: &Self, events: &mut [HostEvent]) -> bool {
        let Some(first) = events.first() else {
            return false;
        };
        if origin.same_snapshot(self) {
            return events.iter().all(|e| e.scene_revision == self.revision());
        }
        let Some(text) = first.text.as_deref() else {
            return false;
        };
        let Some(epoch) = first.input_epoch else {
            return false;
        };
        let id = first.target_node_id;
        // An edit must have been possible at capture as well as on delivery.
        // Check the outer slot too, even where listener propagation stops.
        let writable = |scene: &Scene| {
            scene.input_path(id, id)
                && scene.node(id).is_some_and(|field| {
                    let attrs = &field.attrs;
                    matches!(field.name.as_str(), "input" | "textarea")
                        && epoch > attrs.get("inputEpoch").and_then(Value::as_u64).unwrap_or(0)
                        && attrs.get("focusable") != Some(&Value::Bool(false))
                        && !["readOnly", "readonly"]
                            .iter()
                            .any(|k| attrs.get(*k).is_some_and(|v| v == true || v == "true"))
                })
        };
        if origin.revision() >= self.revision()
            || !self.same_producer(origin)
            || first.phase != EventPhase::Target
            || !writable(origin)
            || !writable(self)
            || !self.same_editor_path(origin, id)
        {
            return false;
        }
        let mut cursor = Some(id);
        let mut route = events.iter();
        while let Some(node_id) = cursor {
            if !self.same_surface(id, node_id) {
                break;
            }
            let (Some(before), Some(now)) = (origin.node(node_id), self.node(node_id)) else {
                return false;
            };
            let public = extract_public_id(&now.attrs);
            if before.listeners.get("input") != now.listeners.get("input") {
                return false;
            }
            if now.listeners.get("input").is_some_and(|r| r.enabled) {
                let Some(event) = route.next() else {
                    return false;
                };
                let expected_phase = if node_id == id {
                    EventPhase::Target
                } else {
                    EventPhase::Bubble
                };
                if !self.same_input_binding(origin, node_id)
                    || event.scene_revision != origin.revision()
                    || event.target_node_id != node_id
                    || event
                        .origin_node_id
                        .is_some_and(|origin| origin != id || id == node_id)
                    || event.public_id != public
                    || event.event_type != "input"
                    || event.phase != expected_phase
                    || event.window_id != first.window_id
                    || event.input_epoch != Some(epoch)
                    || event.text.as_deref() != Some(text)
                    || event.value.as_ref().and_then(Value::as_str) != Some(text)
                {
                    return false;
                }
            }
            cursor = now.parent;
        }
        if route.next().is_some() {
            return false;
        }
        for event in events {
            event.scene_revision = self.revision();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_backend::build_dispatch_chain;
    use serde_json::json;

    fn form() -> Scene {
        let mut s = Scene::default();
        s.apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "column", ""]),
            json!(["insert", 1, 2, null]),
            json!(["event", 2, "input", true]),
            json!(["create", 3, "element", "input", ""]),
            json!(["attr", 3, "id", "field"]),
            json!(["event", 3, "input", true]),
            json!(["insert", 2, 3, null]),
        ])
        .unwrap();
        s
    }

    fn edit(scene: &Scene, id: u64) -> Vec<HostEvent> {
        build_dispatch_chain(
            scene,
            id,
            "input",
            "main",
            None,
            None,
            Some("笔记23".into()),
            Some(json!("笔记23")),
            None,
            8,
            &mut 0,
            Some(3),
            false,
            10,
        )
    }

    #[test]
    fn complete_queued_edits_can_follow_an_earlier_acknowledgement() {
        let origin = form();
        let mut next = origin.clone();
        let mut chain = edit(&origin, 3);
        assert_eq!(chain.len(), 2);
        next.apply_batch(&[
            json!(["attr", 3, "value", "笔记2"]),
            json!(["attr", 3, "inputEpoch", 2]),
        ])
        .unwrap();
        assert!(next.accept_local_edit(&origin, &mut chain));
        assert!(chain
            .iter()
            .all(|event| event.scene_revision == next.revision()));
        assert_eq!(chain[0].text.as_deref(), Some("笔记23"));
        next.apply_batch(&[json!(["attr", 3, "inputEpoch", 3])])
            .unwrap();
        assert!(!next.accept_local_edit(&origin, &mut edit(&origin, 3)));
    }

    fn assert_blocked_edit(origin: &Scene, current: &Scene, id: u64) {
        assert!(current.same_input_binding(origin, id));
        assert_ne!(origin.input_path(id, id), current.input_path(id, id));
        let mut chain = edit(origin, id);
        assert_eq!(chain.len(), 2);
        let original = chain.clone();
        assert!(!current.accept_native_input(origin, &mut chain));
        assert_eq!(chain, original);
    }

    #[test]
    fn queued_edits_require_an_active_path_in_both_snapshots() {
        let origin = form();
        for (key, value) in [
            ("disabled", json!(true)),
            ("hidden", json!("true")),
            ("display", json!("none")),
            ("open", json!(false)),
        ] {
            let mut blocked = origin.clone();
            blocked
                .apply_batch(&[json!(["attr", 2, key, value])])
                .unwrap();
            assert_blocked_edit(&origin, &blocked, 3);

            let mut restored = blocked.clone();
            restored
                .apply_batch(&[json!(["attr", 2, key, null])])
                .unwrap();
            assert_blocked_edit(&blocked, &restored, 3);
        }
    }

    #[test]
    fn queued_edits_require_a_writable_origin_and_a_newer_epoch() {
        for (attr, before, after) in [
            ("readOnly", json!(true), json!(false)),
            ("readonly", json!("true"), json!("false")),
            ("focusable", json!(false), json!(true)),
            ("inputEpoch", json!(3), json!(2)),
        ] {
            let mut origin = form();
            origin
                .apply_batch(&[json!(["attr", 3, attr, before])])
                .unwrap();
            let mut current = origin.clone();
            current
                .apply_batch(&[json!(["attr", 3, attr, after])])
                .unwrap();
            let mut chain = edit(&origin, 3);
            let untouched = chain.clone();
            assert!(!current.accept_native_input(&origin, &mut chain), "{attr}");
            assert_eq!(chain, untouched);
        }
    }

    #[test]
    fn a_new_target_listener_or_ancestor_cannot_receive_an_older_edit() {
        let original = form();
        for changes in [
            vec![
                json!(["event", 3, "input", false]),
                json!(["event", 3, "input", true]),
            ],
            vec![json!(["event", 2, "input", true])],
            vec![json!(["attr", 3, "disabled", true])],
            vec![json!(["attr", 3, "readOnly", true])],
            vec![json!(["attr", 3, "focusable", false])],
            vec![json!(["attr", 2, "id", "other-parent"])],
            vec![json!(["attr", 3, "id", "other"])],
            vec![json!(["insert", 1, 3, null])],
        ] {
            let mut new = original.clone();
            new.apply_batch(&changes).unwrap();
            let mut chain = edit(&original, 3);
            assert!(!new.accept_local_edit(&original, &mut chain), "{changes:?}");
            assert!(chain
                .iter()
                .all(|e| e.scene_revision == original.revision()));
        }
        let mut replacement = form();
        replacement
            .apply_batch(&[json!(["attr", 3, "value", "new instance"])])
            .unwrap();
        assert!(!replacement.accept_local_edit(&original, &mut edit(&original, 3)));
    }

    #[test]
    fn only_a_complete_matching_input_chain_can_be_rebased() {
        let original = form();
        let mut next = original.clone();
        next.apply_batch(&[json!(["attr", 3, "value", "笔记"])])
            .unwrap();
        let mut events = edit(&original, 3);
        events[0].event_type = "click".into();
        assert!(!next.accept_local_edit(&original, &mut events));
        let mut events = edit(&original, 3);
        events[1].value = Some(json!("other"));
        assert!(!next.accept_local_edit(&original, &mut events));
        let mut events = edit(&original, 3);
        events.pop();
        assert!(!next.accept_local_edit(&original, &mut events));
    }

    #[test]
    fn captured_drag_rebases_only_to_the_same_mounted_route() {
        let mut original = form();
        original.apply_batch(&[
            json!(["attr", 3, "data-drag-axis", "horizontal"]),
            json!(["event", 3, "drag", true]),
            json!(["event", 2, "drag", true]),
        ]).unwrap();
        let packet = || {
            build_dispatch_chain(
                &original, 3, "drag", "main", None, None, None,
                Some(json!({"gesture": "1", "phase": "move", "delta": [35., 0.]})),
                None, 1, &mut 0, None, true, 0,
            )
        };
        let mut preview = original.clone();
        preview.apply_batch(&[json!(["attr", 2, "background", "#808080"])]).unwrap();
        let mut chain = packet();
        assert_eq!(chain.len(), 2);
        assert!(preview.accept_native_input(&original, &mut chain));
        assert!(chain.iter().all(|event| event.scene_revision == preview.revision()));
        assert_eq!(chain[0].value, packet()[0].value);

        for changes in [
            vec![json!(["event", 3, "drag", false]), json!(["event", 3, "drag", true])],
            vec![json!(["event", 2, "drag", false]), json!(["event", 2, "drag", true])],
            vec![json!(["attr", 3, "data-drag-axis", "vertical"])],
            vec![json!(["attr", 2, "disabled", true])],
            vec![json!(["insert", 1, 3, null])],
        ] {
            let mut changed = original.clone();
            changed.apply_batch(&changes).unwrap();
            assert!(!changed.accept_native_input(&original, &mut packet()), "{changes:?}");
        }
        let mut incomplete = packet();
        incomplete.pop();
        assert!(!preview.accept_native_input(&original, &mut incomplete));
        let mut replay = packet();
        replay[0].pointer_capture = false;
        assert!(!preview.accept_native_input(&original, &mut replay));
    }

    #[test]
    fn button_focus_cannot_follow_a_replacement_provider_or_a_rebound_listener() {
        let mut shell = Scene::default();
        shell
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "column", ""]),
                json!(["attr", 2, "id", "slot"]),
                json!(["insert", 1, 2, null]),
            ])
            .unwrap();
        let provider = || {
            let mut app = Scene::default();
            app.apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "button", ""]),
                json!(["attr", 2, "id", "save"]),
                json!(["event", 2, "click", true]),
                json!(["insert", 1, 2, null]),
            ])
            .unwrap();
            app
        };
        let mut a = provider();
        let mounted = |scene: &Scene| shell.mount_surfaces(&[("slot", scene, 1)], 10).unwrap();
        let first = mounted(&a);
        let id = (1 << 32) | 2;
        a.apply_batch(&[
            json!(["attr", 2, "busy", true]),
            json!(["attr", 2, "disabled", true]),
        ])
        .unwrap();
        assert!(mounted(&a).same_button_binding(&first, id));
        assert!(!mounted(&a).same_input_binding(&first, id));
        assert!(!mounted(&provider()).same_button_binding(&first, id));
        a.apply_batch(&[
            json!(["event", 2, "click", false]),
            json!(["event", 2, "click", true]),
        ])
        .unwrap();
        assert!(!mounted(&a).same_button_binding(&first, id));
    }

    #[test]
    fn replacing_a_mounted_provider_retires_its_queued_edits() {
        let mut shell = Scene::default();
        shell
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "column", ""]),
                json!(["attr", 2, "id", "slot"]),
                json!(["insert", 1, 2, null]),
            ])
            .unwrap();
        let provider = form();
        let first = shell.mount_surfaces(&[("slot", &provider, 1)], 10).unwrap();
        let id = (1 << 32) | 3;
        let same = shell.mount_surfaces(&[("slot", &provider, 1)], 11).unwrap();
        let replaced = shell.mount_surfaces(&[("slot", &form(), 1)], 11).unwrap();
        assert!(same.same_input_binding(&first, id));
        assert!(!same.same_input_binding(&first, 1));
        assert!(!replaced.same_input_binding(&first, id));
        assert!(same.accept_local_edit(&first, &mut edit(&first, id)));
        assert!(!replaced.accept_local_edit(&first, &mut edit(&first, id)));

        shell
            .apply_batch(&[json!(["attr", 2, "disabled", true])])
            .unwrap();
        let blocked = shell.mount_surfaces(&[("slot", &provider, 1)], 11).unwrap();
        assert_blocked_edit(&first, &blocked, id);
    }
}
