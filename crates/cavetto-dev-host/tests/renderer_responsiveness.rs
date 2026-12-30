//! Two independent provider roots in one host surface. Virtual motion time is
//! intentionally separate from elapsed Host time and display timing.
#![cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]

use cavetto_core::{Core, Subject};
use cavetto_motion::*;
use cavetto_rune_host_renderer::harness::OffscreenSurface;
use cavetto_scene_mutation::contract::HostEvent;
use cavetto_scene_mutation::ui_backend::{publish_ui_host_state, UiEventSink, UiHostState};
use cavetto_scene_mutation::Scene;
use parking_lot::{Condvar, Mutex};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::{mpsc::Sender, Arc};
use std::time::Instant;

fn spring(velocity: f32, to: f32) -> MotionTrackDescriptor {
    MotionTrackDescriptor {
        track_id: "action".into(),
        identity: MotionIdentity {
            scene_id: "local".into(),
            element_id: "card".into(),
            scope_id: None,
            shared_id: None,
        },
        channel: MotionPropertyChannel::Left,
        driver: DriverKind::Spring {
            preset: SpringPreset::Snappy,
        },
        from: MotionValue::Scalar { value: 0. },
        to: MotionValue::Scalar { value: to },
        initial_velocity: vec![velocity],
        interruption: InterruptionPolicy::RetargetPreserveVelocity,
        composition: CompositionRule::Replace,
        priority: 0,
        delay_ms: 0,
        repeat_count: None,
        auto_reverse: false,
        reduce_motion_fallback: None,
        declared_fallback: None,
        group_id: None,
        source: None,
    }
}

#[test]
fn release_velocity_and_retarget_follow_elapsed_time_across_cadences() {
    fn sample(steps: &[f64], velocity: f32) -> f32 {
        let mut motion = MotionDomain::default();
        motion.clock.set_mode(ClockMode::DeterministicTest);
        motion.submit_track(spring(velocity, 110.)).unwrap();
        for dt in steps {
            motion.advance_ms(*dt);
        }
        let MotionValue::Scalar { value } = motion.tracks["action"].current_value else {
            panic!()
        };
        for target in [40., 120., 30., 90.] {
            let before = motion.tracks["action"].clone();
            motion.submit_track(spring(0., target)).unwrap();
            let after = &motion.tracks["action"];
            assert_eq!(before.current_velocity, after.current_velocity);
            assert_eq!(before.current_value, after.current_value);
            motion.advance_ms(24.);
        }
        motion.advance_ms(2000.);
        assert!(!motion.needs_frame());
        value
    }
    let regular = sample(&[16.; 6], 0.);
    let high = sample(&[8.; 12], 0.);
    let mixed = sample(&[16., 16., 8., 8., 16., 16., 8., 8.], 0.);
    assert_eq!((regular, regular), (high, mixed));
    assert!(sample(&[16.; 6], 300.) > regular);
    assert!(sample(&[16.; 6], -300.) < regular);
}

fn scene() -> Scene {
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "panel", ""]),
            json!(["attr", 2, "width", 120]),
            json!(["attr", 2, "height", 80]),
            json!(["attr", 2, "overflow", "hidden"]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "element", "button", ""]),
            json!(["attr", 3, "position", "absolute"]),
            json!(["attr", 3, "id", "card"]),
            json!(["attr", 3, "label", "Article"]),
            json!(["attr", 3, "sharedId", "article"]),
            json!(["attr", 3, "background", "#347099"]),
            json!(["attr", 3, "top", 10]),
            json!(["attr", 3, "width", 60]),
            json!(["attr", 3, "height", 40]),
            json!(["event", 3, "click", true]),
            json!(["insert", 2, 3, null]),
        ])
        .unwrap();
    scene
}

fn shell() -> Scene {
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "row", ""]),
            json!(["attr", 2, "width", 480]),
            json!(["attr", 2, "height", 120]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "element", "panel", ""]),
            json!(["attr", 3, "id", "left"]),
            json!(["attr", 3, "width", 240]),
            json!(["attr", 3, "height", 120]),
            json!(["insert", 2, 3, null]),
            json!(["create", 4, "element", "panel", ""]),
            json!(["attr", 4, "id", "right"]),
            json!(["attr", 4, "width", 240]),
            json!(["attr", 4, "height", 120]),
            json!(["insert", 2, 4, null]),
        ])
        .unwrap();
    scene
}

#[derive(Default)]
struct Events(Mutex<Vec<HostEvent>>);

impl UiEventSink for Events {
    fn dispatch_events(
        &self,
        _: u64,
        events: Vec<HostEvent>,
        _: Option<Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        self.0.lock().extend(events);
        Ok(())
    }
}

fn activate_fixture(core: &mut Core, id: &str) -> Subject {
    let artifact = id.as_bytes();
    let digest = format!("{:x}", Sha256::digest(artifact));
    core.install(id, "fixture-publisher", 1, 1, artifact, &digest)
        .unwrap();
    core.activate(id, |release| {
        if release.publisher != "fixture-publisher" || release.artifact != artifact {
            return Err("unexpected fixture release".into());
        }
        Ok(())
    })
    .unwrap()
}

#[test]
fn simultaneous_roots_share_only_declared_geometry_and_route_moving_hits() {
    let temp = std::env::temp_dir().join(format!("cavetto-pair-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temp).unwrap();
    let mut core = Core::open(&temp.join("private")).unwrap();
    let providers = ["provider-a", "provider-b"].map(|id| activate_fixture(&mut core, id));
    let owner = activate_fixture(&mut core, "shell");
    let host = core.presentation();
    host.switch_skin(&owner, Default::default(), |_| Ok(()))
        .unwrap();
    let home = host.mount_home(&owner, shell()).unwrap();
    let [left, right] = providers
        .clone()
        .map(|app| host.mount(&app, scene(), true).unwrap());
    let bindings = [("left", left, 1), ("right", right, 2)];
    let composed = host.compose(home, &bindings, 1).unwrap();
    let shared = Arc::new((
        Mutex::new(UiHostState {
            scene: composed.clone(),
            generation: 1,
            ..UiHostState::default()
        }),
        Condvar::new(),
    ));
    let events = Arc::new(Events::default());
    let mut surface = OffscreenSurface::new(shared.clone(), events.clone(), (480., 120.));
    let motion = surface.motion();
    let ids = [1u64, 2].map(|ns| (ns << 32) | 3);
    let endpoints = ids.map(|id| composed.motion_element_id(id, composed.node(id).unwrap()));
    assert_ne!(endpoints[0], endpoints[1]);

    motion.lock().clock.set_mode(ClockMode::DeterministicTest);
    // Submit exactly the same provider-local track through each authenticated
    // mount. Only composition may allocate its surface namespace.
    let submit = |target| json!(["motion", 3, {"op":"submit_track", "track":spring(0., target)}]);
    for (index, &(_, mount, _)) in bindings.iter().enumerate() {
        host.commit(&providers[index], mount, &[submit(120.)])
            .unwrap();
    }
    let composed = host.compose(home, &bindings, 2).unwrap();
    publish_ui_host_state(&shared, &composed, 1, |_| {});
    surface.refresh();
    assert_eq!(motion.lock().tracks.len(), 2);
    let initial = surface.rgba().unwrap();
    let first_geometry = ids.map(|id| surface.rect(id));
    let start = Instant::now();
    for _ in 0..6 {
        motion.lock().advance_ms(16.);
        surface.refresh();
    }
    println!("IR18 six paired offscreen layouts {:?}", start.elapsed());
    let moved_geometry = ids.map(|id| surface.rect(id));
    let moved = surface.rgba().unwrap();
    assert!(
        moved != initial,
        "expected moving cards, layout {first_geometry:?} -> {moved_geometry:?}, sampled {:?}",
        motion.lock().resolved_channels
    );
    let mut overlay = MotionDomain::default();
    for (index, &(_, mount, ns)) in bindings.iter().enumerate() {
        let source = host.scene(mount).unwrap();
        let other = host.scene(bindings[1 - index].1).unwrap();
        assert!(surface.shared_layout(source, ns, 3, "private").is_none());
        assert!(surface.shared_layout(other, ns, 3, "article").is_none());
        let card = surface.shared_layout(source, ns, 3, "article").unwrap();
        assert_eq!(card.element_id, endpoints[index]);
        let x = card.rect.x;
        let y = card.rect.y + 10.;
        let [left, _, width, _] = surface.rect(ids[index] - 1).unwrap();
        let clip = left + width;
        assert!(
            x < clip && x + card.rect.width > clip,
            "expected a partially clipped card at {x}..{clip}"
        );
        overlay.update_layout_snapshot(card);
        surface.click(clip + 2., y);
        assert_eq!(events.0.lock().len(), index, "a click escaped the clip");
        surface.click(x + 2., y);
        assert_eq!(events.0.lock().len(), index + 1);
        let event = events.0.lock()[index].clone();
        assert_eq!(event.target_node_id, ids[index]);
        assert_eq!(event.event_type, "click");
        let (app, routed, local) = host
            .route_slot(
                home,
                &bindings,
                event.target_node_id,
                event.scene_revision,
                composed.revision(),
                &event.event_type,
            )
            .unwrap();
        assert_eq!(app, &providers[index]);
        assert_eq!((routed, local), (mount, 3));
        host.focus(mount, local).unwrap();
        assert_eq!(host.focused(), Some((mount, 3)));
        assert!(surface.focused(ids[index]));
    }

    overlay
        .start_shared_transition(
            "nav",
            "article",
            &endpoints[0],
            &endpoints[1],
            ProxyKind::LiveProxy,
            SpringPreset::Smooth,
        )
        .unwrap();
    overlay.advance_ms(40.);
    assert_eq!(overlay.presentation_snapshot().proxies.len(), 1);
    let before = overlay.presentation_snapshot().proxies[0].bounds;
    overlay
        .start_shared_transition(
            "nav",
            "article",
            &endpoints[1],
            &endpoints[0],
            ProxyKind::LiveProxy,
            SpringPreset::Smooth,
        )
        .unwrap();
    overlay.advance_ms(0.);
    assert_eq!(overlay.presentation_snapshot().proxies[0].bounds, before);
    assert!(host.unmount(right));
    overlay.evict_virtualized_element(&endpoints[1], "target unmounted");
    assert!(overlay.presentation_snapshot().proxies.is_empty());
    assert!(host.scene(right).is_err());
    assert_eq!(host.focused(), Some((left, 3)));
    let remaining = host.compose(home, &bindings[..1], 3).unwrap();
    publish_ui_host_state(&shared, &remaining, 1, |_| {});
    surface.refresh();
    assert!(surface.rect(ids[1]).is_none());
    assert!(host
        .route_slot(home, &bindings[..1], ids[1], 3, 3, "click")
        .is_err());
    assert!(host
        .route_slot(home, &bindings[..1], ids[0], 2, 3, "click")
        .is_err());
    assert!(motion
        .lock()
        .tracks
        .values()
        .all(|t| t.descriptor.identity.element_id != endpoints[1]));

    // The trusted shell restores focus without activating the item.
    surface.focus(Some(ids[0]));
    assert!(surface.focused(ids[0]));
    motion.lock().set_reduce_motion(ReduceMotionPolicy {
        enabled: true,
        ..Default::default()
    });
    host.commit(&providers[0], left, &[submit(10.)]).unwrap();
    let reduced = host.compose(home, &bindings[..1], 4).unwrap();
    publish_ui_host_state(&shared, &reduced, 1, |_| {});
    surface.refresh();
    motion.lock().advance_ms(0.);
    surface.refresh();
    {
        let state = motion.lock();
        assert!(state.reduce_motion.enabled);
        assert!(!state.needs_frame());
        assert_eq!(
            state.tracks["@surface/1/action"].current_value,
            MotionValue::Scalar { value: 10. }
        );
    }
    assert!(surface.focused(ids[0]));
    let focused = surface.rect(ids[0]).unwrap();
    surface.focus(None);
    assert!(!surface.focused(ids[0]));
    let blurred = surface.rect(ids[0]).unwrap();
    assert_eq!(blurred[0], 10.);
    assert_eq!(focused, blurred);
    surface.focus(Some(ids[0]));
    assert_eq!(events.0.lock().len(), 2);
    surface.enter();
    let route = events
        .0
        .lock()
        .iter()
        .map(|event| event.target_node_id)
        .collect::<Vec<_>>();
    assert_eq!(route, [ids[0], ids[1], ids[0]]);
    assert_eq!(shared.0.lock().frame_seq, 0);
    drop(core);
    std::fs::remove_dir_all(&temp).unwrap();
}
