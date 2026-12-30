//! Native desktop review gestures. The opt-in Xvfb test uses a reserved
//! .invalid domain to exercise failure without contacting a feed server.
use super::*;
use crate::{sm_host::desktop::resource_confirmation::tests::TestDirectory, BundleSource};
use cavetto_core::storage::StorageSpaces;
use cavetto_scene_mutation::contract::{extract_public_id, HostEvent};
use serde_json::json;
use std::{
    fs,
    process::Command,
    thread,
    time::{Duration, Instant},
};

const URL: &str = "https://reader.invalid/news?view=1";

fn click(
    desktop: &mut Desktop,
    app: &mut Workspace,
    rt: &mut Runtime,
    id: &str,
    native: bool,
) -> Result<(), String> {
    let scene = app.scene();
    let node = scene
        .find_by_public_id(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    let mut event: HostEvent = serde_json::from_value(json!({
        "event_id": 1, "event_type": "click", "target_node_id": node, "window_id": "test",
        "scene_revision": scene.revision(), "phase": "target",
        "pointer_capture": false, "sequence": 1, "timestamp_monotonic_ns": 0
    }))
    .unwrap();
    event.public_id = Some(id.into());
    desktop.dispatch(app, rt, &[event], native)
}

fn button(app: &Workspace, suffix: &str) -> String {
    app.scene()
        .nodes()
        .values()
        .filter_map(|n| extract_public_id(&n.attrs))
        .find(|id| id.starts_with("reader-online-") && id.ends_with(suffix))
        .unwrap_or_else(|| panic!("missing {suffix}"))
}

fn pending_site_decision(desktop: &Desktop) -> Option<bool> {
    match desktop.pending.as_ref()?.dialog.as_ref()? {
        (Decision::Site(_, allow), _) => Some(*allow),
        (Decision::Read, _) => None,
    }
}

fn answer(
    desktop: &mut Desktop,
    app: &mut Workspace,
    rt: &mut Runtime,
    approve: bool,
) -> Result<(), String> {
    let pending = desktop.pending.as_ref().expect("native approval");
    if approve && matches!(pending.dialog, Some((Decision::Read, _))) {
        assert_eq!(desktop.pending_resource_review().unwrap().2, URL);
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    let geometry = loop {
        let out = Command::new("xdotool")
            .args([
                "search",
                "--onlyvisible",
                "--name",
                "^Cavetto - Resource access$",
                "getwindowgeometry",
                "--shell",
            ])
            .output()
            .unwrap();
        if out.status.success() && !out.stdout.is_empty() {
            break String::from_utf8(out.stdout).unwrap();
        }
        assert!(Instant::now() < deadline, "no X11 prompt");
        thread::sleep(Duration::from_millis(20));
    };
    let field = |key| {
        geometry
            .lines()
            .find_map(|line| line.strip_prefix(key))
            .unwrap()
    };
    let height = field("HEIGHT=").parse::<u32>().unwrap();
    assert!(Command::new("xdotool")
        .args([
            "mousemove",
            "--window",
            field("WINDOW="),
            if approve { "90" } else { "28" },
            &(height - 16).to_string(),
            "click",
            "1"
        ])
        .status()
        .unwrap()
        .success());
    while desktop
        .pending
        .as_ref()
        .is_some_and(|pending| pending.dialog.is_some())
    {
        assert!(Instant::now() < deadline, "prompt not consumed");
        desktop.tick(app, rt)?;
        thread::sleep(Duration::from_millis(15));
    }
    assert!(desktop.pending_resource_review().is_none());
    Ok(())
}

#[test]
fn revisiting_apps_between_ticks_retires_earlier_reviews_and_scans() -> Result<(), String> {
    use crate::sm_host::desktop::Selection;
    let dir = TestDirectory(std::env::temp_dir().join(format!("visit-{}", Uuid::new_v4())));
    fs::create_dir(&dir.0).unwrap();
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/evidence/rune-linux-2026-12-20/ecosystem-signed/downloads");
    let installed = cavetto_core::Core::open_apps(&dir.0)
        .unwrap()
        .import_app(
            &fs::read(fixture.join("Journal 1.cavetto")).unwrap(),
            &fs::read(fixture.join("publisher.pub")).unwrap(),
        )
        .unwrap();
    let spaces = StorageSpaces::unified(&dir.0);
    let mut rt = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = Workspace::start_with_spaces(&mut rt, crate::bundled::sources(None)?, spaces)?;
    let mut desktop = Desktop::new(Some(&BundleSource::Bundled { feed: None }), &dir.0);
    desktop.project(&mut app, &mut rt)?;
    click(&mut desktop, &mut app, &mut rt, "nav-apps", true)?;
    assert!(app.apps_visible());
    desktop.selection = Some(Selection::new(&installed, "storage.app".into()));
    assert!(desktop.scan_schedule.start_if_due(Instant::now()));
    desktop.scanning = Some(thread::spawn(|| Ok((Default::default(), Vec::new()))));
    click(&mut desktop, &mut app, &mut rt, "nav-home", true)?;
    assert!(!app.apps_visible());
    assert!(desktop.selection.is_none());
    click(&mut desktop, &mut app, &mut rt, "nav-apps", true)?;
    assert!(app.apps_visible());
    assert!(!desktop.scan_schedule.can_publish(true));
    assert!(desktop.scan_schedule.start_if_due(Instant::now()));
    desktop.scanning.take().unwrap().join().unwrap().unwrap();

    // Dispatch can change the destination before it reports an error.
    // Drive the completion boundary with the departed visit still pending.
    click(&mut desktop, &mut app, &mut rt, "nav-home", true)?;
    assert!(desktop.scan_schedule.start_if_due(Instant::now()));
    desktop.selection = Some(Selection::new(&installed, "storage.app".into()));
    let error = Err("frame unavailable".to_owned());
    assert_eq!(desktop.finish_dispatch(&mut app, &mut rt, error.clone(), true), error);
    assert!(desktop.selection.is_none());
    assert!(!desktop.scan_schedule.can_publish(true));

    desktop.pending_exit_notice = true;
    let hidden = app.scene().revision();
    desktop.tick(&mut app, &mut rt)?;
    assert!(desktop.pending_exit_notice);
    assert_eq!(app.scene().revision(), hidden);
    click(&mut desktop, &mut app, &mut rt, "nav-apps", true)?;
    // Hold the scan so the only publication is the deferred failure.
    assert!(desktop.scan_schedule.start_if_due(Instant::now()));
    let visible = app.scene().revision();
    desktop.tick(&mut app, &mut rt)?;
    assert!(!desktop.pending_exit_notice);
    let notified = app.scene().revision();
    assert_ne!(notified, visible);
    desktop.tick(&mut app, &mut rt)?;
    assert_eq!(app.scene().revision(), notified);
    app.close(&mut rt);
    Ok(())
}

#[test]
#[ignore = "requires isolated Xvfb, xmessage and xdotool"]
fn bundled_desktop_requires_separate_site_and_read_gestures() -> Result<(), String> {
    assert_eq!(
        std::env::var("CAVETTO_TEST_ISOLATED_XVFB").as_deref(),
        Ok("1")
    );
    let dir = TestDirectory(std::env::temp_dir().join(format!("review-{}", Uuid::new_v4())));
    fs::create_dir(&dir.0).unwrap();
    let spaces = StorageSpaces::unified(&dir.0);
    let mut rt = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app =
        Workspace::start_with_spaces(&mut rt, crate::bundled::sources(None)?, spaces.clone())?;
    let owner = app.core().subject("feed-reader")?;
    let data = app.core().data_dir(&owner)?;
    fs::write(
        data.join("reader-subscriptions.json"),
        json!({
            "version":1, "entries":[{"title":"Site test","folder":"","url":URL}]
        })
        .to_string(),
    )
    .unwrap();
    app.close(&mut rt);

    let mut app = Workspace::start_with_spaces(&mut rt, crate::bundled::sources(None)?, spaces)?;
    let mut desktop = Desktop::new(Some(&BundleSource::Bundled { feed: None }), &dir.0);
    desktop.project(&mut app, &mut rt)?;
    for id in [
        "nav-reader",
        "reader-source-menu",
        "reader-subscriptions-upgrade",
        "reader-subscriptions-confirm",
    ] {
        click(&mut desktop, &mut app, &mut rt, id, true)?;
    }
    let owner = app.core().subject("feed-reader")?;
    assert_eq!(owner.version(), 3);
    let site = button(&app, "-site");
    assert!(click(&mut desktop, &mut app, &mut rt, &site, false).is_err());
    assert!(desktop.pending.is_none());
    click(&mut desktop, &mut app, &mut rt, &site, true)?;
    answer(&mut desktop, &mut app, &mut rt, false)?;
    assert!(app.core().review_http_read(&owner, URL).is_err());
    click(&mut desktop, &mut app, &mut rt, &site, true)?;
    assert_eq!(pending_site_decision(&desktop), Some(true));
    answer(&mut desktop, &mut app, &mut rt, true)?;
    assert!(app.core().review_http_read(&owner, URL).is_ok());
    assert!(desktop.resource_reads.active.is_none());
    let read = button(&app, "-review");
    click(&mut desktop, &mut app, &mut rt, &read, true)?;
    assert_eq!(desktop.pending_resource_review().unwrap().2, URL);
    answer(&mut desktop, &mut app, &mut rt, false)?;
    assert!(desktop.resource_reads.active.is_none());
    let status = |app: &Workspace| {
        let node = app
            .scene()
            .find_by_public_id(&button(app, "-refresh-state"))
            .unwrap();
        app.scene().text_content(node)
    };
    for cancel in [true, false] {
        click(&mut desktop, &mut app, &mut rt, &read, true)?;
        answer(&mut desktop, &mut app, &mut rt, true)?;
        assert_eq!(status(&app), "Refreshing…");
        assert!(desktop.resource_reads.active.is_some());
        if cancel {
            // Let an immediate DNS failure race the click. The worker may
            // have exited, but the desktop hasn't polled or delivered it.
            thread::sleep(Duration::from_millis(250));
            let stop = button(&app, "-cancel");
            click(&mut desktop, &mut app, &mut rt, &stop, true)?;
            assert_eq!(status(&app), "Refresh cancelled");
        } else {
            let deadline = Instant::now() + Duration::from_secs(30);
            while desktop.pending.is_some() {
                assert!(Instant::now() < deadline);
                desktop.tick(&mut app, &mut rt)?;
                thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(status(&app), "Refresh failed");
        }
        desktop.tick(&mut app, &mut rt)?;
        assert!(desktop.pending.is_none() && desktop.resource_reads.active.is_none());
        assert_eq!(
            status(&app),
            if cancel {
                "Refresh cancelled"
            } else {
                "Refresh failed"
            }
        );
        assert!(app.scene().find_by_public_id(&read).is_some());
    }
    click(&mut desktop, &mut app, &mut rt, &read, true)?;
    click(&mut desktop, &mut app, &mut rt, "nav-board", true)?;
    desktop.tick(&mut app, &mut rt)?;
    assert!(desktop.pending.is_none() && desktop.pending_resource_review().is_none());
    click(&mut desktop, &mut app, &mut rt, "nav-reader", true)?;
    if app.scene().find_by_public_id(&site).is_none() {
        click(&mut desktop, &mut app, &mut rt, "reader-source-menu", true)?;
    }
    // The same button now asks to remove site access. Declining keeps it.
    assert!(app.core().review_http_read(&owner, URL).is_ok());
    click(&mut desktop, &mut app, &mut rt, &site, true)?;
    assert_eq!(pending_site_decision(&desktop), Some(false));
    answer(&mut desktop, &mut app, &mut rt, false)?;
    assert!(app.core().review_http_read(&owner, URL).is_ok());
    click(&mut desktop, &mut app, &mut rt, &site, true)?;
    assert_eq!(pending_site_decision(&desktop), Some(false));
    answer(&mut desktop, &mut app, &mut rt, true)?;
    assert!(app.core().review_http_read(&owner, URL).is_err());
    assert!(app.scene().find_by_public_id(&read).is_none());
    app.close(&mut rt);
    Ok(())
}
