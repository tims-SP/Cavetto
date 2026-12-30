//! Scene publishes one ordered journal to all native and Web renderers.
use cavetto_scene_mutation::{contract::MotionOp, Scene};
use serde_json::{json, Value};

fn panel() -> Scene {
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "panel", ""]),
            json!(["attr", 2, "id", "hero"]),
            json!(["insert", 1, 2, null]),
        ])
        .unwrap();
    scene
}

fn register(node: u64, id: &str) -> Value {
    json!(["motion", node, {
        "op": "register_identity",
        "identity": { "scene_id": "main", "element_id": id, "shared_id": "book" }
    }])
}

fn transition(node: Option<u64>) -> Value {
    json!(["motion", node, {
        "op": "shared_transition", "session_id": "open", "shared_id": "book",
        "source_element_id": "hero", "target_element_id": "detail"
    }])
}

fn evict(node: u64) -> Value {
    json!(["motion", node, {"op":"evict_element", "element_id":"hero", "reason":"unmounted"}])
}

fn track(node: u64) -> Value {
    json!(["motion", node, {"op":"submit_track", "track": {
        "track_id":"spring-w", "identity":{"scene_id":"main","element_id":"hero"},
        "channel":"width", "driver":{"kind":"spring","preset":{"preset":"smooth"}},
        "from":{"kind":"scalar","value":160.0}, "to":{"kind":"scalar","value":280.0}
    }}])
}

fn assert_single_eviction(scene: &Scene, cursor: u64, owner: u64, name: &str) {
    let events = scene.motion_events_since(cursor).unwrap();
    assert!(
        matches!(events.as_slice(),
            [(_, Some(id), MotionOp::EvictElement { element_id, .. })]
            if *id == owner && element_id == name
        ),
        "{events:?}"
    );
}

#[test]
fn replace_in_one_commit_evicts_the_old_owner_before_starting_the_new_transition() {
    let mut scene = panel();
    scene.apply_batch(&[register(2, "hero")]).unwrap();
    let cursor = scene.motion_seq();
    scene
        .apply_batch(&[
            json!(["remove", 1, 2]),
            json!(["create", 3, "element", "panel", ""]),
            json!(["attr", 3, "id", "hero"]),
            json!(["attr", 3, "sharedId", "book"]),
            json!(["insert", 1, 3, null]),
            register(3, "hero"),
            json!(["create", 4, "element", "panel", ""]),
            json!(["attr", 4, "id", "detail"]),
            json!(["attr", 4, "sharedId", "book"]),
            json!(["insert", 1, 4, null]),
            register(4, "detail"),
            transition(Some(4)),
            evict(2),
        ])
        .unwrap();
    let events = scene.motion_events_since(cursor).unwrap();
    assert!(
        matches!(events.as_slice(), [
        (_, Some(2), MotionOp::EvictElement { element_id, .. }),
        (_, Some(3), MotionOp::RegisterIdentity { .. }),
        (_, Some(4), MotionOp::RegisterIdentity { .. }),
        (_, Some(4), MotionOp::SharedTransition { .. }),
    ] if element_id == "hero"),
        "{events:?}"
    );
    let cursor = scene.motion_seq();
    scene.apply_batch(&[evict(2)]).unwrap();
    assert_eq!(scene.motion_seq(), cursor);
    scene.apply_batch(&[json!(["remove", 1, 3])]).unwrap();
    assert_single_eviction(&scene, cursor, 3, "hero");
    scene.apply_batch(&[json!(["remove", 1, 4])]).unwrap();
    assert_single_eviction(&scene, cursor + 1, 4, "detail");
}

#[test]
fn reordering_and_restoring_the_original_name_preserve_the_owner() {
    let mut scene = panel();
    scene.apply_batch(&[register(2, "hero")]).unwrap();
    let cursor = scene.motion_seq();
    scene
        .apply_batch(&[json!(["remove", 1, 2]), json!(["insert", 1, 2, null])])
        .unwrap();
    assert_eq!(scene.motion_seq(), cursor);
    scene
        .apply_batch(&[
            json!(["attr", 2, "id", "temporary"]),
            json!(["attr", 2, "id", "hero"]),
        ])
        .unwrap();
    assert_eq!(scene.motion_seq(), cursor);
    scene.apply_batch(&[json!(["remove", 1, 2])]).unwrap();
    assert_single_eviction(&scene, cursor, 2, "hero");
}

#[test]
fn rename_immediately_retires_only_the_published_name_not_an_intermediate_alias() {
    let mut scene = panel();
    let mut alias = track(2);
    alias[2]["track"]["identity"]["element_id"] = json!("alias");
    alias[2]["track"]["track_id"] = json!("other-width");
    scene.apply_batch(&[track(2), alias]).unwrap();
    let cursor = scene.motion_seq();
    scene
        .apply_batch(&[
            json!(["attr", 2, "id", "alias"]),
            json!(["attr", 2, "id", "renamed"]),
        ])
        .unwrap();
    assert_single_eviction(&scene, cursor, 2, "hero");
    assert!(!scene.motion_tracks().contains_key("spring-w"));
    assert!(scene.motion_tracks().contains_key("other-width"));
    scene.apply_batch(&[json!(["remove", 1, 2])]).unwrap();
    assert_single_eviction(&scene, cursor + 1, 2, "alias");
}

#[test]
fn fresh_declarations_survive_multiple_selector_writes_in_their_batch() {
    for declaration in [register(2, "hero"), track(2)] {
        let mut scene = panel();
        scene.apply_batch(&[register(2, "hero")]).unwrap();
        let cursor = scene.motion_seq();
        scene
            .apply_batch(&[
                json!(["attr", 2, "id", "temporary"]),
                declaration,
                json!(["attr", 2, "id", "renamed"]),
            ])
            .unwrap();
        assert_eq!(scene.motion_seq(), cursor + 1);
        scene.apply_batch(&[json!(["remove", 1, 2])]).unwrap();
        assert_single_eviction(&scene, cursor + 1, 2, "hero");
    }

    let mut scene = panel();
    scene
        .apply_batch(&[
            json!(["create", 3, "element", "panel", ""]),
            json!(["attr", 3, "id", "hero"]),
            track(3),
            json!(["attr", 3, "id", "other"]),
            json!(["insert", 1, 3, null]),
        ])
        .unwrap();
    assert_eq!(scene.motion_tracks()["spring-w"].0, Some(3));
}

#[test]
fn reusing_a_track_id_does_not_transfer_old_controls_or_leak_failed_batches() {
    let mut scene = panel();
    scene.apply_batch(&[track(2)]).unwrap();
    let cursor = scene.motion_seq();
    let mut batch = vec![
        json!(["remove", 1, 2]),
        evict(2),
        json!(["create", 3, "element", "panel", ""]),
        json!(["attr", 3, "id", "hero"]),
        json!(["insert", 1, 3, null]),
        track(3),
    ];
    batch.push(register(999, "absent"));
    assert!(scene.apply_batch(&batch).is_err());
    assert_eq!(scene.motion_seq(), cursor);
    assert_eq!(scene.motion_tracks()["spring-w"].0, Some(2));
    assert!(scene.node(2).is_some() && scene.node(3).is_none());
    batch.pop();
    scene.apply_batch(&batch).unwrap();
    assert_eq!(scene.motion_seq(), cursor + 2);
    for action in ["pause", "cancel"] {
        scene
            .apply_batch(&[json!(["motion", 2, {
                "op":"control_track", "track_id":"spring-w", "action":action
            }])])
            .unwrap();
    }
    assert_eq!(scene.motion_seq(), cursor + 2);
    assert_eq!(scene.motion_tracks()["spring-w"].0, Some(3));
    scene
        .apply_batch(&[json!(["motion", null, {
            "op":"control_track", "track_id":"spring-w", "action":"pause"
        }])])
        .unwrap();
    assert_eq!(scene.motion_seq(), cursor + 3);
    scene.apply_batch(&[json!(["remove", 1, 3])]).unwrap();
    assert_single_eviction(&scene, cursor + 3, 3, "hero");
    assert!(scene.motion_tracks().is_empty());
}

#[test]
fn global_transition_references_without_explicit_registration_retire_by_public_id() {
    let mut scene = panel();
    scene
        .apply_batch(&[
            json!(["create", 3, "element", "panel", ""]),
            json!(["attr", 3, "testId", "detail"]),
            json!(["insert", 1, 3, null]),
            transition(None),
        ])
        .unwrap();
    let cursor = scene.motion_seq();
    scene.apply_batch(&[json!(["remove", 1, 2])]).unwrap();
    assert_single_eviction(&scene, cursor, 2, "hero");
    scene.apply_batch(&[json!(["remove", 1, 3])]).unwrap();
    assert_single_eviction(&scene, cursor + 1, 3, "detail");
}

fn group(id: Option<u64>, name: &str) -> Value {
    json!(["motion",id,{"op":"register_group","group":{
        "group_id":name, "kind":{"kind":"parallel"}
    }}])
}

#[test]
fn group_replacement_move_rename_and_rollback_preserve_the_current_node() {
    let mut scene = panel();
    scene.apply_batch(&[group(Some(2), "cards")]).unwrap();
    let cursor = scene.motion_seq();
    scene
        .apply_batch(&[json!(["remove", 1, 2]), json!(["insert", 1, 2, null])])
        .unwrap();
    assert_eq!(scene.motion_seq(), cursor);
    let before = scene.clone();
    for rejected in [
        group(Some(9), "missing"),
        group(Some(2), "@surface/3/new"),
        json!(["motion", 2, {"op":"retire_group", "group_id":"cards"}]),
    ] {
        assert!(scene
            .apply_batch(&[group(Some(2), "other"), rejected])
            .is_err());
        assert!(scene.same_snapshot(&before));
    }
    scene
        .apply_batch(&[
            json!(["remove", 1, 2]),
            json!(["create", 3, "element", "panel", ""]),
            json!(["insert", 1, 3, null]),
            group(Some(3), "cards"),
        ])
        .unwrap();
    assert_eq!(scene.motion_seq(), cursor + 1);
    scene.apply_batch(&[group(Some(3), "details")]).unwrap();
    scene.apply_batch(&[json!(["remove", 1, 3])]).unwrap();
    let events = scene.motion_events_since(cursor).unwrap();
    assert!(
        matches!(events.as_slice(), [
            (_, Some(3), MotionOp::RegisterGroup { group: a }),
            (_, Some(3), MotionOp::RetireGroup { group_id: old }),
            (_, Some(3), MotionOp::RegisterGroup { group: b }),
            (_, Some(3), MotionOp::RetireGroup { group_id: new }),
        ] if old == "cards" && new == "details" && &a.group_id == old && &b.group_id == new),
        "{events:?}"
    );
}

#[test]
fn binding_a_global_group_drops_its_prior_owner_and_cannot_retire_a_different_group() {
    let mut scene = panel();
    scene
        .apply_batch(&[
            group(Some(2), "cards"),
            group(None, "cards"),
            group(Some(2), "other"),
        ])
        .unwrap();
    let cursor = scene.motion_seq();
    assert!(scene
        .apply_mutations(&[cavetto_scene_mutation::Mutation::Motion {
            id: Some(2),
            command: MotionOp::RetireGroup {
                group_id: "cards".into()
            }
        }])
        .is_err());
    scene.apply_batch(&[json!(["remove", 1, 2])]).unwrap();
    assert!(
        matches!(scene.motion_events_since(cursor).unwrap().as_slice(),
        [(_, Some(2), MotionOp::RetireGroup { group_id })] if group_id == "other")
    );
}

#[test]
fn direct_unmount_of_active_track_owner_keeps_cancellation_diagnostic_owned_and_readable() {
    let mut scene = panel();
    scene.apply_batch(&[track(2)]).unwrap();
    let cursor = scene.motion_seq();
    scene.apply_batch(&[json!(["remove", 1, 2])]).unwrap();
    assert_eq!(scene.motion_seq(), cursor + 1);
    let events = scene.motion_events_since(cursor).unwrap();
    assert!(
        matches!(events.as_slice(),
            [(_, Some(2), MotionOp::EvictElement { element_id, reason })]
            if element_id == "hero" && reason == "node detached from scene"
        ),
        "{events:?}"
    );
    assert!(scene.node(2).is_none() && scene.motion_tracks().is_empty());
    for batch in [
        vec![
            json!(["motion", 2, {"op": "control_track", "track_id": "spring-w", "action": "cancel"}]),
        ],
        vec![evict(2)],
    ] {
        scene.apply_batch(&batch).unwrap();
        assert_eq!(scene.motion_seq(), cursor + 1);
        assert_single_eviction(&scene, cursor, 2, "hero");
    }
    scene
        .apply_batch(&[
            json!(["create", 3, "element", "panel", ""]),
            json!(["attr", 3, "id", "hero"]),
            json!(["insert", 1, 3, null]),
            track(3),
        ])
        .unwrap();
    assert_eq!(scene.motion_seq(), cursor + 2);
    assert_eq!(scene.motion_tracks()["spring-w"].0, Some(3));
}

#[test]
fn late_old_owner_cannot_remove_replacement_global_track() {
    let mut scene = panel();
    let mut global_track = track(2);
    global_track[1] = Value::Null;
    scene.apply_batch(&[track(2)]).unwrap();
    scene.apply_batch(&[json!(["remove", 1, 2])]).unwrap();
    scene.apply_batch(&[global_track]).unwrap();

    let cursor = scene.motion_seq();
    assert_eq!(scene.motion_tracks()["spring-w"].0, None);

    for stale in [
        json!(["motion", 2, {"op": "control_track", "track_id": "spring-w", "action": "cancel"}]),
        evict(2),
    ] {
        scene.apply_batch(&[stale]).unwrap();
        assert_eq!(scene.motion_seq(), cursor);
        assert_eq!(scene.motion_tracks()["spring-w"].0, None);
        assert!(scene.motion_events_since(cursor).unwrap().is_empty());
    }

    scene
        .apply_batch(&[json!(["motion", null, {
            "op": "control_track",
            "track_id": "spring-w",
            "action": "cancel"
        }])])
        .unwrap();
    assert_eq!(scene.motion_seq(), cursor + 1);
    assert!(!scene.motion_tracks().contains_key("spring-w"));
}
