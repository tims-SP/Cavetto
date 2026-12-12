use cavetto_gpui_host_renderer::HostStateTable;
use cavetto_motion::{ClockMode, TraceEventKind};
use cavetto_scene_mutation::{MotionGap, Scene};
use serde_json::{json, Value};

fn track(id: &str) -> Value {
    json!(["motion", 1, {
        "op":"submit_track",
        "track":{
            "track_id":id, "identity":{"scene_id":"main","element_id":"card"},
            "channel":"width", "driver":{"kind":"spring","preset":{"preset":"smooth"}},
            "from":{"kind":"scalar","value":10.0},"to":{"kind":"scalar","value":100.0}
        }
    }])
}

#[test]
fn lagging_mount_cancels_once_without_replaying_dependent_suffix() {
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "element", "row", ""]),
            json!(["attr", 1, "id", "card"]),
            track("old"),
        ])
        .unwrap();
    let mut lagging = HostStateTable::new();
    let mut current = HostStateTable::new();
    let padding = json!(["motion",null,{"op":"update_environment"}]);
    scene.apply_batch(&vec![padding.clone(); 999]).unwrap();
    let old_scene = scene.clone();
    for host in [&mut lagging, &mut current] {
        host.motion_domain
            .clock
            .set_mode(ClockMode::DeterministicTest);
        host.ingest_scene_motion_events(&scene);
        host.motion_domain.advance_ms(40.);
        assert_eq!(host.last_motion_seq, 1000);
        assert_eq!(host.motion_domain.active_count(), 1);
    }
    scene
        .apply_batch(&[
            json!(["motion",1,{"op":"control_track","track_id":"old","action":"finish"}]),
        ])
        .unwrap();
    scene
        .apply_batch(&[json!(["motion",null,{"op":"update_environment",
            "reduce_motion":{"enabled":true,"crossfade_max_ms":120}
        }])])
        .unwrap();
    scene.apply_batch(&vec![padding; 3094]).unwrap();
    current.ingest_scene_motion_events(&scene);
    scene.apply_batch(&[track("suffix")]).unwrap();
    current.ingest_scene_motion_events(&scene);
    assert_eq!(current.motion_gap_count, 0);
    assert_eq!(current.motion_domain.active_count(), 1);

    let now = lagging.motion_domain.clock.now_us;
    lagging.ingest_scene_motion_events(&scene);
    lagging.ingest_scene_motion_events(&old_scene);
    lagging.ingest_scene_motion_events(&scene);
    assert_eq!(lagging.motion_gap_count, 1);
    assert_eq!(lagging.reduce_motion_override, Some(true));
    assert_eq!(
        lagging.last_motion_gap,
        Some(MotionGap {
            cursor: 1000,
            first_available: 2050,
            latest: 4097
        })
    );
    assert_eq!(lagging.last_motion_seq, 4097);
    assert_eq!(lagging.motion_domain.clock.now_us, now);
    assert!(lagging.motion_domain.resolved_channels.is_empty());
    assert!(lagging.motion_domain.tracks.is_empty());
    assert_eq!(
        lagging
            .motion_domain
            .snapshot()
            .diagnostics
            .last()
            .unwrap()
            .code,
        "MOTION_SEQUENCE_GAP"
    );
    let trace = lagging.motion_domain.trace_events(None);
    assert_eq!(
        trace
            .iter()
            .filter(|e| e.kind == TraceEventKind::TrackCancelled)
            .count(),
        1
    );
    assert!(!trace
        .iter()
        .any(|e| e.kind == TraceEventKind::TrackCompleted));

    scene.apply_batch(&[track("fresh")]).unwrap();
    lagging.ingest_scene_motion_events(&scene);
    assert_eq!(lagging.motion_domain.active_count(), 1);
    assert!(lagging.motion_domain.tracks.contains_key("fresh"));
    assert_eq!(lagging.last_motion_seq, 4098);
}

#[test]
fn one_host_layout_retry_then_stable_fallback_when_participant_stays_missing() {
    let mut scene = Scene::default();
    scene
        .apply_batch(&[json!(["motion",null, {
            "op":"shared_transition","session_id":"case","shared_id":"thumb",
            "source_element_id":"a","target_element_id":"b"
        }])])
        .unwrap();
    let mut host = HostStateTable::new();
    host.ingest_scene_motion_events(&scene);
    assert!(host.step_live_motion_frame());
    assert!(!host.step_live_motion_frame());
    assert!(!host.step_live_motion_frame());
    assert!(host
        .motion_domain
        .presentation_snapshot()
        .proxies
        .is_empty());
}
