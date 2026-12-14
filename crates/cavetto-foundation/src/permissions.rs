//! Exercise unauthorized requests that the bundled UI never offers. The
//! integration example separately drives the actual release bundles.
use super::*;
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

// Test providers run inside the normal SpiderMonkey workers. Every provider
// deliberately reuses local button 2. A click forwards its value as a request,
// so both legitimate and disallowed requests cross the normal drain boundary.
fn provider(name: &str) -> Bundle {
    let script = r#"
        const role = "ROLE";
        if (__cavettoCapabilityCall("os.health", "probe").status !== "denied")
            throw Error("unexpected global privilege");
        const batch = [
            ["create", 1, "fragment", "", ""],
            ["create", 2, "element", "button", ""],
            ["attr", 2, "id", role], ["event", 2, "click", true], ["insert", 1, 2, null]
        ];
        if (role === "shell") batch.push(
            ["create", 3, "element", "column", ""],
            ["attr", 3, "id", "app-surface"], ["insert", 1, 3, null]);
        cavettoEmit(JSON.stringify(batch));
        let request = null;
        globalThis.__cavettoDispatchEvent = ([event]) => { request = event.value; };
        globalThis.__cavettoReceive = message => {
            if (message.type === "state") {
                if (role !== "file-manager" && ["task", "receipt", "picker", "files"]
                        .some(field => field in message.value))
                    throw Error("Files state leaked to " + role);
                return "null";
            }
            if (message.type !== "drain") throw Error("bad message");
            const value = request;
            request = null;
            return JSON.stringify(value);
        };
    "#
    .replace("ROLE", name);
    let manifest = json!({
        "artifact_id": format!("{name}:release"),
        "artifact_digest": format!("{:x}", Sha256::digest(script.as_bytes())),
    });
    Bundle::from_trusted_manifest(&manifest.to_string(), script).unwrap()
}

fn send(
    app: &mut Workspace,
    core: &mut Runtime,
    owner: usize,
    request: Value,
) -> Result<(), String> {
    let scene = app.scene();
    let node = scene
        .find_by_public_id(APPS[owner])
        .expect("provider mounted");
    assert_eq!(node, ((owner as u64) << 32) | 2);
    let input = serde_json::from_value(json!({
        "event_id": 1, "event_type": "click", "target_node_id": node,
        "window_id": "test", "scene_revision": scene.revision(), "phase": "target",
        "value": request, "pointer_capture": false, "sequence": 1, "timestamp_monotonic_ns": 0
    }))
    .unwrap();
    app.dispatch(core, &[input])
}

#[test]
fn only_the_mounted_provider_can_exercise_its_own_authority() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let sources = Sources {
        bundles: APPS.into_iter().map(provider).collect(),
        articles: storage::parse_feed(include_str!("../../../apps/foundation/welcome.xml"))?,
    };
    let article = sources.articles[0].id.clone();
    let other = sources.articles[1].id.clone();
    let mut core = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut core, sources, root.clone())?;
    let targets = app.targets;
    let denied = |app: &mut Workspace, core: &mut Runtime, owner, request| {
        let revision = app.scene().revision();
        let err = send(app, core, owner, request).unwrap_err();
        assert_eq!(err, "operation denied for this provider or task state");
        assert_eq!(app.scene().revision(), revision);
    };
    denied(
        &mut app,
        &mut core,
        SHELL,
        json!({"action":"collect","id":article}),
    );
    denied(
        &mut app,
        &mut core,
        READER,
        json!({"action":"collect","id":"unknown"}),
    );
    assert!(!root.join("board.json").exists());
    send(
        &mut app,
        &mut core,
        READER,
        json!({"action":"collect","id":article}),
    )?;
    denied(
        &mut app,
        &mut core,
        BOARD,
        json!({"action":"save_as","id":other}),
    );
    assert!(app.picker.is_none());
    send(
        &mut app,
        &mut core,
        BOARD,
        json!({"action":"save_as","id":article}),
    )?;
    denied(&mut app, &mut core, SHELL, json!({"action":"documents"}));
    denied(
        &mut app,
        &mut core,
        FILES,
        json!({"action":"remove","id":article}),
    );
    assert_eq!(app.picker.as_ref().map(|p| p.article), Some(0));
    assert_eq!(app.board.as_slice(), std::slice::from_ref(&article));
    send(&mut app, &mut core, SHELL, json!({"action":"reader"}))?;
    send(&mut app, &mut core, SHELL, json!({"action":"files"}))?;
    assert_eq!(
        send(&mut app, &mut core, FILES, json!({"action":"documents"})).unwrap_err(),
        "no save request"
    );
    assert!(matches!(app.receipt, Some(Receipt::Cancelled)));
    assert!(!app.saving());

    // Hold a real lock through cancellation. A provider that learns the exact
    // task ID still cannot act for Files, and Files cannot reuse an old ID.
    let guard = fs::File::create(root.join(".save.lock")).unwrap();
    guard.lock().unwrap();
    let mut previous = None;
    for _ in 0..2 {
        send(&mut app, &mut core, SHELL, json!({"action":"board"}))?;
        send(
            &mut app,
            &mut core,
            BOARD,
            json!({"action":"save_as","id":article}),
        )?;
        send(&mut app, &mut core, FILES, json!({"action":"documents"}))?;
        let id = app.snapshot.unwrap().id;
        if let Some(old) = previous {
            assert_ne!(old, id);
            assert_eq!(
                send(
                    &mut app,
                    &mut core,
                    FILES,
                    json!({"action":"stop","id":old})
                )
                .unwrap_err(),
                "stale save task"
            );
        }
        let cancel = json!({"action":"stop","id":id});
        denied(&mut app, &mut core, SHELL, cancel.clone());
        send(&mut app, &mut core, SHELL, json!({"action":"reader"}))?;
        denied(&mut app, &mut core, READER, cancel.clone());
        send(&mut app, &mut core, SHELL, json!({"action":"board"}))?;
        denied(&mut app, &mut core, BOARD, cancel.clone());
        send(&mut app, &mut core, SHELL, json!({"action":"files"}))?;
        assert_eq!(
            app.task.as_ref().unwrap().progress.snapshot().phase,
            task::Phase::Waiting
        );
        send(&mut app, &mut core, FILES, cancel)?;
        let deadline = Instant::now() + Duration::from_secs(10);
        while app.saving() {
            assert!(Instant::now() < deadline, "cancel timed out");
            app.poll(&mut core)?;
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(matches!(app.receipt, Some(Receipt::Cancelled)));
        assert!(storage::files(&root).unwrap().is_empty());
        assert!(!root.join("last-save.json").exists());
        previous = Some(id);
    }
    send(&mut app, &mut core, SHELL, json!({"action":"board"}))?;
    send(
        &mut app,
        &mut core,
        BOARD,
        json!({"action":"save_as","id":article}),
    )?;
    let c = &mut app.collaboration;
    c.exchange.revoke(&c.board, &c.files, Operation::Save, 1);
    send(&mut app, &mut core, FILES, json!({"action":"documents"}))?;
    assert!(matches!(app.receipt, Some(Receipt::Failed { .. })));
    assert!(!app.saving() && app.picker.is_none());
    assert!(storage::files(&root).unwrap().is_empty());
    app.close(&mut core);
    for target in targets {
        assert!(core.scene(target).is_err());
        assert!(core.message(target, &json!({"type":"drain"})).is_err());
    }
    Ok(())
}
