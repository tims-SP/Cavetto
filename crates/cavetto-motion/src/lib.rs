//! Spec: docs/specs/motion.md (CON-MOTION-ENGINE, CON-MOTION-CLOCK, CTR-MOTION-ARCH, CTR-DS-MOTION-P3)
//! Cavetto Motion Architecture core engine (`M1`):
//! Platform-independent deterministic runtime compiled identically on native and Web hosts.

pub mod clock;
pub mod domain;
pub mod error;
pub mod graph;
pub mod inspector;
pub mod mixer;
pub mod solver;
pub mod tokens;
pub mod value;

pub use clock::{ClockMode, MotionClock};
pub use domain::{
    InteractionOwnership, LayoutSnapshot, LayoutTransitionMode, MotionDomain, PointerArbitrator,
    PresentationProxy, ProxyKind, RuntimeTrack, ScrollAxis, ScrollCoordinator, ScrollPhase,
    ScrollState, SessionStatus, TrackControlOp, TransitionSession,
};
pub use error::MotionError;
pub use graph::{
    CompositionKind, CompositionNode, CompositionRule, DriverKind, InterruptionPolicy,
    MotionDescriptor, MotionIdentity, MotionModel, MotionTrackDescriptor, SourceLocation,
    StateMachineSpec, StateTransitionRule, TrackState,
};
pub use inspector::{
    AssertionResult, BoundedTraceBuffer, MotionAssertion, MotionEvaluationReport, MotionEvaluator,
    MotionGraphView, MotionSnapshot, MotionSpec, MotionTraceEvent, PresentationProxyView,
    PresentationSnapshot, ResolvedChannelView, ScrollStateView, SharedSessionView, TraceEventKind,
    TraceOverflowStats, TrackSnapshotView,
};
pub use mixer::{ChannelSlotSubmission, DiagnosticSeverity, MixedChannelOutput, MotionDiagnostic, PropertyMixer};
pub use solver::{
    rubber_band, sample_easing, sample_keyframes, step_analytical_spring, step_inertial_decay,
    step_vector_spring, KeyframeStop, SpringStepResult,
};
pub use tokens::{
    spring_from_duration_bounce, DurationScale, EasingCurve, InertialDecayConfig, PhysicalSpring,
    ReduceMotionPolicy, RubberBandConfig, SpringPreset,
};
pub use value::{
    interpolate_path_ops, validate_path_topology, BoxShadowValue, CapabilityStatus, ChannelStage,
    LinearGradientStop, LinearGradientValue, MotionPropertyChannel, MotionValue, PathSegment,
    RectValue, RendererCapabilities, RgbaValue, Transform2DValue, Transform3DValue,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn id(el: &str) -> MotionIdentity {
        MotionIdentity {
            scene_id: "test-scene".into(),
            element_id: el.into(),
            scope_id: None,
            shared_id: None,
        }
    }

    #[test]
    fn apple_spring_presets_map_to_valid_physics() {
        let smooth = SpringPreset::Smooth.to_physical();
        let snappy = SpringPreset::Snappy.to_physical();
        let bouncy = SpringPreset::Bouncy.to_physical();

        // Smooth (bounce = 0.0) should have zeta ~= 1.0 (critically damped)
        let zeta_smooth = smooth.damping / (2.0 * (smooth.mass * smooth.stiffness).sqrt());
        assert!((zeta_smooth - 1.0).abs() < 1e-3);

        // Snappy (bounce = 0.15) -> zeta = 0.85
        let zeta_snappy = snappy.damping / (2.0 * (snappy.mass * snappy.stiffness).sqrt());
        assert!((zeta_snappy - 0.85).abs() < 1e-3);

        // Bouncy (bounce = 0.30) -> zeta = 0.70
        let zeta_bouncy = bouncy.damping / (2.0 * (bouncy.mass * bouncy.stiffness).sqrt());
        assert!((zeta_bouncy - 0.70).abs() < 1e-3);
    }

    #[test]
    fn h10_velocity_preserving_retarget_and_continuity_assertion() {
        let mut domain = MotionDomain::default();
        domain.clock.set_mode(ClockMode::DeterministicTest);

        domain
            .submit_track(MotionTrackDescriptor {
                track_id: "card-x".into(),
                identity: id("card"),
                channel: MotionPropertyChannel::Left,
                driver: DriverKind::Spring {
                    preset: SpringPreset::Snappy,
                },
                from: MotionValue::Scalar { value: 0.0 },
                to: MotionValue::Scalar { value: 300.0 },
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
            })
            .unwrap();

        // Step 100ms forward so the card has strong positive velocity toward 300
        domain.advance_ms(100.0);
        let mid_snap = domain.snapshot();
        let mid_track = mid_snap.tracks.iter().find(|t| t.track_id == "card-x").unwrap();
        let vel_before = mid_track.velocity[0];
        let pos_before = match mid_track.current_value {
            MotionValue::Scalar { value } => value,
            _ => unreachable!(),
        };
        assert!(vel_before > 100.0, "expected positive velocity, got {vel_before}");
        assert!(pos_before > 50.0 && pos_before < 300.0);

        // Mid-flight retarget back to 0 preserving C0 position & C1 velocity!
        domain
            .submit_track(MotionTrackDescriptor {
                track_id: "card-x".into(),
                identity: id("card"),
                channel: MotionPropertyChannel::Left,
                driver: DriverKind::Spring {
                    preset: SpringPreset::Snappy,
                },
                from: MotionValue::Scalar { value: 0.0 }, // ignored on retarget
                to: MotionValue::Scalar { value: 0.0 },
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
            })
            .unwrap();

        // Step one frame (16.67ms): inertia carries position slightly forward before spring pulls back!
        domain.step_frame(None);
        let after_one_frame = domain.snapshot();
        let t_after = after_one_frame
            .tracks
            .iter()
            .find(|t| t.track_id == "card-x")
            .unwrap();
        let pos_after = match t_after.current_value {
            MotionValue::Scalar { value } => value,
            _ => unreachable!(),
        };
        assert!(
            (pos_after - pos_before).abs() < 40.0,
            "unexpected jump across retarget: {pos_before} -> {pos_after}"
        );

        // Advance to settle back to 0
        domain.advance_ms(1200.0);
        let settled_snap = domain.snapshot();
        let pres = domain.presentation_snapshot();
        let trace = domain.trace_events(None);

        let spec = MotionSpec {
            spec_id: "h10-continuity".into(),
            assertions: vec![
                MotionAssertion::TrackLifecycle {
                    track_id: "card-x".into(),
                    expected_state: TrackState::Completed,
                },
                MotionAssertion::Continuity {
                    element_id: "card".into(),
                    channel: MotionPropertyChannel::Left,
                    max_position_jump: 35.0,
                    require_nonzero_velocity_at_interrupt: true,
                    require_monotonic_velocity_sign: false,
                },
                MotionAssertion::Conflict {
                    element_id: Some("card".into()),
                    expect_conflict: false,
                },
            ],
        };

        let report = MotionEvaluator::evaluate(&spec, &settled_snap, &pres, &trace);
        assert!(report.passed, "report failed: {report:?}");
    }

    #[test]
    fn h11_mixer_resolves_top_priority_conflict_and_composes_deltas() {
        use CompositionRule::{Additive, Multiply, Replace};

        let channel = MotionPropertyChannel::Left;
        let slot = |track_id: &str, priority, submission_order, composition, value, velocity| {
            ChannelSlotSubmission {
                track_id: track_id.into(),
                element_id: "card".into(),
                channel,
                priority,
                submission_order,
                composition,
                value: MotionValue::Scalar { value },
                velocity: vec![velocity],
            }
        };
        let submissions = [
            slot("winner", 2, 30, Replace, 10.0, 7.0),
            slot("scale", 2, 50, Multiply, 2.0, 5.0),
            slot("low", 1, 60, Replace, 100.0, 9.0),
            slot("alpha", 2, 20, Replace, 20.0, 3.0),
            slot("nudge", 2, 40, Additive, 3.0, 4.0),
            slot("zeta", 2, 10, Replace, 30.0, 1.0),
        ];
        let (resolved, diagnostics) = PropertyMixer::resolve(&submissions, 1234);

        assert_eq!(diagnostics.len(), 1);
        let conflict = &diagnostics[0];
        assert_eq!(conflict.code, "MOTION_PROPERTY_CONFLICT");
        assert_eq!(conflict.severity, DiagnosticSeverity::Warning);
        assert_eq!(conflict.element_id, "card");
        assert_eq!(conflict.channel, Some(channel));
        assert_eq!(conflict.timestamp_us, 1234);
        assert_eq!(conflict.track_ids, ["zeta", "alpha", "winner"]);

        assert_eq!(resolved.len(), 1);
        let output = &resolved[&("card".into(), channel)];
        assert_eq!(output.winning_track_id, "winner");
        assert_eq!(output.value, MotionValue::Scalar { value: 26.0 });
        assert_eq!(output.velocity, [7.0]);
        assert_eq!(output.contributor_track_ids, ["winner", "nudge", "scale"]);
    }

    #[test]
    fn h11_property_conflict_detection_vs_additive_composition() {
        let mut domain = MotionDomain::default();
        domain.clock.set_mode(ClockMode::DeterministicTest);

        for tid in ["t1", "t2"] {
            domain
                .submit_track(MotionTrackDescriptor {
                    track_id: tid.into(),
                    identity: id("badge"),
                    channel: MotionPropertyChannel::Opacity,
                    driver: DriverKind::Tween {
                        duration_ms: 200,
                        easing: EasingCurve::EaseOut,
                    },
                    from: MotionValue::Scalar { value: 0.0 },
                    to: MotionValue::Scalar { value: 1.0 },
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
                })
                .unwrap();
        }
        domain.advance_ms(50.0);
        let snap = domain.snapshot();
        assert!(
            snap.diagnostics
                .iter()
                .any(|d| d.code == "MOTION_PROPERTY_CONFLICT"),
            "expected property conflict diagnostic"
        );

        // Additive second track merges cleanly without conflict
        let mut clean_domain = MotionDomain::default();
        clean_domain
            .submit_track(MotionTrackDescriptor {
                track_id: "base".into(),
                identity: id("box"),
                channel: MotionPropertyChannel::Left,
                driver: DriverKind::Tween {
                    duration_ms: 200,
                    easing: EasingCurve::Linear,
                },
                from: MotionValue::Scalar { value: 0.0 },
                to: MotionValue::Scalar { value: 100.0 },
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
            })
            .unwrap();
        clean_domain
            .submit_track(MotionTrackDescriptor {
                track_id: "nudge".into(),
                identity: id("box"),
                channel: MotionPropertyChannel::Left,
                driver: DriverKind::Tween {
                    duration_ms: 200,
                    easing: EasingCurve::Linear,
                },
                from: MotionValue::Scalar { value: 0.0 },
                to: MotionValue::Scalar { value: 20.0 },
                initial_velocity: vec![],
                interruption: InterruptionPolicy::RetargetPreserveVelocity,
                composition: CompositionRule::Additive,
                priority: 0,
                delay_ms: 0,
                repeat_count: None,
                auto_reverse: false,
                reduce_motion_fallback: None,
                declared_fallback: None,
                group_id: None,
                source: None,
            })
            .unwrap();

        clean_domain.advance_ms(200.0);
        let resolved = clean_domain
            .resolved_channels
            .get(&("box".into(), MotionPropertyChannel::Left))
            .unwrap();
        assert_eq!(resolved.value, MotionValue::Scalar { value: 120.0 });
        assert!(clean_domain.diagnostics.is_empty());
    }

    #[test]
    fn h12_path_topology_validation_and_morph() {
        let mut domain = MotionDomain::default();
        let ok_res = domain.submit_track(MotionTrackDescriptor {
            track_id: "morph-ok".into(),
            identity: id("icon"),
            channel: MotionPropertyChannel::PathProgress,
            driver: DriverKind::Tween {
                duration_ms: 180,
                easing: EasingCurve::Standard,
            },
            from: MotionValue::PathOps {
                segments: vec![
                    PathSegment::MoveTo { x: 0.0, y: 0.0 },
                    PathSegment::LineTo { x: 10.0, y: 0.0 },
                    PathSegment::Close,
                ],
            },
            to: MotionValue::PathOps {
                segments: vec![
                    PathSegment::MoveTo { x: 2.0, y: 2.0 },
                    PathSegment::LineTo { x: 18.0, y: 8.0 },
                    PathSegment::Close,
                ],
            },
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
        });
        assert!(ok_res.is_ok());

        let bad_res = domain.submit_track(MotionTrackDescriptor {
            track_id: "morph-bad".into(),
            identity: id("icon"),
            channel: MotionPropertyChannel::PathProgress,
            driver: DriverKind::Tween {
                duration_ms: 180,
                easing: EasingCurve::Standard,
            },
            from: MotionValue::PathOps {
                segments: vec![PathSegment::MoveTo { x: 0.0, y: 0.0 }],
            },
            to: MotionValue::PathOps {
                segments: vec![
                    PathSegment::MoveTo { x: 0.0, y: 0.0 },
                    PathSegment::Close,
                ],
            },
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
        });
        assert!(bad_res.is_err());
        assert!(domain
            .diagnostics
            .iter()
            .any(|d| d.code == "MOTION_PATH_TOPOLOGY_MISMATCH"));
    }

    #[test]
    fn h13_h14_honest_unsupported_and_shared_element_flip() {
        let mut domain = MotionDomain::default();
        domain.clock.set_mode(ClockMode::DeterministicTest);

        // H14: Transform3D without fallback returns honest Unsupported
        let res_3d = domain.submit_track(MotionTrackDescriptor {
            track_id: "flip-3d".into(),
            identity: id("card3d"),
            channel: MotionPropertyChannel::Transform3D,
            driver: DriverKind::Spring {
                preset: SpringPreset::Default,
            },
            from: MotionValue::Transform3D(Transform3DValue::default()),
            to: MotionValue::Transform3D(Transform3DValue {
                rotate_deg: [0.0, 180.0, 0.0],
                ..Transform3DValue::default()
            }),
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
        });
        assert!(res_3d.is_err());
        assert!(matches!(
            domain.capability_reports.get("flip-3d"),
            Some(CapabilityStatus::Unsupported { .. })
        ));

        // A fallback name is metadata for the caller, not an implementation.
        let mut fallback = domain.tracks["flip-3d"].descriptor.clone();
        fallback.track_id = "fallback-3d".into();
        fallback.declared_fallback = Some("opacity".into());
        assert!(domain.submit_track(fallback).is_err());
        assert!(matches!(
            domain.capability_reports.get("fallback-3d"),
            Some(CapabilityStatus::DeclaredFallback { fallback, .. }) if fallback == "opacity"
        ));
        assert_eq!(domain.tracks["fallback-3d"].state, TrackState::Unsupported);

        // H13: SnapshotProxy unsupported vs LiveProxy supported + FLIP bounds interpolation
        let snap_err = domain.start_shared_transition(
            "sess-snap",
            "hero-snap",
            "thumb",
            "detail",
            ProxyKind::SnapshotProxy,
            SpringPreset::Smooth,
        );
        assert!(snap_err.is_err());

        domain.update_layout_snapshot(LayoutSnapshot {
            element_id: "thumb".into(),
            rect: RectValue {
                x: 16.0,
                y: 80.0,
                width: 120.0,
                height: 80.0,
            },
            opacity: 1.0,
            corner_radii: [8.0; 4],
            visible: true,
            z_index: 1,
            virtualized_index: None,
        });
        domain.update_layout_snapshot(LayoutSnapshot {
            element_id: "detail".into(),
            rect: RectValue {
                x: 40.0,
                y: 40.0,
                width: 480.0,
                height: 320.0,
            },
            opacity: 1.0,
            corner_radii: [16.0; 4],
            visible: true,
            z_index: 2,
            virtualized_index: None,
        });

        let sess = domain
            .start_shared_transition(
                "sess-live",
                "hero-card",
                "thumb",
                "detail",
                ProxyKind::LiveProxy,
                SpringPreset::Smooth,
            )
            .unwrap();
        assert_eq!(sess.status, "active");

        domain.advance_ms(1200.0);
        let snap = domain.snapshot();
        let pres = domain.presentation_snapshot();
        let spec = MotionSpec {
            spec_id: "shared-flip".into(),
            assertions: vec![
                MotionAssertion::SharedTransition {
                    shared_id: "hero-card".into(),
                    expected_status: "completed".into(),
                    expected_proxy_kind: Some("live_proxy".into()),
                },
                MotionAssertion::CapabilityBoundary {
                    channel_or_key: "hero-snap".into(),
                    expected_status: "unsupported".into(),
                },
            ],
        };
        let report = MotionEvaluator::evaluate(&spec, &snap, &pres, &domain.trace_events(None));
        assert!(report.passed, "shared report failed: {report:?}");
    }

    #[test]
    fn h16_reduce_motion_and_h17_eviction_and_h09_scroll() {
        let mut domain = MotionDomain::default();
        domain.clock.set_mode(ClockMode::DeterministicTest);
        domain.set_reduce_motion(ReduceMotionPolicy {
            enabled: true,
            crossfade_max_ms: 140,
        });

        domain
            .submit_track(MotionTrackDescriptor {
                track_id: "spatial-slide".into(),
                identity: id("sheet"),
                channel: MotionPropertyChannel::Top,
                driver: DriverKind::Spring {
                    preset: SpringPreset::Bouncy,
                },
                from: MotionValue::Scalar { value: 400.0 },
                to: MotionValue::Scalar { value: 0.0 },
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
            })
            .unwrap();

        domain.advance_ms(150.0);
        let snap = domain.snapshot();
        let pres = domain.presentation_snapshot();
        let spec = MotionSpec {
            spec_id: "reduce-motion-budget".into(),
            assertions: vec![
                MotionAssertion::TrackLifecycle {
                    track_id: "spatial-slide".into(),
                    expected_state: TrackState::Completed,
                },
                MotionAssertion::ReduceMotion {
                    max_spatial_duration_ms: 140.0,
                },
                MotionAssertion::Budget {
                    max_active_tracks: 8,
                    max_settle_ms: Some(150.0),
                    allow_trace_drops: false,
                },
            ],
        };
        let report = MotionEvaluator::evaluate(&spec, &snap, &pres, &domain.trace_events(None));
        assert!(report.passed, "reduce-motion report failed: {report:?}");

        // H17 virtualized eviction
        domain
            .start_shared_transition(
                "sess-virt",
                "virt-row",
                "row-99",
                "row-detail",
                ProxyKind::LiveProxy,
                SpringPreset::Smooth,
            )
            .unwrap();
        domain.evict_virtualized_element("row-99", "scrolled out of viewport");
        let after_evict = domain.snapshot();
        assert_eq!(after_evict.sessions[0].status, "evicted");

        // H09/H18 Nested scroll + rubber-band overscroll
        let mut parent = ScrollState::new("outer", ScrollAxis::Vertical, [400.0, 600.0], [400.0, 1200.0]);
        parent.offset = [0.0, 0.0];
        let mut child = ScrollState::new("inner", ScrollAxis::Vertical, [400.0, 200.0], [400.0, 400.0]);
        child.parent_scroll_id = Some("outer".into());
        domain.scroll_coordinator.register(parent);
        domain.scroll_coordinator.register(child);

        // Dragging down past top of inner chains to outer, which rubber-bands into negative overscroll!
        domain.scroll_coordinator.apply_drag("inner", [0.0, 120.0], [0.0, 800.0]);
        let outer = domain.scroll_coordinator.scrolls.get("outer").unwrap();
        assert!(outer.offset[1] < 0.0 && outer.phase == ScrollPhase::RubberBanding);
        domain.scroll_coordinator.release("outer", [0.0, 0.0]);
        domain.advance_ms(900.0);
        let outer_settled = domain.scroll_coordinator.scrolls.get("outer").unwrap();
        assert!(outer_settled.offset[1].abs() < 1.0 && outer_settled.phase == ScrollPhase::Idle);
    }

    #[test]
    fn horizontal_scroll_filters_vertical_velocity() {
        let mut scrolls = ScrollCoordinator::default();
        scrolls.register(ScrollState::new("row", ScrollAxis::Horizontal, [100.0; 2], [500.0; 2]));
        scrolls.apply_drag("row", [-20.0, -10.0], [-800.0, -400.0]);
        assert_eq!(scrolls.scrolls["row"].velocity, [-800.0, 0.0]);
        scrolls.release("row", [-800.0, -400.0]);
        let row = &scrolls.scrolls["row"];
        assert_eq!(row.velocity, [800.0, 0.0]);
        assert_eq!(row.deceleration_start_vel, [800.0, 0.0]);
    }

    #[test]
    fn both_axes_preserve_drag_and_release_velocity() {
        let mut scrolls = ScrollCoordinator::default();
        scrolls.register(ScrollState::new("pane", ScrollAxis::Both, [100.0; 2], [500.0; 2]));
        scrolls.apply_drag("pane", [-20.0, -10.0], [-800.0, -400.0]);
        assert_eq!(scrolls.scrolls["pane"].velocity, [-800.0, -400.0]);
        scrolls.release("pane", [-800.0, -400.0]);
        let pane = &scrolls.scrolls["pane"];
        assert_eq!(pane.velocity, [800.0, 400.0]);
        assert_eq!(pane.deceleration_start_vel, [800.0, 400.0]);
    }

    #[test]
    fn compositor_transform2d_and_blur_capabilities_and_tracks() {
        let host_cap = RendererCapabilities {
            renderer_id: "test-adapter".into(),
            supports_compositor_layers: true,
            supports_content_blur: true,
            supports_backdrop_blur: true,
            supports_subtree_transform_2d: true,
            ..RendererCapabilities::default()
        };
        for channel in [
            MotionPropertyChannel::Transform2D,
            MotionPropertyChannel::ContentBlur,
            MotionPropertyChannel::BackdropBlur,
        ] {
            assert_eq!(
                host_cap.check_channel(channel, None),
                CapabilityStatus::Supported
            );
        }

        let a = MotionValue::Transform2D(Transform2DValue {
            translate: [0.0, 10.0],
            rotate_deg: 0.0,
            scale: [1.0, 1.0],
            skew_deg: [0.0, 0.0],
            origin: [0.5, 0.5],
        });
        let b = MotionValue::Transform2D(Transform2DValue {
            translate: [40.0, 30.0],
            rotate_deg: 90.0,
            scale: [2.0, 0.5],
            skew_deg: [12.0, 0.0],
            origin: [0.5, 0.5],
        });
        let mid = a.interpolate(&b, 0.5).unwrap();
        match mid {
            MotionValue::Transform2D(tf) => {
                assert!((tf.translate[0] - 20.0).abs() < 1e-4);
                assert!((tf.translate[1] - 20.0).abs() < 1e-4);
                assert!((tf.scale[0] - 1.5).abs() < 1e-4);
                assert!((tf.scale[1] - 0.75).abs() < 1e-4);
                assert!((tf.rotate_deg - 45.0).abs() < 1e-4);
                assert!((tf.skew_deg[0] - 6.0).abs() < 1e-4);
            }
            other => panic!("expected Transform2D, got {other:?}"),
        }

        let mut domain = MotionDomain::new(host_cap);
        domain.clock.set_mode(ClockMode::DeterministicTest);
        domain
            .submit_track(MotionTrackDescriptor {
                track_id: "card-tf".into(),
                identity: id("card"),
                channel: MotionPropertyChannel::Transform2D,
                driver: DriverKind::Tween {
                    duration_ms: 100,
                    easing: EasingCurve::Linear,
                },
                from: a,
                to: b,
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
            })
            .unwrap();
        domain
            .submit_track(MotionTrackDescriptor {
                track_id: "card-blur".into(),
                identity: id("card"),
                channel: MotionPropertyChannel::ContentBlur,
                driver: DriverKind::Tween {
                    duration_ms: 100,
                    easing: EasingCurve::Linear,
                },
                from: MotionValue::Scalar { value: 0.0 },
                to: MotionValue::Scalar { value: 12.0 },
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
            })
            .unwrap();
        domain.advance_ms(50.0);
        let sampled = domain.presentation_snapshot();
        assert_eq!(sampled.resolved_channels.len(), 2);
        assert_eq!(
            sampled.capability_reports.get("card-tf"),
            Some(&CapabilityStatus::Supported)
        );
        assert_eq!(
            sampled.capability_reports.get("card-blur"),
            Some(&CapabilityStatus::Supported)
        );
        assert!(domain.diagnostics.is_empty());
    }

    #[test]
    fn missing_mappings_cannot_claim_renderer_support() {
        use MotionPropertyChannel as Channel;
        let caps = RendererCapabilities::default();
        for channel in [
            Channel::Transform2D,
            Channel::Transform3D,
            Channel::ContentBlur,
            Channel::BackdropBlur,
            Channel::LinearGradient,
            Channel::BoxShadow,
            Channel::PathProgress,
            Channel::NumericValue,
            Channel::ScrollOffset,
            Channel::ZIndex,
            Channel::ClipRect,
        ] {
            for fallback in [None, Some("  ")] {
                assert!(matches!(
                    caps.check_channel(channel, fallback),
                    CapabilityStatus::Unsupported { .. }
                ));
            }
            assert!(matches!(caps.check_channel(channel, Some("opacity")),
                CapabilityStatus::DeclaredFallback { fallback, .. } if fallback == "opacity"));
        }
        let mut domain = MotionDomain::new(caps);
        for kind in [
            ProxyKind::LiveProxy,
            ProxyKind::ResourceProxy,
            ProxyKind::SnapshotProxy,
        ] {
            let result = domain.start_shared_transition(
                "transition",
                "hero",
                "source",
                "target",
                kind,
                SpringPreset::Smooth,
            );
            match kind {
                ProxyKind::SnapshotProxy => {
                    assert_eq!(result.unwrap_err(), MotionError::SnapshotProxyUnsupported)
                }
                _ => assert!(matches!(
                    result,
                    Err(MotionError::UnsupportedCapability { .. })
                )),
            }
            assert_eq!(
                domain.sessions["transition"].status,
                SessionStatus::Cancelled
            );
        }
    }
}
