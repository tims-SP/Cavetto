use cavetto_motion::*;

fn rect(element: &str, width: f32) -> LayoutSnapshot {
    LayoutSnapshot {
        element_id: element.into(),
        rect: RectValue {
            x: 8.0,
            y: 10.0,
            width,
            height: 48.0,
        },
        visible: true,
        opacity: 1.0,
        corner_radii: [0.; 4],
        z_index: 0,
        virtualized_index: None,
    }
}

fn transition(domain: &mut MotionDomain, from: &str, to: &str) {
    domain
        .start_shared_transition(
            "navigation",
            "photo",
            from,
            to,
            ProxyKind::LiveProxy,
            SpringPreset::Smooth,
        )
        .unwrap();
}

fn sample(domain: &MotionDomain) -> (f32, f32) {
    let session = &domain.sessions["navigation"];
    (
        session.proxy.as_ref().unwrap().bounds.width,
        session.velocity[2],
    )
}

fn spatial_track(driver: DriverKind) -> MotionTrackDescriptor {
    MotionTrackDescriptor {
        track_id: "x".into(),
        identity: MotionIdentity {
            scene_id: "main".into(),
            element_id: "card".into(),
            scope_id: None,
            shared_id: None,
        },
        channel: MotionPropertyChannel::Left,
        driver,
        from: MotionValue::Scalar { value: 0. },
        to: MotionValue::Scalar { value: 300. },
        initial_velocity: vec![],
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
fn size_only_progress_resize_then_reverse_preserve_position_and_velocity() {
    let mut domain = MotionDomain::default();
    domain.update_layout_snapshot(rect("thumb", 40.));
    domain.update_layout_snapshot(rect("detail", 250.));
    transition(&mut domain, "thumb", "detail");
    domain.advance_ms(68.);
    let (width, velocity) = sample(&domain);
    assert!(velocity > 0.);
    let progress = domain.sessions["navigation"].progress;
    assert!((0.01..0.99).contains(&progress));
    assert!((progress - (width - 40.) / 210.).abs() < 0.0001);
    domain.update_layout_snapshot(rect("detail", 310.));
    domain.advance_ms(0.);
    assert_eq!(sample(&domain), (width, velocity));
    domain.advance_ms(16.);
    let before = sample(&domain);
    transition(&mut domain, "detail", "thumb");
    domain.advance_ms(0.);
    assert_eq!(sample(&domain), before);
    // Compare against a finite difference of the actual proxy geometry.
    domain.advance_ms(0.01);
    let derivative = (sample(&domain).0 - before.0) / 0.00001;
    assert!(
        (before.1 - derivative).abs() < 4.0,
        "{derivative} != {}",
        before.1
    );
    domain.advance_ms(1500.);
    assert_eq!(sample(&domain).0, 40.);
    assert!(!domain.needs_frame());
    assert_eq!(
        domain
            .trace_events(None)
            .iter()
            .filter(|e| e.kind == TraceEventKind::SessionCompleted)
            .count(),
        1
    );
}

#[test]
fn late_participant_does_not_revive_an_expired_session() {
    let mut domain = MotionDomain::default();
    transition(&mut domain, "thumb", "detail");
    assert!(!domain.needs_frame());
    assert!(domain.step_frame(None).proxies.is_empty());
    domain.update_layout_snapshot(rect("detail", 120.));
    domain.step_frame(None);
    assert_eq!(domain.sessions["navigation"].status, SessionStatus::Evicted);
    domain.update_layout_snapshot(rect("thumb", 50.));
    assert!(domain.step_frame(None).proxies.is_empty());
    assert!(!domain.needs_frame());
    assert_eq!(
        domain
            .trace_events(None)
            .iter()
            .filter(|e| e.kind == TraceEventKind::SessionEvicted)
            .count(),
        1
    );
}

#[test]
fn missing_layout_can_arrive_in_prepaint_and_retire_on_source_reuse() {
    let mut domain = MotionDomain::default();
    transition(&mut domain, "thumb", "detail");
    domain.step_frame(None);
    domain.update_layout_snapshot(rect("detail", 120.));
    domain.update_layout_snapshot(rect("thumb", 50.));
    assert!(domain.needs_frame());
    assert_eq!(domain.step_frame(None).proxies.len(), 1);
    domain.evict_virtualized_element("thumb", "node removed from scene");
    assert!(!domain.needs_frame());
    assert!(domain.presentation_snapshot().proxies.is_empty());
    assert!(!domain.layout_snapshots.contains_key("thumb"));
}

#[test]
fn refusing_one_live_proxy_never_cancels_shared_participant_motion_or_revives_a_terminal() {
    let mut domain = MotionDomain::default();
    domain.update_layout_snapshot(rect("card", 40.));
    domain.update_layout_snapshot(rect("detail", 250.));
    transition(&mut domain, "card", "detail");
    domain
        .start_shared_transition(
            "other",
            "preview",
            "detail",
            "card",
            ProxyKind::LiveProxy,
            SpringPreset::Smooth,
        )
        .unwrap();
    domain
        .submit_track(spatial_track(DriverKind::Spring {
            preset: SpringPreset::Bouncy,
        }))
        .unwrap();
    domain.advance_ms(16.);
    assert!(!domain.reject_proxy("missing", "unknown"));
    assert!(domain.reject_proxy("navigation", "unsupported shared content"));
    let reason = domain.sessions["navigation"].clone();
    assert!(!domain.reject_proxy("navigation", "repeated refusal"));
    assert_eq!(reason.status, SessionStatus::Evicted);
    assert!(reason.proxy.is_none());
    assert_eq!(domain.diagnostics.len(), 1);
    assert_eq!(domain.diagnostics[0].code, "MOTION_PROXY_UNSUPPORTED");
    assert!(matches!(
        domain.capability_reports["photo"],
        CapabilityStatus::Unsupported { .. }
    ));
    assert_eq!(domain.presentation_snapshot().proxies.len(), 1);
    assert!(domain.tracks["x"].state.is_active());
    domain.update_layout_snapshot(rect("card", 35.));
    domain.advance_ms(3000.);
    assert_eq!(domain.sessions["navigation"], reason);
    assert_eq!(domain.sessions["other"].status, SessionStatus::Completed);
    assert!(!domain.reject_proxy("other", "late refusal"));
    assert_eq!(
        domain
            .trace_events(None)
            .iter()
            .filter(|e| e.kind == TraceEventKind::SessionEvicted)
            .count(),
        1
    );
}

#[test]
fn reduced_motion_finishes_spatial_tracks_and_shared_bounds_exactly_once() {
    let mut domain = MotionDomain::default();
    domain.update_layout_snapshot(rect("thumb", 40.));
    domain.update_layout_snapshot(rect("detail", 250.));
    transition(&mut domain, "thumb", "detail");
    domain
        .submit_track(spatial_track(DriverKind::Spring {
            preset: SpringPreset::Bouncy,
        }))
        .unwrap();
    domain.step_frame(None);
    domain.set_reduce_motion(ReduceMotionPolicy {
        enabled: true,
        crossfade_max_ms: 140,
    });
    domain.step_frame(None);
    assert_eq!(sample(&domain), (250., 0.));
    assert_eq!(
        domain.tracks["x"].current_value,
        MotionValue::Scalar { value: 300. }
    );
    assert!(!domain.needs_frame());
    for op in [TrackControlOp::Finish, TrackControlOp::Cancel] {
        domain.control_track("x", op).unwrap();
    }
    assert_eq!(domain.tracks["x"].state, TrackState::Completed);
    assert_eq!(
        domain
            .trace_events(None)
            .iter()
            .filter(|e| matches!(
                e.kind,
                TraceEventKind::TrackCompleted | TraceEventKind::TrackCancelled
            ))
            .count(),
        1
    );
}

#[test]
fn idle_tracks_are_retained_without_busy_frames_and_scroll_wakes() {
    let mut domain = MotionDomain::default();
    domain
        .submit_track(spatial_track(DriverKind::Spring {
            preset: SpringPreset::Smooth,
        }))
        .unwrap();
    assert!(domain.needs_frame());
    domain.control_track("x", TrackControlOp::Pause).unwrap();
    assert!(!domain.needs_frame());
    assert_eq!(domain.active_count(), 1);
    domain.control_track("x", TrackControlOp::Resume).unwrap();
    assert!(domain.needs_frame());
    for driver in [
        DriverKind::ExternalValue,
        DriverKind::GestureDriven {
            gesture_id: "drag".into(),
        },
    ] {
        domain.submit_track(spatial_track(driver)).unwrap();
        assert!(!domain.needs_frame());
    }
    domain.scroll_coordinator.register(ScrollState::new(
        "scroll",
        ScrollAxis::Vertical,
        [200., 200.],
        [200., 1200.],
    ));
    domain.scroll_coordinator.release("scroll", [0., -180.]);
    assert!(domain.needs_frame());
}

#[test]
fn track_reuse_cannot_mix_units_or_leak_filled_values_to_recycled_nodes() {
    let mut domain = MotionDomain::default();
    let mut track = spatial_track(DriverKind::Spring {
        preset: SpringPreset::Smooth,
    });
    domain.submit_track(track.clone()).unwrap();
    domain.advance_ms(100.);
    track.channel = MotionPropertyChannel::Opacity;
    track.to = MotionValue::Scalar { value: 1.0 };
    domain.submit_track(track).unwrap();
    assert_eq!(
        domain.tracks["x"].current_value,
        MotionValue::Scalar { value: 0. }
    );
    assert_eq!(domain.tracks["x"].current_velocity, vec![0.]);
    domain.control_track("x", TrackControlOp::Finish).unwrap();
    assert_eq!(domain.resolved_channels.len(), 1);
    domain.evict_virtualized_element("card", "node removed from scene");
    assert!(domain.resolved_channels.is_empty());
}
