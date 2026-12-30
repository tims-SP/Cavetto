use cavetto_motion::*;

#[path = "continuity/detached_tracks.rs"]
mod detached_tracks;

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

#[test]
fn recycling_many_heroes_releases_geometry_but_preserves_live_and_pending_sessions() {
    let mut domain = MotionDomain::default();
    domain.update_layout_snapshot(rect("thumb", 40.));
    domain.update_layout_snapshot(rect("detail", 320.));
    transition(&mut domain, "thumb", "detail");
    domain
        .start_shared_transition(
            "waiting",
            "arrival",
            "from",
            "to",
            ProxyKind::LiveProxy,
            SpringPreset::Smooth,
        )
        .unwrap();
    // Keep the clock fixed. FIFO expiry must not depend on distinct timestamps
    // or the lexicographic order of unpadded IDs.
    for n in 0..1024 {
        let source = format!("source-{n}");
        let target = format!("target-{n}");
        domain.update_layout_snapshot(rect(&source, 80.));
        domain.update_layout_snapshot(rect(&target, 200.));
        domain
            .start_shared_transition(
                format!("page-{n}"),
                format!("cover-{n}"),
                &source,
                &target,
                ProxyKind::LiveProxy,
                SpringPreset::Smooth,
            )
            .unwrap();
        domain.evict_virtualized_element(&target, "SharedElement unmounted");
        domain.evict_virtualized_element(&source, "SharedElement unmounted");
    }
    assert_eq!(domain.sessions.len(), 202);
    assert_eq!(domain.layout_snapshots.len(), 2);
    assert_eq!(domain.capability_reports.len(), 202);
    assert!(!domain.capability_reports.contains_key("cover-823"));
    assert!(!domain.reject_proxy("page-823", "late result"));
    for n in 824..1024 {
        let session = &domain.sessions[&format!("page-{n}")];
        assert_eq!(session.status, SessionStatus::Evicted);
        assert!(session.source_snapshot.is_none());
        assert!(session.target_snapshot.is_none());
        assert!(session.proxy.is_none());
    }
    assert_eq!(domain.sessions["navigation"].status, SessionStatus::Active);
    assert_eq!(
        domain.sessions["waiting"].status,
        SessionStatus::PendingCapture
    );
    assert_eq!(domain.presentation_snapshot().proxies.len(), 1);
    domain.update_layout_snapshot(rect("from", 12.));
    domain.update_layout_snapshot(rect("to", 24.));
    assert_eq!(domain.presentation_snapshot().proxies.len(), 2);
    assert_eq!(domain.trace_stats().dropped_events, 0);
    assert_eq!(domain.trace_events(None).len(), 2050);
}

#[test]
fn rejected_sessions_reuse_slots_without_hiding_current_refusal_or_track_capabilities() {
    let mut domain = MotionDomain::default();
    domain
        .submit_track(spatial_track(DriverKind::ExternalValue))
        .unwrap();
    let snapshot = |domain: &mut MotionDomain, id: &str, key: &str| {
        let result = domain.start_shared_transition(
            id,
            key,
            "thumb",
            "detail",
            ProxyKind::SnapshotProxy,
            SpringPreset::Smooth,
        );
        assert_eq!(result.unwrap_err(), MotionError::SnapshotProxyUnsupported);
    };
    for n in 0..512 {
        snapshot(&mut domain, "navigation", &format!("photo-{n}"));
    }
    assert_eq!(domain.sessions.len(), 1);
    assert_eq!(domain.capability_reports.len(), 3);
    assert_eq!(domain.diagnostics.len(), 200);
    assert!(domain
        .diagnostics
        .last()
        .unwrap()
        .message
        .contains("photo-511"));
    domain.update_layout_snapshot(rect("thumb", 40.));
    domain.update_layout_snapshot(rect("detail", 250.));
    transition(&mut domain, "thumb", "detail");
    snapshot(&mut domain, "same-track-id", "x");
    snapshot(&mut domain, "same-channel-id", "card.Left");
    for n in 0..200 {
        snapshot(&mut domain, &format!("m-{n}"), &format!("s-{n}"));
    }
    assert_eq!(domain.sessions["navigation"].status, SessionStatus::Active);
    assert!(domain.tracks["x"].state.is_active());
    for key in ["x", "card.Left"] {
        assert_eq!(
            domain.capability_reports[key],
            domain.tracks["x"].capability
        );
    }
    assert!(domain.reject_proxy("navigation", "editor cannot be copied"));
    assert!(!domain.reject_proxy("navigation", "late rejection"));
    assert_eq!(domain.sessions.len(), 200);
    assert_eq!(domain.diagnostics.len(), 200);
    assert_eq!(
        domain.sessions["navigation"].eviction_reason.as_deref(),
        Some("editor cannot be copied")
    );
    assert!(domain
        .diagnostics
        .last()
        .unwrap()
        .message
        .contains("editor cannot be copied"));
    assert!(domain.presentation_snapshot().proxies.is_empty());
}

#[test]
fn completion_and_capture_timeout_have_the_same_bound_and_reset_discards_old_order() {
    let mut domain = MotionDomain::default();
    for n in 0..240 {
        domain
            .start_shared_transition(
                format!("capture-{n}"),
                format!("absent-{n}"),
                "missing",
                "target",
                ProxyKind::LiveProxy,
                SpringPreset::Smooth,
            )
            .unwrap();
    }
    domain.step_frame(None);
    assert_eq!(domain.sessions.len(), 240);
    domain.step_frame(None);
    assert_eq!(domain.sessions.len(), 200);
    assert!(domain
        .sessions
        .values()
        .all(|s| s.status == SessionStatus::Evicted));
    domain.reset_all();
    domain.update_layout_snapshot(rect("thumb", 24.));
    domain.update_layout_snapshot(rect("detail", 84.));
    for n in 0..240 {
        domain
            .start_shared_transition(
                format!("capture-{n}"),
                format!("photo-{n}"),
                "thumb",
                "detail",
                ProxyKind::LiveProxy,
                SpringPreset::Smooth,
            )
            .unwrap();
    }
    domain.step_frame(Some(3000.));
    assert_eq!(domain.sessions.len(), 200);
    assert_eq!(domain.capability_reports.len(), 200);
    let view = domain.snapshot();
    assert!(view.sessions.iter().all(|s| s.status == "completed"
        && s.proxy_kind.as_deref() == Some("live_proxy")
        && s.proxy_bounds.unwrap().width == 84.));
    domain.retire_root();
    assert!(domain.sessions.is_empty());
    assert!(domain.capability_reports.is_empty());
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
fn deterministic_substeps_land_on_the_exact_clip_midpoint() {
    let mut domain = MotionDomain::default();
    domain.clock.set_mode(ClockMode::DeterministicTest);
    let clip = |x, y| {
        MotionValue::ClipRect(RectValue {
            x,
            y,
            width: 80.,
            height: 60.,
        })
    };
    let mut track = spatial_track(DriverKind::Tween {
        duration_ms: 200,
        easing: EasingCurve::Linear,
    });
    track.channel = MotionPropertyChannel::ClipRect;
    track.from = clip(20., 10.);
    track.to = clip(60., 50.);
    domain.submit_track(track).unwrap();

    let sample = domain.advance_ms(100.);
    assert_eq!((sample.timestamp_us, sample.frame_index), (100_000, 6));
    assert_eq!(sample.resolved_channels[0].value, clip(40., 30.));
}

#[test]
fn deterministic_substeps_keep_the_last_microsecond_without_an_extra_frame() {
    let mut domain = MotionDomain::default();
    domain.clock.reset(7, Some(ClockMode::DeterministicTest));
    for (ms, time, frame) in [(0.0004, 7, 0), (0.0005, 8, 1), (16.668, 16_676, 3)] {
        let sample = domain.advance_ms(ms);
        assert_eq!((sample.timestamp_us, sample.frame_index), (time, frame));
    }
    domain.clock.reset(u64::MAX - 1, None);
    let sample = domain.advance_ms(1.);
    assert_eq!((sample.timestamp_us, sample.frame_index), (u64::MAX, 1));
    assert_eq!(domain.clock.mode, ClockMode::DeterministicTest);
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

#[test]
fn evaluator_observes_the_latest_shared_request_even_on_equal_clocks_and_reused_ids() {
    let mut domain = MotionDomain::default();
    domain.update_layout_snapshot(rect("thumb", 24.));
    domain.update_layout_snapshot(rect("detail", 84.));
    let start = |domain: &mut MotionDomain, id: &str| {
        domain
            .start_shared_transition(
                id,
                "cover",
                "thumb",
                "detail",
                ProxyKind::LiveProxy,
                SpringPreset::Smooth,
            )
            .unwrap();
    };
    let matches = |domain: &MotionDomain, status: &str| {
        let spec = MotionSpec {
            spec_id: "latest".into(),
            assertions: vec![MotionAssertion::SharedTransition {
                shared_id: "cover".into(),
                expected_status: status.into(),
                expected_proxy_kind: None,
            }],
        };
        MotionEvaluator::evaluate(
            &spec,
            &domain.snapshot(),
            &domain.presentation_snapshot(),
            &domain.trace_events(None),
        )
        .passed
    };
    start(&mut domain, "first");
    domain.step_frame(Some(3000.));
    assert!(matches(&domain, "completed"));
    start(&mut domain, "next");
    assert!(matches(&domain, "active"));
    assert!(!matches(&domain, "completed"));
    assert!(domain.reject_proxy("next", "editor cannot be copied"));
    assert!(matches(&domain, "evicted"));
    assert!(!matches(&domain, "completed"));
    start(&mut domain, "old");
    start(&mut domain, "first");
    assert!(domain.reject_proxy("old", "old request rejected"));
    assert!(matches(&domain, "active"));
    assert_eq!(
        domain.capability_reports["cover"],
        CapabilityStatus::Supported
    );
    let snapshot = domain.snapshot();
    let ids: Vec<_> = snapshot
        .sessions
        .iter()
        .map(|s| s.session_id.as_str())
        .collect();
    assert_eq!(ids, ["first", "old", "next"]);
    assert_eq!(
        snapshot.sessions[1].eviction_reason.as_deref(),
        Some("old request rejected")
    );
    assert_eq!(domain.presentation_snapshot().proxies.len(), 1);
    assert!(domain.reject_proxy("first", "latest rejected"));
    assert!(
        matches!(&domain.capability_reports["cover"], CapabilityStatus::Unsupported{reason} if reason=="latest rejected")
    );
}

#[test]
fn reduced_motion_toggle_preserves_optical_feedback_and_never_replays_completion() {
    let mut domain = MotionDomain::default();
    let env = cavetto_platform_core::EnvironmentService::default();
    domain.update_layout_snapshot(rect("thumb", 40.));
    domain.update_layout_snapshot(rect("detail", 250.));
    transition(&mut domain, "thumb", "detail");
    let slide = spatial_track(DriverKind::Spring {
        preset: SpringPreset::Smooth,
    });
    domain.submit_track(slide.clone()).unwrap();
    let mut feedback = spatial_track(DriverKind::Tween {
        duration_ms: 90,
        easing: EasingCurve::Linear,
    });
    feedback.track_id = "feedback".into();
    feedback.channel = MotionPropertyChannel::Opacity;
    feedback.to = MotionValue::Scalar { value: 1. };
    domain.submit_track(feedback).unwrap();
    domain.advance_ms(25.);
    assert!(sample(&domain).1 > 0.);
    domain.sync_environment_service(&env, Some(true));
    domain.advance_ms(20.);
    assert_eq!(sample(&domain), (250., 0.));
    assert_eq!(domain.tracks["x"].state, TrackState::Completed);
    assert_eq!(
        domain.tracks["feedback"].current_value,
        MotionValue::Scalar { value: 0.5 }
    );
    domain.sync_environment_service(&env, Some(true));
    domain.sync_environment_service(&env, None);
    domain.advance_ms(100.);
    assert!(!domain.needs_frame());
    let events = domain.trace_events(None);
    assert_eq!(
        events
            .iter()
            .filter(|e| e.kind == TraceEventKind::SessionCompleted)
            .count(),
        1
    );
    for name in ["x", "feedback"] {
        assert_eq!(
            events
                .iter()
                .filter(|e| e.kind == TraceEventKind::TrackCompleted
                    && e.track_id.as_deref() == Some(name))
                .count(),
            1
        );
    }
    domain.submit_track(slide).unwrap();
    domain.advance_ms(25.);
    assert_eq!(domain.tracks["x"].state, TrackState::Running);
}
