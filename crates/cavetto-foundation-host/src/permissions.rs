//! Exercise unauthorized requests that the bundled UI never offers. The
//! integration example separately drives the actual release bundles.
use super::*;
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

#[test]
fn bundled_release_validates_roles_and_uses_the_embedded_welcome_feed() {
    let source = "void 0";
    let packages = || {
        APPS.into_iter()
            .map(|role| {
                let manifest = json!({
                    "artifact_id": format!("{role}:release"),
                    "artifact_digest": sha256_hex(source.as_bytes()),
                });
                (source, manifest.to_string())
            })
            .collect::<Vec<_>>()
    };
    let release = Sources::bundled_release(packages(), vec![], None).unwrap();
    let welcome =
        storage::parse_feed(include_str!("../../../apps/foundation/welcome.xml")).unwrap();
    assert_eq!(release.articles[0].id, welcome[0].id);
    let mut swapped = packages();
    swapped.swap(BOARD, FILES);
    assert!(Sources::bundled_release(swapped, vec![], None).is_err());
    let tmp = tempfile::tempdir().unwrap();
    let missing = tmp.path().join("missing.xml");
    assert!(Sources::installed_with_skins(packages(), vec![], &missing).is_err());
}

// Test providers run inside the normal SpiderMonkey workers. Every provider
// deliberately reuses local button 2. A click forwards its value as a request,
// so both legitimate and disallowed requests cross the normal drain boundary.
fn provider(name: &str) -> Bundle {
    provider_with_buttons(name, &[])
}

pub(super) fn provider_with_buttons(name: &str, buttons: &[&str]) -> Bundle {
    versioned_provider(name, buttons, None)
}

fn versioned_provider(name: &str, buttons: &[&str], version: Option<u64>) -> Bundle {
    installed_provider(name, buttons, version, None)
}

fn installed_provider(
    name: &str,
    buttons: &[&str],
    version: Option<u64>,
    installation: Option<&str>,
) -> Bundle {
    provider_script(name, buttons, version, installation, "")
}

fn provider_script(
    name: &str,
    buttons: &[&str],
    version: Option<u64>,
    installation: Option<&str>,
    setup: &str,
) -> Bundle {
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
        BUTTONS.forEach((id, offset) => {
            const node = 4 + offset;
            batch.push(["create", node, "element", "button", ""],
                ["attr", node, "id", id], ["event", node, "click", true],
                ["insert", 1, node, null]);
        });
        cavettoEmit(JSON.stringify(batch));
        const documentChannel = role === "staging-board" ? "board_document"
            : role === "books" ? "book_excerpt_document" : null;
        const documents = documentChannel ? new cavettoBoardDocumentFixture.BoardDocumentTransport() : null;
        let request = null;
        globalThis.__cavettoDispatchEvent = ([event]) => { request = event.value; };
        globalThis.__cavettoReceive = message => {
            if (role === "books" && message.type === "book_export_excerpt")
                return JSON.stringify(cavettoBoardDocumentFixture.formatBookExport(message.value));
            if (documents && message.type === documentChannel) return JSON.stringify(documents.receive(message.value));
            if (message.type === "state") {
                if (message.value.workspace?.findRequest && role !== "shell")
                    throw Error("Find command leaked to " + role);
                if (role !== "file-manager" && (["task", "picker", "files"]
                        .some(field => field in message.value) ||
                        (["reader", "board", "shell"].includes(role) && "receipt" in message.value)))
                    throw Error("Files state leaked to " + role);
                return "null";
            }
            if (message.type !== "drain") throw Error("bad message");
            const value = request;
            request = null;
            return JSON.stringify(value);
        };
    "#;
    let fixture = if name == APPS[BOARD] || name == APPS[BOOKS] { board_document_fixture() } else { "" };
    let script = format!("{fixture}\n{setup}\n{script}").replace("ROLE", name)
        .replace("BUTTONS", &json!(buttons).to_string());
    let manifest = json!({
        "node_compat": !setup.is_empty(),
        "artifact_id": format!("{name}:release"),
        "artifact_digest": format!("{:x}", Sha256::digest(script.as_bytes())),
        "version": version,
        "installation": installation,
    });
    Bundle::from_trusted_manifest(&manifest.to_string(), script).unwrap()
}

fn board_document_fixture() -> &'static str {
    let output = include_str!("../../../tests/fixtures/board-document.runtime.js");
    let manifest: Value = serde_json::from_str(include_str!("../../../tests/fixtures/board-document.runtime.js.json")).unwrap();
    assert_eq!(sha256_hex(output.as_bytes()), manifest["digest"], "Board model fixture bytes changed");
    for (path, source) in [
        ("tests/fixtures/board-model-entry.ts", include_bytes!("../../../tests/fixtures/board-model-entry.ts").as_slice()),
        ("apps/foundation/board-document.ts", include_bytes!("../../../apps/foundation/board-document.ts").as_slice()),
        ("apps/foundation/board-document-transport.ts", include_bytes!("../../../apps/foundation/board-document-transport.ts").as_slice()),
        ("apps/foundation/source-excerpt.ts", include_bytes!("../../../apps/foundation/source-excerpt.ts").as_slice()),
    ] { assert_eq!(sha256_hex(source), manifest["modules"][path], "stale Board fixture; run node tools/build-board-model-fixture.mjs"); }
    output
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
        default_feed: true,
        bundles: APPS.into_iter().map(provider).collect(),
        skins: std::collections::BTreeMap::new(),
        articles: storage::parse_feed(include_str!("../../../apps/foundation/welcome.xml"))?,
    };
    let article = sources.articles[0].id.clone();
    let other = sources.articles[1].id.clone();
    let mut core = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut core, sources, root.clone())?;
    let targets: Vec<_> = app.apps.values().map(|app| app.target).collect();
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
        SHELL,
        json!({"action":"read_collected","id":article}),
    );
    denied(
        &mut app,
        &mut core,
        BOARD,
        json!({"action":"read_collected","id":other}),
    );
    denied(
        &mut app,
        &mut core,
        BOARD,
        json!({"action":"read_collected","id":"unknown"}),
    );
    send(
        &mut app,
        &mut core,
        BOARD,
        json!({"action":"read_collected","id":article}),
    )?;
    assert_eq!(app.active, READER);
    send(&mut app, &mut core, SHELL, json!({"action":"board"}))?;
    assert_eq!(app.active, BOARD);
    denied(
        &mut app,
        &mut core,
        BOARD,
        json!({"action":"save_as","id":other}),
    );
    denied(
        &mut app,
        &mut core,
        BOARD,
        json!({"action":"remove","id":other}),
    );
    denied(&mut app, &mut core, BOARD, json!({"action":"retry_board"}));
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
    assert_eq!(app.picker.as_ref().map(|p| p.title.as_str()), Some(app.articles[0].title.as_str()));
    assert_eq!(app.board.as_slice(), std::slice::from_ref(&article));
    assert!(!root.join("board.json").exists());
    assert!(app
        .core
        .data_dir(&app.apps[&BOARD].subject)?
        .join("board.json")
        .is_file());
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
        let id = app.snapshot.as_ref().unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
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
        let save_id = app
            .active_task
            .as_ref()
            .expect("active save task")
            .0
            .clone();
        let files_sub = app.apps[&FILES].subject.clone();
        let snap = app
            .core
            .tasks()
            .snapshot(&files_sub, &save_id)
            .expect("task snapshot");
        assert!(!snap.is_terminal());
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
        assert!(!app
            .core
            .data_dir(&app.apps[&FILES].subject)?
            .join("last-save.json")
            .exists());
        previous = Some(id);
    }
    drop(guard);
    // A valid Exchange delegation cannot override the provider's OS policy.
    send(&mut app, &mut core, SHELL, json!({"action":"board"}))?;
    send(
        &mut app,
        &mut core,
        BOARD,
        json!({"action":"save_as","id":article}),
    )?;
    let files_sub = app.apps[&FILES].subject.clone();
    let before = app.core.tasks().history(&files_sub)?;
    app.core
        .gateway(&files_sub)?
        .set_os_denied(files_sub.generation(), "file.picker", true)?;
    send(&mut app, &mut core, FILES, json!({"action":"documents"}))?;
    assert_eq!(app.status, "Save access expired or denied");
    assert!(matches!(app.receipt, Some(Receipt::Failed { .. })));
    assert!(!app.saving() && app.picker.is_none());
    assert_eq!(app.core.tasks().history(&files_sub)?, before);
    assert!(storage::files(&root).unwrap().is_empty());
    app.core
        .gateway(&files_sub)?
        .set_os_denied(files_sub.generation(), "file.picker", false)?;

    send(&mut app, &mut core, SHELL, json!({"action":"board"}))?;
    send(
        &mut app,
        &mut core,
        BOARD,
        json!({"action":"save_as","id":article}),
    )?;
    let board_sub = app.apps[&BOARD].subject.clone();
    app.core
        .exchange()
        .revoke(&board_sub, &files_sub, Operation::Save, 1);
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

#[test]
fn cancelled_waiter_preserves_the_last_receipt_and_reload_verifies_it() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("apps/foundation");
    let spaces = Workspace::native_spaces(home.clone(), dir.path().join("system"))?;
    let sources = || Sources {
        default_feed: true,
        bundles: APPS.into_iter().map(provider).collect(),
        skins: BTreeMap::new(),
        articles: storage::parse_feed(include_str!("../../../apps/foundation/welcome.xml"))
            .unwrap(),
    };
    let story = sources().articles.remove(0);
    let mut runtime = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut runtime, sources(), spaces.clone())?;
    let wait = |app: &mut Workspace, runtime: &mut Runtime| -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        while app.saving() {
            assert!(Instant::now() < deadline, "save did not finish");
            app.poll(runtime)?;
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    };
    send(
        &mut app,
        &mut runtime,
        READER,
        json!({"action":"collect","id":story.id}),
    )?;
    send(
        &mut app,
        &mut runtime,
        BOARD,
        json!({"action":"save_as","id":story.id}),
    )?;
    send(&mut app, &mut runtime, FILES, json!({"action":"archive"}))?;
    wait(&mut app, &mut runtime)?;
    let file = match &app.receipt {
        Some(Receipt::Saved {
            file,
            sha256,
            bytes,
        }) => {
            assert_eq!(sha256, &story.id);
            assert_eq!(*bytes, story.bytes.len());
            assert!(file.starts_with("Archive/"));
            home.join(file)
        }
        other => panic!("expected verified save, got {other:?}"),
    };
    assert_eq!(fs::read(&file).unwrap(), story.bytes);
    let state = app
        .core
        .data_dir(&app.apps[&FILES].subject)?
        .join("last-save.json");
    let original = fs::read(&state).unwrap();
    let lease = fs::File::options()
        .read(true)
        .write(true)
        .open(home.join(".save.lock"))
        .unwrap();
    lease.lock().unwrap();
    send(&mut app, &mut runtime, SHELL, json!({"action":"board"}))?;
    send(
        &mut app,
        &mut runtime,
        BOARD,
        json!({"action":"save_as","id":story.id}),
    )?;
    send(&mut app, &mut runtime, FILES, json!({"action":"documents"}))?;
    assert!(app.saving());
    assert!(app
        .reload_with(&mut runtime, sources(), |_, _| Ok(()))
        .is_err());
    assert_eq!(fs::read(&state).unwrap(), original);
    let id = app.snapshot.as_ref().unwrap()["id"].clone();
    send(
        &mut app,
        &mut runtime,
        FILES,
        json!({"action":"stop","id":id}),
    )?;
    wait(&mut app, &mut runtime)?;
    assert!(matches!(app.receipt, Some(Receipt::Cancelled)));
    assert_eq!(fs::read(&state).unwrap(), original);
    drop(lease);
    app.close(&mut runtime);

    let mut app = Workspace::start_with_spaces(&mut runtime, sources(), spaces)?;
    assert!(matches!(app.receipt, Some(Receipt::Saved { .. })));
    fs::write(&file, b"edited outside the application").unwrap();
    app.reload_with(&mut runtime, sources(), |_, _| Ok(()))?;
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));
    assert_eq!(fs::read(&file).unwrap(), b"edited outside the application");
    assert_eq!(fs::read(&state).unwrap(), original);
    fs::write(&state, b"{").unwrap();
    app.reload_with(&mut runtime, sources(), |_, _| Ok(()))?;
    assert!(matches!(app.receipt, Some(Receipt::Unknown)));
    assert_eq!(fs::read(&state).unwrap(), b"{");
    send(&mut app, &mut runtime, SHELL, json!({"action":"board"}))?;
    app.close(&mut runtime);
    Ok(())
}

fn test_skin_bundle(artifact: &str, include_aux: bool) -> Bundle {
    test_skin_bundle_with_state(artifact, include_aux, "")
}

fn test_skin_bundle_with_state(artifact: &str, include_aux: bool, state: &str) -> Bundle {
    let aux = if include_aux {
        r#"["create", 4, "element", "column", ""], ["attr", 4, "id", "aux-surface"], ["insert", 1, 4, null],"#
    } else {
        ""
    };
    let script = format!(
        r#"
        const batch = [
            ["create", 1, "fragment", "", ""],
            ["create", 2, "element", "button", ""],
            ["attr", 2, "id", "shell"], ["event", 2, "click", true], ["insert", 1, 2, null],
            ["create", 3, "element", "column", ""],
            ["attr", 3, "id", "app-surface"], ["insert", 1, 3, null],
            {aux}
        ];
        cavettoEmit(JSON.stringify(batch));
        let request = null;
        globalThis.__cavettoDispatchEvent = ([event]) => {{ request = event.value; }};
        globalThis.__cavettoReceive = message => {{
            if (message.type === "state") {{
                {state}
                return "null";
            }}
            if (message.type !== "drain") throw Error("bad message");
            const value = request;
            request = null;
            return JSON.stringify(value);
        }};
    "#
    );
    let manifest = json!({
        "artifact_id": format!("{artifact}:release"),
        "artifact_digest": format!("{:x}", Sha256::digest(script.as_bytes())),
    });
    Bundle::from_trusted_manifest(&manifest.to_string(), script).unwrap()
}

#[test]
fn native_vm_storage_belongs_to_the_installed_sandbox_across_restarts() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("apps/foundation");
    let system = dir.path().join("system");
    let spaces = Workspace::native_spaces(home.clone(), system.clone())?;
    let sources = || Sources {
        default_feed: true,
        bundles: APPS.into_iter().map(provider).collect(),
        skins: BTreeMap::new(),
        articles: storage::parse_feed(include_str!("../../../apps/foundation/welcome.xml")).unwrap(),
    };
    let mut runtime = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    for _ in 0..2 {
        let mut workspace =
            Workspace::start_with_spaces(&mut runtime, sources(), spaces.clone())?;
        assert!(workspace.core.recovery_issues().is_empty());
        assert!(workspace.receipt.is_none());
        assert_eq!(workspace.root, home);
        assert_eq!(workspace.core.spaces(), &spaces);
        workspace.reload_with(&mut runtime, sources(), |_, _| Ok(()))?;
        for role in APPS {
            let path = workspace.core.app_sandbox_dir(role)?;
            assert_eq!(path.parent(), Some(spaces.sandbox_root.as_path()));
            assert!(path.join("storage").is_dir());
            assert!(path.join("grant-owner").is_file());
        }
        workspace.close(&mut runtime);
        let count_dirs = |path: &Path| {
            fs::read_dir(path)
                .unwrap()
                .map(Result::unwrap)
                .filter(|entry| entry.file_type().unwrap().is_dir())
                .count()
        };
        assert_eq!(count_dirs(&system.join("installs")), APPS.len());
        assert_eq!(count_dirs(&spaces.sandbox_root), APPS.len());
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn source_generation_rejects_a_redirected_storage_directory() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let app = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(other.path(), app.path().join("storage")).unwrap();
    let mut runtime = Runtime::new(dir.path().to_owned(), Duration::from_secs(3))?;
    runtime
        .activate_in_sandbox(provider("shell"), &[], app.path().to_owned())
        .expect_err("storage must remain in the trusted sandbox");
    assert_eq!(other.path().read_dir().unwrap().count(), 0);
    Ok(())
}

#[cfg(unix)]
#[test]
fn files_panel_contains_only_authorized_names_and_survives_a_redirected_folder(
) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("apps/foundation");
    let spaces = Workspace::native_spaces(home.clone(), dir.path().join("system"))?;
    let mut runtime = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let sources = Sources {
        default_feed: true,
        bundles: APPS.into_iter().map(provider).collect(),
        skins: BTreeMap::new(),
        articles: storage::parse_feed(include_str!("../../../apps/foundation/welcome.xml"))?,
    };
    let mut app = Workspace::start_with_spaces(&mut runtime, sources, spaces)?;
    let docs = home.join("Documents");
    fs::create_dir(&docs).unwrap();
    fs::write(docs.join("article-not-a-public-reference.txt"), b"data").unwrap();
    fs::write(docs.join("article-0123456789abcdef.txt"), b"article").unwrap();
    let imports = home.join("Imports");
    fs::create_dir(&imports).unwrap();
    fs::write(imports.join("江上.TXT"), b"book").unwrap();
    fs::write(imports.join("maple.png"), b"image").unwrap();
    let payload = app.provider_payload(FILES)?.unwrap();
    assert_eq!(
        payload["files"],
        json!([
            "Documents/article-0123456789abcdef.txt",
            "Imports/maple.png",
            "Imports/江上.TXT"
        ])
    );
    assert_eq!(payload["storage"]["cavetto_home"]["file_count"], 4);
    let serialized = payload.to_string();
    assert!(!serialized.contains("not-a-public-reference"));
    assert!(!serialized.contains("sandbox_dir") && !serialized.contains("sha256"));
    let private = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(private.path(), home.join("Archive")).unwrap();
    send(&mut app, &mut runtime, SHELL, json!({"action":"files"}))?;
    let denied = app.provider_payload(FILES)?.unwrap();
    assert!(denied["listError"].is_string());
    assert_eq!(denied["files"], json!([]));
    let revision = app.scene().revision();
    // Neither extra fields nor a message drained from an unrelated button
    // can produce an OS prompt, even from the Files provider itself.
    for request in [
        json!({"action":"import_files","path":"/tmp/private.txt"}),
        json!({"action":"open_home_folder","path":"/"}),
        json!({"action":"import_files"}),
        json!({"action":"open_home_folder"}),
        json!({"action":"cancel_import"}),
    ] {
        assert!(send(&mut app, &mut runtime, FILES, request).is_err());
        assert_eq!(app.scene().revision(), revision);
        assert!(app.library.request.is_none());
    }
    for action in ["import_files", "open_home_folder", "cancel_import"] {
        assert!(serde_json::from_value::<Action>(json!({"action":action})).is_ok());
        assert!(
            serde_json::from_value::<Action>(json!({"action":action,"path":"private"})).is_err()
        );
    }
    let files = app.apps[&FILES].subject.clone();
    app.core
        .gateway(&files)?
        .set_os_denied(files.generation(), "file.picker", true)?;
    let os_denied = app.provider_payload(FILES)?.unwrap();
    assert_eq!(os_denied["canImportFiles"], false);
    assert_eq!(os_denied["canOpenHome"], false);
    send(&mut app, &mut runtime, SHELL, json!({"action":"reader"}))?;
    assert_eq!(app.active, READER);
    assert!(private.path().read_dir().unwrap().next().is_none());
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn replaceable_skin_rollback_and_multi_root_deck_isolation() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let root_broken = dir.path().join("broken");
    let articles = storage::parse_feed(include_str!("../../../apps/foundation/welcome.xml"))?;
    let article = articles[0].id.clone();

    let mut core = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let broken_sources = Sources {
        default_feed: true,
        bundles: APPS.into_iter().map(provider).collect(),
        skins: BTreeMap::new(),
        articles: articles.clone(),
    }
    .with_skin("shell-deck", test_skin_bundle("shell-deck", false));
    let mut broken = Workspace::start(&mut core, broken_sources, root_broken)?;

    // Reject candidate shell-deck missing aux-surface and reject "bad" skin probe cleanly.
    let before_rev = broken.scene().revision();
    assert!(
        send(
            &mut broken,
            &mut core,
            SHELL,
            json!({"action": "switch_skin", "skin": "deck"})
        )
        .is_err()
    );
    assert_eq!(broken.skin(), cavetto_core::presentation::Skin::columns());
    assert_eq!(broken.scene().revision(), before_rev);
    assert!(broken.scene().find_by_public_id(APPS[READER]).is_some());

    assert_eq!(
        send(
            &mut broken,
            &mut core,
            SHELL,
            json!({"action": "switch_skin", "skin": "bad"})
        )
        .unwrap_err(),
        "skin probe rejected"
    );
    assert_eq!(broken.skin(), cavetto_core::presentation::Skin::columns());
    assert_eq!(broken.scene().revision(), before_rev);
    broken.close(&mut core);

    // Valid shell-deck mounts both app-surface (Reader) and aux-surface (Board) concurrently.
    let root_deck = dir.path().join("deck");
    let deck_sources = Sources {
        default_feed: true,
        bundles: APPS.into_iter().map(provider).collect(),
        skins: BTreeMap::new(),
        articles,
    }
    .with_skin("shell-deck", test_skin_bundle("shell-deck", true));
    let mut deck = Workspace::start(&mut core, deck_sources, root_deck.clone())?;
    let standard_shell = deck.shell();
    let provider_targets = |deck: &Workspace| {
        deck.apps
            .values()
            .skip(1)
            .map(|app| app.target)
            .collect::<Vec<_>>()
    };
    let providers = provider_targets(&deck);

    // A valid candidate whose preference cannot commit must leave every
    // existing mount operational. A directory is unwritable as a normal file
    // even when this test runs as a privileged user.
    let preference = root_deck.join("presentation/shell.json");
    fs::remove_file(&preference).unwrap();
    fs::create_dir(&preference).unwrap();
    send(
        &mut deck,
        &mut core,
        SHELL,
        json!({"action": "switch_skin", "skin": "deck"}),
    )
    .expect_err("a failed preference write must reject the switch");
    assert_eq!(deck.shell(), standard_shell);
    assert_eq!(deck.skin(), Skin::columns());
    send(&mut deck, &mut core, SHELL, json!({"action":"reader"}))?;
    fs::remove_dir(&preference).unwrap();

    send(
        &mut deck,
        &mut core,
        SHELL,
        json!({"action": "switch_skin", "skin": "deck"}),
    )?;
    assert_eq!(deck.skin(), cavetto_core::presentation::Skin::deck());
    assert!(core.scene(standard_shell).is_err());
    assert_eq!(provider_targets(&deck), providers);
    assert!(deck.scene().find_by_public_id("app-surface").is_some());
    assert!(deck.scene().find_by_public_id("aux-surface").is_some());

    let reader_node = deck
        .scene()
        .find_by_public_id(APPS[READER])
        .expect("reader mounted in app-surface");
    let board_node = deck
        .scene()
        .find_by_public_id(APPS[BOARD])
        .expect("board mounted in aux-surface");
    assert_eq!(reader_node, ((READER as u64) << 32) | 2);
    assert_eq!(board_node, ((BOARD as u64) << 32) | 2);
    assert!(deck.scene().find_by_public_id(APPS[FILES]).is_none());

    // Reader action keeps Reader primary in Deck skin while updating mounted Board companion.
    send(
        &mut deck,
        &mut core,
        READER,
        json!({"action": "collect", "id": article}),
    )?;
    assert_eq!(deck.active, READER);
    assert!(deck.scene().find_by_public_id(APPS[BOARD]).is_some());

    // Board in aux-surface can initiate save_as directly without switching primary active view,
    // while unauthorized cross-provider operations remain blocked.
    assert_eq!(
        send(
            &mut deck,
            &mut core,
            SHELL,
            json!({"action": "collect", "id": article})
        )
        .unwrap_err(),
        "operation denied for this provider or task state"
    );
    assert_eq!(
        send(
            &mut deck,
            &mut core,
            READER,
            json!({"action": "save_as", "id": article})
        )
        .unwrap_err(),
        "operation denied for this provider or task state"
    );
    send(
        &mut deck,
        &mut core,
        BOARD,
        json!({"action": "save_as", "id": article}),
    )?;
    assert!(deck.picker.is_some());
    assert_eq!(deck.active, FILES);
    assert!(deck.scene().find_by_public_id(APPS[FILES]).is_some());
    assert!(deck.scene().find_by_public_id(APPS[BOARD]).is_some());
    assert!(deck.scene().find_by_public_id(APPS[READER]).is_none());

    // A normal return also replaces only the shell. The pending Files
    // confirmation remains bound to the same generation.
    let previous_deck = deck.shell();
    send(
        &mut deck,
        &mut core,
        SHELL,
        json!({"action": "switch_skin", "skin": "columns"}),
    )?;
    assert!(core.scene(previous_deck).is_err());
    assert_eq!(provider_targets(&deck), providers);
    assert!(deck.picker.is_some());
    assert!(deck.scene().find_by_public_id("aux-surface").is_none());
    send(
        &mut deck,
        &mut core,
        SHELL,
        json!({"action": "switch_skin", "skin": "deck"}),
    )?;

    // Recover resets Skin back to default Columns layout and drops aux-surface companion.
    deck.recover_shell(&mut core)?;
    assert_eq!(deck.skin(), cavetto_core::presentation::Skin::columns());
    assert!(deck.scene().find_by_public_id("aux-surface").is_none());
    assert!(deck.scene().find_by_public_id(APPS[BOARD]).is_none());
    assert!(deck.scene().find_by_public_id(APPS[FILES]).is_some());
    send(&mut deck, &mut core, SHELL, json!({"action": "reader"}))?;
    assert!(deck.scene().find_by_public_id(APPS[READER]).is_some());

    deck.close(&mut core);
    Ok(())
}


#[test]
fn new_apps_actions_persist_export_cleanup_and_retain() -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let root = dir.path().join("library");
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]))
        .save(root.join("sample.png"))
        .map_err(|e| e.to_string())?;
    image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 255, 0, 255]))
        .save(root.join("sample2.png"))
        .map_err(|e| e.to_string())?;
    fs::write(root.join("notes.txt"), "First passage.\n\nSecond passage.\n")
        .map_err(|e| e.to_string())?;
    fs::write(root.join("notes2.txt"), "Another book.\n").map_err(|e| e.to_string())?;
    fs::write(root.join("clip.mp4"), b"not-a-real-video").map_err(|e| e.to_string())?;
    fs::write(root.join("clip2.mp4"), b"second clip").map_err(|e| e.to_string())?;

    let articles = storage::parse_feed(include_str!("../../../apps/foundation/welcome.xml"))?;
    let sources = || Sources {
        default_feed: true,
        bundles: APPS.into_iter().map(provider).collect(),
        skins: BTreeMap::new(),
        articles: articles.clone(),
    };
    let mut core = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut core, sources(), root.clone())?;

    assert_eq!(
        send(&mut app, &mut core, SHELL, json!({"action":"home_add","provider":"news"}))
            .unwrap_err(),
        "operation denied for this provider or task state"
    );
    assert_eq!(
        send(&mut app, &mut core, READER, json!({"action":"images_import","path":"sample.png"}))
            .unwrap_err(),
        "operation denied for this provider or task state"
    );
    let home_before = app.home.payload()["placements"].clone();
    let home_count = home_before.as_array().map(Vec::len).unwrap_or(0);

    send(&mut app, &mut core, SHELL, json!({"action":"home"}))?;
    assert_eq!(
        send(&mut app, &mut core, HOME, json!({"action":"images_import","path":"sample.png"}))
            .unwrap_err(),
        "operation denied for this provider or task state"
    );
    send(&mut app, &mut core, HOME, json!({"action":"home_add","provider":"news"}))?;
    send(&mut app, &mut core, HOME, json!({"action":"home_add","provider":"files"}))?;
    let home = app.home.payload();
    assert_eq!(home["placements"].as_array().map(Vec::len), Some(home_count + 2));
    let new_id = home["placements"][home_count + 1]["id"].as_u64().ok_or("home placement missing")?;
    send(&mut app, &mut core, HOME, json!({"action":"home_edit","edit":"earlier","id":new_id}))?;
    send(&mut app, &mut core, HOME, json!({"action":"home_edit","edit":"hide","id":new_id}))?;
    assert_eq!(app.home.payload()["placements"][home_count]["hidden"], true);
    send(&mut app, &mut core, HOME, json!({"action":"home_add","provider":"unknown"}))
        .expect_err("unknown provider rejected");

    send(&mut app, &mut core, SHELL, json!({"action":"images"}))?;
    send(&mut app, &mut core, IMAGES, json!({"action":"images_import","path":"sample.png"}))?;
    let image_payload = app.media.images.payload(&root);
    let image_id = image_payload["selected"].as_str().ok_or("image not selected")?.to_string();
    send(&mut app, &mut core, IMAGES, json!({"action":"images_edit","id":image_id,"edit":"rotate"}))?;
    send(&mut app, &mut core, IMAGES, json!({"action":"images_edit","id":image_id,"edit":"favorite"}))?;
    send(&mut app, &mut core, IMAGES, json!({"action":"images_tag","id":image_id,"tag":"trip"}))?;
    send(&mut app, &mut core, IMAGES, json!({"action":"images_export","id":image_id}))?;
    let home_root = app.core.home_root().to_path_buf();
    let exported = home_root.join(format!("Documents/images/image-{image_id}.png"));
    assert!(exported.is_file());
    send(&mut app, &mut core, IMAGES, json!({"action":"images_export","id":image_id}))?;
    assert_eq!(app.media.images.payload(&root)["receipt"]["status"], "conflict");
    send(&mut app, &mut core, IMAGES, json!({"action":"images_import","path":"sample2.png"}))?;
    let second_image = app.media.images.payload(&root)["items"]
        .as_array()
        .and_then(|items| items.iter().find(|item| item["id"] != image_id))
        .and_then(|item| item["id"].as_str())
        .ok_or("second image missing")?
        .to_string();
    send(&mut app, &mut core, IMAGES, json!({"action":"images_select","id":second_image}))?;
    assert_eq!(app.media.images.payload(&root)["selected"], second_image.as_str());
    send(&mut app, &mut core, IMAGES, json!({"action":"images_edit","id":second_image,"edit":"bogus"}))
        .expect_err("invalid image edit rejected");
    assert_eq!(app.media.images.status, "Cannot update this image. Check the selection and free space.");
    // Reject a valid tag at the private index, then retry on the same image.
    let index = app.core.data_dir(&app.apps[&IMAGES].subject)?.join("images.json");
    let saved = index.with_extension("saved");
    fs::rename(&index, &saved).unwrap();
    fs::create_dir(&index).unwrap();
    let toggle = json!({"action":"images_tag","id":second_image,"tag":"travel"});
    let error = send(&mut app, &mut core, IMAGES, toggle.clone()).unwrap_err();
    assert!(error.contains("invalid or oversized file"));
    let notice = "Could not save tags. Your draft is kept. Retry when storage is available.";
    assert_eq!(app.media.images.status, notice);
    assert_eq!(app.status, notice);
    fs::remove_dir(&index).unwrap();
    fs::rename(&saved, &index).unwrap();
    send(&mut app, &mut core, IMAGES, toggle)?;
    assert_eq!(app.media.images.status, "Image tags updated");
    let images = app.media.images.payload(&root);
    let item = images["items"].as_array().unwrap().iter().find(|item| item["id"] == second_image).unwrap();
    assert_eq!(item["tags"], json!(["travel"]));
    send(&mut app, &mut core, IMAGES, json!({"action":"images_tag","id":second_image,"tag":"x".repeat(33)}))
        .expect_err("overlong image tag rejected");
    send(&mut app, &mut core, IMAGES, json!({"action":"images_remove","id":second_image}))?;
    assert_eq!(app.media.images.payload(&root)["items"].as_array().map(Vec::len), Some(1));
    let cache_dir = app.core.app_cache_dir("images").map_err(|e| e.to_string())?;
    assert!(fs::read_dir(&cache_dir).unwrap().next().is_some());

    send(&mut app, &mut core, SHELL, json!({"action":"books"}))?;
    send(
        &mut app,
        &mut core,
        BOOKS,
        json!({"action":"books_import","path":"notes.txt"}),
    )?;
    send(
        &mut app,
        &mut core,
        BOOKS,
        json!({"action":"books_page","delta":1}),
    )?;
    let book_business = app
        .core
        .data_dir(&app.apps[&BOOKS].subject)
        .map_err(|e| e.to_string())?;
    let current_book = &app.media.books.payload(&root, &book_business)["current"];
    send(
        &mut app,
        &mut core,
        BOOKS,
        json!({"action":"books_bookmark","id":current_book["id"],"position":1,"bookmarks":[1]}),
    )?;
    send(
        &mut app,
        &mut core,
        BOOKS,
        json!({"action":"books_excerpt","revision":current_book["revision"],"position":1,"index":0}),
    )?;
    send(
        &mut app,
        &mut core,
        BOOKS,
        json!({"action":"books_export","index":0}),
    )?;
    let book_payload = app.media.books.payload(&root, &book_business);
    let book_file = book_payload["receipt"]["file"].as_str().ok_or("book export missing")?.to_string();
    assert_eq!(book_payload["receipt"]["status"], "saved");
    assert!(home_root.join(&book_file).is_file());
    send(&mut app, &mut core, BOOKS, json!({"action":"books_export","index":0}))?;
    assert_eq!(
        app.media.books.payload(&root, &book_business)["receipt"]["status"],
        "conflict"
    );
    send(&mut app, &mut core, BOOKS, json!({"action":"books_export","index":99}))
        .expect_err("missing excerpt rejected");
    send(&mut app, &mut core, BOOKS, json!({"action":"books_import","path":"notes2.txt"}))?;
    let second_book = app.media.books.payload(&root, &book_business)["shelf"]
        .as_array()
        .and_then(|shelf| shelf.iter().find(|book| book["id"] != app.media.books.payload(&root, &book_business)["current"]))
        .and_then(|book| book["id"].as_str())
        .ok_or("second book missing")?
        .to_string();
    send(&mut app, &mut core, BOOKS, json!({"action":"books_select","id":second_book}))?;
    send(&mut app, &mut core, BOOKS, json!({"action":"books_remove","id":second_book}))?;
    assert_eq!(app.media.books.payload(&root, &book_business)["shelf"].as_array().map(Vec::len), Some(1));

    send(&mut app, &mut core, SHELL, json!({"action":"video"}))?;
    send(&mut app, &mut core, VIDEO, json!({"action":"video_import","path":"notes2.txt"}))
        .expect_err("unsupported video extension rejected");
    send(&mut app, &mut core, VIDEO, json!({"action":"video_import","path":"clip.mp4"}))?;
    send(&mut app, &mut core, VIDEO, json!({"action":"video_import","path":"clip2.mp4"}))?;
    let first_video = app.media.videos.payload(&root)["current"].as_str().ok_or("video not selected")?.to_string();
    send(&mut app, &mut core, VIDEO, json!({"action":"video_select","id":first_video}))?;
    send(&mut app, &mut core, VIDEO, json!({"action":"video_next"}))?;
    let second_video = app.media.videos.payload(&root)["current"].as_str().ok_or("next video missing")?.to_string();
    assert_ne!(first_video, second_video);
    let before_play = app.scene().revision();
    send(&mut app, &mut core, VIDEO, json!({"action":"video_play"}))
        .expect_err("invalid media must never be reported as playing");
    assert!(app.scene().revision() > before_play);
    assert!(app.status.contains("Cannot play"));
    assert!(!app.status.contains(root.to_str().unwrap()));
    assert!(!app.needs_poll());
    assert!(!app.media.videos.has_player());
    assert_eq!(app.media.videos.payload(&root)["playing"], false);
    send(&mut app, &mut core, VIDEO, json!({"action":"video_pause"}))?;
    send(
        &mut app,
        &mut core,
        VIDEO,
        json!({"action":"video_previous"}),
    )?;
    send(
        &mut app,
        &mut core,
        VIDEO,
        json!({"action":"video_seek","position":12.5}),
    )?;
    send(
        &mut app,
        &mut core,
        VIDEO,
        json!({"action":"video_seek","position":-1}),
    )
    .expect_err("negative seek rejected");
    send(
        &mut app,
        &mut core,
        VIDEO,
        json!({"action":"video_subtitle","text":"1\n00:00:01,000 --> 00:00:02,000\nHello\n"}),
    )?;
    fs::write(
        root.join("captions.srt"),
        b"1\n00:00:01,000 --> 00:00:02,000\nHello\n",
    )
    .map_err(|e| e.to_string())?;
    send(
        &mut app,
        &mut core,
        VIDEO,
        json!({"action":"video_subtitle_file","path":"../captions.srt"}),
    )
    .expect_err("subtitle must be in the authorized library");
    assert_eq!(app.media.videos.payload(&root)["subtitle_loaded"], true);
    send(
        &mut app,
        &mut core,
        VIDEO,
        json!({"action":"video_subtitle_clear"}),
    )?;
    assert_eq!(app.media.videos.payload(&root)["subtitle_loaded"], false);
    assert!(root.join("captions.srt").is_file());
    send(
        &mut app,
        &mut core,
        VIDEO,
        json!({"action":"video_subtitle_file","path":"captions.srt"}),
    )?;
    send(
        &mut app,
        &mut core,
        VIDEO,
        json!({"action":"video_remove","id":second_video}),
    )?;
    assert_eq!(app.media.videos.payload(&root)["subtitle_loaded"], true);
    assert_eq!(app.media.videos.payload(&root)["playlist"].as_array().map(Vec::len), Some(1));

    let cleaned = app.cleanup_storage("app_caches", Some("images"))?;
    assert!(cleaned["reclaimed_files"].as_u64().unwrap_or(0) >= 1);
    assert!(fs::read_dir(&cache_dir).unwrap().next().is_none());

    let image_business = app
        .core
        .data_dir(&app.apps[&IMAGES].subject)
        .map_err(|e| e.to_string())?;
    let image_file = image_business
        .join("images")
        .join(format!("{image_id}.bin"));
    assert!(image_file.is_file());
    app.close(&mut core);

    let mut restored = Workspace::start(&mut core, sources(), root.clone())?;
    assert_eq!(restored.home.payload()["placements"].as_array().map(Vec::len), Some(home_count + 2));
    let restored_images = restored.media.images.payload(&root);
    assert_eq!(restored_images["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(restored_images["items"][0]["favorite"], true);
    assert_eq!(restored_images["items"][0]["tags"], json!(["trip"]));
    let restored_business = restored
        .core
        .data_dir(&restored.apps[&IMAGES].subject)
        .map_err(|e| e.to_string())?;
    assert_eq!(restored_business, image_business);
    let restored_books_business = restored
        .core
        .data_dir(&restored.apps[&BOOKS].subject)
        .map_err(|e| e.to_string())?;
    assert_eq!(
        restored.media.books.payload(&root, &restored_books_business)["excerpts"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    assert_eq!(restored.media.videos.payload(&root)["position"], 12.5);
    assert!(exported.is_file());
    send(&mut restored, &mut core, SHELL, json!({"action":"home"}))?;
    send(&mut restored, &mut core, HOME, json!({"action":"home_reset"}))?;
    assert_eq!(restored.home.payload()["placements"].as_array().map(Vec::len), Some(home_count));
    let reader = restored.shell();
    restored
        .uninstall_app(&mut core, "file-manager", "delete")
        .expect_err("Files is required");
    let removed = restored.apps[&IMAGES].target;
    send(&mut restored, &mut core, SHELL, json!({"action":"images"}))?;
    let retained = restored.uninstall_app(&mut core, "images", "retain")?;
    assert!(core.scene(removed).is_err());
    assert_eq!(restored.active, READER);
    assert_eq!(reader, restored.shell());
    send(&mut restored, &mut core, SHELL, json!({"action":"board"}))?;
    assert_eq!(restored.active, BOARD);
    assert_eq!(retained["sandbox_retained"], true);
    assert!(image_file.is_file());
    restored.close(&mut core);

    let mut deleted = Workspace::start(&mut core, sources(), root.clone())?;
    assert!(!deleted.apps.contains_key(&IMAGES));
    assert!(
        !deleted
            .core
            .install_status("images")
            .unwrap()
            .unwrap()
            .installed
    );
    send(&mut deleted, &mut core, SHELL, json!({"action":"images"}))?;
    assert_eq!(deleted.active, READER);
    let install = json!({"action":"install_bundled","app":"images"});
    send(&mut deleted, &mut core, READER, install.clone())
        .expect_err("only the shell can request a bundled application");
    send(
        &mut deleted,
        &mut core,
        SHELL,
        json!({"action":"install_bundled","app":"home"}),
    )
    .expect_err("cannot replace a required application through a shell action");
    send(&mut deleted, &mut core, SHELL, install.clone())?;
    assert_eq!(deleted.active, IMAGES);
    assert_eq!(
        deleted.media.images.payload(&deleted.root)["items"][0]["favorite"],
        true
    );
    let deleted_receipt = deleted.uninstall_app(&mut core, "images", "delete")?;
    assert_eq!(deleted_receipt["sandbox_retained"], false);
    assert!(!image_file.exists());
    deleted.reload_with(&mut core, sources(), |_, _| Ok(()))?;
    assert!(!deleted.apps.contains_key(&IMAGES));
    send(&mut deleted, &mut core, SHELL, install.clone())?;
    assert_eq!(deleted.active, IMAGES);
    assert_eq!(deleted.media.images.payload(&root)["items"], json!([]));
    assert!(exported.is_file());
    deleted.close(&mut core);

    Core::open(&root)?
        .set_app_enabled("images", false)
        .map_err(|e| e.to_string())?;
    let mut disabled = Workspace::start(&mut core, sources(), root)?;
    assert!(!disabled.apps.contains_key(&IMAGES));
    send(&mut disabled, &mut core, SHELL, install)
        .expect_err("reinstall cannot override a disabled selection");
    send(
        &mut disabled,
        &mut core,
        SHELL,
        json!({"action":"enable_bundled","app":"images"}),
    )?;
    assert_eq!(disabled.active, IMAGES);
    assert!(
        disabled
            .core
            .install_status("images")
            .unwrap()
            .unwrap()
            .enabled
    );
    disabled.close(&mut core);
    Ok(())
}

#[test]
fn reload_stages_the_selected_shell_and_keeps_the_live_workspace_on_rejection() -> Result<(), String>
{
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let sources = || {
        Sources {
            default_feed: true,
            bundles: APPS.into_iter().map(provider).collect(),
            skins: BTreeMap::new(),
            articles: storage::parse_feed(include_str!("../../../apps/foundation/welcome.xml"))
                .unwrap(),
        }
        .with_skin("shell-deck", test_skin_bundle("shell-deck", true))
    };
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, sources(), root.clone())?;
    send(
        &mut app,
        &mut runtime,
        SHELL,
        json!({"action":"switch_skin","skin":"deck"}),
    )?;
    let existing = app.shell();
    let previous = app.scene().revision();
    let mut rejected_target = None;
    let err = app.reload_with(&mut runtime, sources(), |runtime, target| {
        assert!(runtime
            .scene(target)?
            .find_by_public_id("aux-surface")
            .is_some());
        rejected_target = Some(target);
        Err::<(), _>("inspector rejected source".to_owned())
    });
    assert_eq!(err.unwrap_err(), "inspector rejected source");
    assert!(runtime.scene(rejected_target.unwrap()).is_err());
    assert_eq!(app.scene().revision(), previous);
    assert_eq!(app.shell(), existing);
    send(&mut app, &mut runtime, SHELL, json!({"action":"files"}))?;
    assert_eq!(app.active, FILES);
    let accepted = app.reload_with(&mut runtime, sources(), |_, target| Ok(target))?;
    assert_eq!(app.shell(), accepted);
    assert_ne!(accepted, existing);
    assert!(runtime.scene(existing).is_err());
    assert_eq!(app.skin(), Skin::deck());
    send(&mut app, &mut runtime, SHELL, json!({"action":"board"}))?;
    assert_eq!(app.active, BOARD);
    app.close(&mut runtime);

    // A removed or malformed optional skin never strands the user at startup.
    let broken = sources().with_skin("shell-deck", test_skin_bundle("shell-deck", false));
    let mut fallback = Workspace::start(&mut runtime, broken, root)?;
    assert_eq!(fallback.skin(), Skin::columns());
    send(
        &mut fallback,
        &mut runtime,
        SHELL,
        json!({"action":"board"}),
    )?;
    assert_eq!(fallback.active, BOARD);
    fallback.close(&mut runtime);
    Ok(())
}

#[test]
fn startup_quarantine_skips_only_the_optional_layout_hint() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let sources = || Sources {
        default_feed: true,
        bundles: APPS.into_iter().map(provider).collect(),
        skins: BTreeMap::from([("shell-deck".into(), test_skin_bundle("shell-deck", true))]),
        articles: storage::parse_feed(include_str!("../../../apps/foundation/welcome.xml"))
            .unwrap(),
    };
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, sources(), root.clone())?;
    let switch = json!({"action":"switch_skin","skin":"deck"});
    send(&mut app, &mut runtime, SHELL, switch.clone())?;
    let record = |role: &str| {
        root.join("installs")
            .join(sha256_hex(role.as_bytes()))
            .join("record.json")
    };
    let deck = record("shell-deck");
    assert!(deck.is_file());
    fs::write(&deck, b"{").unwrap();
    // Not yet quarantined. A failed read cannot retire the live shell.
    let live = app.shell();
    assert!(app.core.installed_skin("shell-deck").is_err());
    assert!(app
        .reload_with(&mut runtime, sources(), |_, _| Ok(()))
        .is_err());
    assert_eq!(app.shell(), live);
    app.close(&mut runtime);

    let mut fallback = Workspace::start(&mut runtime, sources(), root.clone())?;
    assert_eq!(fallback.skin(), Skin::columns());
    assert!(fallback.core.install_status("shell-deck").is_err());
    assert!(!fallback.core.recovery_issues().is_empty());
    assert!(send(&mut fallback, &mut runtime, SHELL, switch).is_err());
    send(
        &mut fallback,
        &mut runtime,
        SHELL,
        json!({"action":"files"}),
    )?;
    assert_eq!(fallback.active, FILES);
    fallback.close(&mut runtime);
    assert_eq!(fs::read(&deck).unwrap(), b"{");

    let required = record("shell");
    fs::write(&required, b"{").unwrap();
    assert!(Workspace::start(&mut runtime, sources(), root).is_err());
    assert_eq!(fs::read(required).unwrap(), b"{");
    Ok(())
}

#[test]
fn saved_split_layout_belongs_to_the_installation_that_created_it() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let sources = |optional: bool| {
        let mut bundles: Vec<_> = APPS.into_iter().map(provider).collect();
        bundles[SHELL] = test_skin_bundle("shell", true);
        let mut sources = Sources {
            default_feed: true,
            bundles,
            skins: BTreeMap::new(),
            articles: storage::parse_feed(include_str!("../../../apps/foundation/welcome.xml"))
                .unwrap(),
        };
        if optional {
            sources = sources.with_skin("shell-deck", test_skin_bundle("shell-deck", true));
        }
        sources
    };
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let split = json!({"action":"switch_skin","skin":"deck"});
    let mut deck = Workspace::start(&mut runtime, sources(true), root.clone())?;
    send(&mut deck, &mut runtime, SHELL, split.clone())?;
    assert_eq!(deck.apps[&SHELL].subject.app(), "shell-deck");
    let live = deck.shell();
    assert!(deck
        .reload_with(&mut runtime, sources(false), |_, _| Ok(()))
        .is_err());
    assert_eq!(deck.shell(), live);
    assert_eq!(deck.skin(), Skin::deck());
    send(&mut deck, &mut runtime, SHELL, json!({"action":"files"}))?;
    assert_eq!(deck.active, FILES);
    deck.close(&mut runtime);

    // With no running window, the missing optional package falls back
    // to columns. The standard shell can independently offer split view.
    let mut standard = Workspace::start(&mut runtime, sources(false), root.clone())?;
    assert_eq!(standard.skin(), Skin::columns());
    send(&mut standard, &mut runtime, SHELL, split)?;
    assert_eq!(standard.skin(), Skin::deck());
    assert_eq!(standard.apps[&SHELL].subject.app(), "shell");
    let old = standard.apps[&SHELL].subject.installation().to_owned();
    standard.close(&mut runtime);
    let restored = Workspace::start(&mut runtime, sources(true), root.clone())?;
    assert_eq!(restored.skin(), Skin::deck());
    assert_eq!(restored.apps[&SHELL].subject.app(), "shell");
    assert_eq!(restored.apps[&SHELL].subject.installation(), old);
    restored.close(&mut runtime);
    {
        let mut core = Core::open(&root)?;
        core.uninstall("shell", cavetto_core::install::DataPolicy::Retain)?;
        install_bundled(&mut core, "shell")?;
    }
    let reset = Workspace::start(&mut runtime, sources(true), root)?;
    assert_ne!(reset.apps[&SHELL].subject.installation(), old);
    assert_eq!(reset.skin(), Skin::columns());
    reset.close(&mut runtime);
    Ok(())
}

fn check_deck_first_state_failure(state: &str) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let sources = |deck| {
        let mut bundles: Vec<_> = APPS.into_iter().map(provider).collect();
        bundles[SHELL] = provider_script("shell", &["standard-shell"], None, None, "");
        Sources {
            default_feed: true,
            bundles,
            skins: BTreeMap::new(),
            articles: storage::parse_feed(include_str!("../../../apps/foundation/welcome.xml"))
                .unwrap(),
        }
        .with_skin("shell-deck", deck)
    };
    let broken = || sources(test_skin_bundle_with_state("shell-deck", true, state));
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(
        &mut runtime,
        sources(test_skin_bundle("shell-deck", true)),
        root.clone(),
    )?;
    send(&mut app, &mut runtime, SHELL, json!({"action":"switch_skin","skin":"deck"}))?;
    assert_eq!(app.skin(), Skin::deck());
    let live = app.shell();
    let revision = app.scene().revision();
    let reader = app.apps[&READER].target;
    let board = app.apps[&BOARD].target;
    let mut staged = false;
    let result = app.reload_with(&mut runtime, broken(), |_, _| {
        staged = true;
        Ok(())
    });
    assert!(result.is_err());
    assert!(!staged);
    assert_eq!(app.shell(), live);
    assert_eq!(app.skin(), Skin::deck());
    assert_eq!(app.scene().revision(), revision);
    assert_eq!(app.apps[&READER].target, reader);
    assert_eq!(app.apps[&BOARD].target, board);
    assert!(runtime.scene(live)?.find_by_public_id("aux-surface").is_some());
    send(&mut app, &mut runtime, SHELL, json!({"action":"files"}))?;
    assert_eq!(app.active, FILES);
    app.close(&mut runtime);

    let mut fallback = Workspace::start(&mut runtime, broken(), root)?;
    assert_eq!(fallback.skin(), Skin::columns());
    assert!(runtime.scene(fallback.shell())?.find_by_public_id("standard-shell").is_some());
    assert!(runtime.scene(live).is_err());
    send(&mut fallback, &mut runtime, SHELL, json!({"action":"board"}))?;
    assert_eq!(fallback.active, BOARD);
    fallback.close(&mut runtime);
    Ok(())
}

#[test]
fn selected_deck_loses_aux_on_first_state() -> Result<(), String> {
    check_deck_first_state_failure(
        r#"cavettoEmit(JSON.stringify([["attr", 4, "id", "lost-aux"]]));"#,
    )
}

#[test]
fn selected_deck_throws_on_first_state() -> Result<(), String> {
    check_deck_first_state_failure(r#"throw Error("deck first state failed");"#)
}

#[test]
fn unreadable_optional_index_is_quarantined_until_a_successful_retry() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    fs::create_dir_all(&root).unwrap();
    image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]))
        .save(root.join("sample.png"))
        .unwrap();
    let articles = storage::parse_feed(include_str!("../../../apps/foundation/welcome.xml"))?;
    let sources = || Sources {
        default_feed: true,
        bundles: APPS.into_iter().map(provider).collect(),
        skins: BTreeMap::new(),
        articles: articles.clone(),
    };
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut workspace = Workspace::start(&mut runtime, sources(), root.clone())?;
    send(
        &mut workspace,
        &mut runtime,
        SHELL,
        json!({"action":"images"}),
    )?;
    send(
        &mut workspace,
        &mut runtime,
        IMAGES,
        json!({"action":"images_import","path":"sample.png"}),
    )?;
    let index = workspace
        .core
        .data_dir(&workspace.apps[&IMAGES].subject)?
        .join("images.json");
    let valid = fs::read(&index).unwrap();
    workspace.close(&mut runtime);

    let invalid = b"{truncated";
    fs::write(&index, invalid).unwrap();
    let mut workspace = Workspace::start(&mut runtime, sources(), root.clone())?;
    assert!(!workspace.apps.contains_key(&IMAGES));
    assert!(
        workspace
            .core
            .install_status("images")
            .unwrap()
            .unwrap()
            .enabled
    );
    let retry = json!({"action":"retry_bundled","app":"images"});
    let install = json!({"action":"install_bundled","app":"images"});
    send(&mut workspace, &mut runtime, READER, retry.clone())
        .expect_err("retry requires the shell");
    send(&mut workspace, &mut runtime, SHELL, retry.clone())
        .expect_err("a damaged index is not an empty library");
    assert!(workspace.status.contains("Cannot open this app"));
    assert!(!workspace.status.contains(root.to_str().unwrap()));
    assert!(!workspace.apps.contains_key(&IMAGES));
    send(&mut workspace, &mut runtime, SHELL, install.clone())
        .expect_err("retry must not reinstall or change the active release");
    send(
        &mut workspace,
        &mut runtime,
        SHELL,
        json!({"action":"board"}),
    )?;
    assert_eq!(workspace.active, BOARD);
    workspace.reload_with(&mut runtime, sources(), |_, _| Ok(()))?;
    assert!(!workspace.apps.contains_key(&IMAGES));
    assert_eq!(fs::read(&index).unwrap(), invalid);
    fs::write(&index, &valid).unwrap();
    send(&mut workspace, &mut runtime, SHELL, retry.clone())?;
    assert_eq!(workspace.active, IMAGES);
    assert_eq!(
        workspace.media.images.payload(&root)["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    send(&mut workspace, &mut runtime, SHELL, retry)
        .expect_err("cannot replace a working generation");

    workspace.uninstall_app(&mut runtime, "images", "retain")?;
    fs::write(&index, invalid).unwrap();
    send(&mut workspace, &mut runtime, SHELL, install.clone())
        .expect_err("failed retained-data activation must roll back to uninstalled");
    let retained = workspace.core.install_status("images").unwrap().unwrap();
    assert!(!retained.installed);
    assert!(retained.sandbox_retained);
    assert_eq!(fs::read(&index).unwrap(), invalid);
    fs::write(&index, &valid).unwrap();
    send(&mut workspace, &mut runtime, SHELL, install)?;
    assert_eq!(workspace.active, IMAGES);
    assert_eq!(fs::read(&index).unwrap(), valid);
    workspace.close(&mut runtime);
    Ok(())
}

#[test]
fn board_corruption_does_not_block_reader_or_authorize_replacement() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let articles = storage::parse_feed(include_str!("../../../apps/foundation/welcome.xml"))?;
    let sources = || Sources {
        default_feed: true,
        bundles: APPS.into_iter().map(provider).collect(),
        skins: BTreeMap::new(),
        articles: articles.clone(),
    };
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut workspace = Workspace::start(&mut runtime, sources(), root.clone())?;
    let index = workspace
        .core
        .data_dir(&workspace.apps[&BOARD].subject)?
        .join("board.json");
    let id = &articles[0].id;
    let collect = json!({"action":"collect","id":id});
    send(&mut workspace, &mut runtime, READER, collect.clone())?;
    let saved = fs::read(&index).unwrap();
    workspace.close(&mut runtime);

    let truncated = b"[";
    fs::write(&index, truncated).unwrap();
    let mut workspace = Workspace::start(&mut runtime, sources(), root.clone())?;
    assert_eq!(workspace.active, READER);
    let payload = workspace.provider_payload(BOARD)?.unwrap();
    assert_eq!(payload["unavailable"], true);
    assert_eq!(payload["items"], json!([]));
    let retry = json!({"action":"retry_board"});
    send(&mut workspace, &mut runtime, READER, retry.clone())
        .expect_err("only the board can authorize rereading its index");
    send(&mut workspace, &mut runtime, READER, collect)?;
    assert_eq!(workspace.active, BOARD);
    send(
        &mut workspace,
        &mut runtime,
        BOARD,
        json!({"action":"save_as","id":id}),
    )?;
    send(
        &mut workspace,
        &mut runtime,
        BOARD,
        json!({"action":"remove","id":id}),
    )?;
    assert!(workspace.picker.is_none());
    assert_eq!(fs::read(&index).unwrap(), truncated);
    send(&mut workspace, &mut runtime, BOARD, retry.clone())?;
    assert!(workspace.board.unavailable());
    fs::write(&index, &saved).unwrap();
    send(&mut workspace, &mut runtime, BOARD, retry.clone())?;
    assert_eq!(workspace.board.as_slice(), std::slice::from_ref(id));
    assert_eq!(
        workspace.provider_payload(BOARD)?.unwrap()["unavailable"],
        false
    );

    // A damaged or restored index can also appear while the user is reading.
    fs::write(&index, truncated).unwrap();
    send(
        &mut workspace,
        &mut runtime,
        BOARD,
        json!({"action":"remove","id":id}),
    )
    .expect_err("a live view cannot silently replace externally changed data");
    assert!(workspace.board.unavailable());
    assert_eq!(fs::read(&index).unwrap(), truncated);
    fs::write(&index, &saved).unwrap();
    send(&mut workspace, &mut runtime, BOARD, retry.clone())?;
    storage::block_next_replace(&index);
    send(
        &mut workspace,
        &mut runtime,
        BOARD,
        json!({"action":"remove","id":id}),
    )
    .expect_err("a failed publication must retire the old view");
    assert!(workspace.board.unavailable());
    let backup = index.with_extension("backup");
    assert_eq!(fs::read(&backup).unwrap(), saved);
    fs::remove_dir(&index).unwrap();
    fs::rename(backup, &index).unwrap();
    send(&mut workspace, &mut runtime, BOARD, retry)?;
    send(
        &mut workspace,
        &mut runtime,
        BOARD,
        json!({"action":"remove","id":id}),
    )?;
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(&index).unwrap()).unwrap(), json!({"version":2,"entries":[]}));
    workspace.close(&mut runtime);
    Ok(())
}

#[test]
fn reader_title_anchor_is_private_and_survives_only_matching_articles() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let articles = storage::parse_feed(include_str!("../../../apps/foundation/welcome.xml"))?;
    let sources = |default_feed, articles| Sources {
        default_feed,
        bundles: APPS.into_iter().map(provider).collect(),
        skins: BTreeMap::new(),
        articles,
    };
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, sources(true, articles.clone()), root.clone())?;
    let private = app.core.data_dir(&app.apps[&READER].subject)?;
    let saved = private.join("reader-titles.json");
    let anchor = |id: &str| json!({"action":"title_anchor","id":id});
    let id = &articles[1].id;
    send(&mut app, &mut runtime, SHELL, anchor(id)).expect_err("wrong provider");
    send(&mut app, &mut runtime, READER, anchor("absent")).expect_err("unknown article");
    assert_eq!(app.title_anchor(), None);
    send(&mut app, &mut runtime, READER, anchor(&articles[0].id))?;
    send(&mut app, &mut runtime, READER, anchor(id))?;
    assert_eq!(app.feed_state()["titleAnchor"], *id);
    assert!(!saved.exists(), "coalesce wheel observations");
    app.articles.push(articles[1].clone());
    assert!(app.title_anchor().is_none());
    app.save_title_anchor();
    assert!(!saved.exists());
    assert!(app.read_progress(id.clone(), 0).is_err());
    assert!(app.apply(&mut runtime, READER, Action::Collect { id: id.clone() }).is_err());
    assert!(app.board.as_slice().is_empty());
    app.articles.pop();
    assert_eq!(app.title_anchor().as_ref(), Some(id));
    app.close(&mut runtime);
    assert_eq!(serde_json::from_slice::<String>(&fs::read(&saved).unwrap()).unwrap(), *id);
    assert!(!private.join("reader-progress.json").exists());
    let mut reordered = articles.clone();
    reordered.swap(0, 1);
    let app = Workspace::start(&mut runtime, sources(true, reordered), root.clone())?;
    assert_eq!(app.feed_state()["titleAnchor"], *id);
    app.close(&mut runtime);
    let app = Workspace::start(&mut runtime, sources(true, articles[..1].to_vec()), root.clone())?;
    assert_eq!(app.feed_state()["titleAnchor"], Value::Null);
    app.close(&mut runtime);
    let mut app = Workspace::start(&mut runtime, sources(false, articles.clone()), root)?;
    assert_eq!(app.feed_state()["titleAnchor"], Value::Null);
    send(&mut app, &mut runtime, READER, anchor(&articles[0].id))?;
    app.close(&mut runtime);
    assert!(private.join("reader-session-titles.json").exists());
    assert_eq!(serde_json::from_slice::<String>(&fs::read(saved).unwrap()).unwrap(), *id);
    Ok(())
}

#[test]
fn only_reader_can_checkpoint_a_current_article_and_valid_page() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let articles = storage::parse_feed(include_str!("../../../apps/foundation/welcome.xml"))?;
    let sources = || Sources {
        default_feed: true,
        bundles: APPS.into_iter().map(provider).collect(),
        skins: BTreeMap::new(),
        articles: articles.clone(),
    };
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut workspace = Workspace::start(&mut runtime, sources(), root.clone())?;
    let private = workspace.core.data_dir(&workspace.apps[&READER].subject)?;
    let index = private.join("reader-progress.json");
    let id = &articles[1].id;
    let progress = json!({"action":"read_progress","id":id,"page":0});
    send(&mut workspace, &mut runtime, SHELL, progress.clone())
        .expect_err("the shell cannot overwrite Reader's position");
    send(
        &mut workspace,
        &mut runtime,
        READER,
        json!({"action":"read_progress","id":"absent","page":0}),
    )
    .expect_err("cannot reference an article outside this feed");
    send(
        &mut workspace,
        &mut runtime,
        READER,
        json!({"action":"read_progress","id":id,"page":100}),
    )
    .expect_err("an invalid page must not overwrite a checkpoint");
    assert!(!index.exists());
    send(&mut workspace, &mut runtime, READER, progress)?;
    let saved = fs::read(&index).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&saved).unwrap(),
        json!({"id":id,"page":0})
    );
    assert!(!root.join("reader-progress.json").exists());
    workspace.close(&mut runtime);
    let workspace = Workspace::start(&mut runtime, sources(), root.clone())?;
    let position = Position::load(&private, &articles, false).unwrap();
    assert_eq!(position.id, *id);
    assert_eq!(position.page, 0);
    assert!(Position::load(&private, &articles[..1], false).is_none());
    let mut repeated = articles.clone();
    repeated.push(articles[1].clone());
    assert!(Position::load(&private, &repeated, false).is_none());
    assert_eq!(fs::read(&index).unwrap(), saved);
    workspace.close(&mut runtime);
    fs::write(&index, b"{").unwrap();
    let workspace = Workspace::start(&mut runtime, sources(), root)?;
    assert!(Position::load(&private, &articles, false).is_none());
    assert_eq!(fs::read(&index).unwrap(), b"{");
    workspace.close(&mut runtime);
    Ok(())
}

#[test]
fn private_view_preferences_follow_the_current_storage_lease() -> Result<(), String> {
    let temp = tempfile::tempdir().unwrap();
    let spaces = Workspace::native_spaces(temp.path().join("home"), temp.path().join("system"))?;
    let mut runtime = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut runtime, dashboard_sources(), spaces.clone())?;
    app.apply(&mut runtime, SHELL, Action::Books)?;
    let read = |app: &mut Workspace| -> Result<Value, String> {
        let payload = app.provider_payload(BOOKS)?.ok_or("no surface")?;
        Ok(payload.get("viewPreferences").cloned().unwrap_or(Value::Null))
    };
    let change = |expected: Value, value: &str| {
        serde_json::from_value::<Action>(json!({
            "action":"store_view_preferences", "expected":expected, "value":value
        })).unwrap()
    };
    assert_eq!(read(&mut app)?, json!({"version":1,"value":null}));
    app.apply(&mut runtime, BOOKS, change(Value::Null, "first"))?;
    assert!(app.apply(&mut runtime, BOOKS, change(Value::Null, "stale")).is_err());
    assert!(app.apply(&mut runtime, BOOKS, change(json!("first"), &"界".repeat(200))).is_err());
    assert!(app.apply(&mut runtime, FILES, change(json!("first"), "foreign")).is_err());
    assert_eq!(read(&mut app)?, json!({"version":1,"value":"first"}));
    app.close(&mut runtime);

    let mut app = Workspace::start_with_spaces(&mut runtime, dashboard_sources(), spaces)?;
    app.apply(&mut runtime, SHELL, Action::Books)?;
    assert_eq!(read(&mut app)?, json!({"version":1,"value":"first"}));
    let owner = app.apps[&BOOKS].subject.clone();
    app.core.gateway(&owner)?.revoke(owner.generation(), "storage.app")?;
    assert!(read(&mut app)?.is_null());
    assert!(app.apply(&mut runtime, BOOKS, change(json!("first"), "denied")).is_err());
    app.core.gateway(&owner)?.grant(owner.generation(), "storage.app",
        serde_json::from_value(json!({"kind":"session"})).unwrap())?;
    assert_eq!(read(&mut app)?, json!({"version":1,"value":"first"}));
    app.apply(&mut runtime, BOOKS, change(json!("first"), "second"))?;
    assert_eq!(read(&mut app)?, json!({"version":1,"value":"second"}));
    app.close(&mut runtime);
    Ok(())
}

pub(super) fn dashboard_sources() -> Sources {
    let mut bundles: Vec<_> = APPS.into_iter().map(provider).collect();
    bundles[FILES] = versioned_provider("file-manager", &[], Some(7));
    bundles[SHELL] = provider_with_buttons(
        "shell",
        &[
            "nav-apps",
            "nav-home",
            "nav-settings",
            "aux-surface",
            "workspace-find",
            "apps-manage",
            "access-declarations",
            "access-storage-0",
            "access-storage-1",
            "access-feed-0",
            "apps-launch-0",
            "apps-launch-1",
            "apps-launch-2",
            "theme-light",
            "provider-collect-allow",
            "provider-collect-confirm",
            "provider-collect-revoke",
            "provider-collect-cancel",
            "provider-save-allow",
            "provider-save-confirm",
            "provider-save-revoke",
        ],
    );
    bundles[HOME] = provider_with_buttons("home", &["nav-reader", "nav-files", "nav-board"]);
    Sources {
        default_feed: true,
        bundles,
        skins: BTreeMap::new(),
        articles: storage::parse_feed(include_str!("../../../apps/foundation/welcome.xml"))
            .unwrap(),
    }
}

pub(super) fn gesture(app: &Workspace, id: &str, request: Value) -> HostEvent {
    let scene = app.scene();
    let node = scene.find_by_public_id(id).expect("control mounted");
    // Native input carries both identities. A serialized null is anonymous.
    serde_json::from_value(json!({
        "event_id": 1, "event_type": "click", "target_node_id": node, "public_id": id,
        "window_id": "test", "scene_revision": scene.revision(), "phase": "target",
        "value": request, "pointer_capture": false, "sequence": 1, "timestamp_monotonic_ns": 0
    }))
    .unwrap()
}

#[test]
fn find_is_bound_to_the_shell_and_never_consumes_a_desktop_request() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut sources = dashboard_sources();
    // The Home provider may not opt another Shell into a global command by
    // borrowing its public id, even in a correctly composed workspace.
    sources.bundles[SHELL] = provider("shell");
    sources.bundles[HOME] = provider_with_buttons("home", &["workspace-find"]);
    let mut app = Workspace::start(&mut runtime, sources, dir.path().join("older"))?;
    let before = app.scene().revision();
    assert!(!app.show_find(&mut runtime)?);
    assert_eq!(app.scene().revision(), before);
    app.close(&mut runtime);

    let mut app = Workspace::start(&mut runtime, dashboard_sources(), dir.path().join("current"))?;
    let before = app.scene().revision();
    assert!(app.show_find(&mut runtime)?);
    assert!(app.scene().revision() > before);
    assert!(app.take_desktop_request().is_none());
    assert!(app.workspace_state(&runtime).get("findRequest").is_none());
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn workspace_requests_require_the_exact_live_shell_button_and_verified_catalog(
) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(
        &mut runtime,
        dashboard_sources(),
        dir.path().join("library"),
    )?;
    assert_eq!(app.active, HOME);
    assert_eq!(app.active_bindings().len(), 2);
    let projection = app.workspace_state(&runtime);
    assert_eq!(projection["apps"][FILES]["version"], 7);
    assert_eq!(projection["apps"][READER]["version"], 0);
    assert_eq!(projection["apps"][READER]["bundled"], true);
    let selected: Vec<_> = [
        "org.example.notes",
        "org.example.paused",
        "org.example.unknown",
    ]
    .iter()
    .enumerate()
    .map(|(index, id)| InstalledSummary {
        id: (*id).to_owned(),
        label: "Notes".into(),
        version: 1,
        enabled: index != 1,
        running: false,
        publisher: (index != 2).then(|| "a".repeat(64)),
        capabilities: vec!["storage.app".into()],
        digest: Some("c".repeat(64)),
        access: None,
    })
    .collect();
    let mut context = DesktopContext {
        platform: "linux".into(),
        manager_available: true,
        manager_open: false,
        catalog_loading: false,
        catalog_incomplete: true,
        control_available: false,
        provider_access_available: false,
        android_connections_available: false,
        ios_connections_available: false,
        file_picker_available: false,
        installed: selected,
    };
    assert!(!app.apps_visible());
    app.report_desktop_error(&mut runtime, "Could not open this app.")?;
    assert_eq!(app.status, "Could not open this app.");
    assert!(app.report_desktop_error(&mut runtime, "invalid\nnotice").is_err());
    app.set_desktop_context(&mut runtime, context.clone())?;
    assert_eq!(app.workspace_state(&runtime)["installed"], json!([]));
    assert_eq!(app.workspace_state(&runtime)["catalogIncomplete"], false);
    assert!(!DesktopContext::default().catalog_incomplete);
    let before = app.scene.revision();
    let mut background = context.clone();
    background.installed[0].running = true;
    background.manager_open = true;
    app.set_desktop_context(&mut runtime, background)?;
    assert_eq!(app.scene.revision(), before);
    assert_eq!(app.workspace_state(&runtime)["managerOpen"], false);
    assert_eq!(app.workspace_state(&runtime)["installed"], json!([]));
    app.set_desktop_context(&mut runtime, context.clone())?;
    let manage = json!({"action":"manage_apps"});
    let launch =
        |index: usize| json!({"action":"launch_installed","id":context.installed[index].id});
    // A trusted element ID alone is insufficient outside the Apps page.
    let event = gesture(&app, "apps-manage", manage.clone());
    assert!(app.dispatch(&mut runtime, &[event]).is_err());
    let event = gesture(&app, "nav-reader", launch(0));
    assert!(app.dispatch(&mut runtime, &[event]).is_err());
    assert!(app.take_desktop_request().is_none());
    let event = gesture(
        &app,
        "nav-reader",
        json!({"action":"open_workspace_app","app":"reader"}),
    );
    app.dispatch(&mut runtime, &[event])?;
    assert_eq!(app.active, READER);
    let event = gesture(
        &app,
        "nav-apps",
        json!({"action":"workspace","section":"apps"}),
    );
    app.dispatch(&mut runtime, &[event])?;
    assert!(app.active_bindings().is_empty());
    assert!(app.scene().find_by_public_id("feed-reader").is_none());
    for (control, request) in [
        ("apps-launch-1", launch(0)), // ID substitution
        ("apps-launch-1", launch(1)), // disabled
        ("apps-launch-2", launch(2)), // no pin
        ("apps-launch-0", manage.clone()),
        ("nav-apps", launch(0)),
        (
            "apps-launch-0",
            json!({"action":"launch_installed","id":"org.example.forged"}),
        ),
    ] {
        let event = gesture(&app, control, request);
        assert!(app.dispatch(&mut runtime, &[event]).is_err());
        assert!(app.take_desktop_request().is_none());
    }
    let review = |id: &str, capability: &str| {
        json!({
            "action":"review_installed_access", "id":id, "capability":capability
        })
    };
    let notes = &context.installed[0].id;
    for (control, target, capability) in [
        ("access-storage-1", notes, "storage.app"),
        ("access-storage-0", &context.installed[1].id, "storage.app"),
        ("access-feed-0", notes, "file.picker"),
        ("access-storage-0", notes, "storage.other"),
        ("apps-manage", notes, "storage.app"),
    ] {
        let event = gesture(&app, control, review(target, capability));
        assert!(app.dispatch(&mut runtime, &[event]).is_err());
        assert!(app.take_desktop_request().is_none());
    }
    let read = gesture(&app, "access-storage-0", review(notes, "storage.app"));
    app.dispatch(&mut runtime, std::slice::from_ref(&read))?;
    assert_eq!(
        app.take_desktop_request(),
        Some(DesktopRequest::ReviewInstalledAccess {
            id: notes.clone(),
            capability: "storage.app".into(),
        })
    );
    assert!(app.dispatch(&mut runtime, &[read]).is_err());
    let mut reviewed = context.clone();
    reviewed.installed[0].access = Some(InstalledAccess {
        capability: "storage.app".into(),
        state: "denied",
    });
    app.set_desktop_context(&mut runtime, reviewed.clone())?;
    assert_eq!(
        app.workspace_state(&runtime)["installed"][0]["access"],
        json!({"capability":"storage.app", "state":"denied"})
    );
    assert!(app.workspace_state(&runtime)["installed"][1]
        .get("access")
        .is_none());
    reviewed.manager_open = true;
    assert!(app.set_desktop_context(&mut runtime, reviewed).is_err());
    app.set_desktop_context(&mut runtime, context.clone())?;
    let event = gesture(&app, "apps-launch-0", launch(0));
    assert!(app.apps_visible());
    let visible = app.workspace_state(&runtime);
    assert_eq!(visible["catalogIncomplete"], true);
    assert_eq!(
        visible["installed"][0]["capabilities"],
        json!(["storage.app"])
    );
    assert_eq!(visible["installed"][0]["digest"], "c".repeat(64));
    let mut forged = event.clone();
    forged.origin_node_id = Some(gesture(&app, "apps-manage", manage.clone()).target_node_id);
    assert!(app.dispatch(&mut runtime, &[forged]).is_err());
    assert!(app.take_desktop_request().is_none());
    let mut delegated = event.clone();
    delegated.phase = cavetto_scene_mutation::contract::EventPhase::Bubble;
    assert!(app.dispatch(&mut runtime, &[delegated]).is_err());
    assert!(app.take_desktop_request().is_none());
    app.dispatch(&mut runtime, std::slice::from_ref(&event))?;
    assert_eq!(
        app.take_desktop_request(),
        Some(DesktopRequest::Launch {
            id: context.installed[0].id.clone()
        })
    );
    assert!(app.take_desktop_request().is_none());
    assert!(app.dispatch(&mut runtime, &[event]).is_err());
    assert!(app.take_desktop_request().is_none());
    let event = gesture(&app, "apps-manage", manage.clone());
    app.dispatch(&mut runtime, &[event])?;
    assert_eq!(app.take_desktop_request(), Some(DesktopRequest::ManageApps));
    for loading in [true, false] {
        let mut active = context.clone();
        active.manager_open = true;
        active.catalog_loading = loading;
        active.installed[0].running = !loading;
        app.set_desktop_context(&mut runtime, active)?;
        let projected = app.workspace_state(&runtime);
        assert_eq!(projected["installed"][0]["running"], !loading);
        assert_eq!(projected["catalogLoading"], loading);
        assert_eq!(projected["managerOpen"], true);
        for (button, intent) in [
            ("apps-launch-0", launch(0)),
            ("apps-manage", manage.clone()),
        ] {
            let event = gesture(&app, button, intent);
            assert!(app.dispatch(&mut runtime, &[event]).is_err());
            assert!(app.take_desktop_request().is_none());
        }
    }
    app.set_desktop_context(&mut runtime, context.clone())?;
    let event = gesture(&app, "apps-launch-0", launch(0));
    app.dispatch(&mut runtime, &[event])?;
    let stale_launch = launch(0);
    context.manager_available = false;
    context.installed[0].version = 2;
    app.set_desktop_context(&mut runtime, context.clone())?;
    assert!(app.take_desktop_request().is_none());
    let event = gesture(&app, "apps-manage", manage);
    assert!(app.dispatch(&mut runtime, &[event]).is_err());
    let mut missing = context.clone();
    missing.installed[0].digest = None;
    app.set_desktop_context(&mut runtime, missing)?;
    let event = gesture(&app, "apps-launch-0", stale_launch);
    assert!(app.dispatch(&mut runtime, &[event]).is_err());
    assert!(app.take_desktop_request().is_none());
    let revision = app.scene.revision();
    let mut invalid = context.clone();
    invalid.installed[0].digest = Some("a".repeat(63));
    assert!(app.set_desktop_context(&mut runtime, invalid).is_err());
    let mut invalid = context.clone();
    invalid.installed[0].capabilities.push("storage.app".into());
    assert!(app.set_desktop_context(&mut runtime, invalid).is_err());
    let mut duplicate = context.clone();
    duplicate.installed.push(duplicate.installed[0].clone());
    assert!(app.set_desktop_context(&mut runtime, duplicate).is_err());
    context.installed[0].publisher = Some("A".repeat(64));
    assert!(app.set_desktop_context(&mut runtime, context).is_err());
    assert_eq!(app.scene.revision(), revision);
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn home_visit_changes_only_after_an_absent_frame() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), dir.path().join("library"))?;
    let initial = app.home_state();
    assert!(initial["visit"].is_string());
    app.publish(&mut runtime)?;
    assert_eq!(app.home_state()["visit"], initial["visit"]);
    app.open_section(workspace::Section::Apps)?;
    app.publish(&mut runtime)?;
    app.open_app(HOME)?;
    app.publish(&mut runtime)?;
    let resumed = app.home_state();
    assert_ne!(resumed["visit"], initial["visit"]);
    assert_eq!(resumed["placements"], initial["placements"]);
    app.publish(&mut runtime)?;
    assert_eq!(app.home_state()["visit"], resumed["visit"]);
    Ok(())
}

#[test]
fn home_recent_is_bounded_and_only_names_same_session_live_explicit_launches() -> Result<(), String>
{
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), root.clone())?;
    // The initially mounted auxiliary Board is not an explicit visit.
    assert_eq!(app.home_state()["recent"], json!([]));
    for role in [READER, FILES, BOARD, READER, IMAGES] {
        app.open_app(role)?;
        assert!(app.home_state().get("recent").is_none());
    }
    app.open_app(HOME)?;
    assert_eq!(
        app.home_state()["recent"],
        json!(["images", "reader", "board"])
    );
    app.open_section(workspace::Section::Apps)?;
    assert!(app.home_state().get("recent").is_none());
    app.open_app(HOME)?;
    app.uninstall_app(&mut runtime, "images", "retain")?;
    assert_eq!(app.home_state()["recent"], json!(["reader", "board"]));
    app.restore_optional(&mut runtime, "images", Restore::Install)?;
    app.open_app(HOME)?;
    assert_eq!(app.home_state()["recent"], json!(["reader", "board"]));
    app.reload_with(&mut runtime, dashboard_sources(), |_, _| Ok(()))?;
    assert_eq!(app.home_state()["recent"], json!([]));
    app.open_launcher("reader")?;
    app.open_app(HOME)?;
    assert_eq!(app.home_state()["recent"], json!(["reader"]));
    app.close(&mut runtime);
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), root)?;
    assert_eq!(app.home_state()["recent"], json!([]));
    app.open_app(BOOKS)?;
    app.open_app(HOME)?;
    assert_eq!(app.home_state()["recent"], json!(["books"]));
    // Even before the mounted worker is retired, its revoked installation
    // must disappear both from the launch history and from navigation.
    app.core
        .revoke_package("books", cavetto_core::install::DataPolicy::Retain)?;
    assert_eq!(app.home_state()["recent"], json!([]));
    app.open_app(BOOKS)?;
    assert!(app.apps_visible());
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn dashboard_persists_only_valid_appearance_and_resets_the_section_on_restart() -> Result<(), String>
{
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), root.clone())?;
    let settings = json!({"action":"workspace","section":"settings"});
    let light = json!({"action":"appearance","theme":"light"});
    let event = gesture(&app, "theme-light", light.clone());
    assert!(app.dispatch(&mut runtime, &[event]).is_err());
    send(&mut app, &mut runtime, SHELL, settings.clone())?;
    let event = gesture(&app, "theme-light", light.clone());
    app.dispatch(&mut runtime, &[event])?;
    assert_eq!(app.dashboard.theme(), workspace::Theme::Light);
    let pref = app
        .core
        .spaces()
        .system_root
        .join("presentation/workspace.json");
    app.close(&mut runtime);
    let app = Workspace::start(&mut runtime, dashboard_sources(), root.clone())?;
    assert_eq!(app.dashboard.theme(), workspace::Theme::Light);
    assert_eq!(app.dashboard.section, workspace::Section::Home);
    app.close(&mut runtime);
    fs::write(&pref, "{bad").unwrap();
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), root)?;
    assert_eq!(app.dashboard.theme(), workspace::Theme::Dark);
    assert_eq!(app.workspace_state(&runtime)["prefsError"], true);
    send(&mut app, &mut runtime, SHELL, settings)?;
    let event = gesture(&app, "theme-light", light);
    app.dispatch(&mut runtime, &[event])?;
    assert_eq!(fs::read(&pref).unwrap(), b"{bad");
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn dismissing_a_section_and_retiring_a_provider_only_release_their_input_roots(
) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(
        &mut runtime,
        dashboard_sources(),
        dir.path().join("library"),
    )?;
    let home = app.apps[&HOME].mount;
    let board = app.apps[&BOARD].mount;
    let presentation = app.core.presentation();
    presentation.focus(home, 2)?;
    presentation.focus(board, 2)?;
    presentation.capture(board, presentation.scene(board)?.revision(), 2)?;
    let images = app.apps[&IMAGES].target;
    let image_mount = app.apps[&IMAGES].mount;
    assert!(app.core.presentation().unmount(image_mount));
    assert!(app.needs_poll());
    assert!(app.poll(&mut runtime)?);
    assert!(!app.needs_poll());
    assert!(runtime.scene(images).is_err());
    assert_eq!(app.core.presentation().focused(), Some((board, 2)));
    assert_eq!(app.core.presentation().captured(), Some((board, 2)));
    assert!(app.scene().find_by_public_id("staging-board").is_some());
    send(
        &mut app,
        &mut runtime,
        SHELL,
        json!({"action":"workspace","section":"activity"}),
    )?;
    assert_eq!(app.core.presentation().focused(), None);
    assert_eq!(app.core.presentation().captured(), None);
    send(
        &mut app,
        &mut runtime,
        SHELL,
        json!({"action":"workspace","section":"home"}),
    )?;
    assert_eq!(app.core.presentation().focused(), None);
    send(
        &mut app,
        &mut runtime,
        SHELL,
        json!({"action":"retry_bundled","app":"images"}),
    )?;
    assert_eq!(app.active, IMAGES);
    assert_ne!(app.apps[&IMAGES].mount, image_mount);
    let new_images = app.apps[&IMAGES].target;
    app.core
        .set_app_enabled(APPS[IMAGES], false)
        .map_err(|e| e.to_string())?;
    assert!(app.poll(&mut runtime)?);
    assert!(runtime.scene(new_images).is_err());
    assert_ne!(app.active, IMAGES);
    send(&mut app, &mut runtime, SHELL, json!({"action":"board"}))?;
    assert_eq!(app.active, BOARD);
    assert!(app
        .core
        .install_status(APPS[IMAGES])
        .unwrap()
        .is_some_and(|status| !status.enabled));
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn a_new_shell_cannot_replace_live_workers_with_an_incomplete_home() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(
        &mut runtime,
        dashboard_sources(),
        dir.path().join("library"),
    )?;
    let shell = app.shell();
    let before = app.scene().revision();
    let mut candidate = dashboard_sources();
    candidate.bundles[HOME] = provider("home");
    let err = app
        .reload_with(&mut runtime, candidate, |_, _| Ok(()))
        .unwrap_err();
    assert!(err.contains("launchers"));
    assert_eq!(app.shell(), shell);
    assert_eq!(app.scene().revision(), before);
    let event = gesture(
        &app,
        "nav-files",
        json!({"action":"open_workspace_app","app":"files"}),
    );
    app.dispatch(&mut runtime, &[event])?;
    assert_eq!(app.active, FILES);
    app.close(&mut runtime);
    Ok(())
}

mod provider_access_tests;
mod provider_storage_tests;

#[test]
fn activity_tracks_saves_and_reconciliation_without_exposing_files_or_authority(
) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), root.clone())?;
    let article = app.articles[0].id.clone();
    let lock = fs::File::create(root.join(".save.lock")).unwrap();
    lock.lock().unwrap();
    send(&mut app, &mut runtime, SHELL, json!({"action":"reader"}))?;
    send(
        &mut app,
        &mut runtime,
        READER,
        json!({"action":"collect","id":article}),
    )?;
    send(
        &mut app,
        &mut runtime,
        BOARD,
        json!({"action":"save_as","id":article}),
    )?;
    send(&mut app, &mut runtime, FILES, json!({"action":"documents"}))?;
    let task = app.active_task.as_ref().unwrap().0.clone();
    send(&mut app, &mut runtime, SHELL, json!({"action":"reader"}))?;
    let activity = json!({"action":"workspace","section":"activity"});
    send(&mut app, &mut runtime, SHELL, activity.clone())?;
    let waiting = app.workspace_state(&runtime);
    assert_eq!(waiting["tasks"][0]["phase"], "waiting");
    assert_eq!(waiting["tasks"][0]["prepared"], 0);
    assert!(waiting["latestSave"].is_null());
    assert!(!waiting.to_string().contains(task.as_str()));
    let home = json!({"action":"workspace","section":"home"});
    send(&mut app, &mut runtime, SHELL, home)?;
    let overview = app.workspace_state(&runtime);
    assert_eq!(overview["tasks"], waiting["tasks"]);
    assert!(overview["latestSave"].is_null());
    drop(lock);
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.saving() {
        assert!(Instant::now() < deadline);
        app.poll(&mut runtime)?;
        std::thread::sleep(Duration::from_millis(10));
    }
    let Some(Receipt::Saved {
        file,
        sha256,
        bytes,
    }) = app.receipt.clone()
    else {
        return Err("expected a verified receipt".into());
    };
    let overview = app.workspace_state(&runtime);
    assert_eq!(overview["tasks"][0]["phase"], "saved");
    assert!(overview["latestSave"].is_null());
    assert_eq!(app.status, "Saved. Open Files for the receipt.");
    let serialized = overview.to_string();
    for private in [file.as_str(), sha256.as_str(), article.as_str(), task.as_str()] {
        assert!(!serialized.contains(private));
    }
    send(&mut app, &mut runtime, SHELL, activity.clone())?;
    let saved = app.workspace_state(&runtime);
    assert_eq!(saved["latestSave"], json!({"status":"saved","bytes":bytes}));
    let last = &saved["tasks"][0];
    assert_eq!(last["phase"], "saved");
    assert_eq!(last["prepared"], bytes);
    assert_eq!(last["bytes"], bytes);
    for private in [&file, &sha256, &article] {
        assert!(!saved.to_string().contains(private));
    }
    send(&mut app, &mut runtime, SHELL, json!({"action":"files"}))?;
    let files = app.provider_payload(FILES)?.unwrap();
    assert_eq!(files["receipt"]["file"], file);
    assert_eq!(files["receipt"]["sha256"], sha256);
    let hidden = app.workspace_state(&runtime);
    assert!(hidden["latestSave"].is_null());
    assert_eq!(hidden["tasks"], json!([]));
    app.close(&mut runtime);
    fs::write(root.join(&file), "changed by the user").unwrap();
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), root)?;
    send(&mut app, &mut runtime, SHELL, activity)?;
    let reopened = app.workspace_state(&runtime);
    assert_eq!(reopened["latestSave"], json!({"status":"unknown"}));
    assert_eq!(reopened["tasks"][0]["phase"], "saved");
    app.close(&mut runtime);
    Ok(())
}

#[cfg(feature = "node-compat")]
#[test]
fn node_storage_follows_foundation_install_across_reload() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(10))?;
    runtime.configure_node_apps(
        |_| {
            Some(cavetto_spidermonkey::NodeConfig::sandboxed(include_str!(
                "../../../tools/node-compat/dist/bootstrap.js"
            )))
        },
        |_| {},
    );
    let sources = || -> Result<Sources, String> {
        let mut bundles: Vec<_> = APPS.into_iter().map(provider).collect();
        for index in [READER, BOARD] {
            bundles[index] = provider_script(
                APPS[index],
                &[],
                None,
                None,
                r#"
                const fs = require("node:fs");
                const name = "generation.txt";
                const prev = fs.existsSync(name) ? fs.readFileSync(name, "utf8") : "";
                fs.writeFileSync(name, prev + "ROLE");
                "#,
            );
        }
        Ok(Sources {
            default_feed: false,
            bundles,
            skins: BTreeMap::from([("shell-deck".into(), test_skin_bundle("shell-deck", true))]),
            articles: storage::parse_feed(include_str!("../../../apps/foundation/welcome.xml"))?,
        })
    };
    let mut app = Workspace::start(&mut runtime, sources()?, dir.path().join("library"))?;
    let images = APPS[IMAGES];
    let retained = app.core.app_sandbox_dir(images)?.join("retained.txt");
    fs::write(&retained, b"original").map_err(|e| e.to_string())?;
    let healthy = app.bundled_sources[images].clone();
    let exited = provider_script(
        images,
        &[],
        None,
        None,
        r#"cavettoEmit(JSON.stringify([["create",1,"fragment","",""]])); process.exit(1);"#,
    );
    app.bundled_sources.insert(images.into(), exited);
    app.release_optional(&mut runtime, IMAGES)?;
    for mode in [Restore::Retry, Restore::Enable, Restore::Install] {
        match mode {
            Restore::Retry => {}
            Restore::Enable => {
                app.core
                    .set_app_enabled(images, false)
                    .map_err(|e| e.to_string())?;
            }
            Restore::Install => {
                app.core
                    .uninstall_tiered(images, UninstallLevel::RetainAppData)?;
            }
        }
        let before = app
            .core
            .install_status(images)
            .map_err(|e| e.to_string())?
            .unwrap();
        let error = app
            .restore_optional(&mut runtime, images, mode)
            .unwrap_err();
        assert!(error.contains("retired generation"), "{error}");
        assert!(!app.apps.contains_key(&IMAGES));
        let after = app
            .core
            .install_status(images)
            .map_err(|e| e.to_string())?
            .unwrap();
        assert_eq!(
            (before.installed, before.enabled, before.sandbox_retained),
            (after.installed, after.enabled, after.sandbox_retained)
        );
        assert_eq!(fs::read(&retained).map_err(|e| e.to_string())?, b"original");
    }
    app.bundled_sources.insert(images.into(), healthy);
    app.restore_optional(&mut runtime, images, Restore::Install)?;
    assert!(runtime.subject(app.apps[&IMAGES].target)?.is_live());
    let original = app.apps[&BOARD].target;
    let mut candidate = sources()?;
    // Exiting after emitting a valid frame must not replace the live board.
    candidate.bundles[BOARD] = provider_script(
        APPS[BOARD],
        &[],
        None,
        None,
        r#"cavettoEmit(JSON.stringify([["create",1,"fragment","",""]])); process.exit(1);"#,
    );
    candidate.bundles[READER] = provider(APPS[READER]);
    let failure = app.reload_with(&mut runtime, candidate, |_, _| Ok(())).unwrap_err();
    assert!(failure.contains("retired generation"), "{failure}");
    assert_eq!(app.apps[&BOARD].target, original);
    assert!(runtime.subject(original)?.is_live());
    assert!(runtime.scene(original)?.root_id().is_some());
    app.reload_with(&mut runtime, sources()?, |_, _| Ok(()))?;
    for index in [READER, BOARD] {
        let file = app
            .core
            .app_sandbox_dir(APPS[index])?
            .join("storage/node-files/generation.txt");
        assert_eq!(fs::read_to_string(file).unwrap(), APPS[index].repeat(2));
    }
    send(
        &mut app,
        &mut runtime,
        SHELL,
        json!({"action":"switch_skin","skin":"deck"}),
    )?;
    assert_eq!(app.skin(), Skin::deck());
    app.close(&mut runtime);

    // A deck that exits with both surfaces present still needs the standard shell.
    let exited_deck = provider_script(
        "shell-deck",
        &[],
        None,
        None,
        r#"cavettoEmit(JSON.stringify([
            ["create",1,"fragment","",""],
            ["create",2,"element","column",""], ["attr",2,"id","app-surface"], ["insert",1,2,null],
            ["create",3,"element","column",""], ["attr",3,"id","aux-surface"], ["insert",1,3,null]
        ])); process.exit(0);"#,
    );
    let app = Workspace::start(
        &mut runtime,
        sources()?.with_skin("shell-deck", exited_deck),
        dir.path().join("library"),
    )?;
    assert_eq!(app.skin(), Skin::columns());
    assert!(runtime.subject(app.shell())?.is_live());
    app.close(&mut runtime);
    Ok(())
}
