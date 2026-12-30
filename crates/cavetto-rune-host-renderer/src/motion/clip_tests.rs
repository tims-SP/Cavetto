//! Clip admission belongs to the final published tree, including provider-local IDs.
use super::*;
use cavetto_motion::TrackState;
use serde_json::{json, Value};

fn panels() -> Scene {
    owners("panel")
}

fn owners(name: &str) -> Scene {
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", name, ""]),
            json!(["attr", 2, "id", "hero"]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "element", name, ""]),
            json!(["attr", 3, "id", "other"]),
            json!(["insert", 1, 3, null]),
        ])
        .unwrap();
    scene
}

fn domain() -> MotionDomain {
    let mut domain = MotionDomain::new(crate::capabilities::renderer());
    domain.clock.set_mode(ClockMode::DeterministicTest);
    domain
}

fn submit(node: u64, key: &str, channel: &str) -> Value {
    let value = |width: f32| match channel {
        "clip_rect" => json!({"kind":"clip_rect","x":0,"y":0,"width":width,"height":40}),
        _ => json!({"kind":"scalar","value":width}),
    };
    json!(["motion",node,{"op":"submit_track","track":{
        "track_id":key,"identity":{"scene_id":"main","element_id":"hero"},
        "channel":channel,"driver":{"kind":"tween","duration_ms":500},
        "from":value(16.),"to":value(96.)
    }}])
}

fn control(node: u64, action: &str) -> Value {
    json!(["motion",node,{"op":"control_track","track_id":"grow","action":action}])
}

#[test]
fn text_clip_follows_the_owner_of_the_shaped_run() {
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "span", ""]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "text", "", "part"]),
            json!(["insert", 2, 3, null]),
            json!(["create", 4, "text", "", "separate"]),
            json!(["insert", 1, 4, null]),
            json!(["create", 5, "text", "", ""]),
            json!(["insert", 1, 5, null]),
        ])
        .unwrap();
    let targets = ClipTargets::default();
    assert!(targets.supports(&scene, Some(2), "node-2"));
    assert!(!targets.supports(&scene, Some(3), "node-3"));
    assert!(targets.supports(&scene, Some(4), "node-4"));
    assert!(!targets.supports(&scene, Some(5), "node-5"));

    // A listener breaks the run and gives the fragment its own hit box.
    scene
        .apply_batch(&[json!(["event", 3, "click", true])])
        .unwrap();
    assert!(ClipTargets::default().supports(&scene, Some(3), "node-3"));
    let held = scene.clone();
    scene.apply_batch(&[json!(["text", 3, "other"])]).unwrap();
    assert!(held.same_leaf_binding(&scene, 3));
    scene
        .apply_batch(&[json!(["event", 3, "click", false])])
        .unwrap();
    assert!(!held.same_leaf_binding(&scene, 3));
    assert!(!ClipTargets::default().supports(&scene, Some(3), "node-3"));
}

#[test]
fn editor_clip_survives_switches_between_intrinsic_and_assigned_axes() {
    for kind in ["input", "textarea"] {
        let mut scene = owners(kind);
        let accepted = |scene: &Scene| ClipTargets::default().supports(scene, Some(2), "hero");
        assert!(accepted(&scene));
        scene
            .apply_batch(&[
                json!(["attr", 2, "width", "full"]),
                json!(["attr", 2, "flex", 1]),
            ])
            .unwrap();
        assert!(accepted(&scene));
        scene
            .apply_batch(&[
                json!(["attr", 2, "flex", null]),
                json!(["attr", 2, "flexGrow", 1]),
            ])
            .unwrap();
        assert!(accepted(&scene));
        scene
            .apply_batch(&[json!(["attr", 2, "height", "auto"])])
            .unwrap();
        assert!(accepted(&scene));
        scene
            .apply_batch(&[json!(["attr", 2, "minHeight", 0])])
            .unwrap();
        assert!(accepted(&scene));
        scene
            .apply_batch(&[json!(["attr", 1, "height", "auto"])])
            .unwrap();
        assert!(accepted(&scene));
        scene
            .apply_batch(&[
                json!(["attr", 1, "height", 180]),
                json!(["attr", 2, "height", "50%"]),
            ])
            .unwrap();
        assert!(accepted(&scene));
        scene
            .apply_batch(&[json!(["attr", 1, "overflow", "scroll"])])
            .unwrap();
        assert!(accepted(&scene));

        // A direct virtual row child gets its own measurement, not the list height.
        scene
            .apply_batch(&[
                json!(["remove", 1, 2]),
                json!(["create", 4, "element", "virtual_list", ""]),
                json!(["attr", 4, "width", 160]),
                json!(["attr", 4, "height", 80]),
                json!(["insert", 1, 4, null]),
                json!(["insert", 4, 2, null]),
                json!(["attr", 2, "height", 32]),
                json!(["attr", 2, "flexGrow", null]),
            ])
            .unwrap();
        assert!(accepted(&scene));
        scene
            .apply_batch(&[json!(["attr", 4, "itemCount", 1_000_001])])
            .unwrap();
        assert!(!accepted(&scene));
        // Fixed geometry must not bypass the same missing row viewport.
        scene
            .apply_batch(&[json!(["attr", 2, "width", 160])])
            .unwrap();
        assert!(!accepted(&scene));
        scene
            .apply_batch(&[json!(["attr", 4, "itemCount", 1])])
            .unwrap();
        assert!(accepted(&scene));
    }
}

#[test]
fn image_clip_requires_the_unique_owner() {
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "image", ""]),
            json!(["attr", 2, "id", "hero"]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "element", "image", ""]),
            json!(["attr", 3, "id", "other"]),
            json!(["insert", 1, 3, null]),
        ])
        .unwrap();
    let targets = ClipTargets::default();
    assert!(targets.supports(&scene, Some(2), "hero"));
    assert!(!targets.supports(&scene, Some(3), "hero"));
    scene
        .apply_batch(&[json!(["attr", 3, "id", "hero"])])
        .unwrap();
    let targets = ClipTargets::default();
    assert!(!targets.supports(&scene, Some(2), "hero"));
    assert!(!targets.supports(&scene, Some(3), "hero"));
}

#[test]
fn rejected_clip_cannot_displace_a_live_track_or_completed_fill() {
    for channel in ["clip_rect", "width"] {
        let mut scene = panels();
        let mut domain = domain();
        let mut stream = Stream::default();
        let epoch = Instant::now();
        scene.apply_batch(&[submit(2, "grow", channel)]).unwrap();
        stream.sample(&mut domain, &scene, epoch, true);
        scene
            .apply_batch(&[
                submit(3, "grow", "clip_rect"),
                submit(3, "other-key", "clip_rect"),
                control(3, "cancel"),
                control(2, "pause"),
            ])
            .unwrap();
        stream.sample(&mut domain, &scene, epoch, true);
        assert_eq!(domain.scene_owner("hero"), Some(2));
        assert_eq!(scene.motion_tracks()["grow"].0, Some(2));
        assert_eq!(domain.tracks["grow"].state, TrackState::Paused);
        assert_eq!(domain.tracks["other-key"].state, TrackState::Unsupported);
        assert!(domain
            .diagnostics
            .iter()
            .any(|d| d.code == "MOTION_UNSUPPORTED_CAPABILITY" && d.track_ids == ["grow"]));
        scene
            .apply_batch(&[
                control(2, "finish"),
                submit(3, "grow", "clip_rect"),
                json!(["motion",3,{"op":"evict_element","element_id":"hero","reason":"cleanup"}]),
                json!(["remove", 1, 3]),
            ])
            .unwrap();
        stream.sample(&mut domain, &scene, epoch, true);
        assert_eq!(domain.tracks["grow"].state, TrackState::Completed);
        assert_eq!(domain.scene_owner("hero"), Some(2));
        assert!(!domain.resolved_channels.is_empty());
    }
}

#[test]
fn admitted_track_replaces_the_old_element_before_reusing_its_key() {
    let mut scene = panels();
    let mut domain = domain();
    let mut stream = Stream::default();
    let epoch = Instant::now();
    scene
        .apply_batch(&[submit(2, "width", "width"), submit(2, "grow", "clip_rect")])
        .unwrap();
    stream.sample(&mut domain, &scene, epoch, true);
    domain.advance_ms(100.);
    let stale = scene.clone();
    scene
        .apply_batch(&[
            submit(3, "grow", "clip_rect"),
            json!(["attr", 2, "id", "retired"]),
            json!(["attr", 3, "id", "hero"]),
            control(2, "cancel"),
            control(3, "pause"),
            json!(["remove", 1, 2]),
        ])
        .unwrap();
    stream.sample(&mut domain, &scene, epoch, true);
    stream.sample(&mut domain, &stale, epoch, true);
    assert_eq!(domain.scene_owner("hero"), Some(3));
    assert_eq!(scene.motion_tracks()["grow"].0, Some(3));
    assert_eq!(domain.tracks["width"].state, TrackState::Cancelled);
    let current = &domain.tracks["grow"];
    assert_eq!(current.state, TrackState::Paused);
    assert_eq!(current.current_value, current.descriptor.from);
    scene.apply_batch(&[json!(["remove", 1, 3])]).unwrap();
    stream.sample(&mut domain, &scene, epoch, true);
    assert_eq!(domain.scene_owner("hero"), None);
    assert!(domain.resolved_channels.is_empty());
}

#[test]
fn remount_does_not_apply_a_renamed_nodes_track_to_its_replacement() {
    let shell = panels();
    let mut provider = panels();
    let mut domain = domain();
    let mut stream = Stream::default();
    let epoch = Instant::now();
    let mount = |source: &Scene, rev| shell.mount_surfaces(&[("other", source, 7)], rev).unwrap();
    stream.sample(&mut domain, &mount(&provider, 10), epoch, true);
    stream.sample(
        &mut domain,
        &shell.mount_surfaces(&[], 11).unwrap(),
        epoch,
        true,
    );

    let mut alias = submit(2, "alias", "width");
    alias[2]["track"]["identity"]["element_id"] = json!("other");
    provider
        .apply_batch(&[submit(2, "grow", "width"), alias])
        .unwrap();
    provider
        .apply_batch(&[
            json!(["attr", 2, "id", "temporary"]),
            json!(["attr", 2, "id", "hero"]),
        ])
        .unwrap();
    assert!(provider.motion_tracks().contains_key("grow"));

    provider
        .apply_batch(&[
            json!(["attr", 2, "id", "renamed"]),
            json!(["create", 4, "element", "panel", ""]),
            json!(["attr", 4, "id", "hero"]),
            json!(["insert", 1, 4, null]),
        ])
        .unwrap();
    assert!(!provider.motion_tracks().contains_key("grow"));
    assert!(provider.motion_tracks().contains_key("alias"));
    stream.sample(&mut domain, &mount(&provider, 12), epoch, true);
    assert_eq!(domain.scene_owner("@surface/7/hero"), None);
    assert!(!stream.overrides.contains_key("@surface/7/hero"));
    assert!(stream.overrides.contains_key("@surface/7/other"));

    provider.apply_batch(&[submit(4, "grow", "width")]).unwrap();
    stream.sample(&mut domain, &mount(&provider, 13), epoch, true);
    assert_eq!(
        domain.scene_owner("@surface/7/hero"),
        Some((7_u64 << 32) | 4)
    );
}

#[test]
fn mounted_clip_tracks_mix_at_the_next_journal_boundary() {
    for pause in [false, true] {
        let shell = panels();
        let mut provider = panels();
        let mut commands = vec![
            submit(2, "grow", "clip_rect"),
            submit(2, "other", "clip_rect"),
        ];
        if pause {
            commands.push(control(2, "pause"));
        }
        // The two equal-priority contributors conflict only when a control
        // makes that state observable before the higher priority submission.
        let mut winner = submit(2, "winner", "clip_rect");
        winner[2]["track"]["priority"] = json!(1);
        commands.push(winner);
        provider.apply_batch(&commands).unwrap();
        let scene = shell
            .mount_surfaces(&[("other", &provider, 7)], 10)
            .unwrap();
        let mut domain = domain();
        Stream::default().sample(&mut domain, &scene, Instant::now(), true);
        let key = (
            "@surface/7/hero".to_owned(),
            MotionPropertyChannel::ClipRect,
        );
        assert_eq!(
            domain.resolved_channels[&key].winning_track_id,
            "@surface/7/winner"
        );
        assert_eq!(
            domain.diagnostics.iter().any(|diagnostic| {
                diagnostic.code == "MOTION_PROPERTY_CONFLICT" && diagnostic.element_id == key.0
            }),
            pause
        );
        assert_eq!(
            domain.tracks["@surface/7/grow"].state == TrackState::Paused,
            pause
        );
    }
}

#[test]
fn provider_rejection_and_retirement_never_target_the_shell() {
    let mut shell = panels();
    let mut provider = panels();
    let mut domain = domain();
    let mut stream = Stream::default();
    let epoch = Instant::now();
    shell
        .apply_batch(&[submit(2, "grow", "clip_rect")])
        .unwrap();
    provider
        .apply_batch(&[submit(2, "grow", "clip_rect")])
        .unwrap();
    let mount = |scene: &Scene, rev| shell.mount_surfaces(&[("other", scene, 7)], rev).unwrap();
    stream.sample(&mut domain, &mount(&provider, 10), epoch, true);
    provider
        .apply_batch(&[
            submit(3, "grow", "clip_rect"),
            control(3, "cancel"),
            control(2, "pause"),
        ])
        .unwrap();
    stream.sample(&mut domain, &mount(&provider, 11), epoch, true);
    assert_eq!(
        domain.scene_owner("@surface/7/hero"),
        Some((7_u64 << 32) | 2)
    );
    assert_eq!(domain.tracks["@surface/7/grow"].state, TrackState::Paused);
    assert_eq!(domain.tracks["grow"].state, TrackState::Running);
    stream.sample(
        &mut domain,
        &shell.mount_surfaces(&[], 12).unwrap(),
        epoch,
        true,
    );
    assert_eq!(domain.scene_owner("@surface/7/hero"), None);
    assert_eq!(domain.scene_owner("hero"), Some(2));
    assert_eq!(domain.tracks["grow"].state, TrackState::Running);
}

#[test]
fn rejected_new_element_does_not_erase_the_same_nodes_fill_cleanup() {
    for mounted in [false, true] {
        for detach in [false, true] {
            let mut scene = panels();
            let shell = panels();
            let publish = |scene: &Scene| {
                if mounted {
                    shell
                        .mount_surfaces(&[("other", scene, 7)], scene.revision())
                        .unwrap()
                } else {
                    scene.clone()
                }
            };
            let mut domain = domain();
            let mut stream = Stream::default();
            let epoch = Instant::now();
            scene
                .apply_batch(&[
                    json!(["motion",3,{"op":"register_identity",
                    "identity":{"scene_id":"main","element_id":"hero"}}]),
                    submit(2, "grow", "clip_rect"),
                    control(2, "finish"),
                ])
                .unwrap();
            stream.sample(&mut domain, &publish(&scene), epoch, true);
            let key = if mounted { "@surface/7/grow" } else { "grow" };
            let name = if mounted { "@surface/7/hero" } else { "hero" };
            assert_eq!(domain.tracks[key].state, TrackState::Completed);
            let mut wrong = submit(2, "grow", "clip_rect");
            wrong[2]["track"]["identity"]["element_id"] = json!("other");
            scene.apply_batch(&[wrong]).unwrap();
            stream.sample(&mut domain, &publish(&scene), epoch, true);
            assert_eq!(domain.tracks[key].descriptor.identity.element_id, name);
            assert_eq!(domain.tracks[key].state, TrackState::Completed);
            let cleanup = if detach {
                json!(["remove", 1, 2])
            } else {
                json!(["motion",2,{"op":"evict_element","element_id":"hero","reason":"cleanup"}])
            };
            scene.apply_batch(&[cleanup]).unwrap();
            stream.sample(&mut domain, &publish(&scene), epoch, true);
            assert!(!domain.tracks.contains_key(key));
            assert_eq!(domain.scene_owner(name), None);
            assert!(domain.resolved_channels.is_empty());
        }
    }
}

#[test]
fn a_late_cancel_does_not_remove_the_new_clip_declaration() {
    let mut scene = panels();
    scene
        .apply_batch(&[submit(2, "grow", "clip_rect")])
        .unwrap();
    scene
        .apply_batch(&[
            submit(3, "grow", "clip_rect"),
            json!(["attr", 2, "id", "retired"]),
            json!(["attr", 3, "id", "hero"]),
        ])
        .unwrap();
    assert_eq!(scene.motion_tracks()["grow"].0, Some(3));
    scene
        .apply_batch(&[control(2, "cancel"), json!(["remove", 1, 2])])
        .unwrap();
    assert_eq!(scene.motion_tracks()["grow"].0, Some(3));
    scene
        .apply_batch(&[submit(3, "grow", "clip_rect"), control(3, "cancel")])
        .unwrap();
    assert!(!scene.motion_tracks().contains_key("grow"));
}

fn project_clip_over_width(
    supported: bool,
    rebind: bool,
) -> (Scene, MotionDomain, Stream, Instant) {
    let mut scene = owners(if supported { "panel" } else { "virtual_list" });
    let mut domain = domain();
    let mut stream = Stream::default();
    let epoch = Instant::now();
    scene.apply_batch(&[submit(2, "grow", "width")]).unwrap();
    stream.sample(&mut domain, &scene, epoch, true);
    if !supported {
        // An over-limit list has no paintable viewport before the handoff.
        scene
            .apply_batch(&[
                json!(["attr", 2, "itemCount", 1_000_001]),
                submit(2, "grow", "clip_rect"),
            ])
            .unwrap();
        stream.sample(&mut domain, &scene, epoch, true);
        assert_eq!(
            domain.tracks["grow"].descriptor.channel,
            MotionPropertyChannel::Width
        );
    }
    assert_eq!(domain.scene_owner("hero"), Some(2));
    assert!(domain
        .resolved_channels
        .contains_key(&("hero".to_owned(), MotionPropertyChannel::Width)));

    let mut handoff = Vec::new();
    if rebind {
        // Preserve the old identity without restarting its width track.
        // Otherwise the selector change retires the original registration.
        handoff.push(json!(["motion", 2, {"op": "register_identity",
            "identity": {"scene_id": "main", "element_id": "hero"}}]));
    }
    handoff.extend([
        submit(3, "grow", "clip_rect"),
        json!(["attr", 2, "id", "retired"]),
        json!(["attr", 3, "id", "hero"]),
    ]);
    if !supported {
        handoff.push(json!(["attr", 3, "itemCount", 1_000_001]));
    }
    scene.apply_batch(&handoff).unwrap();
    // Scene projects the declaration before Rune decides admission.
    assert_eq!(scene.motion_tracks()["grow"].0, Some(3));
    stream.sample(&mut domain, &scene, epoch, true);
    (scene, domain, stream, epoch)
}

#[test]
fn a_projected_clip_cannot_control_the_old_width_without_admission() {
    for supported in [false, true] {
        let (mut scene, mut domain, mut stream, epoch) = project_clip_over_width(supported, true);
        let (owner, retired) = if supported { (3, 2) } else { (2, 3) };
        assert_eq!(domain.scene_owner("hero"), Some(owner));
        scene.apply_batch(&[control(retired, "cancel")]).unwrap();
        stream.sample(&mut domain, &scene, epoch, true);
        assert_eq!(domain.tracks["grow"].state, TrackState::Running);
        scene.apply_batch(&[control(owner, "pause")]).unwrap();
        stream.sample(&mut domain, &scene, epoch, true);
        scene.apply_batch(&[json!(["remove", 1, retired])]).unwrap();
        stream.sample(&mut domain, &scene, epoch, true);
        assert_eq!(domain.tracks["grow"].state, TrackState::Paused);
        assert_eq!(domain.scene_owner("hero"), Some(owner));
        if supported {
            assert_eq!(scene.motion_tracks()["grow"].0, Some(3));
        } else {
            assert_eq!(
                domain.tracks["grow"].descriptor.channel,
                MotionPropertyChannel::Width
            );
        }
    }
}

#[test]
fn a_rename_without_rebinding_never_leaks_width_to_a_projected_clip() {
    for supported in [false, true] {
        let (_, domain, stream, _) = project_clip_over_width(supported, false);
        let owner = supported.then_some(3u64);
        assert_eq!(domain.scene_owner("hero"), owner);
        assert_eq!(stream.clip_owners.get("grow").copied(), owner);
        assert!(!domain
            .resolved_channels
            .contains_key(&("hero".to_owned(), MotionPropertyChannel::Width)));
        if supported {
            assert!(matches!(
                stream.overrides["hero"].as_slice(),
                [(MotionPropertyChannel::ClipRect, MotionValue::ClipRect(_))]
            ));
        } else {
            assert!(!stream.overrides.contains_key("hero"));
        }
    }
}

#[test]
fn a_new_composition_cannot_rewind_one_producer_or_consume_the_others_controls() {
    let initial = panels();
    let mut shell = initial.clone();
    let mut provider = panels();
    let mut domain = domain();
    let mut stream = Stream::default();
    let epoch = Instant::now();
    let mount = |root: &Scene, source: &Scene, revision| {
        root.mount_surfaces(&[("other", source, 7)], revision)
            .unwrap()
    };
    shell
        .apply_batch(&[submit(2, "grow", "clip_rect")])
        .unwrap();
    let mut branch = provider.clone();
    provider
        .apply_batch(&[submit(2, "grow", "clip_rect")])
        .unwrap();
    let old_layout = provider.clone();
    provider
        .apply_batch(&[json!(["attr", 2, "label", "current"])])
        .unwrap();
    stream.sample(&mut domain, &mount(&shell, &provider, 10), epoch, true);

    // One earlier private revision still has the same motion cursor. A
    // different branch reaches the current revision without the submission.
    branch
        .apply_batch(&[json!(["attr", 2, "label", "a"])])
        .unwrap();
    branch
        .apply_batch(&[json!(["attr", 2, "label", "b"])])
        .unwrap();
    shell.apply_batch(&[control(2, "pause")]).unwrap();
    for late in [
        mount(&shell, &old_layout, 11),
        mount(&shell, &branch, 11),
        mount(&initial, &provider, 11),
    ] {
        assert!(stream.stale_publication(&late));
        stream.sample(&mut domain, &late, epoch, true);
        assert_eq!(stream.last_scene_revision, 10);
        assert_eq!(domain.tracks["grow"].state, TrackState::Running);
        assert_eq!(domain.tracks["@surface/7/grow"].state, TrackState::Running);
    }

    stream.sample(&mut domain, &mount(&shell, &provider, 11), epoch, true);
    assert_eq!(domain.tracks["grow"].state, TrackState::Paused);
    let replacement = mount(&shell, &panels(), 12);
    assert!(!stream.stale_publication(&replacement));
    stream.sample(&mut domain, &replacement, epoch, true);
    assert!(!domain.tracks.contains_key("@surface/7/grow"));
    assert_eq!(domain.tracks["grow"].state, TrackState::Paused);
}
