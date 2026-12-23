//! Ordinary Workspace dispatch, one Runtime, no debugger or mocked transport.
use cavetto_foundation_host::{Sources, Workspace};
use cavetto_spidermonkey::Runtime;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

fn sources(delay: u32) -> Result<Sources, String> {
    board_sources(delay, "", false)
}

fn board_sources(delay: u32, setup: &str, node: bool) -> Result<Sources, String> {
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
        BOARD_SETUP
        "#
        .replace(
            "BOARD_SETUP",
            if role == "staging-board" { setup } else { "" },
        )
        .replace("ROLE", role)
        .replace("IDS", &ids.to_string())
        .replace("DELAY", &delay.to_string())
    });
    let packages = roles
        .into_iter()
        .zip(&scripts)
        .map(|(role, source)| {
            let manifest = json!({
                "node_compat": node && role == "staging-board",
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

fn click_home(app: &mut Workspace, runtime: &mut Runtime, seq: u32) -> Result<(), String> {
    let scene = app.scene();
    let node = scene.find_by_public_id("home").unwrap();
    let click = serde_json::from_value(json!({
        "event_id":seq, "event_type":"click", "target_node_id":node,
        "window_id":"test", "scene_revision":scene.revision(), "phase":"target",
        "value":null, "pointer_capture":false, "sequence":seq, "timestamp_monotonic_ns":0
    }))
    .unwrap();
    let home = states(app, "home");
    let shell = states(app, "shell");
    app.dispatch(runtime, &[click])?;
    assert_eq!(
        app.scene().node(node).unwrap().attrs["label"],
        seq.to_string()
    );
    assert_eq!(states(app, "home"), home + 1);
    assert_eq!(states(app, "shell"), shell + 1);
    Ok(())
}

#[test]
fn broken_candidate_keeps_live_sibling_and_its_receipts() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().join("vm"), Duration::from_secs(3))?;
    let mut app = Workspace::start(&mut runtime, sources(0)?, dir.path().join("data"))?;
    click_home(&mut app, &mut runtime, 1)?;
    let original = app.shell();
    let before = app.scene().clone();
    let broken = board_sources(0, "throw new Error('broken board candidate');", false)?;
    let error = app
        .reload_with::<()>(&mut runtime, broken, |_, _| {
            panic!("broken candidate staged")
        })
        .unwrap_err();
    assert!(error.contains("broken board candidate"), "{error}");
    assert_eq!(app.shell(), original);
    assert!(app.scene().same_snapshot(&before));
    click_home(&mut app, &mut runtime, 2)?;
    assert_eq!(states(&app, "staging-board"), 1);
    app.close(&mut runtime);
    Ok(())
}

#[cfg(feature = "node-compat")]
#[test]
fn exited_candidate_and_later_timer_exit_do_not_block_home() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().join("vm"), Duration::from_secs(10))?;
    let (wake, ready) = std::sync::mpsc::channel();
    runtime.configure_node_apps(
        |_| {
            Some(cavetto_spidermonkey::NodeConfig::sandboxed(include_str!(
                "../../../tools/node-compat/dist/bootstrap.js"
            )))
        },
        move |target| {
            let _ = wake.send(target);
        },
    );
    let board = |setup| board_sources(0, setup, true);
    let mut app = Workspace::start(&mut runtime, board("")?, dir.path().join("data"))?;
    let original = app.shell();
    let before = app.scene().clone();
    let error = app
        .reload_with::<()>(&mut runtime, board("process.exit(1);")?, |_, _| {
            panic!("exited candidate staged")
        })
        .unwrap_err();
    assert!(error.contains("retired generation"), "{error}");
    assert_eq!(app.shell(), original);
    assert!(app.scene().same_snapshot(&before));
    click_home(&mut app, &mut runtime, 1)?;
    let timed = board("setTimeout(() => process.exit(17), 1);")?;
    app.reload_with(&mut runtime, timed, |_, _| Ok(()))?;
    assert!(runtime.scene(original).is_err());
    let target = ready.recv_timeout(Duration::from_secs(5)).unwrap();
    let frame = runtime.scene(target)?.clone();
    assert!(runtime.pump_node_ready(target)?);
    assert_eq!(runtime.node_exit_code(target)?, Some(17));
    assert!(runtime.subject(target).is_err());
    assert!(runtime.scene(target)?.same_snapshot(&frame));
    // No scene revision change, so the owner has no new frame to synchronize.
    click_home(&mut app, &mut runtime, 2).expect("Home after Board exit");
    app.recover_shell(&mut runtime)
        .expect("refresh must exclude an exited companion");
    assert_eq!(states(&app, "staging-board"), 1);
    click_home(&mut app, &mut runtime, 3)?;
    app.reload_with(&mut runtime, board("")?, |_, _| Ok(()))?;
    assert!(!runtime.pump_node_ready(target)?);
    assert!(runtime.scene(target).is_err());
    assert_eq!(states(&app, "staging-board"), 1);
    click_home(&mut app, &mut runtime, 4)?;
    app.close(&mut runtime);
    Ok(())
}
