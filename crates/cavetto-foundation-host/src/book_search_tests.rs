//! Compiled application + native data bridge, without claiming Rune painting.
use super::*;

fn input(app: &mut Workspace, runtime: &mut Runtime, id: &str, kind: &str, value: Value) -> Result<(), String> {
    let scene = app.scene();
    let node = scene.find_by_public_id(id).ok_or_else(|| format!("missing control {id}"))?;
    let event: HostEvent = serde_json::from_value(json!({
        "event_id":1,"event_type":kind,"target_node_id":node,"public_id":id,
        "window_id":"books-test","scene_revision":scene.revision(),"phase":"target",
        "value":value,"pointer_capture":false,"sequence":1,"timestamp_monotonic_ns":0
    })).map_err(|error| error.to_string())?;
    app.dispatch(runtime, &[event]).map_err(|error| format!("{id}: {error}"))
}

fn compiled_sources() -> Result<Sources, String> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for role in APPS {
        let manifest_path = root.join(format!("dist/{role}.debug.js.manifest.json"));
        let manifest = fs::read(&manifest_path).map_err(|error| format!("build current Foundation debug inputs: {error}"))?;
        let info: Value = serde_json::from_slice(&manifest).map_err(|error| error.to_string())?;
        for module in info["modules"].as_array().ok_or("module manifest missing")? {
            let path = root.join(module["module_id"].as_str().ok_or("module path missing")?);
            let data = fs::read(path).map_err(|error| error.to_string())?;
            if sha256_hex(&data) != module["digest"].as_str().ok_or("module digest missing")? {
                return Err(format!("stale debug module for {role}; rebuild from this checkout"));
            }
        }
        files.push((manifest, fs::read(root.join(format!("dist/{role}.debug.js"))).map_err(|error| error.to_string())?));
    }
    let packages = std::array::from_fn(|index| (files[index].0.as_slice(), files[index].1.as_slice()));
    Sources::from_embedded(packages, include_bytes!("../../../apps/foundation/welcome.xml"))
}

#[test]
fn old_books_export_marker_cannot_authorize_a_private_snapshot() -> Result<(), String> {
    let legacy_source = r#"
        cavettoEmit(JSON.stringify([
            ["create",1,"fragment","",""], ["create",2,"element","button",""],
            ["attr",2,"id","books"], ["attr",2,"data-books-excerpt-export","v1"],
            ["insert",1,2,null]
        ]));
        let received = [];
        globalThis.__cavettoReceive = ({type,value}) => {
            if (type === "state") return "null";
            if (type === "test_messages") return JSON.stringify(received);
            if (type === "book_export_excerpt") {
                received.push(value.text);
                throw Error("Invalid message");
            }
            return "null";
        };
    "#;
    let manifest = json!({
        "artifact_id":"books:release",
        "artifact_digest":sha256_hex(legacy_source.as_bytes()),
    });
    let mut sources = permissions::dashboard_sources();
    sources.bundles[BOOKS] = Bundle::from_trusted_manifest(
        &manifest.to_string(), legacy_source.into(),
    )?;
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    let mut runtime = Runtime::new(temp.path().into(), std::time::Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, sources, home.clone())?;
    fs::write(home.join("source.txt"), "Private quotation").unwrap();
    app.apply(&mut runtime, SHELL, Action::Books)?;
    app.apply(&mut runtime, BOOKS, Action::BooksImport { path: "source.txt".into() })?;
    let state = app.provider_payload(BOOKS)?.ok_or("missing Books state")?;
    let revision = state["current"]["revision"].as_str().ok_or("missing source revision")?;
    app.apply(&mut runtime, BOOKS, Action::BooksExcerpt {
        revision: revision.into(), position: 0, index: 0,
    })?;
    let index = app.core.data_dir(&app.apps[&BOOKS].subject)?.join("books.json");
    let checkpoint = fs::read(&index).unwrap();
    assert_eq!(
        app.apply(&mut runtime, BOOKS, Action::BooksExport { index: 0 }).unwrap_err(),
        BOOKS_EXPORT_UNAVAILABLE,
    );
    let messages = runtime.message(app.apps[&BOOKS].target, &json!({"type":"test_messages"}))?;
    assert_eq!(messages, json!([providers::BOOK_EXPORT_PROBE_PREFIX.trim_end()]));
    assert_eq!(fs::read(index).unwrap(), checkpoint);
    assert!(!home.join("Documents/books").exists());
    app.close(&mut runtime);
    Ok(())
}

#[test]
#[ignore = "requires current Foundation debug bundles and the original79 fixture via CAVETTO_ISLANDS_EPUB"]
fn compiled_books_islands_denial_then_real_first_chapter() -> Result<(), String> {
    let path = std::env::var_os("CAVETTO_ISLANDS_EPUB").ok_or("missing Islands EPUB fixture")?;
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    let spaces = Workspace::native_spaces(home.clone(), temp.path().join("system"))?;
    let mut runtime = Runtime::new_with_spaces(spaces.clone(), std::time::Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut runtime, compiled_sources()?, spaces)?;
    let candidate = "Islands.EPUB";
    fs::copy(path, home.join(candidate)).map_err(|error| error.to_string())?;
    app.apply(&mut runtime, SHELL, Action::Books)?;
    app.publish(&mut runtime)?;
    let owner = app.apps[&BOOKS].subject.clone();
    let index = app.core.data_dir(&owner)?.join("books.json");
    app.core.gateway(&owner)?.revoke(owner.generation(), "storage.app")?;
    eprintln!("D10_ISLANDS_DENIED_BEGIN");
    let denied = app.apply(&mut runtime, BOOKS, Action::BooksImport { path: candidate.into() });
    eprintln!("D10_ISLANDS_DENIED_END");
    assert_eq!(denied.unwrap_err(), provider_storage::DENIED);
    assert!(!index.exists());

    app.core.gateway(&owner)?.grant(owner.generation(), "storage.app",
        serde_json::from_value(json!({"kind":"session"})).unwrap())?;
    app.publish(&mut runtime)?;
    input(&mut app, &mut runtime, "book-import", "click", Value::Null)?;
    let state = app.provider_payload(BOOKS)?.ok_or("missing Books state")?;
    assert_eq!(state["current"]["title"], "Islands");
    assert_eq!(state["current"]["chapter"], "Section 1");
    assert_eq!(state["current"]["position"], 0);
    assert_eq!(state["current"]["text"], "First");
    for (id, expected) in [("book-chapter", "Section 1 · 1 / 2"), ("book-passage", "First")] {
        let scene = app.scene();
        let node = scene.find_by_public_id(id).ok_or(id)?;
        assert_eq!(scene.text_content(node), expected);
    }
    assert!(index.is_file());
    app.close(&mut runtime);
    Ok(())
}

#[test]
#[ignore = "requires current npm debug Foundation artifacts; build --foundation --profile=debug first"]
fn compiled_books_exports_saved_legacy_snapshot_as_exact_bytes() -> Result<(), String> {
    const LEGACY_TEXT: &str = "第一行\r\n第二行 e\u{301} 🙂";
    check_legacy_export(LEGACY_TEXT)?;
    // Previous Books direct export accepted this saved quotation, even though
    // it is too large for the separate Board-document transport.
    let old_large_excerpt = LEGACY_TEXT.repeat((512 * 1024) / LEGACY_TEXT.len() + 1);
    check_legacy_export(&old_large_excerpt)
}

fn check_legacy_export(text: &str) -> Result<(), String> {
    let temp = tempfile::tempdir().map_err(|error| error.to_string())?;
    let home = temp.path().join("home");
    let spaces = Workspace::native_spaces(home.clone(), temp.path().join("system"))?;
    let mut runtime = Runtime::new_with_spaces(spaces.clone(), std::time::Duration::from_secs(30))?;
    let initial = Workspace::start_with_spaces(&mut runtime, compiled_sources()?, spaces.clone())?;
    let business = initial.core.data_dir(&initial.apps[&BOOKS].subject)?;
    let revision = "a".repeat(64);
    let excerpt = json!({
        "title": "旧书 \"原题\" 🙂",
        "chapter": "旧章",
        "passage": 1,
        "revision": revision,
        "text": text,
    });
    let index = business.join("books.json");
    let legacy = json!({
        "shelf": [], "current": null, "positions": {}, "bookmarks": {},
        "annotations": {}, "excerpts": [excerpt.clone()], "status": "", "receipt": null,
    });
    fs::write(&index, serde_json::to_vec(&legacy).unwrap()).map_err(|error| error.to_string())?;
    initial.close(&mut runtime);

    let mut app = Workspace::start_with_spaces(&mut runtime, compiled_sources()?, spaces)?;
    app.apply(&mut runtime, SHELL, Action::Books)?;
    app.publish(&mut runtime)?;
    let state = app.provider_payload(BOOKS)?.ok_or("missing Books projection")?;
    assert_eq!(state["excerpts"][0]["text"], excerpt["text"]);
    input(&mut app, &mut runtime, "book-export", "click", Value::Null)?;
    let expected = format!(
        "{text}\n\n— 旧书 \"原题\" 🙂 · 旧章 · passage 1 · SHA-256 {revision}\n"
    );
    let digest = sha256_hex(expected.as_bytes());
    let relative = format!("Documents/books/excerpt-{}.md", &digest[..12]);
    let disk = home.join(&relative);
    assert_eq!(fs::read(&disk).unwrap(), expected.as_bytes());
    let state = app.provider_payload(BOOKS)?.unwrap();
    assert_eq!(state["receipt"], json!({
        "status":"saved", "file":relative, "sha256":digest, "bytes":expected.len(),
    }));
    let checkpoint: Value = serde_json::from_slice(&fs::read(&index).unwrap()).unwrap();
    assert_eq!(checkpoint["excerpts"], json!([excerpt]));

    let owner = app.apps[&BOOKS].subject.clone();
    app.core.gateway(&owner)?.revoke(owner.generation(), "storage.app")?;
    let mut replacement = checkpoint;
    replacement["excerpts"][0]["text"] = json!("New authorized excerpt");
    let replacement = serde_json::to_vec(&replacement).unwrap();
    fs::write(&index, &replacement).unwrap();
    app.core.gateway(&owner)?.grant(owner.generation(), "storage.app",
        serde_json::from_value(json!({"kind":"session"})).unwrap())?;
    assert_eq!(
        app.apply(&mut runtime, BOOKS, Action::BooksExport { index: 0 }).unwrap_err(),
        "excerpt changed",
    );

    app.core.gateway(&owner)?.revoke(owner.generation(), "storage.app")?;
    assert!(app.apply(&mut runtime, BOOKS, Action::BooksExport { index: 0 }).is_err());
    assert_eq!(fs::read(&index).unwrap(), replacement);
    assert_eq!(fs::read(&disk).unwrap(), expected.as_bytes());
    assert_eq!(fs::read_dir(home.join("Documents/books")).unwrap().count(), 1);
    app.close(&mut runtime);
    Ok(())
}

#[test]
#[ignore = "requires current npm debug Foundation artifacts; build --foundation --profile=debug first"]
fn compiled_books_search_locates_unexcerpted_body_via_native_poll() -> Result<(), String> {
    let sources = compiled_sources;
    let temp = tempfile::tempdir().map_err(|error| error.to_string())?;
    let home = temp.path().join("home");
    fs::create_dir(&home).map_err(|error| error.to_string())?;
    let mut text = (0..24).map(|index| format!("Passage {index} with unrelated body.\n")).collect::<String>();
    text.push_str("An unexcerpted hidden phrase at the end.\n");
    fs::write(home.join("long.txt"), text).map_err(|error| error.to_string())?;
    let mut runtime = Runtime::new(temp.path().join("runtime"), std::time::Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, sources()?, home.clone())?;
    app.apply(&mut runtime, SHELL, Action::Books)?;
    app.publish(&mut runtime)?;
    input(&mut app, &mut runtime, "book-import", "click", Value::Null)?;
    input(&mut app, &mut runtime, "book-text-search", "input", json!("hidden phrase"))?;
    input(&mut app, &mut runtime, "book-find-text", "click", Value::Null)?;
    assert!(app.book_scan.is_some());
    let mut polls = 0;
    while app.book_scan.is_some() {
        assert!(polls < 20, "bounded scan did not finish");
        app.poll(&mut runtime)?;
        polls += 1;
    }
    assert!(polls > 1, "search did not traverse the full book");
    input(&mut app, &mut runtime, "book-match-next", "click", Value::Null)?;
    let business = app.core.data_dir(&app.apps[&BOOKS].subject)?;
    let payload = app.media.books.payload(&home, &business);
    assert_eq!(payload["current"]["position"], 24);
    assert_eq!(payload["current"]["text"], "An unexcerpted hidden phrase at the end.");
    assert_eq!(payload["excerpts"].as_array().map(Vec::len), Some(0));
    input(&mut app, &mut runtime, "book-highlight", "click", Value::Null)?;
    assert_eq!(app.media.books.payload(&home, &business)["current"]["annotation"]["highlight"], true);
    input(&mut app, &mut runtime, "book-edit-note", "click", Value::Null)?;
    input(&mut app, &mut runtime, "book-note-draft", "input", json!("Discuss this passage 🙂"))?;
    input(&mut app, &mut runtime, "book-save-note", "click", Value::Null)?;
    assert_eq!(app.media.books.payload(&home, &business)["current"]["annotation"]["note"], "Discuss this passage 🙂");
    input(&mut app, &mut runtime, "book-find-text", "click", Value::Null)?;
    input(&mut app, &mut runtime, "book-search-cancel", "click", Value::Null)?;
    assert!(app.book_scan.is_none());
    app.close(&mut runtime);
    let mut reopened = Workspace::start(&mut runtime, sources()?, home.clone())?;
    reopened.apply(&mut runtime, SHELL, Action::Books)?;
    reopened.publish(&mut runtime)?;
    let business = reopened.core.data_dir(&reopened.apps[&BOOKS].subject)?;
    let restored = reopened.media.books.payload(&home, &business);
    assert_eq!(restored["current"]["position"], 24);
    assert_eq!(restored["current"]["annotation"], json!({"highlight":true,"note":"Discuss this passage 🙂"}));
    reopened.close(&mut runtime);
    Ok(())
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "requires current npm debug Foundation artifacts; build --foundation --profile=debug first"]
fn compiled_books_upgrade_requires_distinct_native_reviews_and_independent_sharing() -> Result<(), String> {
    use provider_access::Link;
    let temp = tempfile::tempdir().map_err(|error| error.to_string())?;
    let home = temp.path().join("home");
    let spaces = Workspace::native_spaces(home.clone(), temp.path().join("system"))?;
    {
        let mut core = Core::open_spaces(spaces.clone())?;
        let legacy = books_upgrade::role_manifest(1)?;
        let bytes = legacy.pack(b"books:books:foundation")?;
        core.import_package(&bytes, &sha256_hex(&bytes))?;
    }
    fs::create_dir_all(&home).map_err(|error| error.to_string())?;
    fs::write(home.join("review.txt"), "Keep my original book.").map_err(|error| error.to_string())?;
    let mut runtime = Runtime::new_with_spaces(spaces.clone(), std::time::Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut runtime, compiled_sources()?, spaces)?;
    let desktop = DesktopContext {platform:"linux".into(), provider_access_available:true, ..Default::default()};
    app.set_desktop_context(&mut runtime, desktop.clone())?;
    app.apply(&mut runtime, SHELL, Action::Books)?;
    app.publish(&mut runtime)?;
    input(&mut app, &mut runtime, "book-import", "click", Value::Null)?;
    let old = app.apps[&BOOKS].subject.clone();
    let old_vm = app.apps[&BOOKS].target;
    let business = app.core.data_dir(&old)?;
    let before = fs::read(business.join("books.json")).map_err(|error| error.to_string())?;
    assert_eq!(old.version(), 1);
    assert!(app.provider_allowed(Link::Collect) && app.provider_allowed(Link::Save));
    assert!(!app.provider_allowed(Link::BooksCollect));
    let policy_path = app.core.spaces().system_root.join("presentation/provider-access.json");
    let mut legacy_policy: Value = serde_json::from_slice(&fs::read(&policy_path).map_err(|error| error.to_string())?)
        .map_err(|error| error.to_string())?;
    legacy_policy["version"] = json!(1);
    legacy_policy.as_object_mut().unwrap().remove("books_collect");
    fs::write(&policy_path, serde_json::to_vec(&legacy_policy).map_err(|error| error.to_string())?)
        .map_err(|error| error.to_string())?;
    app.access = provider_access::ProviderAccess::activate(&mut app.core, &runtime, &app.apps, false)?;
    assert!(app.provider_allowed(Link::Collect) && app.provider_allowed(Link::Save));
    assert!(!app.provider_allowed(Link::BooksCollect));
    assert!(app.apply(&mut runtime, BOOKS, Action::ConfirmBooksUpdate {}).is_err());
    app.publish(&mut runtime)?;
    let update = |app: &mut Workspace, runtime: &mut Runtime, id: &str| -> Result<BooksUpdateRequest, String> {
        input(app, runtime, id, "click", Value::Null)?;
        match app.take_desktop_request() {
            Some(DesktopRequest::Books(request)) => Ok(request),
            _ => Err("expected a native Books request".into()),
        }
    };
    let dropped = update(&mut app, &mut runtime, "book-update-review")?;
    assert!(app.books_update_review.is_none());
    app.apply_books_update_request(&mut runtime, dropped.clone())?;
    assert!(app.apply_books_update_request(&mut runtime, dropped).is_err());
    let stale = update(&mut app, &mut runtime, "book-update-confirm")?;
    let mut unavailable = desktop.clone();
    unavailable.provider_access_available = false;
    app.set_desktop_context(&mut runtime, unavailable)?;
    assert!(app.apply_books_update_request(&mut runtime, stale).is_err());
    assert_eq!(app.apps[&BOOKS].subject.version(), 1);
    app.set_desktop_context(&mut runtime, desktop)?;
    let review = update(&mut app, &mut runtime, "book-update-review")?;
    app.apply_books_update_request(&mut runtime, review)?;
    let failed_confirm = update(&mut app, &mut runtime, "book-update-confirm")?;
    let installation_dir = app.core.spaces().system_root.join("installs").join(sha256_hex(b"books"));
    let original_mode = fs::metadata(&installation_dir).map_err(|error| error.to_string())?.permissions();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&installation_dir, fs::Permissions::from_mode(0o555)).map_err(|error| error.to_string())?;
    let failed = app.apply_books_update_request(&mut runtime, failed_confirm);
    fs::set_permissions(&installation_dir, original_mode).map_err(|error| error.to_string())?;
    failed?;
    assert!(old.is_live());
    assert_eq!(app.apps[&BOOKS].subject.version(), 1);
    assert_eq!(app.books_update_status.as_deref(), Some("Update failed. The previous Books is still active."));
    assert_eq!(fs::read(business.join("books.json")).map_err(|error| error.to_string())?, before);
    let review = update(&mut app, &mut runtime, "book-update-review")?;
    app.apply_books_update_request(&mut runtime, review)?;
    let confirm = update(&mut app, &mut runtime, "book-update-confirm")?;
    app.apply_books_update_request(&mut runtime, confirm.clone())?;
    assert!(app.apply_books_update_request(&mut runtime, confirm).is_err());
    assert!(!old.is_live());
    assert_eq!(app.apps[&BOOKS].subject.version(), 2);
    assert_eq!(app.apps[&BOOKS].target, old_vm);
    assert_eq!(fs::read(business.join("books.json")).map_err(|error| error.to_string())?, before);
    assert!(app.provider_allowed(Link::Collect) && app.provider_allowed(Link::Save));
    assert!(!app.provider_allowed(Link::BooksCollect));
    app.apply(&mut runtime, SHELL, Action::Workspace {section:workspace::Section::Apps})?;
    app.publish(&mut runtime)?;
    let access = |app: &mut Workspace, runtime: &mut Runtime, id: &str| -> Result<ProviderAccessRequest, String> {
        input(app, runtime, id, "click", Value::Null)?;
        match app.take_desktop_request() {
            Some(DesktopRequest::ProviderAccess(request)) => Ok(request),
            _ => Err("expected a native connection request".into()),
        }
    };
    let allow = access(&mut app, &mut runtime, "provider-books_collect-allow")?;
    app.apply_provider_access(&mut runtime, allow)?;
    assert!(!app.provider_allowed(Link::BooksCollect));
    let confirm = access(&mut app, &mut runtime, "provider-books_collect-confirm")?;
    app.apply_provider_access(&mut runtime, confirm)?;
    assert!(app.provider_allowed(Link::BooksCollect));
    let revoke = access(&mut app, &mut runtime, "provider-books_collect-revoke")?;
    app.apply_provider_access(&mut runtime, revoke)?;
    assert!(!app.provider_allowed(Link::BooksCollect));
    assert!(app.provider_allowed(Link::Collect) && app.provider_allowed(Link::Save));
    app.close(&mut runtime);
    Ok(())
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "requires current debug applications plus CAVETTO_LEGACY_BOOKS_MANIFEST from a52 source"]
fn real_legacy_books_artifact_requires_current_interface_before_role_update() -> Result<(), String> {
    let path = PathBuf::from(std::env::var("CAVETTO_LEGACY_BOOKS_MANIFEST").map_err(|_| "provide verified legacy Books manifest")?);
    let legacy_manifest = fs::read_to_string(&path).map_err(|error| error.to_string())?;
    let artifact_path = path.with_file_name("books.debug.js");
    let legacy_source = fs::read_to_string(artifact_path).map_err(|error| error.to_string())?;
    let old_info: Value = serde_json::from_str(&legacy_manifest).map_err(|error| error.to_string())?;
    let legacy = Bundle::from_trusted_manifest(&legacy_manifest, legacy_source)?;
    let mut old_sources = compiled_sources()?;
    old_sources.bundles[BOOKS] = legacy;
    let temp = tempfile::tempdir().map_err(|error| error.to_string())?;
    let home = temp.path().join("home");
    let spaces = Workspace::native_spaces(home.clone(), temp.path().join("system"))?;
    {
        let mut core = Core::open_spaces(spaces.clone())?;
        let old = books_upgrade::role_manifest(1)?.pack(b"books:books:foundation")?;
        core.import_package(&old, &sha256_hex(&old))?;
    }
    fs::create_dir_all(&home).map_err(|error| error.to_string())?;
    fs::write(home.join("original.txt"), "Original content survives the interface update.").map_err(|error| error.to_string())?;
    let desktop = DesktopContext {platform:"linux".into(), provider_access_available:true, ..Default::default()};
    let mut runtime = Runtime::new_with_spaces(spaces.clone(), std::time::Duration::from_secs(30))?;
    let mut old = Workspace::start_with_spaces(&mut runtime, old_sources, spaces.clone())?;
    old.set_desktop_context(&mut runtime, desktop.clone())?;
    old.apply(&mut runtime, SHELL, Action::Books)?;
    old.publish(&mut runtime)?;
    input(&mut old, &mut runtime, "book-import", "click", Value::Null)?;
    assert_eq!(old.apps[&BOOKS].subject.version(), 1);
    assert!(old.scene.find_by_public_id("book-update-review").is_none());
    assert!(old.provider_payload(BOOKS)?.unwrap()["status"].as_str().unwrap().contains("current Books interface"));
    let old_target = old.apps[&BOOKS].target;
    let business = old.core.data_dir(&old.apps[&BOOKS].subject)?;
    let before = fs::read(business.join("books.json")).map_err(|error| error.to_string())?;
    assert!(old.apply(&mut runtime, BOOKS, Action::ConfirmBooksUpdate {}).is_err());
    old.close(&mut runtime);
    assert!(runtime.subject(old_target).is_err());
    let mut current = Workspace::start_with_spaces(&mut runtime, compiled_sources()?, spaces)?;
    current.set_desktop_context(&mut runtime, desktop)?;
    current.apply(&mut runtime, SHELL, Action::Books)?;
    current.publish(&mut runtime)?;
    assert!(current.scene.find_by_public_id("book-update-review").is_some());
    let new_manifest_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../dist/books.debug.js.manifest.json");
    let new_info: Value = serde_json::from_slice(&fs::read(new_manifest_path).map_err(|error| error.to_string())?)
        .map_err(|error| error.to_string())?;
    assert_ne!(old_info["artifact_digest"], new_info["artifact_digest"]);
    let active_target = current.apps[&BOOKS].target;
    for id in ["book-update-review", "book-update-confirm"] {
        input(&mut current, &mut runtime, id, "click", Value::Null)?;
        let Some(DesktopRequest::Books(request)) = current.take_desktop_request() else {
            return Err("expected trusted Books update request".into());
        };
        current.apply_books_update_request(&mut runtime, request)?;
    }
    assert_eq!(current.apps[&BOOKS].subject.version(), 2);
    assert_eq!(current.apps[&BOOKS].target, active_target);
    assert_eq!(fs::read(business.join("books.json")).map_err(|error| error.to_string())?, before);
    assert!(current.scene.find_by_public_id("book-find-text").is_some());
    input(&mut current, &mut runtime, "book-text-search", "input", json!("survives"))?;
    input(&mut current, &mut runtime, "book-find-text", "click", Value::Null)?;
    while current.book_scan.is_some() { current.poll(&mut runtime)?; }
    input(&mut current, &mut runtime, "book-match-next", "click", Value::Null)?;
    assert!(!current.provider_allowed(provider_access::Link::BooksCollect));
    println!("legacy artifact={} current artifact={}", old_info["artifact_digest"], new_info["artifact_digest"]);
    current.close(&mut runtime);
    Ok(())
}

#[test]
#[ignore = "requires current debug Foundation artifacts"]
fn compiled_reader_board_uses_bounded_ts_document_migration_and_reopen() -> Result<(), String> {
    let temp = tempfile::tempdir().map_err(|error| error.to_string())?;
    let home = temp.path().join("home");
    fs::create_dir(&home).map_err(|error| error.to_string())?;
    let mut runtime = Runtime::new(temp.path().join("runtime"), std::time::Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, compiled_sources()?, home.clone())?;
    let id = app.articles[0].id.clone();
    app.apply(&mut runtime, SHELL, Action::Reader)?;
    app.publish(&mut runtime)?;
    input(&mut app, &mut runtime, "collect", "click", Value::Null)?;
    let dir = app.core.data_dir(&app.apps[&BOARD].subject)?;
    let value: Value = serde_json::from_slice(&fs::read(dir.join("board.json")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    assert_eq!(value["version"], 2, "real Reader collection bypassed the typed TS model");
    assert_eq!(value["entries"], json!([{"kind":"article", "id":id}]));
    app.close(&mut runtime);
    let mut reopened = Workspace::start(&mut runtime, compiled_sources()?, home.clone())?;
    assert_eq!(reopened.board.as_slice(), &[id.clone()]);
    assert_eq!(reopened.provider_payload(BOARD)?.unwrap()["items"][0]["id"], id);
    // An externally restored valid empty array must not be overwritten by the
    // old displayed collection; the product retry then observes the empty state.
    fs::write(dir.join("board.json"), b"[]").map_err(|e| e.to_string())?;
    assert!(reopened.apply(&mut runtime, BOARD, Action::Remove{id:id.clone()}).is_err());
    assert_eq!(fs::read(dir.join("board.json")).map_err(|e| e.to_string())?, b"[]");
    reopened.apply(&mut runtime, BOARD, Action::RetryBoard)?;
    assert!(reopened.board.as_slice().is_empty());
    reopened.close(&mut runtime);
    // Full old indexes exceed a single mailbox. Validate and move one
    // existing Reader reference through the same bounded protocol, with no
    // truncation or publication until the complete TS output is available.
    let mut legacy: Vec<String> = (0..4096).map(|index| format!("{index:064x}")).collect();
    legacy[4000] = id.clone();
    fs::write(dir.join("board.json"), serde_json::to_vec(&legacy).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let mut full = Workspace::start(&mut runtime, compiled_sources()?, home)?;
    assert_eq!(full.board.as_slice(), legacy.as_slice());
    full.apply(&mut runtime, READER, Action::Collect {id:id.clone()})?;
    assert_eq!(full.board.as_slice().len(), 4096);
    assert_eq!(full.board.as_slice()[0], id);
    assert_eq!(full.board.as_slice()[1], legacy[0]);
    let persisted: Value = serde_json::from_slice(&fs::read(dir.join("board.json")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    assert_eq!(persisted["entries"].as_array().unwrap().len(), 4096);
    full.close(&mut runtime);
    Ok(())
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "requires current debug Foundation artifacts; optional verified old Books source is a red fixture only"]
fn compiled_books_collects_source_snapshot_with_independent_permission() -> Result<(), String> {
    use provider_access::Link;
    let temp = tempfile::tempdir().map_err(|error| error.to_string())?;
    let home = temp.path().join("home");
    let spaces = Workspace::native_spaces(home.clone(), temp.path().join("system"))?;
    {
        let mut core = Core::open_spaces(spaces.clone())?;
        let bytes = books_upgrade::role_manifest(2)?.pack(b"books:books:foundation")?;
        core.import_package(&bytes, &sha256_hex(&bytes))?;
    }
    fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    fs::write(home.join("source.txt"), format!("a{} end", "\u{0301}".repeat(12000))).map_err(|e| e.to_string())?;
    let mut sources = compiled_sources()?;
    if let Ok(path) = std::env::var("CAVETTO_BOOKS_COLLECT_RED_MANIFEST") {
        let path = PathBuf::from(path);
        let manifest = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let source = fs::read_to_string(path.with_file_name("books.debug.js")).map_err(|e| e.to_string())?;
        eprintln!("red Books artifact {}", sha256_hex(source.as_bytes()));
        sources.bundles[BOOKS] = Bundle::from_trusted_manifest(&manifest, source)?;
    }
    let mut runtime = Runtime::new_with_spaces(spaces.clone(), std::time::Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut runtime, sources, spaces)?;
    app.set_desktop_context(&mut runtime, DesktopContext {platform:"linux".into(), provider_access_available:true, ..Default::default()})?;
    let reader = app.articles[0].id.clone();
    app.apply(&mut runtime, READER, Action::Collect {id:reader.clone()})?;
    app.apply(&mut runtime, SHELL, Action::Books)?;
    app.publish(&mut runtime)?;
    input(&mut app, &mut runtime, "book-import", "click", Value::Null)?;
    input(&mut app, &mut runtime, "book-excerpt", "click", Value::Null)?;
    assert!(app.scene().find_by_public_id("book-collect").is_some(), "Books has no real Add to board entry");
    assert!(!app.provider_allowed(Link::BooksCollect));
    assert!(input(&mut app, &mut runtime, "book-collect", "click", Value::Null).is_err(), "disabled collection accepted input");
    assert_eq!(app.board.as_slice(), &[reader.clone()]);
    let access = |app: &mut Workspace, runtime: &mut Runtime, id: &str| -> Result<(), String> {
        input(app, runtime, id, "click", Value::Null)?;
        let Some(DesktopRequest::ProviderAccess(request)) = app.take_desktop_request() else {return Err("expected connection review".into())};
        app.apply_provider_access(runtime, request)
    };
    app.apply(&mut runtime, SHELL, Action::Workspace {section:workspace::Section::Apps})?;
    app.publish(&mut runtime)?;
    access(&mut app, &mut runtime, "provider-books_collect-allow")?;
    access(&mut app, &mut runtime, "provider-books_collect-confirm")?;
    assert!(app.provider_allowed(Link::BooksCollect));
    app.apply(&mut runtime, SHELL, Action::Books)?;
    app.publish(&mut runtime)?;
    let book_dir = app.core.data_dir(&app.apps[&BOOKS].subject)?;
    let original = app.media.books.payload(&home, &book_dir);
    let book = original["current"]["id"].as_str().unwrap().to_owned();
    input(&mut app, &mut runtime, "book-collect", "click", Value::Null)?;
    assert_eq!(app.active, BOARD);
    let collected = app.provider_payload(BOARD)?.unwrap();
    let key = collected["items"][0]["id"].as_str().unwrap().to_owned();
    assert!(key.starts_with("excerpt:"));
    let first_part = collected["excerpt"]["text"].as_str().unwrap().to_owned();
    assert!(first_part.len() <= 16 * 1024);
    assert!(original["excerpts"][0]["text"].as_str().unwrap().starts_with(&first_part));
    assert!(app.scene().find_by_public_id("board-excerpt-range").is_some());
    input(&mut app, &mut runtime, "board-excerpt-next", "click", Value::Null)?;
    let final_part = app.provider_payload(BOARD)?.unwrap()["excerpt"].clone();
    assert_eq!(format!("{}{}", first_part, final_part["text"].as_str().unwrap()), original["excerpts"][0]["text"].as_str().unwrap());
    assert_eq!(final_part["next"], final_part["total"]);
    input(&mut app, &mut runtime, "board-excerpt-prev", "click", Value::Null)?;
    assert_eq!(app.provider_payload(BOARD)?.unwrap()["excerpt"]["text"], first_part);
    assert_eq!(collected["items"][0]["kind"], "excerpt");
    assert_eq!(collected["items"][0]["canSave"], true);
    assert_eq!(collected["items"][1]["id"], reader);
    let board_file = app.core.data_dir(&app.apps[&BOARD].subject)?.join("board.json");
    let persisted = fs::read(&board_file).map_err(|e| e.to_string())?;
    app.media.books.remove(&book_dir, &book)?;
    assert_eq!(app.provider_payload(BOARD)?.unwrap()["excerpt"]["text"], first_part);
    let books_owner = app.apps[&BOOKS].subject.clone();
    app.core.gateway(&books_owner)?.revoke(books_owner.generation(), "storage.app")?;
    assert!(app.needs_poll(), "Board did not retain its transitive Books storage observation");
    assert!(app.poll(&mut runtime)?);
    assert_eq!(app.provider_payload(BOARD)?.unwrap()["items"][0]["canRead"], false);
    app.core.gateway(&books_owner)?.grant(books_owner.generation(), "storage.app", serde_json::from_value(json!({"kind":"session"})).map_err(|e| e.to_string())?)?;
    assert!(app.needs_poll());
    assert!(app.poll(&mut runtime)?);
    assert_eq!(app.provider_payload(BOARD)?.unwrap()["excerpt"]["text"], first_part);
    assert!(app.apply(&mut runtime, BOOKS, Action::BooksCollect {index:0,key:"0".repeat(64)}).is_err());
    assert_eq!(fs::read(&board_file).map_err(|e| e.to_string())?, persisted);
    // A storage grant restored before confirmation cannot revive the picker
    // prepared under the retired handle, even though the connection is allowed.
    input(&mut app, &mut runtime, "save-as", "click", Value::Null)?;
    assert_eq!(app.active, FILES);
    let board_owner = app.apps[&BOARD].subject.clone();
    let files_owner = app.apps[&FILES].subject.clone();
    let old_lease = app.picker.as_ref().unwrap().lease.clone();
    let obsolete = app.core.exchange().request_save(&board_owner, &files_owner, &old_lease)?;
    app.apply(&mut runtime, BOARD, Action::SaveAs{id:key.clone()})?;
    app.publish(&mut runtime)?;
    assert!(app.core.exchange().accept_save(&files_owner, obsolete).is_err(), "replaced Books chooser retained its delegated source offer");
    assert_eq!(app.provider_payload(FILES)?.unwrap()["picker"], original["excerpts"][0]["title"]);
    app.core.gateway(&books_owner)?.revoke(books_owner.generation(), "storage.app")?;
    app.core.gateway(&books_owner)?.grant(books_owner.generation(), "storage.app", serde_json::from_value(json!({"kind":"session"})).map_err(|e| e.to_string())?)?;
    assert!(input(&mut app, &mut runtime, "save-documents", "click", Value::Null).is_err());
    assert!(app.picker.is_none() && !app.saving());
    assert!(storage::files(&home).map_err(|e| e.to_string())?.is_empty());
    app.apply(&mut runtime, SHELL, Action::Board)?;
    app.publish(&mut runtime)?;
    input(&mut app, &mut runtime, "save-as", "click", Value::Null)?;
    let lock = fs::File::options().read(true).write(true).create(true).truncate(false).open(home.join(".save.lock")).map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    input(&mut app, &mut runtime, "save-documents", "click", Value::Null)?;
    assert!(app.saving());
    let admitted = app.active_task.as_ref().unwrap().0.clone();
    app.apply(&mut runtime, BOARD, Action::SaveAs{id:reader.clone()})?;
    assert_eq!(app.active_task.as_ref().unwrap().0, admitted, "new intent retired confirmed work");
    assert!(app.picker.is_none());
    app.apply(&mut runtime, SHELL, Action::Workspace {section:workspace::Section::Apps})?;
    app.publish(&mut runtime)?;
    access(&mut app, &mut runtime, "provider-collect-revoke")?;
    for _ in 0..8 {std::thread::sleep(std::time::Duration::from_millis(25)); app.poll(&mut runtime)?;}
    assert!(app.saving(), "unrelated Reader revocation cancelled the Books task");
    drop(lock);
    let wait = |app: &mut Workspace, runtime: &mut Runtime| -> Result<(),String> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while app.saving() && std::time::Instant::now() < deadline {std::thread::sleep(std::time::Duration::from_millis(10)); app.poll(runtime)?;}
        if app.saving() {return Err("Files task did not finish".into());}
        Ok(())
    };
    wait(&mut app, &mut runtime)?;
    let Some(Receipt::Saved {file,sha256,bytes}) = app.receipt.as_ref() else {return Err("missing verified excerpt save receipt".into())};
    let saved_excerpt = fs::read(home.join(file)).map_err(|e| e.to_string())?;
    assert_eq!(*sha256, sha256_hex(&saved_excerpt));
    assert_eq!(*bytes, saved_excerpt.len());
    let copy = std::str::from_utf8(&saved_excerpt).map_err(|e| e.to_string())?;
    assert!(copy.starts_with(original["excerpts"][0]["text"].as_str().unwrap()));
    assert!(copy.contains(original["excerpts"][0]["revision"].as_str().unwrap()));
    // A fresh save remains available through Books while Reader sharing is off.
    app.apply(&mut runtime, SHELL, Action::Board)?;
    app.publish(&mut runtime)?;
    assert_eq!(app.provider_payload(BOARD)?.unwrap()["items"][0]["canSave"], true);
    input(&mut app, &mut runtime, "save-as", "click", Value::Null)?;
    input(&mut app, &mut runtime, "save-archive", "click", Value::Null)?;
    wait(&mut app, &mut runtime)?;
    let Some(Receipt::Saved {file,..}) = app.receipt.as_ref() else {return Err("missing independent Archive receipt".into())};
    assert_eq!(fs::read(home.join(file)).map_err(|e| e.to_string())?, saved_excerpt);
    app.apply(&mut runtime, SHELL, Action::Workspace {section:workspace::Section::Apps})?;
    app.publish(&mut runtime)?;
    access(&mut app, &mut runtime, "provider-collect-allow")?;
    access(&mut app, &mut runtime, "provider-collect-confirm")?;
    app.apply(&mut runtime, SHELL, Action::Board)?;
    app.publish(&mut runtime)?;
    input(&mut app, &mut runtime, "board-next", "click", Value::Null)?;
    input(&mut app, &mut runtime, "save-as", "click", Value::Null)?;
    let old_lease = app.picker.as_ref().unwrap().lease.clone();
    let obsolete = app.core.exchange().request_save(&board_owner, &files_owner, &old_lease)?;
    app.apply(&mut runtime, BOARD, Action::SaveAs{id:reader.clone()})?;
    app.publish(&mut runtime)?;
    assert!(app.core.exchange().accept_save(&files_owner, obsolete).is_err(), "replaced Reader chooser retained its delegated source offer");
    let lock = fs::File::options().read(true).write(true).open(home.join(".save.lock")).map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    input(&mut app, &mut runtime, "save-archive", "click", Value::Null)?;
    app.apply(&mut runtime, SHELL, Action::Workspace {section:workspace::Section::Apps})?;
    app.publish(&mut runtime)?;
    access(&mut app, &mut runtime, "provider-books_collect-revoke")?;
    for _ in 0..8 {std::thread::sleep(std::time::Duration::from_millis(25)); app.poll(&mut runtime)?;}
    assert!(app.saving(), "unrelated Books revocation cancelled the Reader task");
    drop(lock);
    wait(&mut app, &mut runtime)?;
    assert!(matches!(app.receipt, Some(Receipt::Saved {..})));
    let hidden = app.provider_payload(BOARD)?.unwrap();
    assert_eq!(hidden["items"][0]["canRead"], false);
    assert!(hidden["excerpt"].is_null());
    assert_eq!(fs::read(&board_file).map_err(|e| e.to_string())?, persisted);
    assert!(app.provider_allowed(Link::Collect) && app.provider_allowed(Link::Save));
    access(&mut app, &mut runtime, "provider-books_collect-allow")?;
    access(&mut app, &mut runtime, "provider-books_collect-confirm")?;
    app.apply(&mut runtime, SHELL, Action::Board)?;
    app.publish(&mut runtime)?;
    input(&mut app, &mut runtime, "board-prev", "click", Value::Null)?;
    input(&mut app, &mut runtime, "save-as", "click", Value::Null)?;
    let journal = app.core.data_dir(&app.apps[&FILES].subject)?.join("last-save.json");
    let verified_journal = fs::read(&journal).map_err(|e| e.to_string())?;
    let files_before = storage::files(&home).map_err(|e| e.to_string())?;
    let preserved: Vec<_> = files_before.iter().map(|path| Ok((path.clone(), fs::read(home.join(path)).map_err(|e| e.to_string())?))).collect::<Result<_,String>>()?;
    let lock = fs::File::options().read(true).write(true).open(home.join(".save.lock")).map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    input(&mut app, &mut runtime, "save-documents", "click", Value::Null)?;
    let task = app.active_task.as_ref().unwrap().0.clone();
    let files_owner = app.apps[&FILES].subject.clone();
    let mut watch = app.core.tasks().watch(&files_owner, &task)?;
    app.core.gateway(&books_owner)?.revoke(books_owner.generation(), "storage.app")?;
    // The worker must notice its producer lease independently of Workspace
    // polling while it still cannot acquire the library lock.
    assert_eq!(watch.wait(std::time::Duration::from_secs(10))?.status, Status::Cancelled);
    assert_eq!(fs::read(&journal).map_err(|e| e.to_string())?, verified_journal);
    drop(lock);
    app.poll(&mut runtime)?;
    assert!(matches!(app.receipt, Some(Receipt::Cancelled)));
    for (path,bytes) in &preserved {assert_eq!(fs::read(home.join(path)).map_err(|e| e.to_string())?, *bytes);}
    app.core.gateway(&books_owner)?.grant(books_owner.generation(), "storage.app", serde_json::from_value(json!({"kind":"session"})).map_err(|e| e.to_string())?)?;
    app.poll(&mut runtime)?;
    // Adapter boundary only: prepare a real parser-preserved publication and
    // persisted source without claiming the oversized Books UI state is a
    // valid GUI message. All formatter transfers are still bounded chunks.
    let oversized = format!("a{}", "\u{0301}".repeat((storage::ARTICLE_LIMIT - 1) / 2));
    fs::write(home.join("oversize.txt"), oversized).map_err(|e| e.to_string())?;
    app.media.books.import(&book_dir, &home, "oversize.txt")?;
    let large = app.media.books.payload(&home,&book_dir);
    let revision = large["current"]["revision"].as_str().unwrap();
    app.media.books.append_excerpt(&book_dir, revision, 0, 1)?;
    let large = app.media.books.payload(&home,&book_dir);
    assert_eq!(large["excerpts"][1]["text"].as_str().unwrap().len(), storage::ARTICLE_LIMIT - 1);
    let large_key = large["excerpts"][1]["key"].as_str().unwrap().to_owned();
    app.apply(&mut runtime, BOOKS, Action::BooksCollect {index:1,key:large_key.clone()})?;
    let complete_snapshot = fs::read(&board_file).map_err(|e| e.to_string())?;
    app.apply(&mut runtime, BOARD, Action::SaveAs{id:key.clone()})?;
    let old_lease = app.picker.as_ref().unwrap().lease.clone();
    let obsolete = app.core.exchange().request_save(&board_owner, &files_owner, &old_lease)?;
    app.apply(&mut runtime, BOARD, Action::SaveAs{id:format!("excerpt:{large_key}")})?;
    assert!(app.core.exchange().accept_save(&files_owner, obsolete).is_err(), "failed new preflight left an older chooser redeemable");
    assert!(app.status.contains("Files save limit"));
    assert!(app.picker.is_none() && !app.saving());
    assert_eq!(fs::read(&board_file).map_err(|e| e.to_string())?, complete_snapshot);
    assert_eq!(storage::files(&home).map_err(|e| e.to_string())?, files_before);
    for (path,bytes) in &preserved {assert_eq!(fs::read(home.join(path)).map_err(|e| e.to_string())?, *bytes);}
    app.close(&mut runtime);
    Ok(())
}
