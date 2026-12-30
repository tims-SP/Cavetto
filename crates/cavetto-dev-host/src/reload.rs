//! Spec: docs/specs/dev-runtime-control-plane.md, docs/specs/rune-backend.md
//! (CON-DEV-RUNTIME, CTR-UI-BACKEND-ARCH)
use super::{Condvar, Duration, Instant, Mutex, SharedHostState};
use serde_json::{json, Value};

pub(super) const TRANSACTION_BUDGET: Duration = Duration::from_secs(10);
const VIEW_BUDGET: Duration = Duration::from_secs(2);

// Metadata and the UI are published by different parts of the reload.
// Only the matching, actually painted snapshot can identify this artifact.
pub(super) fn linux_project_frame(
    host: &SharedHostState,
    build_generation: u64,
    code_revision: &str,
) -> Option<Value> {
    if build_generation == 0
        || code_revision.is_empty()
        || host.frame_seq == 0
        || host.painted_scene_rev == 0
        || host.painted_scene_rev != host.scene.revision()
        || host.painted_bounds.is_empty()
        || host.painted_input_scene(build_generation, true).is_err()
    {
        return None;
    }
    Some(json!({
        "source": "linux",
        "code_revision": code_revision,
        "generation": build_generation,
        "scene_revision": host.painted_scene_rev,
        "frame_seq": host.frame_seq,
    }))
}

pub(super) fn timing(host: &SharedHostState) -> Value {
    let Some(frame) = host.generation_frame else {
        return Value::Null;
    };
    let elapsed = |end: Instant| {
        end.saturating_duration_since(frame.published_at)
            .as_micros() as u64
    };
    json!({
        "generation": frame.generation, "revision": frame.revision,
        "queue_us": frame.view_at.map(elapsed),
        "draw_us": frame.view_at.zip(frame.drawn_at).map(|(begin, end)| end.saturating_duration_since(begin).as_micros() as u64),
        "publish_to_draw_us": frame.drawn_at.map(elapsed),
        "superseded": frame.superseded,
    })
}

/// Preserve the two-second watchdog for a missing UI event loop. Only a
/// matching view already in construction can finish within the remaining
/// worker transaction budget. Repaints never restart either clock.
pub(super) fn wait_for_draw(
    shared: &(Mutex<SharedHostState>, Condvar),
    started: Instant,
    frame_before: u64,
    generation: u64,
    revision: u64,
) -> Result<(), String> {
    let mut host = shared.0.lock();
    loop {
        let Some(frame) = host.generation_frame.filter(|frame| {
            frame.generation == generation
                && frame.revision == revision
                && !frame.superseded
                && host.generation == generation
                && host.scene.revision() == revision
        }) else {
            return Err(format!(
                "hot reload gen-{generation} revision {revision} was replaced before paint acknowledgement"
            ));
        };
        let view_deadline = frame.published_at + VIEW_BUDGET;
        let entered = frame.view_at.is_some_and(|time| time <= view_deadline);
        let deadline = if entered {
            view_deadline.max(started + TRANSACTION_BUDGET)
        } else {
            view_deadline
        };
        if let Some(drawn) = frame.drawn_at {
            if entered
                && drawn <= deadline
                && host.has_frame(frame_before, generation, revision)
                && host
                    .painted_scene
                    .as_ref()
                    .is_some_and(|painted| host.scene.same_snapshot(painted))
            {
                return Ok(());
            }
        }
        if frame.drawn_at.is_some() || Instant::now() >= deadline {
            let phase = if entered { "draw" } else { "view" };
            return Err(format!(
                "hot reload has no paint for the requested generation (gen-{generation} revision {revision}, {phase} deadline)"
            ));
        }
        shared.1.wait_until(&mut host, deadline);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{publish, Scene};

    type Shared = (Mutex<SharedHostState>, Condvar);

    // All deadlines are in the past so a broken watchdog never delays CI.
    fn generation() -> (Instant, Scene, Shared) {
        let started = Instant::now() - Duration::from_secs(20);
        let scene = Scene::default();
        let shared = Shared::default();
        publish(&shared, &scene, 2, |host| {
            host.generation_frame.as_mut().unwrap().published_at = started + Duration::from_secs(1);
        });
        (started, scene, shared)
    }

    fn paint(host: &mut SharedHostState, scene: &Scene, when: Instant) {
        host.frame_seq += 1;
        host.painted_scene = Some(scene.clone());
        host.painted_generation = 2;
        host.painted_scene_rev = scene.revision();
        host.finish_generation_view(when);
    }

    #[test]
    fn linux_project_frame_requires_current_mount_generation_and_painted_layout() {
        let mounted = || {
            let mut scene = Scene::default();
            scene.apply_batch(&[json!(["create", 1, "fragment", "", ""])]).unwrap();
            scene
        };
        let scene = mounted();
        let other = mounted();
        assert_eq!(scene.revision(), other.revision());
        assert!(!scene.same_snapshot(&other));
        let shared = Shared::default();
        publish(&shared, &scene, 2, |_| {});
        {
            let mut host = shared.0.lock();
            assert!(linux_project_frame(&host, 2, "sdk-a").is_none());
            paint(&mut host, &scene, Instant::now());
            assert!(linux_project_frame(&host, 2, "sdk-a").is_none());
            host.painted_bounds.insert(1, crate::BoundsRect {
                x: 0., y: 0., width: 10., height: 10.,
                coordinate_space: "window".into(), scale_factor: None,
            });
            assert_eq!(linux_project_frame(&host, 2, "sdk-a"), Some(json!({
                "source": "linux", "code_revision": "sdk-a", "generation": 2,
                "scene_revision": scene.revision(), "frame_seq": 1,
            })));
            assert!(linux_project_frame(&host, 1, "sdk-a").is_none());
            host.painted_generation = 1;
            assert!(linux_project_frame(&host, 2, "sdk-a").is_none());
            host.painted_generation = 2;
            host.painted_scene = Some(other.clone());
            assert!(linux_project_frame(&host, 2, "sdk-a").is_none());
            host.painted_scene = Some(scene.clone());
            host.painted_scene_rev += 1;
            assert!(linux_project_frame(&host, 2, "sdk-a").is_none());
            host.painted_scene_rev = scene.revision();
        }
        publish(&shared, &other, 3, |_| {});
        let host = shared.0.lock();
        assert!(linux_project_frame(&host, 2, "sdk-a").is_none());
        assert!(linux_project_frame(&host, 3, "sdk-a").is_none());
    }

    #[test]
    fn drawing_can_finish_within_the_transaction_only_after_a_timely_view() {
        let (start, scene, shared) = generation();
        {
            let mut host = shared.0.lock();
            host.begin_generation_view(2, &scene, start + Duration::from_millis(1500));
            host.begin_generation_view(2, &scene, start + Duration::from_secs(4));
            paint(&mut host, &scene, start + Duration::from_secs(5));
            paint(&mut host, &scene, start + Duration::from_secs(12));
            let timing = timing(&host);
            assert_eq!(timing["queue_us"], 500_000);
            assert_eq!(timing["draw_us"], 3_500_000);
            assert_eq!(timing["publish_to_draw_us"], 4_000_000);
        }
        wait_for_draw(&shared, start, 0, 2, scene.revision()).unwrap();
        assert!(wait_for_draw(&shared, start, 2, 2, scene.revision()).is_err());
    }

    #[test]
    fn missing_wrong_or_late_views_and_draws_are_not_acknowledged() {
        for (entered, drawn) in [
            (None, Some(2)),
            (Some(4), Some(5)),
            (Some(2), None),
            (Some(2), Some(11)),
        ] {
            let (start, scene, shared) = generation();
            {
                let mut host = shared.0.lock();
                host.begin_generation_view(1, &scene, start + Duration::from_secs(1));
                host.begin_generation_view(2, &Scene::default(), start + Duration::from_secs(1));
                assert!(host.generation_frame.unwrap().view_at.is_none());
                if let Some(time) = entered {
                    host.begin_generation_view(2, &scene, start + Duration::from_secs(time));
                }
                if let Some(time) = drawn {
                    paint(&mut host, &scene, start + Duration::from_secs(time));
                }
            }
            assert!(wait_for_draw(&shared, start, 0, 2, scene.revision())
                .unwrap_err()
                .contains("no paint"));
        }
    }

    #[test]
    fn same_revision_different_snapshot_or_generation_cannot_replace_the_requested_draw() {
        let (start, scene, shared) = generation();
        {
            let mut host = shared.0.lock();
            host.begin_generation_view(2, &scene, start + Duration::from_secs(1));
            paint(&mut host, &Scene::default(), start + Duration::from_secs(2));
            assert!(host.generation_frame.unwrap().drawn_at.is_none());
        }
        let replaced = || {
            wait_for_draw(&shared, start, 0, 2, scene.revision())
                .unwrap_err()
                .contains("replaced")
        };
        publish(&shared, &Scene::default(), 2, |_| {});
        assert!(replaced());
        publish(&shared, &scene, 2, |_| {});
        assert!(replaced());
        publish(&shared, &scene, 3, |_| {});
        assert!(replaced());
    }
}
