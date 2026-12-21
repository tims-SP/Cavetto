//! Reduced motion from a real EnvironmentService snapshot and Scene updates.
#![cfg(not(target_family = "wasm"))]

use cavetto_motion::{MotionDomain, ReduceMotionPolicy};
use cavetto_platform_core::{EnvironmentService, ObservationFreshness, ObservationProvenance};
use cavetto_rune_host_renderer::harness::OffscreenSurface;
use cavetto_scene_mutation::{
    contract::HostEvent,
    ui_backend::{UiEventSink, UiHostState},
};
use parking_lot::{Condvar, Mutex};
use serde_json::json;
use std::sync::{mpsc::Sender, Arc};

fn publish(env: &EnvironmentService, enabled: Option<bool>) {
    let mut source = ObservationProvenance::never_observed("fixture", "locale");
    source.freshness = ObservationFreshness::Current;
    env.commit_snapshot(
        "locale.config",
        source,
        json!({
            "locale_tag":"en","color_scheme":"dark","reduced_motion":enabled
        }),
    );
}

#[test]
fn missing_locale_preference_does_not_swallow_an_override() {
    let mut domain = MotionDomain::default();
    let env = EnvironmentService::default();
    publish(&env, None);
    assert_eq!(domain.sync_environment_service(&env, Some(true)), 1);
    assert!(domain.snapshot().reduce_motion_enabled);
    domain.sync_environment_service(&env, None);
    assert!(!domain.snapshot().reduce_motion_enabled);
}

#[test]
fn lifting_an_override_uses_the_latest_preference_without_a_new_revision() {
    let mut domain = MotionDomain::default();
    let env = EnvironmentService::default();
    publish(&env, Some(false));
    domain.sync_environment_service(&env, Some(false));
    publish(&env, Some(true));
    domain.sync_environment_service(&env, Some(false));
    assert!(!domain.reduce_motion.enabled);
    assert_eq!(domain.sync_environment_service(&env, None), 2);
    assert!(domain.reduce_motion.enabled);
}

#[derive(Default)]
struct Clicks(Mutex<Vec<u64>>);
impl UiEventSink for Clicks {
    fn dispatch_events(
        &self,
        _: u64,
        events: Vec<HostEvent>,
        _: Option<Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        self.0.lock().extend(
            events
                .into_iter()
                .filter(|e| e.event_type == "click")
                .map(|e| e.target_node_id),
        );
        Ok(())
    }
}

#[test]
fn scene_clear_restores_host_policy_and_keeps_the_focused_button() {
    let mut host = UiHostState {
        generation: 1,
        ..Default::default()
    };
    host.scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "button", ""]),
            json!(["attr", 2, "width", 72]),
            json!(["attr", 2, "height", 40]),
            json!(["attr", 2, "label", "Preview"]),
            json!(["event", 2, "click", true]),
            json!(["insert", 1, 2, null]),
        ])
        .unwrap();
    let shared = Arc::new((Mutex::new(host), Condvar::new()));
    let sink = Arc::new(Clicks::default());
    let mut surface = OffscreenSurface::new(shared.clone(), sink.clone(), (240., 100.));
    let motion = surface.motion();
    let baseline = ReduceMotionPolicy {
        enabled: false,
        crossfade_max_ms: 96,
    };
    motion.lock().set_reduce_motion(baseline);
    surface.focus(Some(2));
    let update = |policy: Option<ReduceMotionPolicy>| json!(["motion", null, {"op": "update_environment", "reduce_motion": policy}]);
    let reduced = ReduceMotionPolicy {
        enabled: true,
        crossfade_max_ms: 100,
    };
    shared
        .0
        .lock()
        .scene
        .apply_batch(&[update(Some(reduced))])
        .unwrap();
    surface.refresh();
    assert_eq!(motion.lock().reduce_motion, reduced);
    surface.enter();
    shared.0.lock().scene.apply_batch(&[update(None)]).unwrap();
    surface.refresh();
    assert_eq!(motion.lock().reduce_motion, baseline);
    assert!(shared.0.lock().scene.motion_policy().is_none());
    assert!(surface.focused(2));
    surface.click(24., 20.);
    assert_eq!(*sink.0.lock(), [2, 2]);

    // A slow consumer can miss the clear when the Scene truncates its journal.
    shared
        .0
        .lock()
        .scene
        .apply_batch(&[update(Some(reduced))])
        .unwrap();
    surface.refresh();
    let latest = ReduceMotionPolicy {
        enabled: false,
        crossfade_max_ms: 120,
    };
    motion.lock().set_reduce_motion(latest);
    assert_eq!(motion.lock().reduce_motion, reduced);
    {
        let mut host = shared.0.lock();
        let cursor = host.scene.motion_seq();
        host.scene.apply_batch(&vec![update(None); 4097]).unwrap();
        assert!(host.scene.motion_events_since(cursor).is_err());
    }
    surface.refresh();
    assert_eq!(motion.lock().reduce_motion, latest);
    assert_eq!(*sink.0.lock(), [2, 2]);
}

#[test]
fn rune_system_preference_reaches_the_mounted_motion_domain_without_scene_updates() {
    use cavetto_motion::{TraceEventKind, TrackState};
    use cavetto_rune_host_renderer::{view, RuneView};

    let mut host = UiHostState {
        generation: 1,
        ..Default::default()
    };
    let resize = |from: u32, to: u32| {
        json!(["motion", 2, {"op": "submit_track", "track": {
            "track_id": "resize",
            "identity": {"scene_id": "local", "element_id": "preview"},
            "channel": "width",
            "driver": {"kind": "tween", "duration_ms": 8000},
            "from": {"kind": "scalar", "value": from},
            "to": {"kind": "scalar", "value": to}
        }}])
    };
    host.scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "button", ""]),
            json!(["attr", 2, "id", "preview"]),
            json!(["attr", 2, "label", "Preview"]),
            json!(["attr", 2, "width", 72]),
            json!(["attr", 2, "height", 40]),
            json!(["insert", 1, 2, null]),
            resize(72, 180),
        ])
        .unwrap();
    let shared = Arc::new((Mutex::new(host), Condvar::new()));
    let state = RuneView::new(shared.clone(), Arc::new(Clicks::default()));
    let motion = state.motion();
    let mut runtime = rune::Runtime::new(state, view, (240., 100.), rune::Env::new(false, 1.));
    runtime.frame(0.);
    let cursor = runtime.state.motion_progress();
    assert!(motion.lock().needs_frame());
    runtime.set_system_reduced_motion(true);
    runtime.frame(0.);
    assert!(motion.lock().reduce_motion.enabled);
    runtime.update(|state, tx| {
        state.poll(tx);
    });
    runtime.frame(0.);
    assert_eq!(motion.lock().tracks["resize"].state, TrackState::Completed);
    assert_eq!(runtime.state.motion_progress(), cursor);
    runtime.set_system_reduced_motion(false);
    runtime.frame(0.);
    assert!(!motion.lock().reduce_motion.enabled);
    assert_eq!(
        motion
            .lock()
            .trace_events(None)
            .iter()
            .filter(|event| event.kind == TraceEventKind::TrackCompleted)
            .count(),
        1
    );
    shared
        .0
        .lock()
        .scene
        .apply_batch(&[resize(180, 72)])
        .unwrap();
    runtime.update(|state, tx| {
        state.poll(tx);
    });
    runtime.frame(0.);
    assert_eq!(motion.lock().tracks["resize"].state, TrackState::Running);

    // The Scene may temporarily override the OS, even while it is changing.
    let policy = |enabled, crossfade_max_ms| ReduceMotionPolicy {
        enabled,
        crossfade_max_ms,
    };
    motion.lock().set_reduce_motion(policy(false, 96));
    motion
        .lock()
        .set_scene_reduce_motion(Some(policy(false, 120)));
    runtime.set_system_reduced_motion(true);
    runtime.frame(0.);
    assert_eq!(motion.lock().reduce_motion, policy(false, 120));
    motion.lock().set_scene_reduce_motion(None);
    assert_eq!(motion.lock().reduce_motion, policy(true, 96));
}
