//! Exercises the real release VM and Gateway with local response fixtures.
//! No HTTP request is dispatched by this test.
use super::*;
use crate::{permissions::gesture, DesktopContext, DesktopRequest, Sources};
use cavetto_core::{execution::HttpResponseData, storage::StorageSpaces};
use std::{path::Path, time::Duration};

fn start(rt: &mut Runtime, spaces: StorageSpaces) -> Result<Workspace, String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut sources = Sources::load(
        &root.join("dist"),
        "release",
        &root.join("apps/foundation/welcome.xml"),
    )?;
    sources.default_feed = true;
    let mut app = Workspace::start_with_spaces(rt, sources, spaces)?;
    app.set_desktop_context(
        rt,
        DesktopContext {
            platform: "linux".into(),
            provider_access_available: true,
            file_picker_available: true,
            ..Default::default()
        },
    )?;
    app.set_resource_review_available(rt, true)?;
    app.open_app(READER)?;
    app.publish(rt)?;
    click(&mut app, rt, "reader-source-menu")?;
    Ok(app)
}

fn click(app: &mut Workspace, rt: &mut Runtime, id: &str) -> Result<(), String> {
    assert!(
        app.scene().find_by_public_id(id).is_some(),
        "missing control {id}"
    );
    let mut event = gesture(app, id, Value::Null);
    event.public_id = Some(id.into());
    event.value = None;
    app.dispatch(rt, &[event])
}

fn text(app: &Workspace, id: &str) -> Option<String> {
    app.scene()
        .find_by_public_id(id)
        .map(|node| app.scene().text_content(node))
}

fn fixture(body: &str) -> HttpResponseData {
    HttpResponseData {
        status: 200,
        final_url_redacted: String::new(),
        body: body.into(),
        bytes_read: body.len(),
        truncated: false,
    }
}

#[test]
#[ignore = "requires node tools/build.mjs --foundation --profile=release"]
fn release_resource_delivery_keeps_verified_pages_and_reopens_without_a_network_grant(
) -> Result<(), String> {
    use crate::ResourceEvent::*;
    let dir = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(dir.path());
    let mut rt = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let mut app = start(&mut rt, spaces.clone())?;
    let article = app.articles[0].id.clone();
    let private = app.core.data_dir(&app.apps[&READER].subject)?;
    let url = "https://example.org/source?view=1";
    app.feed.opml.preview(br#"<opml><body><outline text="News" xmlUrl="https://example.org/source?view=1"/></body></opml>"#)?;
    let preview = app.feed_state()["opml"]["preview"].clone();
    app.feed.opml.confirm(
        &private,
        preview["token"].as_str().unwrap(),
        json!({"version":1,"entries":preview["entries"]}),
    )?;
    app.refresh_reader_appearance(&mut rt)?;
    app.publish(&mut rt)?;
    for button in [
        "reader-subscriptions-upgrade",
        "reader-subscriptions-confirm",
    ] {
        click(&mut app, &mut rt, button)?;
        let Some(DesktopRequest::Reader(req)) = app.take_desktop_request() else {
            panic!("missing {button}")
        };
        app.apply_feed_request(&mut rt, req)?;
    }
    let id = app.feed_state()["resourceReview"]["sources"][0]["sourceId"]
        .as_str()
        .unwrap()
        .to_owned();
    let owner = app.apps[&READER].subject.clone();
    let target = app.apps[&READER].target;
    let prefix = format!("reader-online-{id}");
    assert!(text(&app, &format!("{prefix}-site")).is_some());
    assert!(text(&app, &format!("{prefix}-review")).is_none());
    click(&mut app, &mut rt, &format!("{prefix}-site"))?;
    let Some(DesktopRequest::Reader(req)) = app.take_desktop_request() else {
        panic!("site review")
    };
    assert_eq!(req.site_change(), Some(true));
    app.with_feed_resource_review(&rt, &req, |_, core, subject, _, registered| {
        assert_eq!(registered.exact_url(), url);
        assert!(core.review_http_read(subject, url).is_err());
        Ok(())
    })?
    .unwrap();
    let site = |app: &Workspace, allow: bool| {
        let gateway = app.core.gateway(&owner).unwrap();
        let choice = gateway.review_http_site(owner.generation(), url).unwrap();
        gateway
            .apply_http_site(owner.generation(), choice, allow)
            .unwrap();
    };
    app.resource_event(&mut rt, target, &id, Open("decline"))?;
    app.resource_event(&mut rt, target, &id, Close("decline", false))?;
    assert_eq!(
        text(&app, &format!("{prefix}-review-state")).as_deref(),
        Some("Access declined")
    );
    assert!(app.core.review_http_read(&owner, url).is_err());
    app.resource_event(&mut rt, target, &id, Open("site"))?;
    site(&app, true);
    app.resource_event(&mut rt, target, &id, Close("site", true))?;
    let begin = |app: &mut Workspace, rt: &mut Runtime, token: &str| -> Result<(), String> {
        click(app, rt, &format!("{prefix}-review"))?;
        let Some(DesktopRequest::Reader(req)) = app.take_desktop_request() else {
            panic!("read review")
        };
        app.with_feed_resource_review(rt, &req, |_, _, _, _, registered| {
            assert_eq!(registered.exact_url(), url);
            Ok(())
        })?
        .unwrap();
        app.resource_event(rt, target, &id, Open("review"))?;
        app.resource_event(rt, target, &id, Reading("review", token))
    };
    begin(&mut app, &mut rt, "first")?;
    let response = fixture(
        r#"<rss><channel><item><title>North</title><description>Saved page</description></item></channel></rss>"#,
    );
    assert!(app
        .resource_event(&mut rt, target, &id, Finish("other", Some(&response)))
        .is_err());
    app.resource_event(&mut rt, target, &id, Finish("first", Some(&response)))?;
    assert_eq!(
        text(&app, &format!("{prefix}-refresh-state")).as_deref(),
        Some("Refresh complete")
    );
    assert!(app
        .resource_event(&mut rt, target, &id, Finish("first", Some(&response)))
        .is_err());
    click(&mut app, &mut rt, &format!("{prefix}-read-saved"))?;
    assert_eq!(
        text(&app, "reader-online-article-body").as_deref(),
        Some("Saved page")
    );
    let mut partial = fixture("missing");
    partial.truncated = true;
    let mut failed = response.clone();
    failed.status = 404;
    for (token, bad) in [
        ("partial", partial),
        ("error", failed),
        ("invalid", fixture("broken")),
    ] {
        begin(&mut app, &mut rt, token)?;
        app.resource_event(&mut rt, target, &id, Finish(token, Some(&bad)))?;
        assert_eq!(
            text(&app, &format!("{prefix}-refresh-state")).as_deref(),
            Some("Refresh failed")
        );
        assert_eq!(
            text(&app, "reader-online-article-body").as_deref(),
            Some("Saved page")
        );
    }
    let cache = app.resource_path(url, &app.provider_storage(READER, ())?)?;
    let saved = std::fs::read(&cache).unwrap();
    let atom = fixture(
        r#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><id>a1</id><title type="xhtml"><div xmlns="http://www.w3.org/1999/xhtml">初<b>夏</b>!</div></title><content>Literal �</content></entry></feed>"#,
    );
    begin(&mut app, &mut rt, "blocked")?;
    crate::storage::block_next_replace(&cache);
    app.resource_event(&mut rt, target, &id, Finish("blocked", Some(&response)))?;
    // The fault injector moves the original aside and puts a directory
    // in the way of the last rename. Remove only that test obstruction.
    let backup = cache.with_extension("backup");
    assert_eq!(std::fs::read(&backup).unwrap(), saved);
    std::fs::remove_dir(&cache).unwrap();
    std::fs::rename(backup, &cache).unwrap();
    app.refresh_reader_appearance(&mut rt)?;
    app.publish(&mut rt)?;
    assert_eq!(
        text(&app, &format!("{prefix}-refresh-state")).as_deref(),
        Some("Refresh failed")
    );
    begin(&mut app, &mut rt, "conflict")?;
    let mut concurrent = saved.clone();
    concurrent.push(b' ');
    std::fs::write(&cache, &concurrent).unwrap();
    app.resource_event(&mut rt, target, &id, Finish("conflict", Some(&response)))?;
    assert_eq!(std::fs::read(&cache).unwrap(), concurrent);
    assert_eq!(
        text(&app, &format!("{prefix}-refresh-state")).as_deref(),
        Some("Refresh failed")
    );
    let json_feed = fixture(
        r#"{"version":"https://jsonfeed.org/version/1","items":[{"id":"j","title":"Third","content_text":"Saved page"}]}"#,
    );
    for (token, body, revision) in [("retry", &atom, 2), ("json", &json_feed, 3)] {
        begin(&mut app, &mut rt, token)?;
        app.resource_event(&mut rt, target, &id, Finish(token, Some(body)))?;
        let (title, text_body) = if token == "retry" {
            ("初夏!", "Literal �")
        } else {
            ("Third", "Saved page")
        };
        assert_eq!(
            text(&app, "reader-online-article-title").as_deref(),
            Some(title)
        );
        assert_eq!(
            text(&app, "reader-online-article-body").as_deref(),
            Some(text_body)
        );
        assert_eq!(
            app.feed_state()["resourceRecords"]["entries"][0]["snapshot"]["revision"],
            revision
        );
    }
    begin(&mut app, &mut rt, "aborted")?;
    click(&mut app, &mut rt, &format!("{prefix}-cancel"))?;
    let Some(DesktopRequest::Reader(req)) = app.take_desktop_request() else {
        panic!("cancel")
    };
    assert_eq!(req.cancel_read(), Some("aborted"));
    app.resource_event(&mut rt, target, &id, Cancel("aborted"))?;
    assert!(app
        .resource_event(&mut rt, target, &id, Finish("aborted", Some(&response)))
        .is_err());
    begin(&mut app, &mut rt, "expired")?;
    app.core
        .gateway(&owner)?
        .revoke(owner.generation(), "storage.app")?;
    app.poll(&mut rt)?;
    assert!(text(&app, "reader-online-article-body").is_none());
    assert_eq!(article, app.articles[0].id);
    app.core.gateway(&owner)?.grant(
        owner.generation(),
        "storage.app",
        serde_json::from_value(json!({"kind":"session"})).unwrap(),
    )?;
    app.poll(&mut rt)?;
    assert!(app
        .resource_event(&mut rt, target, &id, Finish("expired", Some(&response)))
        .is_err());
    begin(&mut app, &mut rt, "replaced")?;
    assert!(app.resource_pending(&rt, target, &id, "replaced"));
    let other = "https://example.org/source?view=2";
    let before = std::fs::read(&cache).unwrap();
    let registrations =
        app.replace_mounted_http_resource_registrations(&rt, target, &[(url, other)])?;
    assert_ne!(registrations[0].id().to_string(), id);
    let replacement = registrations[0].id().to_string();
    assert_eq!(registrations[0].exact_url(), other);
    assert_eq!(app.mounted_http_resource(&rt, target, &replacement)?.exact_url(), other);
    assert!(!app.resource_pending(&rt, target, &id, "replaced"));
    assert!(app
        .resource_event(&mut rt, target, &id, Finish("replaced", Some(&response)))
        .is_err());
    assert!(app
        .resource_event(
            &mut rt,
            target,
            &registrations[0].id().to_string(),
            Finish("replaced", Some(&response))
        )
        .is_err());
    assert_eq!(std::fs::read(&cache).unwrap(), before);
    assert!(!app
        .resource_path(other, &app.provider_storage(READER, ())?)?
        .exists());
    app.retire_resource(&mut rt, target, &id, "replaced")?;
    site(&app, false);
    app.close(&mut rt);
    let mut app = start(&mut rt, spaces)?;
    let new_id = app.feed_state()["resourceReview"]["sources"][0]["sourceId"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(new_id, id);
    assert_eq!(
        owner.installation(),
        app.apps[&READER].subject.installation()
    );
    let restored = app.apps[&READER].subject.clone();
    assert!(app.provider_storage(READER, ()).is_err());
    assert!(text(&app, &format!("reader-online-{new_id}-read-saved")).is_none());
    app.core.gateway(&restored)?.grant(
        restored.generation(),
        "storage.app",
        serde_json::from_value(json!({"kind":"session"})).unwrap(),
    )?;
    assert!(app.poll(&mut rt)?);
    assert!(
        app.feed_state()["resourceRecords"]["entries"][0]["snapshot"].is_object(),
        "missing restored snapshot"
    );
    assert_eq!(article, app.articles[0].id);
    assert!(text(&app, &format!("reader-online-{new_id}-review")).is_none());
    click(
        &mut app,
        &mut rt,
        &format!("reader-online-{new_id}-read-saved"),
    )?;
    assert_eq!(
        text(&app, "reader-online-article-body").as_deref(),
        Some("Saved page")
    );
    app.close(&mut rt);
    Ok(())
}
