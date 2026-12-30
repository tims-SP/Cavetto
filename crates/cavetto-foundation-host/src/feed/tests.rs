//! Spec: docs/product/features/FTR-ECO-003-article-save.md
use super::*;
use crate::{
    permissions::{dashboard_sources, provider_with_buttons},
    Position, Sources, APPS, BOARD,
};
#[cfg(target_os = "linux")]
use crate::{permissions::gesture, provider_access::Link, DesktopContext, DesktopRequest};
use cavetto_core::storage::StorageSpaces;
use std::{fs, time::Duration};

const ONE: &[u8] = b"<rss><channel><item><title>Alpha</title><description>Original</description></item></channel></rss>";
const TWO: &[u8] =
    b"<feed><entry><title>Alpha</title><content>Replacement</content></entry></feed>";

fn default_sources() -> Sources {
    let mut s = dashboard_sources();
    s.bundles[READER] = provider_with_buttons(
        APPS[READER],
        &[
            "reader-feed-upgrade",
            "reader-feed-confirm",
            "reader-feed-cancel",
            "reader-subscriptions-upgrade",
            "reader-subscriptions-confirm",
            "reader-open-feed",
        ],
    );
    s
}

#[test]
fn replacing_a_feed_requires_a_verified_copy_and_retires_only_obsolete_references(
) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(dir.path());
    let mut rt = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut rt, default_sources(), spaces.clone())?;
    app.open_app(READER)?;
    assert_eq!(app.feed_state()["revision"], 0);
    app.replace_feed(ONE)?;
    assert_eq!(app.feed_state()["revision"], 1);
    let owner = app.apps[&READER].subject.clone();
    let board = app.apps[&BOARD].subject.clone();
    let private = app.core.data_dir(&owner)?;
    let old_id = app.articles[0].id.clone();
    let first = &app.resources[0];
    let lease = app
        .core
        .exchange()
        .collect(&owner, &board, first, Duration::from_secs(30))?;
    app.change_board(&mut rt, json!({"type":"collect", "entry":{"kind":"article", "id":old_id}}))?;
    assert!(app.replace_feed(b"<feed/>").is_err());
    assert_eq!(app.feed_state()["revision"], 1);
    assert_eq!(app.articles[0].id, old_id);
    assert_eq!(fs::read(private.join(FILE)).unwrap(), ONE);
    app.replace_feed(ONE)?;
    assert_eq!(app.feed_state()["revision"], 1);
    assert_eq!(
        app.core.exchange().read(&board, &lease)?,
        b"Alpha\n\nOriginal\n"
    );
    fs::write(private.join(FILE), b"externally changed").unwrap();
    assert_eq!(app.replace_feed(ONE), Err(CHANGED.into()));
    assert_eq!(app.replace_feed(TWO), Err(CHANGED.into()));
    assert_eq!(app.feed_state()["revision"], 1);
    assert_eq!(app.articles[0].id, old_id);
    assert_eq!(
        app.core.exchange().read(&board, &lease)?,
        b"Alpha\n\nOriginal\n"
    );
    assert_eq!(fs::read(private.join(FILE)).unwrap(), b"externally changed");
    fs::write(private.join(FILE), ONE).unwrap();
    app.replace_feed(TWO)?;
    assert!(app.core.exchange().read(&board, &lease).is_err());
    assert_eq!(
        app.provider_payload(BOARD)?.unwrap()["items"][0]["title"],
        "Article unavailable"
    );
    assert_ne!(app.articles[0].id, old_id);
    // A request issued before the source changed can still arrive after the
    // Board disables the button. The host must reject it independently.
    app.apply(&mut rt, BOARD, crate::Action::SaveAs { id: old_id.clone() })?;
    assert_eq!(app.status, "Source changed or missing. Reopen the article in Reader.");
    assert!(app.picker.is_none());
    assert!(!app.saving());
    app.replace_feed(ONE)?;
    assert_eq!(
        app.provider_payload(BOARD)?.unwrap()["items"][0]["title"],
        "Alpha"
    );
    let pos = Position {
        id: old_id.clone(),
        page: 0,
    };
    pos.save(&private, false).unwrap();
    app.close(&mut rt);

    let mut override_source = default_sources();
    override_source.default_feed = false;
    let mut session = Workspace::start_with_spaces(&mut rt, override_source, spaces.clone())?;
    assert_ne!(session.articles[0].id, old_id);
    assert!(session.replace_feed(TWO).is_err());
    Position {
        id: session.articles[0].id.clone(),
        page: 0,
    }
    .save(&private, true)
    .unwrap();
    session.close(&mut rt);
    let restored = Workspace::start_with_spaces(&mut rt, default_sources(), spaces.clone())?;
    assert_eq!(restored.articles[0].id, old_id);
    assert_eq!(
        Position::load(&private, &restored.articles, false)
            .unwrap()
            .id,
        old_id
    );
    assert_eq!(fs::read(private.join(FILE)).unwrap(), ONE);
    assert!(!spaces.home_root.join(FILE).exists());
    restored.close(&mut rt);

    let damaged = b"damaged";
    fs::write(private.join(FILE), damaged).unwrap();
    let mut app = Workspace::start_with_spaces(&mut rt, default_sources(), spaces)?;
    assert_eq!(app.feed.source, Source::Welcome);
    assert_eq!(fs::read(private.join(FILE)).unwrap(), damaged);
    app.replace_feed(TWO)?;
    assert_eq!(fs::read(private.join(FILE)).unwrap(), TWO);
    assert_eq!(
        fs::read(private.join(format!("reader-recovery-{}.xml", sha256_hex(damaged)))).unwrap(),
        damaged
    );
    app.close(&mut rt);
    Ok(())
}


#[test]
#[ignore = "requires the matching production staging-board debug bundle"]
fn same_article_feed_replacement_retires_the_editor_but_keeps_the_private_copy() -> Result<(), String> {
    use crate::{permissions::gesture, Bundle};

    const SAME: &[u8] = b"<rss><channel><!-- replacement source --><item><title>Alpha</title><description>Original</description></item></channel></rss>";
    const ORIGINAL: &[u8] = b"Alpha\n\nOriginal\n";
    let dist = Path::new(
        &std::env::var("CAVETTO_TEST_EDITOR_BOARD_DIST").map_err(|error| error.to_string())?,
    ).to_owned();
    let read = |name: &str| fs::read_to_string(dist.join(name)).map_err(|error| error.to_string());
    let mut sources = default_sources();
    sources.bundles[BOARD] = Bundle::from_trusted_manifest(
        &read("staging-board.debug.js.manifest.json")?,
        read("staging-board.debug.js")?,
    )?;
    let dir = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(dir.path());
    let mut runtime = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(10))?;
    let mut app = Workspace::start_with_spaces(&mut runtime, sources, spaces.clone())?;
    app.replace_feed(ONE)?;
    let article = app.articles[0].id.clone();
    let source = app.resources[0].clone();
    let revision = app.feed.revision();
    let reader = app.apps[&READER].subject.clone();
    let board = app.apps[&BOARD].subject.clone();
    let xml = app.core.data_dir(&reader)?.join(FILE);
    let home = app.core.data_dir(&board)?;
    let private_copy = home.join(format!("article-edit-{article}.json"));
    let board_index = home.join("board.json");
    let original_lease = app.core.exchange().collect(&reader, &board, &source, Duration::from_secs(60))?;
    let storage_lease = app.provider_storage(BOARD, ())?;

    app.apply(&mut runtime, READER, Action::Collect { id: article.clone() })?;
    app.publish(&mut runtime)?;
    let click = |app: &mut Workspace, runtime: &mut Runtime, id: &str| {
        let event = gesture(app, id, Value::Null);
        app.dispatch(runtime, &[event])
    };
    let input = |app: &mut Workspace, runtime: &mut Runtime, text: &str| -> Result<(), String> {
        let event = gesture(app, "board-edit-text", json!(text));
        let mut value = serde_json::to_value(event).map_err(|error| error.to_string())?;
        value["event_type"] = json!("input");
        app.dispatch(runtime, &[serde_json::from_value(value).map_err(|error| error.to_string())?])
    };
    click(&mut app, &mut runtime, "board-edit")?;
    let opened = app.article_edit_payload().unwrap();
    assert!(opened["document"]["revision"].is_null());
    assert_eq!(opened["document"]["text"], "Original");
    input(&mut app, &mut runtime, "Saved private copy")?;
    click(&mut app, &mut runtime, "board-edit-save")?;
    let prior = app.article_edit_payload().unwrap();
    let doc = &prior["document"];
    assert_eq!(doc["result"], json!({"request":1,"status":"saved"}));
    assert!(doc["revision"].as_str().is_some_and(|revision| !revision.is_empty()));
    assert_eq!(doc["text"], "Saved private copy");
    let persisted = fs::read(&private_copy).unwrap();
    let collected = fs::read(&board_index).unwrap();
    let modified = private_copy.metadata().unwrap().modified().unwrap();
    assert_eq!(fs::read(&xml).unwrap(), ONE);
    assert_eq!(app.core.exchange().read(&board, &original_lease)?, ORIGINAL);

    // Capture a genuine Board confirmation before the feed is replaced.
    input(&mut app, &mut runtime, "Stale private edit")?;
    let old_event = gesture(&app, "board-edit-save", Value::Null);
    assert_ne!(ONE, SAME);
    app.replace_feed(SAME)?;
    assert_eq!(app.feed.revision(), revision + 1);
    assert_eq!(app.articles[0].id, article);
    assert_eq!(app.resources[0], source);
    assert_eq!(app.apps[&READER].subject, reader);
    assert_eq!(app.apps[&BOARD].subject, board);
    assert!(storage_lease.permits(&board));
    assert_eq!(app.core.exchange().read(&board, &original_lease)?, ORIGINAL);
    assert_eq!(
        app.dispatch(&mut runtime, &[old_event]),
        Err(crate::provider_storage::DENIED.into()),
    );
    let current = app.article_edit_payload().unwrap();
    assert_ne!(current["grant"], prior["grant"]);
    assert!(current.get("document").is_none());
    assert_eq!(fs::read(&xml).unwrap(), SAME);
    assert_eq!(fs::read(&private_copy).unwrap(), persisted);
    assert_eq!(fs::read(&board_index).unwrap(), collected);
    assert_eq!(private_copy.metadata().unwrap().modified().unwrap(), modified);
    assert_eq!(app.core.exchange().read(&board, &original_lease)?, ORIGINAL);

    // The current Read in Reader route still opens the original. A subsequent
    // workspace startup must restore the private copy only on a fresh open.
    app.apply(&mut runtime, BOARD, Action::ReadCollected { id: article.clone() })?;
    assert_eq!(app.active, READER);
    app.close(&mut runtime);
    let mut sources = default_sources();
    sources.bundles[BOARD] = Bundle::from_trusted_manifest(
        &read("staging-board.debug.js.manifest.json")?,
        read("staging-board.debug.js")?,
    )?;
    let mut app = Workspace::start_with_spaces(&mut runtime, sources, spaces)?;
    assert_eq!(app.articles[0].id, article);
    assert_eq!(app.articles[0].body, "Original");
    app.open_app(BOARD)?;
    app.publish(&mut runtime)?;
    click(&mut app, &mut runtime, "board-edit")?;
    let reopened = app.article_edit_payload().unwrap();
    assert_ne!(reopened["grant"], prior["grant"]);
    assert_ne!(reopened["document"]["session"], doc["session"]);
    assert_eq!(reopened["document"]["revision"], doc["revision"]);
    assert_eq!(reopened["document"]["text"], doc["text"]);
    assert!(reopened["document"].get("result").is_none());
    assert_eq!(fs::read(&private_copy).unwrap(), persisted);
    assert_eq!(fs::read(&xml).unwrap(), SAME);
    assert!(storage::files(&app.root).unwrap().is_empty());
    app.close(&mut runtime);
    Ok(())
}

#[test]
#[ignore = "requires node tools/build.mjs --foundation --profile=release"]
fn release_atom_retry_keeps_the_selected_page_and_collection() -> Result<(), String> {
    fn launch() -> Result<Sources, String> {
        let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dist");
        let mut packages = Vec::new();
        for role in APPS {
            let read = |suffix: &str| {
                fs::read_to_string(dist.join(format!("{role}.js{suffix}")))
                    .map_err(|e| e.to_string())
            };
            packages.push((read("")?, read(".manifest.json")?));
        }
        let bundles = packages
            .iter()
            .map(|(source, manifest)| (source.as_str(), manifest.clone()))
            .collect();
        Sources::bundled_release(bundles, vec![], None)
    }
    fn press(app: &mut Workspace, rt: &mut Runtime, id: &str) -> Result<(), String> {
        let mut event = crate::permissions::gesture(app, id, Value::Null);
        event.public_id = Some(id.into());
        event.value = None;
        app.dispatch(rt, &[event])
    }
    fn body(app: &Workspace) -> String {
        let scene = app.scene();
        scene.text_content(scene.find_by_public_id("article-body").expect("open article"))
    }
    // The picker is tested separately. Start with the selected document and
    // drive the actual Reader and Board bundles through composed Scene events.
    let dir = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(dir.path());
    let mut rt = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut rt, launch()?, spaces.clone())?;
    let source = format!(
        "<feed><entry><id>a</id><title>Earlier</title><content>First</content></entry>\
         <entry><id>b</id><title>Selected</title><content>{}End</content></entry></feed>",
        "x".repeat(320)
    );
    press(&mut app, &mut rt, "nav-reader")?;
    app.replace_feed(source.as_bytes())?;
    app.refresh_connections(&mut rt)?;
    app.publish(&mut rt)?;
    for action in ["article-next", "article-page", "collect", "board-read"] {
        press(&mut app, &mut rt, action)?;
    }
    assert_eq!(body(&app), "End");
    let private = app.core.data_dir(&app.apps[&READER].subject)?;
    let id = app.articles[1].id.clone();
    let resources = app.resources.clone();
    for (input, valid) in [(b"<feed><entry>".as_slice(), false), (source.as_bytes(), true)] {
        let result = app.replace_feed(input);
        assert_eq!(result.is_ok(), valid);
        app.feed.status = Some(Status::Message(result.unwrap_or_else(|message| message)));
        app.refresh_connections(&mut rt)?;
        app.publish(&mut rt)?;
        assert_eq!(body(&app), "End");
        assert_eq!(app.feed_state()["revision"], 1);
        assert_eq!(app.resources, resources);
        assert_eq!(app.board.as_slice(), std::slice::from_ref(&id));
        assert_eq!(fs::read(private.join(FILE)).unwrap(), source.as_bytes());
    }

    let updated = source.replace("Earlier", "Updated");
    app.replace_feed(updated.as_bytes())?;
    app.replace_feed(updated.as_bytes())?;
    assert_eq!(app.feed_state()["revision"], 2);
    app.close(&mut rt);
    let mut restored = Workspace::start_with_spaces(&mut rt, launch()?, spaces)?;
    assert_eq!(restored.articles.len(), 2);
    assert_eq!(restored.articles[0].title, "Updated");
    assert_eq!(restored.board.as_slice(), std::slice::from_ref(&id));
    press(&mut restored, &mut rt, "nav-board")?;
    press(&mut restored, &mut rt, "board-read")?;
    assert_eq!(body(&restored), "End");
    // A late SaveAs for the previous revision must reach the real Shell as
    // a rejection even though the current Board cannot issue it anymore.
    restored.replace_feed(TWO)?;
    restored.refresh_connections(&mut rt)?;
    restored.publish(&mut rt)?;
    restored.open_app(BOARD)?;
    restored.apply(&mut rt, BOARD, crate::Action::SaveAs { id })?;
    restored.publish(&mut rt)?;
    let scene = restored.scene();
    assert_eq!(
        scene.text_content(scene.find_by_public_id("shell-status").unwrap()),
        "Source changed or missing. Reopen the article in Reader."
    );
    assert!(scene.find_by_public_id("picker-title").is_none());
    restored.close(&mut rt);
    Ok(())
}

#[cfg(target_os = "linux")]
fn request(
    app: &mut Workspace,
    rt: &mut Runtime,
    button: &str,
    action: &str,
) -> Result<FeedRequest, String> {
    let input = gesture(app, button, json!({"action":action}));
    app.dispatch(rt, &[input])?;
    match app.take_desktop_request() {
        Some(DesktopRequest::Reader(request)) => Ok(request),
        _ => Err("missing Reader intent".into()),
    }
}

// Exercise the real Reader intent and owner poll on Linux. The injected
// completion deliberately has no access to an OS picker or a file path.
#[cfg(target_os = "linux")]
#[test]
fn ios_reader_cancel_error_retry_and_retirement() -> Result<(), String> {
    use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};

    let dir = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(dir.path());
    let mut rt = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut rt, default_sources(), spaces)?;
    app.open_app(READER)?;
    app.publish(&mut rt)?;
    assert_eq!(app.feed_state()["canOpen"], false);
    let article = app.articles[0].id.clone();
    let owner = app.apps[&READER].subject.clone();
    let expected = owner.clone();
    let begins = Arc::new(AtomicUsize::new(0));
    let count = begins.clone();
    app.bind_ios_reader(&mut rt, move |_, caller, revision| {
        assert_eq!(caller, &expected);
        assert!(revision > 0);
        let attempt = count.fetch_add(1, Ordering::SeqCst);
        let mut first = true;
        Ok(Box::new(move |_| {
            if std::mem::take(&mut first) {
                return Ok(None);
            }
            match attempt {
                0 => Ok(Some(LibraryResult::Cancelled)),
                1 => Err(LibraryError::InvalidContent),
                _ => panic!("retired picker polled"),
            }
        }))
    })?;
    assert_eq!(app.feed_state()["canOpen"], true);
    assert_eq!(app.feed_state()["opml"]["available"], false);
    assert!(!app.accepts_feed_intent(&Intent::OpenOpml));
    for attempt in 0..3 {
        let click = request(&mut app, &mut rt, "reader-open-feed", "open_feed")?;
        app.apply_feed_request(&mut rt, click.clone())?;
        assert!(app.apply_feed_request(&mut rt, click).is_err());
        assert_eq!(app.feed_state()["pending"], true);
        assert!(app.feed_state()["selectionError"].is_null());
        assert!(!app.poll_feed(&mut rt)?);
        if attempt == 2 {
            app.feed.dismiss();
        } else {
            assert!(app.poll_feed(&mut rt)?);
        }
        assert!(!app.poll_feed(&mut rt)?);
        assert_eq!(app.feed_state()["pending"], false);
        assert_eq!(app.feed_state()["revision"], 0);
        assert_eq!(app.articles[0].id, article);
        if attempt == 0 {
            assert_eq!(app.feed_state()["status"], "Selection cancelled. Reading list unchanged.");
        } else if attempt == 1 {
            assert_eq!(app.feed_state()["selectionError"], "invalidContent");
        }
        app.publish(&mut rt)?;
    }
    assert_eq!(begins.load(Ordering::SeqCst), 3);
    app.core.gateway(&owner)?.set_os_denied(owner.generation(), "file.picker", true)?;
    assert!(!app.accepts_feed_intent(&Intent::Open));
    assert_eq!(app.feed_state()["canOpen"], false);
    app.close(&mut rt);
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn ios_reader_never_replaces_an_explicit_source() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(dir.path());
    let mut rt = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut sources = default_sources();
    sources.default_feed = false;
    let mut app = Workspace::start_with_spaces(&mut rt, sources, spaces)?;
    assert!(app.bind_ios_reader(&mut rt, |_, _, _| panic!("override picker")).is_err());
    assert_eq!(app.feed_state()["source"], "override");
    assert_eq!(app.feed_state()["canOpen"], false);
    app.close(&mut rt);
    Ok(())
}

#[cfg(target_os = "linux")]
fn old_role(spaces: &StorageSpaces, payload: &[u8]) -> Result<(), String> {
    let mut core = Core::open_spaces(spaces.clone())?;
    let mut role = crate::bundled_manifest(APPS[READER])?;
    role.version = 1;
    role.capabilities.clear();
    let package = role.pack(payload)?;
    core.import_package(&package, &sha256_hex(&package))?;
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn only_exact_legacy_reader_uses_two_distinct_confirmed_gestures_to_upgrade() -> Result<(), String>
{
    let dir = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(dir.path());
    old_role(&spaces, b"feed-reader:feed-reader:foundation")?;
    let mut rt = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut rt, default_sources(), spaces.clone())?;
    app.set_desktop_context(
        &mut rt,
        DesktopContext {
            platform: "linux".into(),
            provider_access_available: true,
            ..Default::default()
        },
    )?;
    app.open_app(READER)?;
    app.publish(&mut rt)?;
    let old = app.apps[&READER].subject.clone();
    let old_vm = app.apps[&READER].target;
    let dir = app.core.data_dir(&old)?;
    let position = Position {
        id: app.articles[1].id.clone(),
        page: 0,
    };
    position.save(&dir, false).unwrap();
    let old_bytes = fs::read(dir.join("reader-progress.json")).unwrap();
    assert_eq!(app.feed.source, Source::Legacy);
    assert!(app.core.library_support(&old).is_err());
    // Do not ask a user to trade a functioning connection for a chooser
    // the current host cannot open. Its presence alone grants no access.
    assert!(app.feed_state()["upgrade"].is_null());
    assert!(request(
        &mut app,
        &mut rt,
        "reader-feed-upgrade",
        "review_feed_update"
    )
    .is_err());
    let desktop = DesktopContext {
        platform: "linux".into(),
        provider_access_available: true,
        file_picker_available: true,
        ..Default::default()
    };
    app.set_desktop_context(&mut rt, desktop.clone())?;
    assert_eq!(app.feed_state()["upgrade"], "available");
    assert!(app.core.library_support(&old).is_err());
    assert!(request(
        &mut app,
        &mut rt,
        "reader-feed-confirm",
        "confirm_feed_update"
    )
    .is_err());
    assert!(request(&mut app, &mut rt, "reader-open-feed", "review_feed_update").is_err());
    let mut delegated = gesture(
        &app,
        "reader-feed-upgrade",
        json!({"action":"review_feed_update"}),
    );
    delegated.origin_node_id = Some(delegated.target_node_id);
    assert!(app.dispatch(&mut rt, &[delegated]).is_err());
    let review = request(
        &mut app,
        &mut rt,
        "reader-feed-upgrade",
        "review_feed_update",
    )?;
    assert!(
        app.feed.review.is_none(),
        "the JS intent is not a trusted grant"
    );
    app.apply_feed_request(&mut rt, review.clone())?;
    assert!(!app.show_find(&mut rt)?);
    assert!(app.apply_feed_request(&mut rt, review).is_err());
    let stale = request(
        &mut app,
        &mut rt,
        "reader-feed-confirm",
        "confirm_feed_update",
    )?;
    // Keep the caller and painted revision valid, but try the other transition.
    let mut wrong = stale.clone();
    let (gesture, _) = upgrade::Gesture::binding(&Action::ConfirmSubscriptionUpdate {}).unwrap();
    wrong.intent = Intent::Install(gesture);
    assert!(app.apply_feed_request(&mut rt, wrong).is_err());
    assert_eq!(app.feed.review.as_ref().unwrap().status().version, Some(1));
    let cancel = request(
        &mut app,
        &mut rt,
        "reader-feed-cancel",
        "cancel_feed_update",
    )?;
    app.apply_feed_request(&mut rt, cancel)?;
    assert_eq!(app.core.manifest(APPS[READER])?.version, 1);
    assert!(app.apply_feed_request(&mut rt, stale).is_err());
    let review = request(
        &mut app,
        &mut rt,
        "reader-feed-upgrade",
        "review_feed_update",
    )?;
    app.apply_feed_request(&mut rt, review)?;
    let stale = request(
        &mut app,
        &mut rt,
        "reader-feed-confirm",
        "confirm_feed_update",
    )?;
    let mut offline = desktop.clone();
    offline.file_picker_available = false;
    app.set_desktop_context(&mut rt, offline)?;
    assert!(app.feed.review.is_none());
    assert!(app.apply_feed_request(&mut rt, stale).is_err());
    assert_eq!(app.core.manifest(APPS[READER])?.version, 1);
    app.set_desktop_context(&mut rt, desktop)?;
    let review = request(
        &mut app,
        &mut rt,
        "reader-feed-upgrade",
        "review_feed_update",
    )?;
    app.apply_feed_request(&mut rt, review)?;
    let confirm = request(
        &mut app,
        &mut rt,
        "reader-feed-confirm",
        "confirm_feed_update",
    )?;
    app.apply_feed_request(&mut rt, confirm.clone())?;
    // Sharing is a live permission. A static upgrade receipt must not claim
    // it remains off after a subsequent user approval in Apps.
    assert_eq!(
        app.feed_state()["status"],
        "Reader updated. You can now open a local feed."
    );
    assert!(app.apply_feed_request(&mut rt, confirm).is_err());
    assert!(!old.is_live());
    assert_eq!(app.apps[&READER].target, old_vm);
    assert_eq!(app.apps[&READER].subject.version(), 2);
    assert_eq!(
        app.core.manifest(APPS[READER])?.capabilities,
        ["file.picker"]
    );
    assert_eq!(
        fs::read(dir.join("reader-progress.json")).unwrap(),
        old_bytes
    );
    assert!(!app.provider_allowed(Link::Collect));
    app.close(&mut rt);
    let mut restored = Workspace::start_with_spaces(&mut rt, default_sources(), spaces)?;
    assert_eq!(restored.feed.source, Source::Welcome);
    assert_eq!(restored.apps[&READER].subject.version(), 2);
    assert!(!restored.provider_allowed(Link::Collect));
    restored.close(&mut rt);
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn android_legacy_reader_keeps_data_and_requires_separate_connection_reviews() -> Result<(), String> {
    use crate::{Receipt, FILES};

    let temp = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(temp.path());
    old_role(&spaces, b"feed-reader:feed-reader:foundation")?;
    let mut rt = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut rt, android_embedded_sources(false)?, spaces.clone())?;
    let context = |ready| DesktopContext {
        platform: "android".into(),
        android_connections_available: true,
        file_picker_available: ready,
        ..Default::default()
    };
    let connect = |app: &mut Workspace, rt: &mut Runtime, link: &str, change: &str, value: Value| {
        let event = gesture(app, &format!("provider-{link}-{change}"), json!({
            "action":"provider_access", "capability":link, "change":value,
        }));
        app.dispatch(rt, &[event])?;
        let Some(DesktopRequest::ProviderAccess(intent)) = app.take_desktop_request() else {
            return Err("missing connection review".into());
        };
        app.apply_provider_access(rt, intent)
    };
    let press = |app: &mut Workspace, rt: &mut Runtime, control, action| {
        let intent = request(app, rt, control, action)?;
        app.apply_feed_request(rt, intent)
    };

    let reader = app.apps[&READER].subject.clone();
    let roles = [READER, BOARD, FILES];
    let installations = roles.map(|role| app.apps[&role].subject.installation().to_owned());
    let private = app.core.data_dir(&reader)?;
    fs::write(private.join(FILE), ONE).unwrap();
    Position { id: app.articles[1].id.clone(), page: 0 }
        .save(&private, false).unwrap();
    let progress = fs::read(private.join("reader-progress.json")).unwrap();

    app.open_app(READER)?;
    app.set_desktop_context(&mut rt, context(false))?;
    assert_eq!(app.feed.source, Source::Legacy);
    assert!(!app.can_upgrade_reader());
    assert!(app.core.library_support(&reader).is_err());
    assert!(!app.provider_allowed(Link::Collect) && !app.provider_allowed(Link::Save));

    app.feed.android_picker_ready = Some(true);
    app.set_desktop_context(&mut rt, context(true))?;
    assert_eq!(app.feed_state()["upgrade"], "available");
    press(&mut app, &mut rt, "reader-feed-upgrade", "review_feed_update")?;
    press(&mut app, &mut rt, "reader-feed-cancel", "cancel_feed_update")?;
    assert_eq!(app.apps[&READER].subject, reader);
    assert_eq!(app.feed.source, Source::Legacy);
    assert_eq!(fs::read(private.join(FILE)).unwrap(), ONE);
    assert_eq!(fs::read(private.join("reader-progress.json")).unwrap(), progress);

    press(&mut app, &mut rt, "reader-feed-upgrade", "review_feed_update")?;
    let confirm = request(&mut app, &mut rt, "reader-feed-confirm", "confirm_feed_update")?;
    // Simulate the live route disappearing without a new frame.
    app.feed.android_picker_ready = Some(false);
    assert!(app.apply_feed_request(&mut rt, confirm.clone()).is_err());
    assert_eq!(app.apps[&READER].subject, reader);
    assert_eq!(app.feed.source, Source::Legacy);
    assert!(app.feed.review.is_none());
    assert_eq!(fs::read(private.join(FILE)).unwrap(), ONE);
    assert_eq!(fs::read(private.join("reader-progress.json")).unwrap(), progress);

    app.feed.android_picker_ready = Some(true);
    assert!(app.apply_feed_request(&mut rt, confirm).is_err());
    press(&mut app, &mut rt, "reader-feed-upgrade", "review_feed_update")?;
    press(&mut app, &mut rt, "reader-feed-confirm", "confirm_feed_update")?;
    assert_eq!(app.apps[&READER].subject.version(), 2);
    assert_eq!(app.feed.source, Source::Local);
    assert_eq!(fs::read(private.join(FILE)).unwrap(), ONE);
    assert_eq!(fs::read(private.join("reader-progress.json")).unwrap(), progress);
    assert!(!app.provider_allowed(Link::Collect) && !app.provider_allowed(Link::Save));
    app.close(&mut rt);
    drop(rt);

    let mut rt = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut rt, android_embedded_sources(false)?, spaces.clone())?;
    app.set_desktop_context(&mut rt, context(true))?;
    assert_eq!(app.feed.source, Source::Local);
    assert!(!app.provider_allowed(Link::Collect) && !app.provider_allowed(Link::Save));
    assert_eq!(fs::read(private.join(FILE)).unwrap(), ONE);
    assert_eq!(fs::read(private.join("reader-progress.json")).unwrap(), progress);
    let apps = gesture(&app, "nav-apps", json!({"action":"workspace", "section":"apps"}));
    app.dispatch(&mut rt, &[apps])?;
    connect(&mut app, &mut rt, "collect", "allow", json!("allow"))?;
    assert!(!app.provider_allowed(Link::Collect));
    connect(&mut app, &mut rt, "collect", "confirm", json!("confirm"))?;
    assert!(app.provider_allowed(Link::Collect) && !app.provider_allowed(Link::Save));

    let state = app.provider_state();
    let save = state["links"].as_array()
        .and_then(|rows| rows.iter().find(|row| row["capability"] == "save"))
        .ok_or("missing Files connection")?;
    connect(&mut app, &mut rt, "save", "allow", json!({"select":save["choice"]}))?;
    assert!(!app.provider_allowed(Link::Save));
    connect(&mut app, &mut rt, "save", "confirm", json!("confirm"))?;
    assert!(app.provider_allowed(Link::Save));

    app.open_app(READER)?;
    // Start at the private-copy boundary. The system chooser is verified on device.
    app.replace_feed(TWO)?;
    let item = app.articles[0].id.clone();
    let receipt_bytes = b"Alpha\n\nReplacement\n";
    app.apply(&mut rt, READER, crate::Action::Collect { id: item.clone() })?;
    app.publish(&mut rt)?;
    app.apply(&mut rt, BOARD, crate::Action::SaveAs { id: item.clone() })?;
    app.publish(&mut rt)?;
    app.apply(&mut rt, FILES, crate::Action::Documents)?;
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while app.saving() {
        assert!(std::time::Instant::now() < deadline);
        app.poll(&mut rt)?;
        std::thread::sleep(Duration::from_millis(10));
    }
    let Some(Receipt::Saved { file, .. }) = app.receipt.as_ref() else {
        return Err("missing save receipt".into());
    };
    let saved = spaces.home_root.join(file);
    assert_eq!(fs::read(&saved).unwrap(), receipt_bytes);
    app.close(&mut rt);
    drop(rt);

    let mut rt = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut reopened = Workspace::start_with_spaces(&mut rt, android_embedded_sources(false)?, spaces)?;
    assert!(reopened.provider_allowed(Link::Collect) && reopened.provider_allowed(Link::Save));
    assert_eq!(roles.map(|role| reopened.apps[&role].subject.installation().to_owned()), installations);
    assert_eq!(reopened.articles[0].id, item);
    assert_eq!(reopened.board.as_slice(), &[item]);
    assert_eq!(fs::read(private.join(FILE)).unwrap(), TWO);
    assert_eq!(fs::read(saved).unwrap(), receipt_bytes);
    reopened.close(&mut rt);
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn removing_one_full_directory_row_preserves_articles_and_retires_the_token() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(dir.path());
    let mut rt = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut rt, default_sources(), spaces)?;
    app.set_desktop_context(&mut rt, DesktopContext {
        platform: "linux".into(),
        file_picker_available: true,
        ..Default::default()
    })?;
    app.open_app(READER)?;
    app.replace_feed(ONE)?;
    app.publish(&mut rt)?;
    let owner = app.apps[&READER].subject.clone();
    let foreign = app.apps[&BOARD].subject.clone();
    let vm = rt.subject(app.apps[&READER].target)?.clone();
    let private = app.core.data_dir(&owner)?;
    let path = private.join("reader-subscriptions.json");
    let article = app.articles[0].id.clone();
    let revision = app.feed.revision();
    let rows = (0..32)
        .map(|i| format!(r#"<outline text="Feed {i}" xmlUrl="https://example.org/feed/{i}"/>"#))
        .collect::<String>();
    let raw = format!("<opml><body>{rows}</body></opml>");
    let opml = &mut app.feed.opml;
    opml.preview(raw.as_bytes())?;
    let preview = opml.state(true)["preview"].clone();
    let mut expected = json!({"version":1,"entries":preview["entries"]});
    assert_eq!(expected["entries"].as_array().unwrap().len(), 32);
    opml.confirm(&private, preview["token"].as_str().unwrap(), expected.clone())?;
    let before = fs::read(&path).unwrap();
    assert!(opml.bind_removal(&owner, &vm));
    let token = opml.state(true)["removalToken"].as_str().unwrap().to_owned();
    assert!(!token.is_empty());
    opml.bind_removal(&owner, &vm);
    assert_eq!(opml.state(true)["removalToken"], token);
    assert!(opml.can_remove(&owner, &token, 15));
    assert!(!opml.can_remove(&foreign, &token, 15));
    assert!(!opml.can_remove(&owner, &token, 32));
    assert!(!opml.can_remove(&owner, "", 15));
    assert!(opml.remove(&private, &foreign, &vm, &token, 15).is_err());
    assert!(opml.remove(&private, &owner, &foreign, &token, 15).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
    opml.bind_removal(&owner, &vm);
    let token = opml.state(true)["removalToken"].as_str().unwrap().to_owned();
    opml.retire_removal();
    assert!(opml.state(true).get("removalToken").is_none());
    opml.bind_removal(&owner, &vm);
    assert!(!opml.can_remove(&owner, &token, 15));
    let token = opml.state(true)["removalToken"].as_str().unwrap().to_owned();
    let extra = br#"<opml><body><outline text="Extra" xmlUrl="https://example.org/extra"/></body></opml>"#;
    opml.preview(extra)?;
    opml.bind_removal(&owner, &vm);
    assert!(opml.state(true).get("removalToken").is_none());
    assert!(!opml.can_remove(&owner, &token, 15));
    opml.cancel();
    opml.bind_removal(&owner, &vm);
    assert!(!opml.can_remove(&owner, &token, 15));
    let token = opml.state(true)["removalToken"].as_str().unwrap().to_owned();
    opml.remove(&private, &owner, &vm, &token, 15)?;
    expected["entries"].as_array_mut().unwrap().remove(15);
    assert_eq!(opml.state(true)["catalog"], expected);
    opml.bind_removal(&owner, &vm);
    assert!(!opml.can_remove(&owner, &token, 15));
    assert!(opml.remove(&private, &owner, &vm, &token, 15).is_err());
    let mut reopened = opml::Opml::default();
    reopened.restore(&private);
    assert_eq!(reopened.state(true)["catalog"], expected);
    reopened.preview(extra)?;
    let preview = reopened.state(true)["preview"].clone();
    assert_eq!(preview["entries"].as_array().unwrap().len(), 1);
    expected["entries"].as_array_mut().unwrap().push(preview["entries"][0].clone());
    reopened.confirm(&private, preview["token"].as_str().unwrap(), expected.clone())?;
    assert_eq!(reopened.state(true)["catalog"], expected);
    // A byte-identical replacement still retires the original selection.
    assert!(reopened.bind_removal(&owner, &vm));
    let token = reopened.state(true)["removalToken"].as_str().unwrap().to_owned();
    let unchanged = fs::read(&path).unwrap();
    storage::write_private(&path, &unchanged).unwrap();
    assert!(reopened.remove(&private, &owner, &vm, &token, 15).is_err());
    assert_eq!(fs::read(&path).unwrap(), unchanged);
    assert!(reopened.state(true).get("removalToken").is_none());
    assert_eq!(reopened.state(true)["unavailable"], true);
    assert_eq!(app.articles[0].id, article);
    assert_eq!(app.feed.revision(), revision);
    assert_eq!(fs::read(private.join(FILE)).unwrap(), ONE);
    app.close(&mut rt);
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn resource_ids_come_only_from_the_current_confirmed_directory() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(dir.path());
    let mut rt = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut rt, default_sources(), spaces.clone())?;
    let desktop = DesktopContext {
        platform: "linux".into(), provider_access_available: true,
        file_picker_available: true, ..Default::default()
    };
    app.set_desktop_context(&mut rt, desktop.clone())?;
    app.set_resource_review_available(&mut rt, true)?;
    app.open_app(READER)?;
    app.publish(&mut rt)?;
    let private = app.core.data_dir(&app.apps[&READER].subject)?;
    let directory = private.join("reader-subscriptions.json");
    let url = "https://example.org/path?item=1";
    let raw = br#"<opml><body><outline text="News" xmlUrl="https://example.org/path?item=1"/>
        <outline text="Archive" xmlUrl="https://example.org/a%2Fb"/></body></opml>"#;
    app.feed.opml.preview(raw)?;
    let preview = app.feed_state()["opml"]["preview"].clone();
    assert_eq!(preview["entries"].as_array().unwrap().len(), 2);
    assert!(app.feed_state()["resourceReview"].is_null());
    let catalog = json!({"version":1,"entries":preview["entries"]});
    app.feed.opml.confirm(&private, preview["token"].as_str().unwrap(), catalog.clone())?;
    app.refresh_reader_appearance(&mut rt)?;
    assert!(app.feed_state()["resourceReview"].is_null(), "v2 cannot register URLs");
    for (button, action) in [
        ("reader-subscriptions-upgrade", "review_subscription_update"),
        ("reader-subscriptions-confirm", "confirm_subscription_update"),
    ] {
        let req = request(&mut app, &mut rt, button, action)?;
        app.apply_feed_request(&mut rt, req)?;
    }
    let review = app.feed_state()["resourceReview"].clone();
    assert_eq!(review["version"], 1);
    assert_eq!(review["sources"].as_array().unwrap().len(), 1);
    let item = &review["sources"][0];
    let id = item["sourceId"].as_str().unwrap();
    let reader = app.apps[&READER].target;
    assert_eq!(item["url"], url);
    assert_eq!(item["phase"], "idle");
    assert_eq!(app.mounted_http_resource(&rt, reader, id)?.exact_url(), url);
    assert!(app.review_mounted_http_resource(&rt, reader, id).is_err());
    assert_eq!(app.feed_state()["opml"]["catalog"], catalog);
    app.refresh_reader_appearance(&mut rt)?;
    assert_eq!(app.feed_state()["resourceReview"], review);
    app.feed.opml.preview(br#"<opml><body><outline text="Other" xmlUrl="https://example.org/new"/></body></opml>"#)?;
    app.refresh_reader_appearance(&mut rt)?;
    assert_eq!(app.feed_state()["resourceReview"], review);
    app.feed.opml.cancel();
    let before = fs::read(&directory).unwrap();
    fs::write(&directory, b"invalid").unwrap();
    // An unrelated Runtime cannot resolve this mount. Retry on the original
    // one must retire the old handle even while the directory stays invalid.
    let other_home = tempfile::tempdir().unwrap();
    let mut other = Runtime::new(other_home.path().into(), Duration::from_secs(30))?;
    assert!(app.sync_resource_registrations(&other).is_err());
    assert!(app.feed_state()["resourceReview"].is_null());
    assert!(!app.feed_resource_current(id));
    assert_eq!(app.mounted_http_resource(&rt, reader, id)?.exact_url(), url);
    app.refresh_reader_appearance(&mut rt)?;
    assert!(app.mounted_http_resource(&rt, reader, id).is_err());
    assert!(app.feed_state()["resourceReview"].is_null());
    assert_eq!(app.feed_state()["opml"]["unavailable"], true);
    fs::write(&directory, before).unwrap();
    app.feed.opml.restore(&private);
    app.refresh_reader_appearance(&mut rt)?;
    let new_id = app.feed_state()["resourceReview"]["sources"][0]["sourceId"].as_str().unwrap().to_owned();
    assert_ne!(new_id, id);
    app.feed.source = Source::Unavailable;
    assert!(!app.feed_resource_current(&new_id));
    assert!(app.feed_state()["resourceReview"].is_null());
    app.refresh_reader_appearance(&mut rt)?;
    assert!(app.mounted_http_resource(&rt, reader, &new_id).is_err());
    app.feed.source = Source::Welcome;
    app.refresh_reader_appearance(&mut rt)?;
    let restored = app.feed_state()["resourceReview"]["sources"][0]["sourceId"].as_str().unwrap().to_owned();
    assert_ne!(new_id, restored);
    // If the same directory comes back before the retry, do not reuse its
    // previous handles. Repeating a failed clear must keep the retry pending.
    app.feed.source = Source::Unavailable;
    for _ in 0..2 {
        assert!(app.sync_resource_registrations(&other).is_err());
        assert!(!app.feed_resource_current(&restored));
    }
    app.feed.source = Source::Welcome;
    app.refresh_reader_appearance(&mut rt)?;
    assert!(app.mounted_http_resource(&rt, reader, &restored).is_err());
    let latest = app.feed_state()["resourceReview"]["sources"][0]["sourceId"].as_str().unwrap().to_owned();
    assert_ne!(latest, restored);
    assert_eq!(app.mounted_http_resource(&rt, reader, &latest)?.exact_url(), url);
    assert!(app.set_resource_review_available(&mut other, false).is_err());
    assert!(app.feed_state()["resourceReview"].is_null());
    assert!(!app.feed_resource_current(&latest));
    app.set_resource_review_available(&mut rt, false)?;
    assert!(app.mounted_http_resource(&rt, reader, &latest).is_err());
    assert!(app.mounted_http_resource(&rt, reader, &restored).is_err());
    // Repeatedly projecting an unavailable control must keep it closed.
    app.set_resource_review_available(&mut rt, false)?;
    assert!(app.feed_state()["resourceReview"].is_null());
    // If the first activation fails, retry the same value on the live runtime.
    assert!(app.set_resource_review_available(&mut other, true).is_err());
    assert!(app.feed_state()["resourceReview"].is_null());
    app.set_resource_review_available(&mut rt, true)?;
    let reopened = app.feed_state()["resourceReview"]["sources"][0]["sourceId"]
        .as_str().ok_or("Reader did not restore subscriptions on retry")?.to_owned();
    assert_ne!(latest, reopened);
    assert_eq!(app.mounted_http_resource(&rt, reader, &reopened)?.exact_url(), url);
    app.set_resource_review_available(&mut rt, true)?;
    assert_eq!(app.feed_state()["resourceReview"]["sources"][0]["sourceId"], reopened);
    app.set_resource_review_available(&mut rt, false)?;
    assert!(app.mounted_http_resource(&rt, reader, &reopened).is_err());

    // A rejected replacement cannot leave a removed source usable while
    // its prior Core registration awaits cleanup on the original Runtime.
    app.set_resource_review_available(&mut rt, true)?;
    let removed_id = app.feed_state()["resourceReview"]["sources"][0]["sourceId"]
        .as_str().unwrap().to_owned();
    let owner = app.apps[&READER].subject.clone();
    let vm = rt.subject(reader)?.clone();
    app.feed.opml.bind_removal(&owner, &vm);
    let state = app.feed.opml.state(true);
    let token = state["removalToken"].as_str().unwrap();
    let index = state["catalog"]["entries"].as_array().unwrap().iter()
        .position(|entry| entry["url"] == url).unwrap();
    app.feed.opml.remove(&private, &owner, &vm, token, index)?;
    assert!(app.sync_resource_registrations(&other).is_err());
    assert!(!app.feed_resource_current(&removed_id));
    assert!(app.feed_state()["resourceReview"].is_null());
    app.refresh_reader_appearance(&mut rt)?;
    assert!(app.mounted_http_resource(&rt, reader, &removed_id).is_err());
    app.close(&mut rt);
    let mut session = default_sources();
    session.default_feed = false;
    let mut app = Workspace::start_with_spaces(&mut rt, session, spaces)?;
    app.set_desktop_context(&mut rt, desktop)?;
    app.set_resource_review_available(&mut rt, true)?;
    assert!(app.feed_state()["resourceReview"].is_null());
    app.close(&mut rt);
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn optional_subscription_upgrade_keeps_local_data_but_never_grants_a_read() -> Result<(), String> {
    use cavetto_core::package::ResourceReview;
    let dir = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(dir.path());
    let mut rt = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut rt, default_sources(), spaces.clone())?;
    app.set_desktop_context(&mut rt, DesktopContext {
        platform: "linux".into(), provider_access_available: true,
        file_picker_available: true, ..Default::default()
    })?;
    app.open_app(READER)?;
    app.replace_feed(ONE)?;
    app.publish(&mut rt)?;
    let old = app.apps[&READER].subject.clone();
    let target = app.apps[&READER].target;
    let private = app.core.data_dir(&old)?;
    let id = app.articles[0].id.clone();
    Position { id: id.clone(), page: 0 }.save(&private, false).unwrap();
    let original = fs::read(private.join("reader-progress.json")).unwrap();
    let review = |app: &mut Workspace, rt: &mut Runtime| {
        request(app, rt, "reader-subscriptions-upgrade", "review_subscription_update")
    };
    let confirm = |app: &mut Workspace, rt: &mut Runtime| {
        request(app, rt, "reader-subscriptions-confirm", "confirm_subscription_update")
    };
    assert!(app.feed_state()["upgrade"].is_null());
    assert!(review(&mut app, &mut rt).is_err());
    app.set_resource_review_available(&mut rt, true)?;
    assert_eq!(app.feed_state()["upgrade"], "available");
    assert_eq!(app.feed_state()["upgradeTo"], 3);
    assert!(confirm(&mut app, &mut rt).is_err());
    assert!(request(&mut app, &mut rt, "reader-feed-upgrade", "review_feed_update").is_err());
    let open = review(&mut app, &mut rt)?;
    app.apply_feed_request(&mut rt, open)?;
    assert_eq!(app.feed_state()["upgrade"], "confirm");
    assert!(request(&mut app, &mut rt, "reader-feed-confirm", "confirm_feed_update").is_err());
    let cancel = request(&mut app, &mut rt, "reader-feed-cancel", "cancel_feed_update")?;
    app.apply_feed_request(&mut rt, cancel)?;
    assert!(old.is_live() && app.provider_allowed(Link::Collect));
    assert_eq!(app.core.manifest(APPS[READER])?.version, 2);
    let open = review(&mut app, &mut rt)?;
    app.apply_feed_request(&mut rt, open)?;
    let stale = confirm(&mut app, &mut rt)?;
    // Keep the caller and painted revision valid, but try the other transition.
    let mut wrong = stale.clone();
    let (gesture, _) = upgrade::Gesture::binding(&Action::ConfirmFeedUpdate {}).unwrap();
    wrong.intent = Intent::Install(gesture);
    assert!(app.apply_feed_request(&mut rt, wrong).is_err());
    assert_eq!(app.feed.review.as_ref().unwrap().status().version, Some(2));
    app.feed.opml.preview(br#"<opml><body><outline text="News" xmlUrl="https://example.org/new"/></body></opml>"#)?;
    let preview = app.feed_state()["opml"]["preview"].clone();
    assert!(preview.is_object());
    app.set_resource_review_available(&mut rt, false)?;
    assert_eq!(app.feed_state()["opml"]["preview"], preview);
    app.feed.opml.cancel();
    assert!(app.apply_feed_request(&mut rt, stale).is_err());
    app.set_resource_review_available(&mut rt, true)?;
    assert!(confirm(&mut app, &mut rt).is_err());
    let open = review(&mut app, &mut rt)?;
    app.apply_feed_request(&mut rt, open)?;
    let accept = confirm(&mut app, &mut rt)?;
    app.apply_feed_request(&mut rt, accept.clone())?;
    assert!(app.apply_feed_request(&mut rt, accept).is_err());
    let owner = &app.apps[&READER].subject;
    assert!(!old.is_live());
    assert_eq!(owner.version(), 3);
    assert_eq!(app.apps[&READER].target, target);
    assert_eq!(owner.installation(), old.installation());
    let package = app.core.manifest(APPS[READER])?;
    assert_eq!(package.resource_review, Some(ResourceReview::V1));
    assert_eq!(package.capabilities, ["file.picker", "storage.app"]);
    assert!(app.core.review_http_read(owner, "https://example.org/feed").is_err());
    assert!(app.core.hold_app_storage(owner, ()).is_ok());
    assert!(!app.provider_allowed(Link::Collect));
    assert!(app.provider_allowed(Link::Save));
    assert_eq!(app.articles[0].id, id);
    assert_eq!(fs::read(private.join(FILE)).unwrap(), ONE);
    assert_eq!(fs::read(private.join("reader-progress.json")).unwrap(), original);
    app.close(&mut rt);
    let mut reopened = Workspace::start_with_spaces(&mut rt, default_sources(), spaces)?;
    assert_eq!(reopened.apps[&READER].subject.version(), 3);
    assert_eq!(reopened.articles[0].id, id);
    assert_eq!(reopened.feed.source, Source::Local);
    assert!(!reopened.provider_allowed(Link::Collect));
    reopened.bind_ios_reader(&mut rt, |_, _, _| panic!("binding alone cannot open a picker"))?;
    assert!(reopened.feed.ios_picker.is_some() && reopened.can_open_feed());
    reopened.replace_feed(TWO)?;
    assert_eq!(fs::read(private.join(FILE)).unwrap(), TWO);
    reopened.close(&mut rt);
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn an_unrecognised_role_with_the_same_manifest_does_not_get_file_access() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(dir.path());
    old_role(&spaces, b"different payload")?;
    let mut rt = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut rt, default_sources(), spaces)?;
    assert_eq!(app.feed.source, Source::Unavailable);
    assert!(app.replace_feed(ONE).is_err());
    assert!(app.reader_installation().is_none());
    app.close(&mut rt);
    Ok(())
}

#[test]
fn picker_failure_exposes_only_a_code_until_the_next_status() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(dir.path());
    let mut rt = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut rt, default_sources(), spaces)?;
    app.open_app(READER)?;
    app.feed.status = Some(Status::SelectionError(LibraryError::SizeLimit));
    let state = app.feed_state();
    assert_eq!(state["selectionError"], "sizeLimit");
    assert!(state["status"].is_null());
    assert_eq!(state["revision"], 0);
    app.feed.dismiss();
    let state = app.feed_state();
    assert!(state["selectionError"].is_null());
    assert!(state["status"].is_string());
    app.close(&mut rt);
    Ok(())
}

#[test]
fn save_busy_projection_preserves_source_and_permission() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(dir.path());
    let mut rt = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut rt, default_sources(), spaces)?;
    let before = app.feed_state();
    let ids = app
        .articles
        .iter()
        .map(|article| article.id.clone())
        .collect::<Vec<_>>();
    assert_eq!(before["saveBusy"], false);
    // Projection-only fixture: this is not a queued save or a native picker run.
    app.active_task = Some((
        crate::TaskId::new("reader-busy-projection"),
        String::new(),
    ));
    let busy = app.feed_state();
    assert_eq!(busy["saveBusy"], true);
    assert_eq!(busy["pending"], false);
    assert_eq!(busy["canOpen"], before["canOpen"]);
    assert!(!app.accepts_feed_intent(&Intent::Open));
    app.active_task = None;
    assert_eq!(app.feed_state(), before);
    app.feed.dismiss();
    let cancelled = app.feed_state();
    for key in ["source", "revision", "canOpen", "saveBusy"] {
        assert_eq!(cancelled[key], before[key]);
    }
    assert_eq!(
        app.articles
            .iter()
            .map(|article| article.id.clone())
            .collect::<Vec<_>>(),
        ids
    );
    app.close(&mut rt);
    Ok(())
}

#[test]
#[cfg(target_os = "linux")]
fn native_feed_selection_does_not_require_provider_management_ui() -> Result<(), String> {
    // Linux discovers picker routes from process-wide settings. Use a fresh process
    // for each configuration so parallel tests keep their own desktop environment.
    const ROUTE: &str = "CAVETTO_TEST_READER_PICKER_ROUTE";
    let Ok(route) = std::env::var(ROUTE) else {
        let exe = std::env::current_exe().map_err(|error| error.to_string())?;
        const TEST: &str = "feed::tests::native_feed_selection_does_not_require_provider_management_ui";
        for route in ["desktop", "headless"] {
            let mut child = std::process::Command::new(&exe);
            child
                .args(["--exact", TEST, "--nocapture"])
                .env(ROUTE, route)
                .env_remove("DISPLAY")
                .env_remove("WAYLAND_DISPLAY")
                .env_remove("DBUS_SESSION_BUS_ADDRESS");
            if route == "desktop" {
                // Only query route availability. No dialog is opened.
                child
                    .env("DISPLAY", ":99")
                    .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null");
            }
            let output = child.output().map_err(|error| error.to_string())?;
            assert!(
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
                "{route}: {output:?}"
            );
        }
        return Ok(());
    };
    assert!(matches!(route.as_str(), "desktop" | "headless"));
    let dir = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(dir.path());
    let mut rt = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut rt, default_sources(), spaces)?;
    app.open_app(READER)?;
    app.set_desktop_context(&mut rt, DesktopContext {
        platform: "android".into(),
        provider_access_available: false,
        file_picker_available: true,
        ..Default::default()
    })?;
    let support = app
        .core
        .library_support(&app.apps[&READER].subject)
        .map_err(|error| format!("{error:?}"))?;
    if route == "headless" {
        assert!(!support.select_file);
        assert_eq!(app.feed_state()["canOpen"], false);
        assert!(!app.accepts_feed_intent(&Intent::Open));
        return Ok(());
    }
    assert!(support.select_file);
    assert_eq!(app.feed_state()["canOpen"], true);
    assert!(app.accepts_feed_intent(&Intent::Open));
    assert!(!app.can_upgrade_reader());
    app.set_desktop_context(&mut rt, DesktopContext {
        platform: "android".into(),
        provider_access_available: false,
        file_picker_available: false,
        ..Default::default()
    })?;
    assert_eq!(app.feed_state()["canOpen"], false);
    assert!(!app.accepts_feed_intent(&Intent::Open));
    Ok(())
}

fn android_embedded_sources(explicit: bool) -> Result<Sources, String> {
    let manifest = APPS.map(|role| {
        serde_json::json!({
            "artifact_id": format!("{role}:debug"),
            "artifact_digest": sha256_hex(b"void 0"),
            "build_profile": "debug",
        })
        .to_string()
    });
    let packages = std::array::from_fn(|i| (manifest[i].as_bytes(), b"void 0".as_slice()));
    let welcome = include_bytes!("../../../../apps/foundation/welcome.xml");
    let mut sources = if explicit {
        Sources::from_embedded(packages, welcome)?
    } else {
        Sources::from_android_default_feed(packages)?
    };
    // Keep the embedded source classification, with the existing test VM fixtures.
    sources.bundles = default_sources().bundles;
    Ok(sources)
}

#[test]
fn android_embedded_welcome_restores_local_feed_and_keeps_it_on_selection_failure() -> Result<(), String> {
    let temp = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(temp.path());
    let mut rt = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut rt, android_embedded_sources(false)?, spaces.clone())?;
    app.open_app(READER)?;
    assert_eq!(app.feed.source, Source::Welcome);
    app.replace_feed(ONE)?;
    let article = app.articles[0].id.clone();
    let private = app.core.data_dir(&app.apps[&READER].subject)?;
    Position { id: article.clone(), page: 0 }
        .save(&private, false)
        .unwrap();
    let progress = fs::read(private.join("reader-progress.json")).unwrap();

    app.feed.request = Some(Selection::Reader(Box::new(|_| {
        Ok(Some(LibraryResult::Cancelled))
    })));
    assert!(app.poll_feed(&mut rt)?);
    assert!(app.replace_feed(b"<feed/>").is_err());
    assert_eq!(app.articles[0].id, article);
    assert_eq!(fs::read(private.join(FILE)).unwrap(), ONE);
    assert_eq!(fs::read(private.join("reader-progress.json")).unwrap(), progress);
    app.close(&mut rt);

    let mut explicit = Workspace::start_with_spaces(&mut rt, android_embedded_sources(true)?, spaces.clone())?;
    assert_eq!(explicit.feed.source, Source::Session);
    assert!(!explicit.can_open_feed());
    assert!(explicit.replace_feed(TWO).is_err());
    explicit.close(&mut rt);

    let reopened = Workspace::start_with_spaces(&mut rt, android_embedded_sources(false)?, spaces)?;
    assert_eq!(reopened.feed.source, Source::Local);
    assert_eq!(reopened.articles[0].id, article);
    assert_eq!(Position::load(&private, &reopened.articles, false).unwrap().id, article);
    assert_eq!(fs::read(private.join(FILE)).unwrap(), ONE);
    reopened.close(&mut rt);
    Ok(())
}


#[cfg(target_os = "linux")]
#[test]
fn native_reader_rejects_online_actions_without_touching_the_local_profile() -> Result<(), String> {
    let profile = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(profile.path());
    let mut runtime = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut runtime, default_sources(), spaces.clone())?;
    app.open_app(READER)?;
    app.replace_feed(ONE)?;
    let private = app.core.data_dir(&app.apps[&READER].subject)?;
    let local = private.join(FILE);
    let progress = private.join("reader-progress.json");
    Position { id: app.articles[0].id.clone(), page: 0 }.save(&private, false)
        .map_err(|error| error.to_string())?;
    let old_progress = fs::read(&progress).map_err(|error| error.to_string())?;
    app.publish(&mut runtime)?;
    let before = app.feed_state();
    assert!(before["onlineSubscriptions"].is_null());
    // The fixture can emit wire actions from a stale or mismatched UI
    // even though the current Reader shows no online controls.
    for action in [
        json!({"action":"review_subscription","sourceId":"source"}),
        json!({"action":"confirm_subscription","sourceId":"source","reviewId":"review"}),
        json!({"action":"refresh_subscription","sourceId":"source"}),
        json!({"action":"cancel_subscription_refresh","sourceId":"source","requestId":"request"}),
        json!({"action":"revoke_subscription","sourceId":"source"}),
    ] {
        let event = gesture(&app, "reader-open-feed", action);
        assert_eq!(
            app.dispatch(&mut runtime, &[event]).unwrap_err(),
            ONLINE_UNAVAILABLE
        );
        assert!(app.take_desktop_request().is_none());
        assert_eq!(app.feed_state(), before);
        assert_eq!(fs::read(&local).map_err(|error| error.to_string())?, ONE);
        assert_eq!(fs::read(&progress).map_err(|error| error.to_string())?, old_progress);
    }
    app.close(&mut runtime);

    let mut sources = default_sources();
    sources.default_feed = false;
    let mut app = Workspace::start_with_spaces(&mut runtime, sources, spaces)?;
    app.open_app(READER)?;
    app.publish(&mut runtime)?;
    assert!(app.feed.session_only());
    let event = gesture(&app, "reader-open-feed", json!({
        "action":"refresh_subscription","sourceId":"source"
    }));
    assert_eq!(app.dispatch(&mut runtime, &[event]).unwrap_err(), DENIED);
    assert!(app.take_desktop_request().is_none());
    assert!(app.feed_state()["onlineSubscriptions"].is_null());
    assert_eq!(fs::read(&local).map_err(|error| error.to_string())?, ONE);
    assert_eq!(fs::read(&progress).map_err(|error| error.to_string())?, old_progress);
    app.close(&mut runtime);
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn native_workspace_keeps_legacy_mounted_registration_unavailable() -> Result<(), String> {
    let profile = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(profile.path());
    let mut runtime = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut runtime, default_sources(), spaces)?;
    app.open_app(READER)?;
    let target = app.apps[&READER].target;
    let before = app.feed_state();
    assert_eq!(
        app.replace_mounted_http_resource_registrations(
            &runtime,
            target,
            &[("candidate", "https://example.invalid/registered")],
        )
        .unwrap_err(),
        "resource registration requires an active opted-in installation"
    );
    assert!(app.mounted_http_resource(&runtime, target, "invalid-id").is_err());
    assert_eq!(app.feed_state(), before);
    app.close(&mut runtime);
    assert!(runtime.subject(target).is_err());
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn native_workspace_resolves_a_registration_only_for_its_enabled_mount() -> Result<(), String> {
    use cavetto_core::package::ResourceReview;

    const EXACT: &str = "https://example.invalid/candidate?revision=1";
    let profile = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(profile.path());
    {
        let mut core = Core::open_spaces(spaces.clone())?;
        let mut manifest = crate::bundled_manifest(APPS[READER])?;
        manifest.version += 1;
        manifest.resource_review = Some(ResourceReview::V1);
        let bytes = manifest.pack(b"isolated Workspace opt-in")?;
        core.import_package(&bytes, &sha256_hex(&bytes))?;
    }

    let mut runtime = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut runtime, default_sources(), spaces)?;
    let target = app.apps[&READER].target;
    let other_target = app.apps[&BOARD].target;
    let before = app.feed_state();
    let registration = app.replace_mounted_http_resource_registrations(
        &runtime,
        target,
        &[("candidate", EXACT)],
    )?;
    let source_id = registration[0].id().to_string();
    assert_eq!(app.mounted_http_resource(&runtime, target, &source_id)?.exact_url(), EXACT);
    assert!(app.mounted_http_resource(&runtime, other_target, &source_id).is_err());

    app.replace_mounted_http_resource_registrations(&runtime, target, &[])?;
    assert!(app.mounted_http_resource(&runtime, target, &source_id).is_err());
    assert_eq!(app.feed_state(), before);
    app.close(&mut runtime);
    Ok(())
}

#[path = "subscription_lifecycle.rs"]
mod subscription_lifecycle;

#[cfg(target_os = "linux")]
#[test]
fn native_reader_routes_only_registered_review_gestures() -> Result<(), String> {
    use cavetto_core::package::ResourceReview;

    const EXACT: &str = "https://review.example.invalid/a?cursor=1";
    const OTHER: &str = "https://elsewhere.example.invalid/b";
    let profile = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(profile.path());
    {
        let mut core = Core::open_spaces(spaces.clone())?;
        let mut manifest = crate::bundled_manifest(APPS[READER])?;
        manifest.version += 1;
        manifest.resource_review = Some(ResourceReview::V1);
        let bytes = manifest.pack(b"isolated Reader review dispatch")?;
        core.import_package(&bytes, &sha256_hex(&bytes))?;
    }

    let script = r#"
        cavettoEmit(JSON.stringify([
            ["create", 1, "fragment", "", ""],
            ["create", 2, "element", "button", ""],
            ["attr", 2, "id", "test-review"],
            ["event", 2, "click", true],
            ["insert", 1, 2, null],
            ["create", 3, "element", "button", ""],
            ["attr", 3, "id", "unrelated"],
            ["event", 3, "click", true],
            ["insert", 1, 3, null]
        ]));
        let request = null;
        globalThis.__cavettoDispatchEvent = ([event]) => { request = event.value; };
        globalThis.__cavettoReceive = message => {
            if (message.type === "test-review-id") {
                cavettoEmit(JSON.stringify([["attr", 2, "id", message.id]]));
            }
            if (message.type !== "drain") return "null";
            const result = request;
            request = null;
            return JSON.stringify(result);
        };
    "#;
    let mut sources = default_sources();
    let manifest = json!({
        "artifact_id": format!("{}:release", APPS[READER]),
        "artifact_digest": sha256_hex(script.as_bytes())
    });
    sources.bundles[READER] =
        crate::Bundle::from_trusted_manifest(&manifest.to_string(), script.into())?;
    let mut runtime = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut runtime, sources, spaces)?;
    app.open_app(READER)?;
    let target = app.apps[&READER].target;
    let owner = app.apps[&READER].subject.clone();
    let registrations = app.replace_mounted_http_resource_registrations(
        &runtime,
        target,
        &[("a", EXACT), ("b", OTHER)],
    )?;
    let source_id = registrations[0].id().to_string();
    let button = format!("reader-online-{source_id}-review");
    runtime.message(target, &json!({"type": "test-review-id", "id": button}))?;
    app.publish(&mut runtime)?;
    let action = json!({"action": "review_subscription", "sourceId": source_id});
    let event = gesture(&app, &button, action.clone());
    assert_eq!(
        app.dispatch(&mut runtime, &[event]).unwrap_err(),
        ONLINE_UNAVAILABLE
    );
    assert!(app.take_desktop_request().is_none());

    app.core.gateway(&owner)?.grant(
        owner.generation(),
        "network.http",
        serde_json::from_value(
            json!({"kind": "host_locked", "hosts": ["review.example.invalid"]}),
        )
        .unwrap(),
    )?;
    let event = gesture(&app, "unrelated", action.clone());
    assert_eq!(app.dispatch(&mut runtime, &[event]).unwrap_err(), DENIED);
    assert!(app.take_desktop_request().is_none());
    let event = gesture(
        &app,
        &button,
        json!({"action": "review_subscription", "sourceId": registrations[1].id().to_string()}),
    );
    assert_eq!(
        app.dispatch(&mut runtime, &[event]).unwrap_err(),
        ONLINE_UNAVAILABLE
    );
    assert!(app.take_desktop_request().is_none());
    let event = gesture(
        &app,
        &button,
        json!({"action": "confirm_subscription", "sourceId": source_id, "reviewId": source_id}),
    );
    assert_eq!(
        app.dispatch(&mut runtime, &[event]).unwrap_err(),
        ONLINE_UNAVAILABLE
    );
    assert!(app.take_desktop_request().is_none());

    let event = gesture(&app, &button, action);
    app.dispatch(&mut runtime, &[event])?;
    let Some(DesktopRequest::Reader(request)) = app.take_desktop_request() else {
        panic!("registered review must reach the native dispatcher");
    };
    assert_eq!(
        app.apply_feed_request(&mut runtime, request.clone()).unwrap_err(),
        DENIED
    );
    let expected_recipient = runtime.subject(target)?;
    let handed_off = app.with_feed_resource_review(
        &runtime,
        &request,
        |mount, core, registered_owner, recipient, resource| {
            assert_eq!(mount, target);
            assert_eq!(registered_owner, &owner);
            assert_eq!(recipient, expected_recipient);
            assert_ne!(registered_owner, recipient);
            assert_eq!(resource.exact_url(), EXACT);
            assert_eq!(resource.id(), registrations[0].id());
            let review = core
                .review_http_read(registered_owner, resource.exact_url())
                .map_err(|err| err.to_string())?;
            assert_eq!(review.resource(), EXACT);
            Ok(resource.id())
        },
    )?;
    assert_eq!(handed_off, Some(registrations[0].id()));
    assert_eq!(
        app.core
            .gateway(&owner)?
            .permissions()
            .generation_handle_count(owner.generation()),
        0
    );

    app.replace_mounted_http_resource_registrations(
        &runtime,
        target,
        &[("a", "https://review.example.invalid/a?cursor=2"), ("b", OTHER)],
    )?;
    assert!(app
        .with_feed_resource_review::<()>(&runtime, &request, |_, _, _, _, _| {
            panic!("replaced registration must not reach the receiver")
        })
        .is_err());
    runtime.close(target)?;
    assert!(app
        .with_mounted_http_resource_context::<()>(&runtime, target, |_, _, _| {
            panic!("closed target must not receive a native follow-up")
        })
        .is_err());
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn replacement_reader_starts_without_an_open_picker_or_a_pending_title() {
    let mut current = Feed::new(false);
    current.pending_title = Some("Unfinished selection".into());
    current.request = Some(Selection::Reader(Box::new(|_| Ok(None))));
    current.opening_opml = true;
    let next = current.for_next_generation();
    assert!(!next.busy());
    assert!(next.pending_title.is_none());
    assert!(!next.opening_opml);
    assert!(!next.session_only());
    assert!(current.busy());
    assert_eq!(current.pending_title.as_deref(), Some("Unfinished selection"));
}

#[test]
fn opml_intent_diagnostics_omit_the_selection_and_export_name() {
    let confirm = Intent::ConfirmOpml {
        token: "selection".into(),
        catalog: json!({"title": "Private reading list"}),
    };
    let export = Intent::ExportOpml {
        name: "directory.opml".into(),
    };
    assert_eq!(format!("{confirm:?}"), "ConfirmOpml");
    assert_eq!(format!("{export:?}"), "ExportOpml");
    #[cfg(target_os = "linux")]
    {
        let remove = Intent::RemoveOpml { token: "selection".into(), index: 31 };
        assert_eq!(format!("{remove:?}"), "RemoveOpml");
    }
}
