//! Spec: docs/specs/runtime-and-core.md (CON-EXCHANGE-LEASE, CTR-APP-ECOSYSTEM-ARCH)
//! Revoke through the real gateway. No permission or disk edits for recovery.
use super::*;

fn revoke(app: &Workspace, role: usize) -> Result<(), String> {
    let owner = &app.apps[&role].subject;
    app.core
        .gateway(owner)?
        .revoke(owner.generation(), "storage.app")
}

fn collect(app: &mut Workspace, runtime: &mut Runtime) -> Result<String, String> {
    let article = app.articles[0].id.clone();
    send(app, runtime, SHELL, json!({"action":"reader"}))?;
    send(
        app,
        runtime,
        READER,
        json!({"action":"collect","id":article}),
    )?;
    assert_eq!(app.active, BOARD);
    Ok(article)
}

#[test]
fn retiring_a_board_projection_invalidates_the_picker_without_a_task() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("library");
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), home.clone())?;
    let article = collect(&mut app, &mut runtime)?;
    let board = app.apps[&BOARD].subject.clone();
    let path = app.core.data_dir(&board)?.join("board.json");
    let index = fs::read(&path).unwrap();
    send(
        &mut app,
        &mut runtime,
        BOARD,
        json!({"action":"save_as","id":article}),
    )?;
    assert!(app.picker.is_some());
    let gateway = app.core.gateway(&board)?;
    // The permission is available again before the event is delivered. This
    // must not redeem the picker that was issued under the previous grant.
    gateway.set_os_denied(board.generation(), "storage.app", true)?;
    gateway.set_os_denied(board.generation(), "storage.app", false)?;
    gateway.grant(
        board.generation(),
        "storage.app",
        serde_json::from_value(json!({"kind":"session"})).unwrap(),
    )?;
    assert!(app.needs_poll());
    assert!(send(&mut app, &mut runtime, FILES, json!({"action":"documents"})).is_err());
    assert!(app.picker.is_none() && !app.saving());
    assert!(app.core.tasks().history(&board)?.is_empty());
    assert!(storage::files(&home).unwrap().is_empty());
    send(&mut app, &mut runtime, SHELL, json!({"action":"board"}))?;
    assert_eq!(
        app.provider_payload(BOARD)?.unwrap()["items"][0]["id"],
        article
    );
    revoke(&app, BOARD)?;
    assert!(app.needs_poll());
    assert!(app.poll(&mut runtime)?);
    assert!(!app.needs_poll());
    let payload = app.provider_payload(BOARD)?.unwrap();
    assert_eq!(payload["storageDenied"], true);
    assert_eq!(payload["items"], json!([]));
    for action in ["remove", "save_as"] {
        assert!(send(
            &mut app,
            &mut runtime,
            BOARD,
            json!({"action":action,"id":article})
        )
        .is_err());
    }
    send(&mut app, &mut runtime, SHELL, json!({"action":"reader"}))?;
    assert!(app.projections.board_denied);
    assert!(send(
        &mut app,
        &mut runtime,
        READER,
        json!({"action":"collect","id":article})
    )
    .is_err());
    assert_eq!(fs::read(&path).unwrap(), index);
    assert!(app.core.tasks().history(&board)?.is_empty());
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn a_blocked_writer_loses_storage_without_polling_or_overwriting_prior_success(
) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let spaces = Workspace::native_spaces(root.clone(), dir.path().join("system"))?;
    let mut runtime = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut runtime, dashboard_sources(), spaces.clone())?;
    let article = collect(&mut app, &mut runtime)?;
    let board = app.apps[&BOARD].subject.clone();
    let files = app.apps[&FILES].subject.clone();
    let state = app.core.data_dir(&files)?.join("last-save.json");
    let save =
        |app: &mut Workspace, runtime: &mut Runtime, folder: &str| -> Result<TaskId, String> {
            send(
                app,
                runtime,
                BOARD,
                json!({"action":"save_as","id":article}),
            )?;
            send(app, runtime, FILES, json!({"action":folder}))?;
            Ok(app.active_task.as_ref().unwrap().0.clone())
        };
    let first = save(&mut app, &mut runtime, "archive")?;
    let wait = Duration::from_secs(10);
    let completed = app.core.tasks().watch(&files, &first)?.wait(wait)?;
    assert!(matches!(completed.status, Status::Succeeded(_)));
    assert!(app.poll(&mut runtime)?);
    let Some(Receipt::Saved { file, .. }) = &app.receipt else {
        return Err("first receipt missing".into());
    };
    let published = root.join(file);
    let bytes = fs::read(&published).unwrap();
    let receipt = fs::read(&state).unwrap();
    let lock = fs::File::options()
        .read(true)
        .write(true)
        .open(root.join(".save.lock"))
        .unwrap();
    lock.lock().unwrap();
    send(&mut app, &mut runtime, SHELL, json!({"action":"board"}))?;
    let next = save(&mut app, &mut runtime, "documents")?;
    let mut watch = app.core.tasks().watch(&files, &next)?;
    assert!(!watch.latest()?.is_terminal());
    revoke(&app, BOARD)?;
    // Neither polling Workspace nor an explicit cancel is needed, even when
    // the writer has not been able to acquire the destination's lock yet.
    assert_eq!(watch.wait(wait)?.status, Status::Cancelled);
    assert_eq!(app.core.tasks().snapshot(&board, &first)?, completed);
    assert_eq!(app.core.tasks().history(&board)?.len(), 2);
    assert!(app.poll(&mut runtime)?);
    assert!(matches!(app.receipt, Some(Receipt::Cancelled)));
    assert_eq!(fs::read(&state).unwrap(), receipt);
    assert_eq!(fs::read(&published).unwrap(), bytes);
    assert_eq!(storage::files(&root).unwrap().len(), 1);
    drop(lock);
    app.close(&mut runtime);
    let mut app = Workspace::start_with_spaces(&mut runtime, dashboard_sources(), spaces)?;
    assert!(matches!(app.receipt, Some(Receipt::Saved { .. })));
    assert_eq!(fs::read(&state).unwrap(), receipt);
    assert_eq!(fs::read(&published).unwrap(), bytes);
    assert_eq!(app.provider_payload(BOARD)?.unwrap()["items"], json!([]));
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn revoking_private_indices_hides_content_and_preserves_home_navigation() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("library");
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), home.clone())?;
    image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]))
        .save(home.join("confidential.png"))
        .map_err(|e| e.to_string())?;
    fs::write(home.join("confidential.txt"), "Confidential passage.").unwrap();

    send(
        &mut app,
        &mut runtime,
        HOME,
        json!({"action":"home_add","provider":"news"}),
    )?;
    let path = app
        .core
        .data_dir(&app.apps[&HOME].subject)?
        .join("home.json");
    let layout = fs::read(&path).unwrap();
    revoke(&app, HOME)?;
    assert!(app.poll(&mut runtime)?);
    let payload = app.provider_payload(HOME)?.unwrap();
    assert_eq!(payload["primary"], true);
    assert_eq!(payload["placements"], json!([]));
    assert_eq!(payload["storageDenied"], true);
    assert!(send(&mut app, &mut runtime, HOME, json!({"action":"home_reset"})).is_err());
    assert_eq!(fs::read(&path).unwrap(), layout);
    let click = gesture(
        &app,
        "nav-reader",
        json!({"action":"open_workspace_app","app":"reader"}),
    );
    app.dispatch(&mut runtime, &[click])?;
    assert_eq!(app.active, READER);

    for (owner, name, file, key) in [
        (IMAGES, "images", "confidential.png", "items"),
        (BOOKS, "books", "confidential.txt", "shelf"),
    ] {
        send(&mut app, &mut runtime, SHELL, json!({"action":name}))?;
        send(
            &mut app,
            &mut runtime,
            owner,
            json!({"action":format!("{name}_import"),"path":file}),
        )?;
        let payload = app.provider_payload(owner)?.unwrap();
        let id = payload[key][0]["id"].as_str().unwrap();
        let path = app
            .core
            .data_dir(&app.apps[&owner].subject)?
            .join(format!("{name}.json"));
        let data = fs::read(&path).unwrap();
        revoke(&app, owner)?;
        assert!(app.needs_poll());
        assert!(app.poll(&mut runtime)?);
        assert!(!app.needs_poll());
        let hidden = app.provider_payload(owner)?.unwrap();
        assert_eq!(hidden[key], json!([]));
        assert_eq!(hidden["available"], json!([]));
        assert!(!hidden.to_string().to_lowercase().contains("confidential"));
        assert!(!hidden.to_string().contains(id));
        assert!(send(
            &mut app,
            &mut runtime,
            owner,
            json!({"action":format!("{name}_remove"),"id":id})
        )
        .is_err());
        assert_eq!(fs::read(path).unwrap(), data);
        assert!(home.join(file).is_file());
    }
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn regrant_during_a_media_input_turn_retires_the_reply_even_for_the_same_item(
) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("library");
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), home.clone())?;
    for (role, file, index, rows) in [
        (BOOKS, "book.txt", "books.json", "shelf"),
        (VIDEO, "clip.mp4", "videos.json", "playlist"),
    ] {
        // Video only records a reference. No decoder is needed to remove it.
        fs::write(home.join(file), "Private item").unwrap();
        let name = APPS[role];
        send(&mut app, &mut runtime, SHELL, json!({"action":name}))?;
        send(
            &mut app,
            &mut runtime,
            role,
            json!({"action":format!("{name}_import"),"path":file}),
        )?;
        let payload = app.provider_payload(role)?.unwrap();
        let id = payload[rows][0]["id"].as_str().unwrap();
        let remove = json!({"action":format!("{name}_remove"),"id":id});
        let event = gesture(&app, name, remove.clone());
        let owner = app.apps[&role].subject.clone();
        let path = app.core.data_dir(&owner)?.join(index);
        let before = fs::read(&path).unwrap();

        // Deliver a real provider reply across a grant change without an idle poll.
        assert!(!app.storage_expired());
        let input = app.route_input(std::slice::from_ref(&event))?;
        runtime.dispatch(input.target, &input.local)?;
        revoke(&app, role)?;
        app.core.gateway(&owner)?.grant(
            owner.generation(),
            "storage.app",
            serde_json::from_value(json!({"kind":"session"})).unwrap(),
        )?;
        let reply = runtime.message(input.target, &json!({"type":"drain"}))?;
        assert_eq!(reply, remove);
        assert_eq!(
            app.finish_input(&mut runtime, role, &event, reply).unwrap_err(),
            provider_storage::DENIED
        );
        assert_eq!(fs::read(&path).unwrap(), before);
        assert!(!app.storage_expired());
        send(&mut app, &mut runtime, role, remove)?;
        assert_eq!(app.provider_payload(role)?.unwrap()[rows], json!([]));
    }
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn books_regrant_reloads_the_changed_index_and_rejects_the_old_book() -> Result<(), String> {
    books_changed_index_after_regrant(RegrantOrder::PollEachChange)
}

#[test]
fn books_regrant_between_polls_rejects_the_old_book_before_an_action() -> Result<(), String> {
    books_changed_index_after_regrant(RegrantOrder::ActionAfterBoth)
}

#[test]
fn books_idle_poll_reloads_after_revoke_and_regrant_in_one_turn() -> Result<(), String> {
    books_changed_index_after_regrant(RegrantOrder::PollAfterBoth)
}

enum RegrantOrder {
    PollEachChange,
    PollAfterBoth,
    ActionAfterBoth,
}

fn books_changed_index_after_regrant(order: RegrantOrder) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("library");
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), home.clone())?;
    fs::write(home.join("old.txt"), "Old private passage").unwrap();
    fs::write(home.join("new.txt"), "New effective passage").unwrap();
    send(&mut app, &mut runtime, SHELL, json!({"action":"books"}))?;
    send(&mut app, &mut runtime, BOOKS, json!({"action":"books_import","path":"old.txt"}))?;
    let old = app.provider_payload(BOOKS)?.unwrap()["current"]["id"].as_str().unwrap().to_owned();
    let owner = app.apps[&BOOKS].subject.clone();
    let business = app.core.data_dir(&owner)?;
    revoke(&app, BOOKS)?;
    if matches!(order, RegrantOrder::PollEachChange) {
        assert!(app.poll(&mut runtime)?);
        assert_eq!(app.provider_payload(BOOKS)?.unwrap()["shelf"], json!([]));
    }

    // An independent writer changes the isolated library while this session has no access.
    let mut replacement = BooksState::default();
    replacement.import(&business, &home, "new.txt")?;
    let effective = fs::read(business.join("books.json")).unwrap();
    let expected = replacement.payload(&home, &business);
    app.core.gateway(&owner)?.grant(owner.generation(), "storage.app",
        serde_json::from_value(json!({"kind":"session"})).unwrap())?;
    match order {
        RegrantOrder::PollEachChange | RegrantOrder::PollAfterBoth => {
            assert!(app.needs_poll());
            assert!(app.poll(&mut runtime)?);
            assert_eq!(app.active, BOOKS);
            assert!(!app.needs_poll());
            assert!(!app.poll(&mut runtime)?);
        }
        RegrantOrder::ActionAfterBoth => {
            assert!(send(
                &mut app,
                &mut runtime,
                BOOKS,
                json!({"action":"books_remove","id":old})
            )
            .is_err());
        }
    }
    let actual = app.provider_payload(BOOKS)?.unwrap();
    assert_eq!(actual["current"], expected["current"], "regrant must use the effective Books index");
    assert_eq!(actual["shelf"], expected["shelf"]);
    assert!(!actual.to_string().contains("Old private passage"));
    assert!(send(&mut app, &mut runtime, BOOKS,
        json!({"action":"books_remove","id":old})).is_err());
    assert!(send(&mut app, &mut runtime, BOOKS,
        json!({"action":"books_bookmark","id":old,"position":0,"bookmarks":[0]})).is_err());
    assert_eq!(fs::read(business.join("books.json")).unwrap(), effective);
    assert!(home.join("old.txt").is_file() && home.join("new.txt").is_file());
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn books_regrant_keeps_a_bad_index_hidden_until_a_valid_retry() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("library");
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), home.clone())?;
    fs::write(home.join("private.txt"), "Private passage").unwrap();
    send(&mut app, &mut runtime, SHELL, json!({"action":"books"}))?;
    send(&mut app, &mut runtime, BOOKS, json!({"action":"books_import","path":"private.txt"}))?;
    let before = app.provider_payload(BOOKS)?.unwrap();
    let owner = app.apps[&BOOKS].subject.clone();
    let index = app.core.data_dir(&owner)?.join("books.json");
    let valid = fs::read(&index).unwrap();
    revoke(&app, BOOKS)?;
    assert!(app.poll(&mut runtime)?);
    fs::write(&index, b"not valid JSON").unwrap();
    app.core.gateway(&owner)?.grant(owner.generation(), "storage.app",
        serde_json::from_value(json!({"kind":"session"})).unwrap())?;
    assert!(app.poll(&mut runtime)?);
    let hidden = app.provider_payload(BOOKS)?.unwrap();
    assert_eq!(hidden["current"], Value::Null);
    assert_eq!(hidden["shelf"], json!([]));
    assert!(!hidden.to_string().contains("Private passage"));
    assert!(!app.needs_poll(), "a malformed index must not spin");
    assert!(!app.poll(&mut runtime)?);
    assert!(send(&mut app, &mut runtime, BOOKS,
        json!({"action":"books_page","delta":1})).is_err());
    assert_eq!(fs::read(&index).unwrap(), b"not valid JSON");
    let denied = app.scene.clone();
    fs::write(&index, &valid).unwrap();
    assert!(!app.needs_poll());
    assert!(!app.poll(&mut runtime)?);
    // Asking for a fresh payload would itself retry the now valid index.
    assert!(app.media.books_deferred);
    assert!(app.scene.same_snapshot(&denied));
    send(&mut app, &mut runtime, SHELL, json!({"action":"books"}))?;
    assert!(!app.media.books_deferred);
    let restored = app.provider_payload(BOOKS)?.unwrap();
    assert_eq!(restored["current"], before["current"]);
    assert_eq!(restored["excerpts"], before["excerpts"]);
    assert_eq!(fs::read(&index).unwrap(), valid);
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn images_regrant_between_polls_reads_the_current_index_before_editing() -> Result<(), String> {
    changed_images_after_regrant(false)
}

#[test]
fn reopening_hidden_images_after_regrant_cannot_restore_the_old_index() -> Result<(), String> {
    changed_images_after_regrant(true)
}

fn changed_images_after_regrant(hidden: bool) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("library");
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), home.clone())?;
    for (name, red) in [("old.png", 0), ("new.png", 255)] {
        image::RgbaImage::from_pixel(2, 2, image::Rgba([red, 0, 0, 255]))
            .save(home.join(name))
            .map_err(|e| e.to_string())?;
    }
    let open = json!({"action":"images"});
    send(&mut app, &mut runtime, SHELL, open.clone())?;
    send(&mut app, &mut runtime, IMAGES, json!({"action":"images_import","path":"old.png"}))?;
    let old = app.provider_payload(IMAGES)?.unwrap()["selected"].clone();
    // An unchanged active projection must keep its transient feedback.
    send(&mut app, &mut runtime, IMAGES, json!({"action":"images_import","path":"old.png"}))?;
    assert_eq!(app.provider_payload(IMAGES)?.unwrap()["receipt"]["status"], "conflict");
    let stale = json!({"action":"images_edit","id":old,"edit":"favorite"});
    let owner = app.apps[&IMAGES].subject.clone();
    let business = app.core.data_dir(&owner)?;
    let cache = app.core.app_cache_dir("images")?;
    let index = business.join("images.json");
    if hidden {
        send(&mut app, &mut runtime, SHELL, json!({"action":"reader"}))?;
    }

    // Another session replaced the index. No poll observed the denial.
    revoke(&app, IMAGES)?;
    let mut replacement = ImagesState::default();
    replacement.import(&business, &cache, &home, "new.png")?;
    let expected = replacement.payload(&home);
    let effective = fs::read(&index).unwrap();
    let grant = |app: &Workspace| app.core.gateway(&owner)?.grant(
        owner.generation(),
        "storage.app",
        serde_json::from_value(json!({"kind":"session"})).unwrap(),
    );
    grant(&app)?;
    // A command admitted after regrant but before poll or reopening must
    // never use the old gallery alongside a fresh storage lease.
    let pending = serde_json::from_value(stale.clone()).unwrap();
    assert!(app.storage_for_action(IMAGES, &pending).is_err());
    assert_eq!(fs::read(&index).unwrap(), effective);
    if hidden {
        send(&mut app, &mut runtime, SHELL, open.clone())?;
    } else {
        assert!(app.needs_poll());
        assert!(app.poll(&mut runtime)?);
        assert!(!app.needs_poll());
    }
    // Even a newly dispatched command may no longer edit the old image.
    assert!(send(&mut app, &mut runtime, IMAGES, stale).is_err());
    assert_eq!(fs::read(&index).unwrap(), effective);
    let actual = app.provider_payload(IMAGES)?.unwrap();
    assert_eq!(actual["selected"], expected["selected"]);
    assert_eq!(actual["items"], expected["items"]);
    let edit = json!({"action":"images_edit","id":actual["selected"],"edit":"favorite"});
    send(&mut app, &mut runtime, IMAGES, edit.clone())?;
    let saved = ImagesState::load(&business)?.payload(&home);
    assert_eq!(saved["items"][0]["favorite"], true);
    assert_eq!(saved["selected"], expected["selected"]);

    // A bad replacement must neither revive the old selection nor be overwritten.
    let valid = fs::read(&index).unwrap();
    revoke(&app, IMAGES)?;
    fs::write(&index, b"broken index").unwrap();
    grant(&app)?;
    assert!(send(&mut app, &mut runtime, IMAGES, edit.clone()).is_err());
    let denied = app.provider_payload(IMAGES)?.unwrap();
    assert_eq!(denied["items"], json!([]));
    assert_eq!(denied["selected"], Value::Null);
    assert!(!app.needs_poll());
    assert!(send(&mut app, &mut runtime, IMAGES, edit).is_err());
    assert_eq!(fs::read(&index).unwrap(), b"broken index");
    fs::write(&index, &valid).unwrap();
    send(&mut app, &mut runtime, SHELL, open)?;
    assert_eq!(app.provider_payload(IMAGES)?.unwrap()["items"], saved["items"]);
    assert_eq!(fs::read(&index).unwrap(), valid);
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn images_regrant_restores_the_selection_without_another_import() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("library");
    let spaces = Workspace::native_spaces(home.clone(), dir.path().join("system"))?;
    let mut runtime = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut runtime, dashboard_sources(), spaces.clone())?;
    send(&mut app, &mut runtime, SHELL, json!({"action":"images"}))?;
    for (file, red) in [("first.png", 0), ("second.png", 255)] {
        image::RgbaImage::from_pixel(2, 2, image::Rgba([red, 0, 0, 255]))
            .save(home.join(file))
            .map_err(|e| e.to_string())?;
        send(
            &mut app,
            &mut runtime,
            IMAGES,
            json!({"action":"images_import","path":file}),
        )?;
    }
    let before = app.provider_payload(IMAGES)?.unwrap();
    assert_eq!(before["selected"], before["items"][1]["id"]);
    assert!(before["items"][1]["preview"].is_string());
    let path = app
        .core
        .data_dir(&app.apps[&IMAGES].subject)?
        .join("images.json");
    let index = fs::read(&path).unwrap();
    revoke(&app, IMAGES)?;
    assert!(app.poll(&mut runtime)?);
    assert!(app.media.images_deferred);
    assert_eq!(app.provider_payload(IMAGES)?.unwrap()["items"], json!([]));
    app.close(&mut runtime);

    let mut app = Workspace::start_with_spaces(&mut runtime, dashboard_sources(), spaces)?;
    assert!(app.media.images_deferred);
    send(&mut app, &mut runtime, SHELL, json!({"action":"images"}))?;
    let denied = app.provider_payload(IMAGES)?.unwrap();
    assert_eq!(denied["selected"], Value::Null);
    assert_eq!(denied["available"], json!([]));
    assert!(!app.needs_poll());
    let owner = &app.apps[&IMAGES].subject;
    app.core.gateway(owner)?.grant(
        owner.generation(),
        "storage.app",
        serde_json::from_value(json!({"kind":"session"})).unwrap(),
    )?;
    assert!(app.needs_poll());
    assert!(app.poll(&mut runtime)?);
    assert_eq!(app.active, IMAGES);
    assert!(!app.media.images_deferred);
    assert_eq!(app.provider_payload(IMAGES)?.unwrap(), before);
    assert_eq!(fs::read(path).unwrap(), index);
    assert!(!app.needs_poll());
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn storage_regrant_refreshes_the_current_board_and_reader_without_navigation() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, dashboard_sources(), dir.path().join("library"))?;
    let article = collect(&mut app, &mut runtime)?;
    let board = app.apps[&BOARD].subject.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    app.set_storage_waker(move || { let _ = tx.send(()); });
    for role in [BOARD, READER] {
        if role == READER {
            send(&mut app, &mut runtime, SHELL, json!({"action":"reader"}))?;
        }
        revoke(&app, BOARD)?;
        rx.recv_timeout(Duration::from_secs(1)).expect("revoke wakes owner");
        assert!(app.poll(&mut runtime)?);
        assert!(!app.needs_poll(), "denied storage must not spin");
        if role == READER {
            assert!(app.projections.board_denied);
        } else {
            assert_eq!(app.provider_payload(BOARD)?.unwrap()["storageDenied"], true);
        }
        app.core.gateway(&board)?.grant(
            board.generation(),
            "storage.app",
            serde_json::from_value(json!({"kind":"session"})).unwrap(),
        )?;
        rx.recv_timeout(Duration::from_secs(1)).expect("regrant wakes idle owner");
        assert!(app.needs_poll(), "fresh grant on the visible surface");
        assert!(app.poll(&mut runtime)?);
        assert_eq!(app.active, role);
        assert!(!app.needs_poll());
        assert!(!app.poll(&mut runtime)?);
        assert!(!app.projections.board_denied);
        if role == BOARD {
            assert_eq!(app.provider_payload(BOARD)?.unwrap()["items"][0]["id"], article);
        }
        assert!(app.picker.is_none() && !app.saving());
        assert!(app.core.tasks().history(&board)?.is_empty());
    }
    app.close(&mut runtime);
    Ok(())
}

#[test]
#[ignore = "requires node tools/build.mjs --foundation"]
fn release_board_storage_recovers_on_the_mounted_scene() -> Result<(), String> {
    fn input(app: &Workspace, id: &str) -> HostEvent {
        let mut event = gesture(app, id, Value::Null);
        event.public_id = Some(id.into());
        event.value = None;
        event
    }

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let sources = Sources::load(
        &root.join("dist"),
        "release",
        &root.join("apps/foundation/welcome.xml"),
    )?;
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, sources, dir.path().join("library"))?;
    for id in ["nav-reader", "collect"] {
        let event = input(&app, id);
        app.dispatch(&mut runtime, &[event])?;
    }
    let board = app.apps[&BOARD].subject.clone();
    let title = |app: &Workspace, id| {
        app.scene()
            .find_by_public_id(id)
            .map(|node| app.scene().text_content(node))
    };
    let article = title(&app, "board-title").expect("collected article");
    let stale = input(&app, "save-as");
    for role in [BOARD, READER] {
        if role == READER {
            let event = input(&app, "nav-reader");
            app.dispatch(&mut runtime, &[event])?;
        }
        revoke(&app, BOARD)?;
        assert!(app.poll(&mut runtime)?);
        assert!(title(&app, "board-title").is_none());
        assert!(title(&app, "save-as").is_none());
        let notice = if role == BOARD {
            "board-unavailable"
        } else {
            "collect-blocked"
        };
        assert!(title(&app, notice).unwrap().contains("storage access"));
        app.core.gateway(&board)?.grant(
            board.generation(),
            "storage.app",
            serde_json::from_value(json!({"kind":"session"})).unwrap(),
        )?;
        assert!(app.poll(&mut runtime)?);
        assert_eq!(app.active, role);
        assert!(title(&app, notice).is_none());
        if role == BOARD {
            assert_eq!(title(&app, "board-title").as_ref(), Some(&article));
            assert!(title(&app, "save-as").is_some());
            assert!(app
                .dispatch(&mut runtime, std::slice::from_ref(&stale))
                .is_err());
        } else {
            assert_eq!(title(&app, "article-title").as_ref(), Some(&article));
            let event = input(&app, "collect");
            app.dispatch(&mut runtime, &[event])?;
            assert_eq!(app.active, BOARD);
        }
        assert!(app.picker.is_none() && app.core.tasks().history(&board)?.is_empty());
    }
    app.close(&mut runtime);
    Ok(())
}

#[test]
#[ignore = "requires node tools/build.mjs --foundation --profile=release"]
fn restored_split_view_keeps_independent_article_and_board_selections() -> Result<(), String> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let sources = Sources::load(
        &root.join("dist"),
        "release",
        &root.join("apps/foundation/welcome.xml"),
    )?;
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, sources, dir.path().join("library"))?;
    for id in [
        "nav-reader",
        "collect",
        "nav-reader",
        "article-next",
        "collect",
        "board-next",
        "board-titles",
        "nav-reader",
        "skin-deck",
    ] {
        let mut event = gesture(&app, id, Value::Null);
        event.public_id = Some(id.into());
        event.value = None;
        app.dispatch(&mut runtime, &[event])?;
    }
    let text = |app: &Workspace, id| {
        app.scene()
            .find_by_public_id(id)
            .map(|node| app.scene().text_content(node))
    };
    let first = text(&app, "board-title").expect("selected reference");
    let second = text(&app, "article-title").expect("current article");
    assert_ne!(first, second);
    assert_eq!(text(&app, "board-selected").as_ref(), Some(&first));
    assert_eq!(text(&app, "board-position").as_deref(), Some("2 / 2"));
    let board = app.apps[&BOARD].subject.clone();
    let path = app.core.data_dir(&board)?.join("board.json");
    let references = fs::read(&path).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    app.set_storage_waker(move || {
        let _ = tx.send(());
    });

    revoke(&app, BOARD)?;
    rx.recv_timeout(Duration::from_secs(1)).expect("revoke");
    assert!(app.poll(&mut runtime)?);
    assert!(text(&app, "board-unavailable").is_some());
    assert!(text(&app, "collect-blocked").is_some());
    for id in ["board-title", "board-selected", "board-search", "save-as"] {
        assert!(text(&app, id).is_none(), "{id}");
    }
    assert_eq!(text(&app, "article-title").as_ref(), Some(&second));
    assert!(!app.needs_poll());

    app.core.gateway(&board)?.grant(
        board.generation(),
        "storage.app",
        serde_json::from_value(json!({"kind":"session"})).unwrap(),
    )?;
    rx.recv_timeout(Duration::from_secs(1)).expect("restore");
    assert!(app.poll(&mut runtime)?);
    assert!(!app.needs_poll());
    assert!(text(&app, "board-unavailable").is_none());
    assert!(text(&app, "collect-blocked").is_none());
    assert_eq!(text(&app, "board-position").as_deref(), Some("2 / 2"));
    assert_eq!(text(&app, "board-selected").as_ref(), Some(&first));
    assert_eq!(text(&app, "board-title").as_ref(), Some(&first));
    assert_eq!(text(&app, "article-title").as_ref(), Some(&second));
    assert_eq!(fs::read(path).unwrap(), references);
    assert!(app.picker.is_none() && app.core.tasks().history(&board)?.is_empty());
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn media_exports_keep_the_home_result_when_the_private_index_is_blocked() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("library");
    let spaces = Workspace::native_spaces(home.clone(), dir.path().join("system"))?;
    let mut runtime = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut runtime, dashboard_sources(), spaces)?;
    image::RgbaImage::from_pixel(3, 2, image::Rgba([40, 90, 170, 255]))
        .save(home.join("proof.png"))
        .unwrap();
    fs::write(home.join("proof.txt"), "Passage for export.\n").unwrap();

    for (owner, source) in [(IMAGES, "proof.png"), (BOOKS, "proof.txt")] {
        let role = APPS[owner];
        send(&mut app, &mut runtime, SHELL, json!({"action":role}))?;
        send(
            &mut app,
            &mut runtime,
            owner,
            json!({"action":format!("{role}_import"),"path":source}),
        )?;
        let state = app.provider_payload(owner)?.unwrap();
        let expected_book_revision = (owner == BOOKS).then(|| {
            state["current"]["revision"].as_str().unwrap().to_owned()
        });
        let (prepare, export) = if owner == IMAGES {
            let id = &state["selected"];
            (
                json!({"action":"images_edit","id":id,"edit":"rotate"}),
                json!({"action":"images_export","id":id}),
            )
        } else {
            let revision = &state["current"]["revision"];
            (
                json!({"action":"books_excerpt","revision":revision,"position":0,"index":0}),
                json!({"action":"books_export","index":0}),
            )
        };
        send(&mut app, &mut runtime, owner, prepare)?;
        // A blocked Home destination is a write failure, not an index warning.
        let documents = home.join("Documents");
        fs::create_dir_all(&documents).unwrap();
        let blocked = documents.join(role);
        fs::write(&blocked, b"not a directory").unwrap();
        send(&mut app, &mut runtime, owner, export.clone())?;
        let failed = &app.provider_payload(owner)?.unwrap()["receipt"];
        assert_eq!(failed, &json!({"status":"failed","reason":"write_failed"}));
        assert_eq!(fs::read(&blocked).unwrap(), b"not a directory");
        fs::remove_file(blocked).unwrap();

        let index = app
            .core
            .data_dir(&app.apps[&owner].subject)?
            .join(format!("{role}.json"));
        let backup = index.with_extension("backup");
        let original = fs::read(&index).unwrap();
        fs::rename(&index, &backup).unwrap();
        fs::create_dir(&index).unwrap();

        if owner == BOOKS {
            // An unreadable source is a rejection before publication, not a
            // successful export with an index warning.
            let err = send(&mut app, &mut runtime, owner, export.clone()).unwrap_err();
            assert!(err.contains("invalid or oversized file"), "{err}");
            assert!(!documents.join(role).exists());
            assert_eq!(fs::read(&backup).unwrap(), original);
            fs::remove_dir(&index).unwrap();
            fs::rename(&backup, &index).unwrap();
            storage::block_next_replace(&index);
        }

        send(&mut app, &mut runtime, owner, export.clone())?;
        let state = app.provider_payload(owner)?.unwrap();
        let receipt = &state["receipt"];
        let file = receipt["file"].as_str().unwrap();
        let bytes = fs::read(home.join(file)).unwrap();
        assert_eq!(receipt["status"], "saved");
        assert_eq!(receipt["bytes"], bytes.len());
        assert_eq!(receipt["sha256"], format!("{:x}", Sha256::digest(&bytes)));
        assert_eq!(receipt["warning"], "index_update_failed");
        assert!(state["status"].as_str().unwrap().contains("index"));
        assert!(app.status.contains("index") && !app.status.contains("Export failed"));
        assert!(!receipt.to_string().contains(dir.path().to_str().unwrap()));
        if owner == IMAGES {
            let png = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).unwrap();
            assert_eq!((png.width(), png.height()), (2, 3));
        } else {
            assert_eq!(
                bytes,
                format!(
                    "Passage for export.\n\n— proof.txt · proof.txt · passage 1 · SHA-256 {}\n",
                    expected_book_revision.as_deref().unwrap()
                )
                .as_bytes()
            );
        }

        // A user may have edited the exported copy before retrying.
        fs::write(home.join(file), b"user edits").unwrap();
        if owner == BOOKS {
            assert_eq!(fs::read(&backup).unwrap(), original);
            fs::remove_dir(&index).unwrap();
            fs::rename(&backup, &index).unwrap();
            storage::block_next_replace(&index);
        }
        send(&mut app, &mut runtime, owner, export.clone())?;
        let conflict = &app.provider_payload(owner)?.unwrap()["receipt"];
        assert_eq!(conflict["status"], "conflict");
        assert_eq!(conflict["warning"], "index_update_failed");
        assert_eq!(fs::read(home.join(file)).unwrap(), b"user edits");
        assert_eq!(fs::read(&backup).unwrap(), original);

        fs::remove_dir(&index).unwrap();
        fs::rename(&backup, &index).unwrap();
        send(&mut app, &mut runtime, owner, export)?;
        let clean = json!({"status":"conflict","file":file});
        assert_eq!(app.provider_payload(owner)?.unwrap()["receipt"], clean);
        let saved: Value = serde_json::from_slice(&fs::read(index).unwrap()).unwrap();
        assert_eq!(saved["receipt"], clean);
        assert_eq!(fs::read(home.join(file)).unwrap(), b"user edits");
    }
    app.close(&mut runtime);
    Ok(())
}

#[test]
#[ignore = "requires node tools/build.mjs --foundation --profile=release"]
fn release_media_exports_show_saved_receipts_and_index_warnings() -> Result<(), String> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let sources = Sources::load(
        &root.join("dist"),
        "release",
        &root.join("apps/foundation/welcome.xml"),
    )?;
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("library");
    let spaces = Workspace::native_spaces(home.clone(), dir.path().join("system"))?;
    image::RgbImage::new(3, 2)
        .save(home.join("proof.png"))
        .unwrap();
    fs::write(home.join("proof.txt"), "Passage for export.\n").unwrap();
    let mut runtime = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut runtime, sources, spaces)?;
    for (owner, prefix, edit) in [
        (IMAGES, "image", "image-rotate"),
        (BOOKS, "book", "book-excerpt"),
    ] {
        let role = APPS[owner];
        let index = app
            .core
            .data_dir(&app.apps[&owner].subject)?
            .join(format!("{role}.json"));
        for id in [
            format!("nav-{role}"),
            format!("{prefix}-import"),
            edit.into(),
            format!("{prefix}-export"),
        ] {
            if id.ends_with("-export") {
                storage::block_next_replace(&index);
            }
            let mut event = gesture(&app, &id, Value::Null);
            event.public_id = Some(id);
            event.value = None;
            app.dispatch(&mut runtime, &[event])?;
        }
        let scene = app.scene();
        for id in [format!("{prefix}-status"), "shell-status".into()] {
            let text = scene.text_content(scene.find_by_public_id(&id).unwrap());
            assert!(
                text.contains("index") && !text.contains("Export failed"),
                "{text}"
            );
        }
        let id = scene
            .find_by_public_id(&format!("{prefix}-receipt"))
            .unwrap();
        let node = scene.node(id).unwrap();
        let receipt: Value = serde_json::from_str(node.attrs["value"].as_str().unwrap()).unwrap();
        let bytes = fs::read(home.join(receipt["file"].as_str().unwrap())).unwrap();
        assert_eq!(receipt["status"], "saved");
        assert_eq!(receipt["warning"], "index_update_failed");
        assert_eq!(receipt["bytes"], bytes.len());
        assert_eq!(receipt["sha256"], format!("{:x}", Sha256::digest(&bytes)));
        assert!(scene.text_content(id).contains("Saved to"));
    }
    app.close(&mut runtime);
    Ok(())
}

#[test]
#[ignore = "requires node tools/build.mjs --foundation --profile=release"]
fn split_save_offer_follows_the_selected_board_reference() -> Result<(), String> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let sources = Sources::load(
        &root.join("dist"),
        "release",
        &root.join("apps/foundation/welcome.xml"),
    )?;
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, sources, dir.path().join("library"))?;
    let board = app.apps[&BOARD].subject.clone();
    let press = |app: &mut Workspace, id: &str, runtime: &mut Runtime| {
        let mut event = gesture(app, id, Value::Null);
        event.public_id = Some(id.into());
        event.value = None;
        app.dispatch(runtime, &[event])
    };
    for id in [
        "nav-reader",
        "skin-deck",
        "collect",
        "article-next",
        "collect",
        "save-as",
    ] {
        press(&mut app, id, &mut runtime)?;
    }
    let first = app.picker.as_ref().unwrap().lease.clone();
    assert!(app.core.exchange().read(&board, &first).is_ok());
    // Removing the other reference must not cancel this selection.
    press(&mut app, "board-next", &mut runtime)?;
    press(&mut app, "board-remove", &mut runtime)?;
    assert_eq!(app.picker.as_ref().unwrap().lease, first);
    press(&mut app, "save-as", &mut runtime)?;
    let second = app.picker.as_ref().unwrap().lease.clone();
    assert_ne!(first, second);
    let old_released = app.core.exchange().read(&board, &first).is_err();
    let stale = gesture(&app, "save-documents", Value::Null);
    press(&mut app, "board-remove", &mut runtime)?;
    assert!(app.board.as_slice().is_empty());
    assert!(app.scene().find_by_public_id("save-documents").is_none());
    assert!(app.picker.is_none() && matches!(app.receipt, Some(Receipt::Cancelled)));
    assert!(old_released && app.core.exchange().read(&board, &second).is_err());
    assert!(app.dispatch(&mut runtime, &[stale]).is_err());
    assert!(app.core.tasks().history(&board)?.is_empty());
    app.close(&mut runtime);
    Ok(())
}
