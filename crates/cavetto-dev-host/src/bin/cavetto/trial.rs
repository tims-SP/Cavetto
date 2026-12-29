//! Spec: docs/specs/runtime-and-core.md. Signed desktop activation.
//! Only the committed, current application surface can complete a trial.
use super::show;
use anyhow::{bail, Context, Result};
use async_channel::Receiver;
use cavetto_core::{app::InstalledApp, Core};
use cavetto_dev_host::{HostRuntimeInit, SharedHostState};
use cavetto_scene_mutation::{contract::NodeCategory, Scene, SceneNode};
use parking_lot::{Condvar, Mutex, MutexGuard};
use std::{
    fmt,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

/// Host guidance for a failed trial, separate from the publisher's diagnostic.
#[derive(Debug)]
pub(super) struct Failure(String);

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn recovered_version(root: &Path, id: &str, attempted: u64) -> Result<Option<u64>> {
    let core = Core::open_apps(root).context("Could not reopen the installation store")?;
    let Some(status) = core
        .install_status(id)
        .context("Could not read the installation record")?
    else {
        return Ok(None);
    };
    if !status.enabled || status.needs_confirmation || status.version == Some(attempted) {
        return Ok(None);
    }
    let info = core
        .trusted_app_info(id)
        .context("Could not verify the selected package")?;
    if status.version != Some(info.version) {
        bail!("The selected version changed during recovery");
    }
    Ok(Some(info.version))
}

/// Ask Core to recover after releasing the trial VM and profile leases.
/// Only name another version when its selection and signature are verified.
pub(super) fn failure(root: &Path, id: &str, attempted: u64) -> Failure {
    let action = match recovered_version(root, id, attempted) {
        Ok(Some(version)) => format!("Version {version} is selected. Open it again from Apps."),
        Ok(None) => "Open Apps and choose Manage packages to check the installation.".into(),
        Err(error) => {
            // Log just the host operation, never a path or package contents.
            eprintln!("Cavetto: Trial recovery failed. {error}");
            "Could not verify the installation. Try Manage packages in Apps again.".into()
        }
    };
    Failure(format!(
        "{id} version {attempted} failed to start or closed unexpectedly.\n{action}"
    ))
}

fn content(scene: &Scene, node: &SceneNode) -> bool {
    let attr = |key: &str| node.attrs.get(key).and_then(|v| v.as_str());
    let text = || attr("text").map(std::borrow::Cow::Borrowed);
    let nonempty = |key: &str| attr(key).is_some_and(|s| !s.trim().is_empty());
    let category = NodeCategory::from_node(&node.kind, &node.name);
    match category {
        // Rune shapes anonymous fragments into their parent's bounds. Other
        // children own their bounds and suppress the parent's fallback text.
        NodeCategory::Text | NodeCategory::Button if !node.children.is_empty() => scene
            .plain_text_children(node.id)
            .is_some_and(|s| !s.trim().is_empty()),
        NodeCategory::Text => !text()
            .or_else(|| node.label_text())
            .unwrap_or_else(|| node.data.as_str().into())
            .trim()
            .is_empty(),
        NodeCategory::Button => node
            .label_text()
            .or_else(text)
            .is_some_and(|s| !s.trim().is_empty()),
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
            && scene.node(id).is_some_and(|node| content(&scene, node))
    })
}

fn confirm_frame(
    frame: MutexGuard<'_, SharedHostState>,
    wake: &Receiver<()>,
    commit: impl FnOnce() -> Result<()>,
) -> Result<()> {
    // Rune closes the channel independently of the scene lock. Check it
    // after scanning the painted nodes, while that exact frame is pinned.
    // Once accepted, a later window exit does not cancel the Core write.
    if wake.is_closed() {
        bail!("The window closed before application confirmation");
    }
    drop(frame);
    let result = commit();
    if result.is_err() {
        wake.close();
    }
    result
}

fn confirm(
    shared: &(Mutex<SharedHostState>, Condvar),
    wake: &Receiver<()>,
    deadline: Instant,
    commit: impl FnOnce() -> Result<()>,
) -> Result<()> {
    // The window thread cannot observe a failed join until show() returns.
    // If confirmation unwinds, wake that loop just as for a failed write.
    struct CloseOnPanic<'a>(&'a Receiver<()>);
    impl Drop for CloseOnPanic<'_> {
        fn drop(&mut self) {
            if std::thread::panicking() {
                self.0.close();
            }
        }
    }
    let _close = CloseOnPanic(wake);
    let (lock, frames) = shared;
    let mut state = lock.lock();
    while !wake.is_closed() {
        if has_app_frame(&state, deadline) {
            return confirm_frame(state, wake, commit);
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

fn show_trial(
    shared: &(Mutex<SharedHostState>, Condvar),
    wake: &Receiver<()>,
    window: impl FnOnce() -> Result<()>,
) -> Result<()> {
    // The scope also joins the observer when the window unwinds. Close
    // before that join and pair notification with the observer's wait.
    struct WindowExit<'a> {
        shared: &'a (Mutex<SharedHostState>, Condvar),
        wake: &'a Receiver<()>,
    }
    impl Drop for WindowExit<'_> {
        fn drop(&mut self) {
            self.wake.close();
            let _state = self.shared.0.lock();
            self.shared.1.notify_all();
        }
    }
    let _exit = WindowExit { shared, wake };
    window()
}

fn trial_result(window: Result<()>, confirmation: std::thread::Result<Result<()>>) -> Result<()> {
    // A failed join must not replace the window's startup or session error.
    window?;
    confirmation.map_err(|_| anyhow::anyhow!("Application confirmation worker stopped"))?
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
        let result = show_trial(shared, wake, || show(init, title));
        let confirmation = observer.join();
        // The VM and its installation lease outlive the whole window, even if
        // the confirmation thread released the profile transaction early.
        drop(app);
        trial_result(result, confirmation)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cavetto_scene_mutation::contract::BoundsRect;
    use serde_json::json;

    #[test]
    fn window_failure_takes_precedence_over_confirmation_worker_failure() {
        let stopped = || -> std::thread::Result<Result<()>> { Err(Box::new(())) };
        let window = Err(anyhow::anyhow!("window failed"));
        assert_eq!(
            trial_result(window, stopped()).unwrap_err().to_string(),
            "window failed"
        );
        assert_eq!(
            trial_result(Ok(()), stopped()).unwrap_err().to_string(),
            "Application confirmation worker stopped"
        );
        let failure = Err(anyhow::anyhow!("confirmation failed"));
        assert_eq!(
            trial_result(Ok(()), Ok(failure)).unwrap_err().to_string(),
            "confirmation failed"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn trial_dialog_excludes_publisher_diagnostics() {
        let failure = Failure("Version 1 is selected.".into());
        let error = anyhow::anyhow!("publisher message").context(failure);
        assert_eq!(crate::dialog_text(&error), "Version 1 is selected.");
        assert!(format!("{error:#}").contains("publisher message"));
    }
    #[test]
    fn locked_store_does_not_report_a_recovered_version() -> Result<()> {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let core = Core::open_apps(&dir)?;
        let message = failure(&dir, "org.example.notes", 2).to_string();
        assert!(message.contains("Could not verify the installation"));
        assert!(!message.contains("is selected"));
        assert!(!message.contains(&*dir.to_string_lossy()));
        drop(core);
        assert_eq!(recovered_version(&dir, "org.example.notes", 2)?, None);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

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
    fn trial_uses_the_text_run_painted_for_the_owner() {
        let now = Instant::now();
        for (name, label, text, child, expected) in [
            ("label", json!("Fallback"), Some(" "), None, false),
            ("button", json!(" "), Some("Fallback"), None, false),
            ("label", json!("Fallback"), Some("Unused"), Some(" "), false),
            (
                "button",
                json!("Fallback"),
                Some("Unused"),
                Some(" "),
                false,
            ),
            ("label", json!(""), Some(""), Some("Journal"), true),
            ("button", json!(""), Some(""), Some("Open"), true),
            ("label", json!(0), None, None, true),
            ("label", json!(0), Some(" "), None, false),
            ("button", json!(0), Some(" "), None, true),
        ] {
            let mut state = frame(now, name);
            let mut changes = vec![json!(["attr", 2, "label", label])];
            if let Some(value) = text {
                changes.push(json!(["attr", 2, "text", value]));
            }
            if let Some(value) = child {
                changes.extend([
                    json!(["create", 3, "text", "", value]),
                    json!(["insert", 2, 3, null]),
                ]);
            }
            state.scene.apply_batch(&changes).unwrap();
            state.painted_scene_rev = state.scene.revision();
            state.painted_scene = Some(state.scene.clone());
            assert_eq!(has_app_frame(&state, now), expected, "{name} {child:?}");
        }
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
    fn a_window_closed_during_frame_inspection_cannot_be_confirmed() {
        let now = Instant::now();
        let (_sender, wake) = async_channel::bounded(1);
        let state = Mutex::new(frame(now, "button"));
        let painted = state.lock();
        assert!(has_app_frame(&painted, now));
        wake.close();
        let result = confirm_frame(painted, &wake, || panic!("closed window was accepted"));
        assert!(result.is_err());
        assert!(state.try_lock().is_some());
    }

    #[test]
    fn a_window_exit_during_an_accepted_write_does_not_replace_its_result() {
        let now = Instant::now();
        let (_sender, wake) = async_channel::bounded(1);
        let shared = (Mutex::new(frame(now, "button")), Condvar::new());
        confirm(&shared, &wake, now, || {
            assert!(shared.0.try_lock().is_some());
            wake.close();
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn a_panicking_window_closes_the_trial_before_late_confirmation() {
        let now = Instant::now();
        let (_sender, wake) = async_channel::bounded(1);
        let shared = (Mutex::new(frame(now, "button")), Condvar::new());
        let window = std::thread::scope(|scope| {
            scope
                .spawn(|| show_trial(&shared, &wake, || panic!("interrupted window")))
                .join()
        });
        assert!(window.is_err());
        assert!(wake.is_closed());
        assert!(confirm(&shared, &wake, now, || panic!("late confirmation")).is_err());
    }

    #[test]
    fn a_panicking_confirmation_still_wakes_the_window() {
        let now = Instant::now();
        let (_sender, wake) = async_channel::bounded(1);
        let shared = (Mutex::new(frame(now, "button")), Condvar::new());
        let confirmation = std::thread::scope(|scope| {
            scope
                .spawn(|| confirm(&shared, &wake, now, || panic!("interrupted commit")))
                .join()
        });
        assert!(confirmation.is_err());
        assert!(wake.is_closed());
        assert!(shared.0.try_lock().is_some());
        assert!(trial_result(Ok(()), confirmation).is_err());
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
