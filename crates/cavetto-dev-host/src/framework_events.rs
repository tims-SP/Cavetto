//! Spec: docs/specs/scene-and-host.md (CTR-HOST-CONTRACT-0.1, CON-HOST-EVENT-BRIDGE).
//! Resolve framework.invoke against one immutable Scene. This route bypasses
//! host input and never supplies a pointer location or a user gesture.

use cavetto_scene_mutation::contract::{extract_public_id, HostEvent, NodeCategory};
use cavetto_scene_mutation::ui_backend::{build_dispatch_chain, next_input_epoch};
use cavetto_scene_mutation::Scene;
use serde_json::Value;

/// Stamp every listener of one logical operation with the same host sequence.
pub struct Stamp<'a> {
    pub window: &'a str,
    pub frame: u64,
    pub sequence: u64,
    pub monotonic_ns: u64,
}

/// Resolve the logical target and the nonempty list of registered handlers.
/// Only a registered ancestor in the same application may receive a bubble.
pub fn resolve(
    scene: &Scene,
    target_id: &str,
    action: &str,
    value: Option<&Value>,
    stamp: Stamp<'_>,
) -> Result<(u64, Vec<HostEvent>), String> {
    let mut matches = scene.nodes().iter().filter_map(|(&id, node)| {
        (extract_public_id(&node.attrs).as_deref() == Some(target_id)).then_some(id)
    });
    let target = matches
        .next()
        .ok_or_else(|| format!("NODE_NOT_FOUND: id='{target_id}'"))?;
    if matches.next().is_some() {
        return Err(format!(
            "AMBIGUOUS_LOCATOR: multiple nodes match public id '{target_id}'"
        ));
    }
    if !scene.input_path(target, target) {
        return Err("ELEMENT_NOT_INTERACTABLE: target is detached, hidden or disabled".into());
    }
    let node = scene
        .node(target)
        .ok_or("input target is no longer mounted")?;
    let event = match action {
        "click" | "dismiss" => action,
        "input" | "type" => "input",
        "toggle" | "change" => "change",
        _ => {
            return Err(format!(
                "INVALID_ARGUMENT: unsupported framework.invoke action '{action}'"
            ))
        }
    };
    let epoch = if event == "input" {
        if ["readOnly", "readonly"].iter().any(|name| {
            node.attrs
                .get(*name)
                .is_some_and(|v| v == true || v == "true")
        }) {
            return Err("ELEMENT_NOT_INTERACTABLE: cannot edit a read-only target".into());
        }
        if !value.is_some_and(Value::is_string) {
            return Err("INVALID_ARGUMENT: framework input requires text".into());
        }
        Some(next_input_epoch(scene, target)?)
    } else {
        None
    };
    let control = NodeCategory::from_node(&node.kind, &node.name);
    let toggle = action == "toggle"
        || (event == "change" && matches!(control, NodeCategory::Checkbox | NodeCategory::Switch));
    let value = if toggle {
        let checked = match value {
            Some(Value::Bool(value)) => *value,
            None | Some(Value::Null) => !node
                .attrs
                .get("checked")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            _ => return Err("INVALID_ARGUMENT: toggle requires a boolean".into()),
        };
        Some(Value::Bool(checked))
    } else {
        value.cloned()
    };
    let mut local_sequence = 0;
    let mut chain = build_dispatch_chain(
        scene,
        target,
        event,
        stamp.window,
        None,
        None,
        value.as_ref().and_then(Value::as_str).map(str::to_owned),
        value.clone(),
        value.as_ref().and_then(Value::as_bool),
        stamp.frame,
        &mut local_sequence,
        epoch,
        false,
        stamp.monotonic_ns,
    );
    if chain.is_empty() {
        return Err(format!(
            "NO_LISTENER: no enabled '{event}' handler for id='{target_id}'"
        ));
    }
    for entry in &mut chain {
        entry.event_id = stamp.sequence;
        entry.sequence = stamp.sequence;
        if entry.target_node_id != target {
            entry.input_epoch = None;
        }
    }
    Ok((target, chain))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cavetto_scene_mutation::contract::EventPhase;
    use serde_json::json;

    fn sample() -> Scene {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "column", ""]),
                json!(["attr", 2, "id", "panel"]),
                json!(["insert", 1, 2, null]),
                json!(["create", 3, "element", "input", ""]),
                json!(["attr", 3, "id", "field"]),
                json!(["insert", 2, 3, null]),
                json!(["create", 4, "element", "checkbox", ""]),
                json!(["attr", 4, "id", "switch"]),
                json!(["insert", 1, 4, null]),
            ])
            .unwrap();
        scene
    }

    fn stamp() -> Stamp<'static> {
        Stamp {
            window: "main",
            frame: 7,
            sequence: 4,
            monotonic_ns: 15,
        }
    }

    #[test]
    fn only_valid_listeners_receive_an_enabled_delegated_target() {
        let mut scene = sample();
        assert!(resolve(&scene, "field", "click", None, stamp())
            .unwrap_err()
            .contains("NO_LISTENER"));
        scene
            .apply_batch(&[json!(["event", 2, "click", true])])
            .unwrap();
        let (id, events) = resolve(&scene, "field", "click", None, stamp()).unwrap();
        assert_eq!(id, 3);
        assert_eq!(events.len(), 1);
        let delegated = &events[0];
        assert_eq!(delegated.origin_node_id, Some(id));
        assert_eq!(delegated.target_node_id, 2);
        assert_eq!(delegated.phase, EventPhase::Bubble);
        assert_eq!(delegated.point, None);
        assert_eq!(delegated.input_epoch, None);
        assert!(scene.accepts_host_event(delegated));
        let mut stale = delegated.clone();
        stale.public_id = Some("replaced".into());
        assert!(!scene.accepts_host_event(&stale));
        let mut wrong = delegated.clone();
        for origin in [2, 4, 9] {
            wrong.origin_node_id = Some(origin);
            assert!(!scene.accepts_host_event(&wrong));
        }
        wrong.origin_node_id = Some(id);
        wrong.phase = EventPhase::Target;
        assert!(!scene.accepts_host_event(&wrong));
        for (node, key, value) in [
            (2, "hidden", json!(true)),
            (2, "open", json!(false)),
            (3, "disabled", json!("true")),
            (2, "display", json!("none")),
        ] {
            let mut disabled = scene.clone();
            disabled
                .apply_batch(&[json!(["attr", node, key, value])])
                .unwrap();
            assert!(resolve(&disabled, "field", "click", None, stamp()).is_err());
            let mut packet = delegated.clone();
            packet.scene_revision = disabled.revision();
            assert!(!disabled.accepts_host_event(&packet));
        }
        scene
            .apply_batch(&[json!(["event", 2, "click", false])])
            .unwrap();
        assert!(!scene.accepts_host_event(delegated));
        assert!(resolve(&scene, "field", "click", None, stamp()).is_err());
    }

    #[test]
    fn controlled_input_acknowledges_only_its_own_epoch_and_keeps_legacy_packets() {
        let mut scene = sample();
        scene
            .apply_batch(&[
                json!(["attr", 3, "inputEpoch", 17]),
                json!(["event", 2, "input", true]),
                json!(["event", 3, "input", true]),
            ])
            .unwrap();
        for text in [None, Some(json!(null)), Some(json!(false))] {
            assert!(resolve(&scene, "field", "type", text.as_ref(), stamp()).is_err());
        }
        let (_, chain) = resolve(&scene, "field", "input", Some(&json!("甲")), stamp()).unwrap();
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0].input_epoch, Some(18));
        assert_eq!(chain[0].origin_node_id, None);
        assert_eq!(chain[1].input_epoch, None);
        assert_eq!(chain[1].origin_node_id, Some(3));
        let encoded = serde_json::to_value(&chain).unwrap();
        assert!(encoded[0].get("origin_node_id").is_none());
        assert_eq!(
            serde_json::from_value::<Vec<HostEvent>>(encoded).unwrap(),
            chain
        );
        scene
            .apply_batch(&[json!(["attr", 3, "readOnly", true])])
            .unwrap();
        assert!(resolve(&scene, "field", "type", Some(&json!("乙")), stamp()).is_err());
    }

    #[test]
    fn toggle_observes_controlled_state_and_never_picks_an_ambiguous_node() {
        let mut scene = sample();
        scene
            .apply_batch(&[
                json!(["event", 4, "change", true]),
                json!(["attr", 4, "checked", true]),
            ])
            .unwrap();
        let (_, events) = resolve(&scene, "switch", "toggle", None, stamp()).unwrap();
        assert_eq!(events[0].checked, Some(false));
        assert_eq!(events[0].value, Some(Value::Bool(false)));
        assert!(resolve(&scene, "switch", "change", Some(&json!("true")), stamp()).is_err());
        assert!(resolve(&scene, "missing", "change", None, stamp())
            .unwrap_err()
            .contains("NODE_NOT_FOUND"));
        scene
            .apply_batch(&[json!(["attr", 2, "id", "switch"])])
            .unwrap();
        assert!(resolve(&scene, "switch", "change", None, stamp())
            .unwrap_err()
            .contains("AMBIGUOUS_LOCATOR"));
    }

    #[test]
    fn an_unbound_provider_never_bubbles_into_the_shell() {
        let mut shell = Scene::default();
        shell
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "column", ""]),
                json!(["attr", 2, "id", "slot"]),
                json!(["insert", 1, 2, null]),
                json!(["event", 2, "click", true]),
            ])
            .unwrap();
        let mut app = sample();
        let mounted = shell.mount_surfaces(&[("slot", &app, 1)], 4).unwrap();
        assert!(!mounted.input_path((1 << 32) | 3, 2));
        assert!(resolve(&mounted, "field", "click", None, stamp())
            .unwrap_err()
            .contains("NO_LISTENER"));
        app.apply_batch(&[json!(["event", 2, "click", true])])
            .unwrap();
        let mounted = shell.mount_surfaces(&[("slot", &app, 1)], 5).unwrap();
        let (_, events) = resolve(&mounted, "field", "click", None, stamp()).unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].target_node_id, (1 << 32) | 2);
        assert_eq!(events[0].origin_node_id, Some((1 << 32) | 3));
        assert!(mounted.accepts_host_event(&events[0]));
    }
}
