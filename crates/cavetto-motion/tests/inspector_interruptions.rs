//! Spec: docs/specs/motion.md H10. Exercise the real solver and deterministic clock.
use cavetto_motion::*;

fn track(id: &str, from: f32, to: f32, policy: InterruptionPolicy) -> MotionTrackDescriptor {
    MotionTrackDescriptor {
        track_id: id.into(),
        identity: MotionIdentity {
            scene_id: "main".into(),
            element_id: "card-x".into(),
            scope_id: None,
            shared_id: None,
        },
        channel: MotionPropertyChannel::Left,
        driver: DriverKind::Spring {
            preset: SpringPreset::Snappy,
        },
        from: MotionValue::Scalar { value: from },
        to: MotionValue::Scalar { value: to },
        initial_velocity: vec![],
        interruption: policy,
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

fn evaluate(domain: &MotionDomain, trace: &[MotionTraceEvent]) -> MotionEvaluationReport {
    MotionEvaluator::evaluate(
        &MotionSpec {
            spec_id: "h10-each-interruption".into(),
            assertions: vec![MotionAssertion::Continuity {
                element_id: "card-x".into(),
                channel: MotionPropertyChannel::Left,
                max_position_jump: 35.0,
                require_nonzero_velocity_at_interrupt: true,
                require_monotonic_velocity_sign: false,
            }],
        },
        &domain.snapshot(),
        &domain.presentation_snapshot(),
        trace,
    )
}

fn motion(second: InterruptionPolicy) -> MotionDomain {
    let mut domain = MotionDomain::default();
    domain.clock.reset(0, Some(ClockMode::DeterministicTest));
    domain
        .submit_track(track(
            "card-x",
            0.,
            300.,
            InterruptionPolicy::RetargetPreserveVelocity,
        ))
        .unwrap();
    domain.advance_ms(100.);
    domain
        .submit_track(track(
            "card-x",
            0.,
            0.,
            InterruptionPolicy::RetargetPreserveVelocity,
        ))
        .unwrap();
    domain.step_frame(None);
    domain.advance_ms(48.);
    domain
        .submit_track(track("card-x", 0., 500., second))
        .unwrap();
    domain
}

#[test]
fn two_preserving_interruptions_pass() {
    let domain = motion(InterruptionPolicy::RetargetPreserveVelocity);
    let trace = domain.trace_events(None);
    assert_eq!(
        trace
            .iter()
            .filter(|e| e.kind == TraceEventKind::TrackInterrupted)
            .count(),
        2
    );
    let report = evaluate(&domain, &trace);
    assert!(report.passed, "{report:?}");
}

#[test]
fn later_snap_cannot_hide_behind_a_preserving_interrupt() {
    let domain = motion(InterruptionPolicy::Snap);
    let trace = domain.trace_events(None);
    let interrupts: Vec<_> = trace
        .iter()
        .enumerate()
        .filter(|(_, e)| e.kind == TraceEventKind::TrackInterrupted)
        .collect();
    assert_eq!(interrupts.len(), 2);
    let isolated_second = &trace[interrupts[0].0 + 1..];
    let isolated = evaluate(&domain, isolated_second);
    assert!(
        !isolated.passed,
        "the real second interruption must exceed the unchanged threshold: {isolated:?}"
    );
    let full = evaluate(&domain, &trace);
    eprintln!("full={full:?}; second_only={isolated:?}");
    assert!(
        !full.passed,
        "an earlier preserving interruption cannot mask a later snap: {full:?}"
    );
}

#[test]
fn truncated_boundaries_cannot_borrow_another_tracks_samples() {
    let mut domain = motion(InterruptionPolicy::RetargetPreserveVelocity);
    let trace = domain.trace_events(None);
    let index = trace
        .iter()
        .rposition(|e| e.kind == TraceEventKind::TrackInterrupted)
        .unwrap();
    let after_first = trace
        .iter()
        .position(|e| e.kind == TraceEventKind::TrackInterrupted)
        .unwrap()
        + 1;
    let mut missing_after = trace[after_first..=index].to_vec();
    let before = domain.trace_events(None).len();
    let value = match trace[index].value.as_ref().unwrap() {
        MotionValue::Scalar { value } => *value,
        _ => unreachable!(),
    };
    domain
        .submit_track(track(
            "other-track",
            value,
            value + 1.,
            InterruptionPolicy::RetargetPreserveVelocity,
        ))
        .unwrap();
    missing_after.extend(
        domain.trace_events(None)[before..]
            .iter()
            .filter(|e| e.track_id.as_deref() == Some("other-track"))
            .cloned(),
    );
    assert!(
        !evaluate(&domain, &missing_after).passed,
        "another track cannot supply the missing outgoing boundary"
    );
    assert!(
        !evaluate(&domain, &trace[index..]).passed,
        "a truncated incoming boundary is not continuity evidence"
    );
}
