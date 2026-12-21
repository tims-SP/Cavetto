//! Ordinary Workspace dispatch, one Runtime, no debugger or mocked transport.
use cavetto_foundation_host::{Sources, Workspace};
use cavetto_spidermonkey::Runtime;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

fn sources(delay: u32) -> Result<Sources, String> {
    let roles = [
        "shell",
        "feed-reader",
        "staging-board",
        "file-manager",
        "home",
        "images",
        "books",
        "video",
    ];
    let scripts = roles.map(|role| {
        let ids = match role {
            "shell" => json!(["app-surface", "nav-apps", "aux-surface"]),
            "home" => json!(["nav-reader", "nav-files", "nav-board"]),
            _ => json!([]),
        };
        r#"
        const role = "ROLE";
        const batch = [["create", 1, "fragment", "", ""]];
        [role, ...IDS].forEach((id, index) => {
            const n = index + 2;
            batch.push(["create", n, "element", id.endsWith("-surface") ? "column" : "button", ""],
                ["attr", n, "id", id], ["event", n, "click", true], ["insert", 1, n, null]);
        });
        cavettoEmit(JSON.stringify(batch));
        let states = 0;
        globalThis.__cavettoDispatchEvent = ([event]) => {
            cavettoEmit(JSON.stringify([["attr", 2, "label", String(event.sequence)]]));
        };
        globalThis.__cavettoReceive = message => {
            if (message.type === "state") {
                if (role === "staging-board") {
                    const end = Date.now() + DELAY;
                    for (let i = 0; i < 50000000 && Date.now() < end; ++i) {}
                }
                cavettoEmit(JSON.stringify([["attr", 2, "title", String(++states)]]));
            }
            return "null";
        };
        "#
        .replace("ROLE", role)
        .replace("IDS", &ids.to_string())
        .replace("DELAY", &delay.to_string())
    });
    let packages = roles
        .into_iter()
        .zip(&scripts)
        .map(|(role, source)| {
            let manifest = json!({
                "artifact_id": format!("{role}:release"),
                "artifact_digest": format!("{:x}", Sha256::digest(source.as_bytes()))
            });
            (source.as_str(), manifest.to_string())
        })
        .collect();
    Sources::bundled_release(packages, vec![], None)
}

fn states(app: &Workspace, role: &str) -> u32 {
    let scene = app.scene();
    let id = scene.find_by_public_id(role).unwrap();
    scene.node(id).unwrap().attrs["title"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap()
}

#[test]
fn foreground_click_does_not_replay_unchanged_companion_state() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().join("vm"), Duration::from_secs(3))?;
    for delay in [180, 0] {
        let mut app = Workspace::start(
            &mut runtime,
            sources(delay)?,
            dir.path().join(delay.to_string()),
        )?;
        let board = "staging-board";
        let shell = states(&app, "shell");
        let mut deliveries = vec![states(&app, board)];
        for seq in 1..=4 {
            let role = if seq == 4 { board } else { "home" };
            let node = app.scene().find_by_public_id(role).unwrap();
            let rev = app.scene().revision();
            let click = serde_json::from_value(json!({
                "event_id":seq, "event_type":"click", "target_node_id":node,
                "window_id":"test", "scene_revision":rev, "phase":"target",
                "value":null, "pointer_capture":false, "sequence":seq, "timestamp_monotonic_ns":0
            }))
            .unwrap();
            let start = Instant::now();
            app.dispatch(&mut runtime, &[click])?;
            eprintln!("board={delay}ms {role} click {seq} {:?}", start.elapsed());
            assert_eq!(app.scene().revision(), rev + 1);
            assert_eq!(
                app.scene().node(node).unwrap().attrs["label"],
                seq.to_string()
            );
            assert_eq!(states(&app, "home"), seq + 1);
            assert_eq!(states(&app, "shell"), seq + shell);
            deliveries.push(states(&app, board));
        }
        app.recover_shell(&mut runtime)?;
        deliveries.push(states(&app, board));
        let retired = app.shell();
        app.reload_with(&mut runtime, sources(delay)?, |_, _| Ok(()))?;
        assert!(runtime.scene(retired).is_err());
        assert_eq!(states(&app, board), 1);
        let current = app.shell();
        app.close(&mut runtime);
        assert!(runtime.scene(current).is_err());
        // Count deliveries instead of assuming a wall-clock threshold on busy machines.
        assert_eq!(deliveries, [1, 1, 1, 1, 2, 3]);
    }
    Ok(())
}
