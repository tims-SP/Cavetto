//! Spec: docs/product/features/FTR-ECO-003-article-save.md
use super::*;
use crate::{
    permissions::{dashboard_sources, gesture, provider_with_buttons},
    provider_access::Link,
    DesktopContext, DesktopRequest, Position, Sources, APPS, BOARD,
};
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
    app.change_board(vec![old_id.clone()])?;
    assert!(app.replace_feed(b"<feed/>").is_err());
    assert_eq!(app.feed_state()["revision"], 1);
    assert_eq!(app.articles[0].id, old_id);
    assert_eq!(fs::read(private.join(FILE)).unwrap(), ONE);
    app.replace_feed(ONE)?;
    assert_eq!(
        app.core.exchange().read(&board, &lease)?,
        b"Alpha\n\nOriginal\n"
    );
    fs::write(private.join(FILE), b"externally changed").unwrap();
    assert_eq!(app.replace_feed(TWO), Err(CHANGED.into()));
    assert_eq!(app.feed_state()["revision"], 2);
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
