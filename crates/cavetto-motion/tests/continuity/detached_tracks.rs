use super::spatial_track;
use cavetto_motion::*;

fn track(id: &str, owner: &str) -> MotionTrackDescriptor {
    let mut desc = spatial_track(DriverKind::ExternalValue);
    desc.track_id = id.to_owned();
    desc.identity.element_id = owner.to_owned();
    desc
}

#[test]
fn cancelled_history_expires_without_cancelling_replacements_or_mounted_tracks() {
    let mut domain = MotionDomain::default();
    domain.submit_track(track("same", "victim")).unwrap();
    domain
        .control_track("same", TrackControlOp::Cancel)
        .unwrap();
    domain.evict_virtualized_element("victim", "detached");
    domain
        .control_track("same", TrackControlOp::Cancel)
        .unwrap();
    assert_eq!(domain.tracks["same"].state, TrackState::Cancelled);
    assert_eq!(
        domain
            .trace_events(None)
            .iter()
            .filter(|event| event.kind == TraceEventKind::TrackCancelled)
            .count(),
        1
    );
    domain.submit_track(track("same", "replacement")).unwrap();
    domain.submit_track(track("paused", "other")).unwrap();
    domain
        .control_track("paused", TrackControlOp::Pause)
        .unwrap();
    for i in 0..1024 {
        let owner = format!("card-{i}");
        domain
            .submit_track(track(&format!("width-{i}"), &owner))
            .unwrap();
        domain.evict_virtualized_element(&owner, "unmounted");
    }
    assert!(!domain.capability_reports.contains_key("victim.Left"));
    assert_eq!(domain.tracks["same"].state, TrackState::Running);
    assert_eq!(domain.tracks["paused"].state, TrackState::Paused);
    assert_eq!(domain.snapshot().tracks.len(), 202);
    assert_eq!(domain.graph_view().tracks.len(), 202);
    assert_eq!(domain.presentation_snapshot().capability_reports.len(), 404);
    assert_eq!(domain.resolved_channels.len(), 2);
    assert_eq!(domain.trace_stats().dropped_events, 0);
    assert!(matches!(
        domain.control_track("width-823", TrackControlOp::Cancel),
        Err(MotionError::UnknownTrack { .. })
    ));
    for i in 824..1024 {
        let key = format!("width-{i}");
        domain.control_track(&key, TrackControlOp::Cancel).unwrap();
        assert_eq!(domain.tracks[&key].state, TrackState::Cancelled);
    }
}

#[test]
fn completed_fills_and_invalid_topology_do_not_leave_orphaned_capabilities() {
    let mut domain = MotionDomain::default();
    for i in 0..256 {
        let owner = format!("card-{i}");
        let id = format!("width-{i}");
        domain.submit_track(track(&id, &owner)).unwrap();
        domain.control_track(&id, TrackControlOp::Finish).unwrap();
        domain.evict_virtualized_element(&owner, "unmounted");
        let mut malformed = track(&id, &owner);
        malformed.channel = MotionPropertyChannel::PathProgress;
        malformed.from = MotionValue::PathOps {
            segments: vec![PathSegment::MoveTo { x: 1., y: 2. }],
        };
        malformed.to = MotionValue::PathOps {
            segments: vec![PathSegment::Close],
        };
        assert!(domain.submit_track(malformed).is_err());
    }
    assert!(domain.capability_reports.is_empty());
    assert!(domain.identities.is_empty());
    assert!(domain.tracks.is_empty());
    assert!(domain.resolved_channels.is_empty());
    assert_eq!(domain.diagnostics.len(), 200);
    assert_eq!(
        domain.diagnostics.last().unwrap().code,
        "MOTION_PATH_TOPOLOGY_MISMATCH"
    );
    assert_eq!(domain.diagnostics.last().unwrap().element_id, "card-255");
}

#[test]
fn recent_refusals_do_not_hide_mounted_failures_and_reset_forgets_detached_slots() {
    let mut domain = MotionDomain::default();
    domain.capabilities.supports_path_morph = false;
    let reject = |domain: &mut MotionDomain, id: &str, owner: &str| {
        let mut rejected = track(id, owner);
        rejected.channel = MotionPropertyChannel::PathProgress;
        assert!(matches!(
            domain.submit_track(rejected),
            Err(MotionError::UnsupportedCapability { .. })
        ));
    };
    for _ in 0..8 {
        reject(&mut domain, "visible", "mounted");
    }
    for i in 0..256 {
        let owner = format!("card-{i}");
        reject(&mut domain, &format!("refused-{i}"), &owner);
        domain.evict_virtualized_element(&owner, "unmounted");
    }
    assert_eq!(domain.tracks.len(), 201);
    assert_eq!(domain.capability_reports.len(), 402);
    assert_eq!(domain.diagnostics.len(), 201);
    assert_eq!(domain.diagnostics[0].element_id, "mounted");
    assert_eq!(domain.diagnostics[1].element_id, "card-56");
    assert_eq!(domain.diagnostics.last().unwrap().element_id, "card-255");
    let snapshot = domain.snapshot();
    assert_eq!(snapshot.active_track_count, 0);
    assert!(snapshot
        .tracks
        .iter()
        .all(|track| track.state == TrackState::Unsupported));
    domain.reset_all();
    domain.submit_track(track("refused-56", "new")).unwrap();
    for i in 0..200 {
        let owner = format!("second-{i}");
        reject(&mut domain, &format!("error-{i}"), &owner);
        domain.evict_virtualized_element(&owner, "unmounted");
    }
    assert!(domain.tracks["refused-56"].state.is_active());
}
