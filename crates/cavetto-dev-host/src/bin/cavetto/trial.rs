//! Spec: docs/specs/runtime-and-core.md. Signed desktop activation.
//! Only the committed, current application surface can complete a trial.
use super::show;
use anyhow::{bail, Context, Result};
use async_channel::Receiver;
use cavetto_core::{app::InstalledApp, Core};
use cavetto_dev_host::{HostRuntimeInit, SharedHostState};
use cavetto_scene_mutation::{contract::NodeCategory, SceneNode};
use parking_lot::{Condvar, Mutex};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

fn content(node: &SceneNode) -> bool {
    let nonempty = |key: &str| {
        node.attrs
            .get(key)
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.trim().is_empty())
    };
    // Listeners, ids and accessibility labels on an otherwise empty panel
    // are not drawn content. A child with ink has its own painted bounds.
    match NodeCategory::from_node(&node.kind, &node.name) {
        NodeCategory::Text => !node.data.trim().is_empty() || nonempty("text") || nonempty("label"),
        NodeCategory::Button => nonempty("label") || nonempty("text"),
        NodeCategory::Image => nonempty("src") || nonempty("alt"),
        NodeCategory::Input | NodeCategory::Textarea => {
            nonempty("value") || nonempty("placeholder") || node.listeners.contains_key("input")
        }
        NodeCategory::Checkbox | NodeCategory::Switch => true,
        _ => false,
    }
}

fn has_app_frame(state: &SharedHostState, deadline: Instant) -> bool {
    if !state.has_frame(0, state.generation, state.scene.revision())
        || !state.last_paint_at.is_some_and(|at| at <= deadline)
    {
        return false;
    }
    let Ok(scene) = state.painted_input_scene(state.generation, true) else {
        return false;
    };
    state.painted_bounds.iter().any(|(&id, bounds)| {
        [bounds.x, bounds.y, bounds.width, bounds.height]
            .into_iter()
            .all(f32::is_finite)
            && bounds.width > 0.
            && bounds.height > 0.
            && bounds.x + bounds.width > 0.
            && bounds.y + bounds.height > 0.
            && scene.node(id).is_some_and(content)
    })
}

fn confirm(
    shared: &(Mutex<SharedHostState>, Condvar),
    wake: &Receiver<()>,
    deadline: Instant,
    commit: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let (lock, frames) = shared;
    let mut state = lock.lock();
    while !wake.is_closed() {
        if has_app_frame(&state, deadline) {
            drop(state);
            let result = commit();
            if result.is_err() {
                wake.close();
            }
            return result;
        }
        if Instant::now() >= deadline {
            break;
        }
        frames.wait_until(&mut state, deadline);
    }
    drop(state);
    // Closing the host's wake channel asks the window loop to exit normally.
    // Even if setup is still running, its first receive observes closure.
    wake.close();
    bail!("No usable frame. The application update could not be confirmed")
}

pub(super) fn launch(
    init: HostRuntimeInit,
    title: String,
    mut core: Core,
    app: Arc<InstalledApp>,
) -> Result<()> {
    let shared = init.shared.clone();
    let wake = init.wake_rx.clone();
    let deadline = Instant::now() + Duration::from_secs(30);
    std::thread::scope(|scope| -> Result<()> {
        let shared = &*shared;
        let wake = &wake;
        let held = app.clone();
        let observer = scope.spawn(move || {
            confirm(shared, wake, deadline, || {
                core.confirm_app(&held)
                    .context("Could not confirm the new application version")
            })
        });
        let result = show(init, title);
        {
            let _state = shared.0.lock();
            wake.close();
            shared.1.notify_all();
        }
        let confirmation = observer
            .join()
            .map_err(|_| anyhow::anyhow!("Application confirmation worker stopped"))?;
        // The VM and its installation lease outlive the whole window, even if
        // the confirmation thread released the profile transaction early.
        drop(app);
        result.and(confirmation)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cavetto_scene_mutation::{contract::BoundsRect, Scene};
    use serde_json::json;

    fn frame(now: Instant, name: &str) -> SharedHostState {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", name, ""]),
                json!(["insert", 1, 2, null]),
                json!(["attr", 2, "label", "Notebook"]),
                json!(["event", 2, "click", true]),
            ])
            .unwrap();
        SharedHostState {
            generation: 3,
            frame_seq: 1,
            painted_generation: 3,
            painted_scene_rev: scene.revision(),
            last_paint_at: Some(now),
            painted_scene: Some(scene.clone()),
            painted_bounds: [(
                2,
                BoundsRect {
                    x: 8.,
                    y: 10.,
                    width: 100.,
                    height: 26.,
                    coordinate_space: "window-logical".into(),
                    scale_factor: Some(1.),
                },
            )]
            .into(),
            scene,
            ..Default::default()
        }
    }

    #[test]
    fn only_a_current_drawn_surface_with_content_can_confirm() {
        let now = Instant::now();
        assert!(!has_app_frame(&SharedHostState::default(), now));
        assert!(!has_app_frame(&frame(now, "panel"), now));
        let mut state = frame(now, "label");
        assert!(has_app_frame(&state, now));
        assert!(!has_app_frame(&state, now - Duration::from_millis(1)));
        state.painted_generation -= 1;
        assert!(!has_app_frame(&state, now));
        state.painted_generation = state.generation;
        state.painted_bounds.get_mut(&2).unwrap().height = 0.;
        assert!(!has_app_frame(&state, now));
        state.painted_bounds.get_mut(&2).unwrap().height = 26.;
        let other = frame(now, "button");
        assert_eq!(other.scene.revision(), state.painted_scene_rev);
        state.scene = other.scene;
        assert!(!has_app_frame(&state, now));
    }

    #[test]
    fn timeout_and_user_close_never_commit_and_both_release_the_window() {
        let now = Instant::now();
        for closed in [false, true] {
            let (_sender, wake) = async_channel::bounded(1);
            let shared = (
                Mutex::new(frame(now, if closed { "label" } else { "panel" })),
                Condvar::new(),
            );
            if closed {
                wake.close();
            }
            let err =
                confirm(&shared, &wake, now, || panic!("invalid trial was accepted")).unwrap_err();
            assert!(err.to_string().contains("No usable frame"));
            assert!(wake.is_closed());
        }
    }

    #[test]
    fn confirmation_releases_the_state_lock_and_only_errors_close_the_window() {
        let now = Instant::now();
        for fail in [false, true] {
            let (_sender, wake) = async_channel::bounded(1);
            let shared = (Mutex::new(frame(now, "button")), Condvar::new());
            let result = confirm(&shared, &wake, now, || {
                assert!(shared.0.try_lock().is_some());
                if fail {
                    bail!("storage unavailable")
                }
                Ok(())
            });
            assert_eq!(result.is_err(), fail);
            assert_eq!(wake.is_closed(), fail);
        }
    }
}
