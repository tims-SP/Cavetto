//! Spec: docs/specs/rune-backend.md. Shared checks for trusted desktop
//! actions in the packaged workspace and the standalone installer.
pub mod managed;
#[cfg(feature = "bundled-desktop")]
pub mod save_mounts;

use crate::SharedHostState;
use cavetto_scene_mutation::{
    contract::{EventPhase, HostEvent},
    Scene,
};
use std::{
    io,
    path::Path,
    process::{Child, Command},
};

/// Check geometry only after the caller has established the physical origin.
/// This function does not grant authority to replay or control events.
/// A matching click still requires an exact, visible target from the
/// painted publication. Never use the most recent event as a later token.
pub fn matches_visible_click(
    host: &SharedHostState,
    scene: &Scene,
    generation: u64,
    events: &[HostEvent],
) -> bool {
    let Some(event) = events.first() else {
        return false;
    };
    event.scene_revision == scene.revision()
        && host
            .painted_input_scene(generation, true)
            .is_ok_and(|s| s.same_snapshot(scene))
        && hits_painted_target(host, event)
}

/// Require a real frame and a finite, visible hit area even for keyboard input.
/// Callers must also check the appropriate generation and scene snapshot.
pub(crate) fn hits_painted_target(host: &SharedHostState, event: &HostEvent) -> bool {
    let Some(frame) = event
        .frame_id
        .as_deref()
        .and_then(|v| v.strip_prefix("frame-"))
        .and_then(|v| v.parse::<u64>().ok())
    else {
        return false;
    };
    if event.event_type != "click"
        || event.phase != EventPhase::Target
        || frame == 0
        || frame > host.frame_seq
    {
        return false;
    }
    let Some(bounds) = host.painted_bounds.get(&event.target_node_id) else {
        return false;
    };
    if bounds.width <= 0.
        || bounds.height <= 0.
        || ![
            bounds.x,
            bounds.y,
            bounds.width,
            bounds.height,
            bounds.x + bounds.width,
            bounds.y + bounds.height,
        ]
        .into_iter()
        .all(f32::is_finite)
    {
        return false;
    }
    // Keyboard or accessibility activation is valid only on the focused
    // control. Pointer activation must land inside the drawn hit area.
    match event.point {
        None => host.painted_focused == Some(event.target_node_id),
        Some([x, y]) => {
            x >= bounds.x
                && x < bounds.x + bounds.width
                && y >= bounds.y
                && y < bounds.y + bounds.height
        }
    }
}

/// Open one installed app in a separate process, pinning the exact archive
/// that was presented to the user. The child checks both its signature and
/// the pin under Core's exclusive install lease before it can run.
///
/// # Errors
/// The executable path or a child process may be unavailable.
pub fn launch_app(root: &Path, id: &str, digest: &str) -> io::Result<Child> {
    app_command(root, id, digest)?.spawn()
}

fn app_command(root: &Path, id: &str, digest: &str) -> io::Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg("--data-dir")
        .arg(root)
        .arg("--app")
        .arg(id)
        .arg("--expect-digest")
        .arg(digest);
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cavetto_scene_mutation::{contract::BoundsRect, ui_backend::build_dispatch_chain};
    use serde_json::json;

    #[test]
    fn stale_hidden_unfocused_and_outside_activations_have_no_authority() {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "button", ""]),
                json!(["event", 2, "click", true]),
                json!(["insert", 1, 2, null]),
            ])
            .unwrap();
        let mut host = SharedHostState {
            generation: 1,
            painted_generation: 1,
            scene: scene.clone(),
            painted_scene: Some(scene.clone()),
            painted_scene_rev: scene.revision(),
            frame_seq: 3,
            ..Default::default()
        };
        let mut seq = 0;
        let mut click = build_dispatch_chain(
            &scene,
            2,
            "click",
            "main",
            Some([52., 42.]),
            None,
            None,
            None,
            None,
            3,
            &mut seq,
            None,
            false,
            1,
        );
        assert!(!matches_visible_click(&host, &scene, 1, &click));
        host.painted_bounds.insert(
            2,
            BoundsRect {
                x: 50.,
                y: 40.,
                width: 80.,
                height: 34.,
                coordinate_space: "window-logical".into(),
                scale_factor: Some(1.5),
            },
        );
        assert!(matches_visible_click(&host, &scene, 1, &click));
        assert!(!matches_visible_click(&host, &scene, 2, &click));
        click[0].point = Some([130., 42.]);
        assert!(!matches_visible_click(&host, &scene, 1, &click));
        click[0].point = None;
        assert!(!matches_visible_click(&host, &scene, 1, &click));
        host.painted_focused = Some(2);
        assert!(matches_visible_click(&host, &scene, 1, &click));
        click[0].phase = EventPhase::Bubble;
        assert!(!matches_visible_click(&host, &scene, 1, &click));
        click[0].phase = EventPhase::Target;
        host.scene
            .apply_batch(&[json!(["attr", 2, "label", "New action"])])
            .unwrap();
        assert!(!matches_visible_click(&host, &scene, 1, &click));
    }
}
