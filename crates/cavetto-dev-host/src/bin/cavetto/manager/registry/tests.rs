//! Real loopback reads against a controlled HTTP fixture. The distribution
//! CLI tests separately start and stop the actual registry service.
use super::*;
use cavetto_core::Core;
use cavetto_dev_host::desktop::managed::ManagedApp;
use serde_json::json;
use std::{
    fs,
    io::{BufRead, BufReader, ErrorKind, Write},
    net::{TcpListener, TcpStream},
    os::unix::fs::{symlink, DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::PathBuf,
    time::{Duration, Instant},
};

use super::super::{
    tests::{choose, shows, signed, APP},
    Manager, Page,
};

struct Fixture {
    root: PathBuf,
    listener: TcpListener,
}

impl Fixture {
    fn new() -> Result<Self> {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::DirBuilder::new().mode(0o700).create(&root)?;
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let fixture = Self { root, listener };
        fixture.access(&format!("http://{}", fixture.listener.local_addr()?))?;
        Ok(fixture)
    }

    fn access(&self, address: &str) -> Result<()> {
        let invitation = json!({"url":address,"read":format!("cvdesk1_{}","d".repeat(64))});
        let mut file = fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(self.root.join("desktop.access"))?;
        file.write_all(invitation.to_string().as_bytes())?;
        Ok(())
    }

    fn select(&self, browser: &mut Browser) -> Result<()> {
        browser.select(
            InstallationFile::RegistryAccess,
            &self.root.join("desktop.access"),
        )
    }

    fn request(&self, route: &str) -> Result<TcpStream> {
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut socket = loop {
            match self.listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error)
                    if error.kind() == ErrorKind::WouldBlock && Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(5))
                }
                Err(error) => return Err(error.into()),
            }
        };
        socket.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut lines = BufReader::new(&mut socket).lines();
        assert_eq!(lines.next().unwrap()?, format!("GET {route} HTTP/1.1"));
        for line in lines {
            if line?.is_empty() {
                break;
            }
        }
        Ok(socket)
    }

    fn list(&self, browser: &mut Browser, body: &[u8]) -> Result<()> {
        browser.act(Action::Connect)?;
        respond(self.request("/v1/apps")?, "application/json", body)?;
        assert!(matches!(self.finish(browser)?, Update::Listed));
        Ok(())
    }

    fn download(&self, browser: &mut Browser, version: u64, body: &[u8]) -> Result<Box<Draft>> {
        browser.act(Action::Download)?;
        respond(
            self.request(&format!("/v1/apps/{APP}/{version}"))?,
            "application/octet-stream",
            body,
        )?;
        let Update::Review(draft) = self.finish(browser)? else {
            bail!("Expected the review page.")
        };
        Ok(draft)
    }

    fn finish(&self, browser: &mut Browser) -> Result<Update> {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let update = browser.poll(&self.root.join("profile"))?;
            if !matches!(update, Update::Pending) {
                return Ok(update);
            }
            ensure!(Instant::now() < deadline, "Registry test timed out.");
            thread::sleep(Duration::from_millis(5));
        }
    }
}

// Wait until the worker has produced a reply without letting poll consume it.
fn wait_for_unread_reply(browser: &Browser) -> Result<()> {
    let work = browser.work.as_ref().context("No request to await.")?;
    let deadline = Instant::now() + Duration::from_secs(15);
    while !work.finished() {
        ensure!(
            Instant::now() < deadline,
            "Registry request did not finish."
        );
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn respond(mut socket: TcpStream, mime: &str, body: &[u8]) -> Result<()> {
    write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len())?;
    socket.write_all(body)?;
    Ok(())
}

#[test]
fn a_private_invitation_is_required_and_selection_never_contacts_the_service() -> Result<()> {
    let fixture = Fixture::new()?;
    let mut browser = Browser::default();
    fixture.select(&mut browser)?;
    assert_eq!(browser.address(), Some(fixture.listener.local_addr()?));
    let file = fixture.root.join("desktop.access");
    for invalid in [
        "https://127.0.0.1:4100",
        "http://localhost:4100",
        "http://0.0.0.0:4100",
        "http://[::1]:0",
        "http://127.0.0.1:80/path",
        "http://127.0.0.1:4100?password=private",
    ] {
        fixture.access(invalid)?;
        let reason = fixture.select(&mut browser).unwrap_err().to_string();
        assert!(!reason.contains("cvdesk1_") && !reason.contains(invalid));
        assert!(browser.address().is_none());
        assert!(browser.act(Action::Connect).is_err());
    }
    fixture.access("http://[::1]:4100")?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640))?;
    assert!(fixture.select(&mut browser).is_err());
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600))?;
    fixture.select(&mut browser)?;
    let link = fixture.root.join("link");
    symlink(&file, &link)?;
    assert!(browser
        .select(InstallationFile::RegistryAccess, &link)
        .is_err());
    assert!(browser.address().is_none());
    fs::write(file, vec![b' '; 513])?;
    assert!(fixture.select(&mut browser).is_err());
    assert_eq!(
        fixture.listener.accept().unwrap_err().kind(),
        ErrorKind::WouldBlock
    );
    Ok(())
}

#[test]
fn cancelled_and_late_responses_cannot_replace_a_retried_listing() -> Result<()> {
    let fixture = Fixture::new()?;
    let mut browser = Browser::default();
    fixture.select(&mut browser)?;
    // Replacing the file after selection must never retarget the request.
    fixture.access("http://127.0.0.1:1")?;
    browser.act(Action::Connect)?;
    let socket = fixture.request("/v1/apps")?;
    assert!(browser.act(Action::Connect).is_err());
    assert!(browser.act(Action::Choose(0)).is_err());
    browser.act(Action::Cancel)?;
    assert!(!browser.busy());
    browser.act(Action::Connect)?;
    // Depending on TCP close timing, the stale response may be rejected
    // at the socket or already queued. Neither result may reach the UI.
    drop(respond(
        socket,
        "application/json",
        b"stale invalid catalog",
    ));
    respond(
        fixture.request("/v1/apps")?,
        "application/json",
        br#"{"applications":[]}"#,
    )?;
    assert!(matches!(fixture.finish(&mut browser)?, Update::Listed));
    assert_eq!(browser.list().unwrap().len(), 0);
    assert!(!fixture.root.join("profile").exists());
    Ok(())
}

fn wait_for_change(manager: &mut Manager) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !manager.poll()? {
        ensure!(Instant::now() < deadline, "Manager did not receive a reply.");
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

#[test]
fn cancelling_refresh_keeps_the_visible_page_until_a_new_catalog_arrives() -> Result<()> {
    let fixture = Fixture::new()?;
    let root = &fixture.root;
    cavetto_install::foundation::generate_key(&root.join("secret"), &root.join("publisher.pub"))
        .map_err(anyhow::Error::msg)?;
    let mut offers = Vec::new();
    for version in 1..=4 {
        offers.push(signed(root, version)?.0);
    }
    let catalog = serde_json::to_vec(&json!({"applications":offers}))?;
    let mut browser = Browser::default();
    fixture.select(&mut browser)?;
    fixture.list(&mut browser, &catalog)?;
    let mut manager = Manager::new(root.join("profile"), None, None)?;
    manager.page = Page::Registry(Box::new(browser));
    choose(&mut manager, "Next")?;
    assert!(shows(&manager, "Choose v1")?);
    choose(&mut manager, "Refresh catalog")?;
    let late = fixture.request("/v1/apps")?;
    assert!(!shows(&manager, "Choose v1")?);
    choose(&mut manager, "Cancel")?;
    assert!(shows(&manager, "Previous")?);
    assert!(shows(&manager, "Choose v1")?);
    assert!(!shows(&manager, "Choose v4")?);
    choose(&mut manager, "Refresh catalog")?;
    drop(respond(late, "application/json", br#"{"applications":[]}"#));
    respond(fixture.request("/v1/apps")?, "application/json", &catalog)?;
    wait_for_change(&mut manager)?;
    assert!(shows(&manager, "Next")?);
    assert!(shows(&manager, "Choose v4")?);
    assert!(!shows(&manager, "Choose v1")?);

    // An explicit denial must retire the previous rows.
    choose(&mut manager, "Refresh catalog")?;
    fixture.request("/v1/apps")?.write_all(
        b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    )?;
    let denial = wait_for_change(&mut manager).unwrap_err();
    manager.fault(&denial);
    assert!(shows(&manager, "HTTP 401")?);
    assert!(!shows(&manager, "Refresh catalog")?);
    assert!(shows(&manager, "Choose access file")?);
    assert!(!shows(&manager, "Choose v4")?);
    Ok(())
}

#[test]
fn cancelling_an_unread_listing_preserves_the_page_until_a_shorter_retry() -> Result<()> {
    let fixture = Fixture::new()?;
    let root = &fixture.root;
    cavetto_install::foundation::generate_key(&root.join("secret"), &root.join("publisher.pub"))
        .map_err(anyhow::Error::msg)?;
    let mut offers = Vec::new();
    for version in 1..=4 {
        offers.push(signed(root, version)?.0);
    }
    let mut browser = Browser::default();
    fixture.select(&mut browser)?;
    let catalog = serde_json::to_vec(&json!({"applications":offers}))?;
    fixture.list(&mut browser, &catalog)?;
    browser.act(Action::Next)?;
    let (last, item) = browser.page().next().unwrap();
    assert_eq!(item.version, 1);

    // Finish a valid response before cancellation, independently of socket timing.
    browser.act(Action::Connect)?;
    respond(
        fixture.request("/v1/apps")?,
        "application/json",
        br#"{"applications":[]}"#,
    )?;
    wait_for_unread_reply(&browser)?;
    browser.act(Action::Cancel)?;
    assert!(matches!(
        browser.poll(&root.join("profile"))?,
        Update::Pending
    ));
    assert_eq!(browser.count(), 4);
    assert_eq!(browser.page().next().unwrap().1.version, 1);

    let short = serde_json::to_vec(&json!({"applications":[offers[1]]}))?;
    fixture.list(&mut browser, &short)?;
    assert_eq!(browser.count(), 1);
    assert!(browser.act(Action::Previous).is_err());
    assert!(browser.act(Action::Next).is_err());
    assert!(browser.act(Action::Choose(last)).is_err());
    assert!(browser.choice().is_none());
    browser.act(Action::Choose(0))?;
    assert_eq!(browser.choice().unwrap().version, 2);
    assert!(!browser.has_key());
    assert!(!root.join("profile").exists());
    Ok(())
}

#[test]
fn switching_sources_discards_a_completed_download_before_review() -> Result<()> {
    let first = Fixture::new()?;
    let second = Fixture::new()?;
    for source in [&first, &second] {
        cavetto_install::foundation::generate_key(
            &source.root.join("secret"),
            &source.root.join("publisher.pub"),
        )
        .map_err(anyhow::Error::msg)?;
    }
    // Same ID, name and version, independently signed on two listeners.
    let (old, bytes) = signed(&first.root, 1)?;
    let (new, replacement) = signed(&second.root, 1)?;
    assert_ne!(old.publisher, new.publisher);
    let mut browser = Browser::default();
    first.select(&mut browser)?;
    first.list(
        &mut browser,
        &serde_json::to_vec(&json!({"applications":[old]}))?,
    )?;
    browser.act(Action::Choose(0))?;
    browser.select(
        InstallationFile::PublisherKey,
        &first.root.join("publisher.pub"),
    )?;
    browser.act(Action::Download)?;
    respond(
        first.request(&format!("/v1/apps/{APP}/1"))?,
        "application/octet-stream",
        &bytes,
    )?;
    // The worker has a verified reply, but the UI has not consumed it yet.
    wait_for_unread_reply(&browser)?;
    assert!(second.select(&mut browser).is_err());
    browser.act(Action::Cancel)?;
    browser.act(Action::Back)?;
    second.select(&mut browser)?;
    assert!(browser.list().is_none() && !browser.has_key());
    assert!(browser.act(Action::Choose(0)).is_err());
    second.list(
        &mut browser,
        &serde_json::to_vec(&json!({"applications":[new]}))?,
    )?;
    browser.act(Action::Choose(0))?;
    assert!(browser.act(Action::Download).is_err());
    browser.select(
        InstallationFile::PublisherKey,
        &second.root.join("publisher.pub"),
    )?;
    assert!(second.download(&mut browser, 1, &bytes).is_err());
    let profile = second.root.join("profile");
    assert!(!profile.exists());
    let mut manager = Manager::new(profile.clone(), None, None)?;
    manager.page = Page::Registry(Box::new(browser));
    choose(&mut manager, "Download and verify")?;
    respond(
        second.request(&format!("/v1/apps/{APP}/1"))?,
        "application/octet-stream",
        &replacement,
    )?;
    wait_for_change(&mut manager)?;
    let Page::Review(draft) = &manager.page else {
        bail!("Expected the second source's review.");
    };
    assert_eq!(draft.origin(), Some(second.listener.local_addr()?));
    assert_eq!(draft.review().unwrap().app(), &new);
    assert!(Core::open_apps(&profile)?.review_installation(APP)?.is_none());
    choose(&mut manager, "Trust and install")?;
    assert_eq!(Core::open_apps(&profile)?.trusted_app_info(APP)?, new);
    Ok(())
}

#[test]
fn every_selection_requires_review_and_neither_back_nor_download_installs() -> Result<()> {
    let fixture = Fixture::new()?;
    let root = &fixture.root;
    let key = root.join("publisher.pub");
    cavetto_install::foundation::generate_key(&root.join("secret"), &key)
        .map_err(anyhow::Error::msg)?;
    let (one, bytes) = signed(root, 1)?;
    let (two, newer) = signed(root, 2)?;
    let (three, _) = signed(root, 3)?;
    let (four, _) = signed(root, 4)?;
    let mut browser = Browser::default();
    fixture.select(&mut browser)?;
    let list = json!({"applications":[one,two,three,four]}).to_string();
    fixture.list(&mut browser, list.as_bytes())?;
    assert!(browser.act(Action::Choose(PAGE_SIZE)).is_err());
    browser.act(Action::Choose(0))?;
    assert_eq!(browser.choice().unwrap().version, 4);
    browser.select(InstallationFile::PublisherKey, &key)?;
    browser.act(Action::Back)?;
    assert!(!browser.has_key());
    browser.act(Action::Next)?;
    browser.act(Action::Choose(PAGE_SIZE))?;
    assert_eq!(browser.choice().unwrap().version, 1);
    assert!(browser.act(Action::Download).is_err());
    browser.select(InstallationFile::PublisherKey, &key)?;
    assert!(browser
        .select(InstallationFile::PublisherKey, &root.join("missing"))
        .is_err());
    assert!(!browser.has_key());
    fs::write(root.join("wrong.pub"), [0u8; 32])?;
    browser.select(InstallationFile::PublisherKey, &root.join("wrong.pub"))?;
    assert!(fixture.download(&mut browser, 1, &bytes).is_err());
    browser.select(InstallationFile::PublisherKey, &key)?;
    assert!(fixture.download(&mut browser, 1, &newer).is_err());
    assert!(!root.join("profile").exists());
    let draft = fixture.download(&mut browser, 1, &bytes)?;
    assert_eq!(draft.review().unwrap().app(), &one);
    drop(draft);
    let profile = root.join("profile");
    assert!(Core::open_apps(&profile)?
        .review_installation(APP)?
        .is_none());
    let mut stale = fixture.download(&mut browser, 1, &bytes)?;
    Core::open_apps(&profile)?.import_app(&newer, &fs::read(&key)?)?;
    assert!(stale.commit(&profile).is_err());
    Ok(())
}

#[test]
fn updates_preserve_catalog_identity_and_never_reuse_a_key() -> Result<()> {
    let fixture = Fixture::new()?;
    let root = &fixture.root;
    let key = root.join("publisher.pub");
    cavetto_install::foundation::generate_key(&root.join("secret"), &key)
        .map_err(anyhow::Error::msg)?;
    let (two, package) = signed(root, 2)?;
    let profile = root.join("profile");
    Core::open_apps(&profile)?.import_app(&package, &fs::read(&key)?)?;
    let (mut installed, _) = model::Entry::list(&profile)?;
    assert_eq!(installed.len(), 1);
    let (three, bytes) = signed(root, 3)?;
    let mut offers = vec![two.clone(), three.clone()];
    for version in [1, 4, 5, 6, 7, 8] {
        let (mut info, _) = signed(root, version)?;
        if version == 7 {
            info.publisher = "a".repeat(64);
        }
        if version == 8 {
            info.id = "org.example.other".into();
        }
        offers.push(info);
    }
    let catalog = serde_json::to_vec(&json!({"applications":offers}))?;
    let mut browser = Browser::default();
    fixture.select(&mut browser)?;
    fixture.list(&mut browser, &catalog)?;
    browser.act(Action::Next)?;
    browser.toggle_updates(&installed)?;
    assert_eq!(browser.start(), 0);
    assert_eq!(browser.count(), 4);
    let first: Vec<_> = browser.page().map(|(i, app)| (i, app.version)).collect();
    assert_eq!(first, [(1, 6), (2, 5), (3, 4)]);
    assert!(browser.act(Action::Choose(0)).is_err());
    assert!(browser.act(Action::Choose(4)).is_err());
    browser.act(Action::Next)?;
    assert!(browser.act(Action::Next).is_err());
    assert!(browser.act(Action::Choose(5)).is_err());
    browser.act(Action::Choose(4))?;
    assert_eq!(browser.choice().unwrap().version, 3);
    browser.select(InstallationFile::PublisherKey, &key)?;
    // A change to an unrelated inventory row must not reset the page.
    let mut refreshed = installed.clone();
    let mut unrelated = installed[0].clone();
    unrelated.status.id = "org.example.offline".into();
    unrelated.info = None;
    refreshed.push(unrelated);
    browser.set_updates(&refreshed, true)?;
    assert_eq!(browser.start(), PAGE_SIZE);
    assert!(browser.toggle_updates(&installed).is_err());
    let draft = fixture.download(&mut browser, 3, &bytes)?;
    assert_eq!(draft.review().unwrap().app(), &three);
    browser.act(Action::Back)?;
    assert!(!browser.has_key());
    browser.act(Action::Connect)?;
    let pending = fixture.request("/v1/apps")?;
    browser.act(Action::Cancel)?;
    drop(pending);
    assert!(browser.updates_only());
    assert_eq!(browser.start(), PAGE_SIZE);
    assert_eq!(browser.page().next().unwrap().1.version, 3);
    browser.act(Action::Choose(4))?;
    browser.select(InstallationFile::PublisherKey, &key)?;
    browser.act(Action::Download)?;
    let download = fixture.request(&format!("/v1/apps/{APP}/3"))?;
    refreshed[0].status.highest = 5;
    browser.set_updates(&refreshed, true)?;
    respond(download, "application/octet-stream", &bytes)?;
    let Err(error) = fixture.finish(&mut browser) else {
        bail!("A retired update reached package review.")
    };
    assert!(error.to_string().contains("selection changed"));
    assert!(!browser.busy());
    let rejected = browser.toggle_updates(&refreshed).unwrap_err();
    assert_eq!(rejected.to_string(), "Return to the catalog first.");
    assert_eq!(browser.choice().unwrap().version, 3);
    assert!(browser.has_key());
    assert!(!browser.accepts(InstallationFile::PublisherKey));
    assert!(browser.act(Action::Download).is_err());
    assert!(!browser.busy());
    browser.act(Action::Back)?;
    assert!(!browser.has_key());
    assert_eq!(browser.start(), 0);
    let rows: Vec<_> = browser.page().map(|(i, app)| (i, app.version)).collect();
    assert_eq!(rows, [(1, 6), (2, 5)]);
    browser.act(Action::Connect)?;
    let pending = fixture.request("/v1/apps")?;
    refreshed[0].info = None;
    assert!(browser.toggle_updates(&refreshed).is_err());
    assert!(browser.busy());
    browser.act(Action::Cancel)?;
    drop(pending);
    assert!(browser.updates_only());
    assert_eq!(browser.count(), 0);
    browser.toggle_updates(&installed)?;
    assert_eq!(browser.count(), 8);
    assert_eq!(browser.start(), 0);
    // A rollback keeps the highest version on record. Only that version
    // and higher may be offered, and revoked releases stay hidden.
    installed[0].status.highest = 5;
    browser.toggle_updates(&installed)?;
    assert_eq!(browser.count(), 2);
    browser.toggle_updates(&installed)?;
    installed[0].status.revoked_through = Some(5);
    browser.toggle_updates(&installed)?;
    assert_eq!(browser.count(), 1);
    assert_eq!(browser.page().next().unwrap().1.version, 6);
    browser.toggle_updates(&installed)?;
    installed[0].info = None;
    browser.toggle_updates(&installed)?;
    assert_eq!(browser.count(), 0);
    assert!(browser.act(Action::Choose(0)).is_err());
    fixture.list(&mut browser, &catalog)?;
    assert!(!browser.updates_only());
    assert_eq!(browser.count(), 8);
    Ok(())
}

#[test]
fn local_update_keeps_new_requests_ungranted() -> Result<()> {
    check_update(false)
}

#[test]
fn registry_update_keeps_new_requests_ungranted() -> Result<()> {
    check_update(true)
}

fn check_update(download: bool) -> Result<()> {
    use super::super::tests::signed_source;
    use cavetto_core::execution::SourceGeneration;
    let fixture = Fixture::new()?;
    let root = &fixture.root;
    let profile = root.join("profile");
    let key = root.join("publisher.pub");
    cavetto_install::foundation::generate_key(&root.join("secret"), &key)
        .map_err(anyhow::Error::msg)?;
    let (one, bytes) = signed(root, 1)?;
    let (two, newer) = signed_source(
        root,
        2,
        "void 0",
        &["storage.app", "file.picker", "notifications"],
    )?;
    let open = || Core::open_apps(&profile);
    let original = {
        let mut core = open()?;
        core.import_app(&bytes, &fs::read(&key)?)?;
        let app = core.begin_trusted_app(APP)?;
        core.confirm_app(&app)?;
        core.review_installation(APP)?.unwrap()
    };
    let mut manager = Manager::new(profile.clone(), None, None)?;
    for cancel in [true, false] {
        if download {
            let mut browser = Browser::default();
            fixture.select(&mut browser)?;
            fixture.list(
                &mut browser,
                &serde_json::to_vec(&json!({"applications":[two]}))?,
            )?;
            browser.act(Action::Choose(0))?;
            browser.select(InstallationFile::PublisherKey, &key)?;
            manager.page = Page::Registry(Box::new(browser));
            choose(&mut manager, "Download and verify")?;
            respond(
                fixture.request(&format!("/v1/apps/{APP}/2"))?,
                "application/octet-stream",
                &newer,
            )?;
            wait_for_change(&mut manager)?;
        } else {
            manager.act(super::super::Action::Add)?;
            let Page::Review(draft) = &mut manager.page else {
                bail!("Expected local review")
            };
            draft.select(InstallationFile::Package, &root.join("v2.cavetto"))?;
            draft.select(InstallationFile::PublisherKey, &key)?;
            choose(&mut manager, "Verify package")?;
        }
        assert_eq!(shows(&manager, "Downloaded from")?, download);
        assert!(shows(&manager, "This replaces version 1")?);
        assert!(shows(
            &manager,
            "New requests  ·  file.picker, notifications"
        )?);
        assert!(shows(&manager, "You choose each time")?);
        assert!(shows(&manager, "Trust and update")?);
        assert!(open()?.review_installation(APP)?.as_ref() == Some(&original));
        if cancel {
            choose(&mut manager, "Cancel")?;
            assert!(!shows(&manager, "Trust and update")?);
            assert!(open()?.review_installation(APP)?.as_ref() == Some(&original));
            assert_eq!(open()?.begin_trusted_app(APP)?.info, one);
        }
    }
    choose(&mut manager, "Trust and update")?;
    let mut core = open()?;
    let app = core.begin_trusted_app(APP)?;
    assert_eq!(app.info, two);
    assert!(app.needs_confirmation);
    core.confirm_app(&app)?;
    let (owner, _) = SourceGeneration::prepare_installed(&app)?;
    let gateway = owner.gateway();
    for id in ["file.picker", "notifications"] {
        assert!(owner.declares(id));
        assert!(gateway.permissions().decision_time(id).is_none());
        assert!(
            !gateway
                .permissions()
                .evaluate(gateway.execution_context(), id, None, None, false)
                .allowed
        );
    }
    Ok(())
}

#[test]
fn refresh_uses_the_recovered_installation_and_discards_unreadable_versions() -> Result<()> {
    let fixture = Fixture::new()?;
    let root = &fixture.root;
    let profile = root.join("profile");
    let key = root.join("publisher.pub");
    cavetto_install::foundation::generate_key(&root.join("secret"), &key)
        .map_err(anyhow::Error::msg)?;
    let public = fs::read(key)?;
    let (one, first) = signed(root, 1)?;
    let (two, second) = signed(root, 2)?;
    let open = || Core::open_apps(&profile);
    {
        let mut core = open()?;
        core.import_app(&first, &public)?;
        let app = core.begin_trusted_app(APP)?;
        core.confirm_app(&app)?;
        drop(app);
        core.import_app(&second, &public)?;
    }
    let mut manager = Manager::new(profile.clone(), None, None)?;
    let mut browser = Browser::default();
    fixture.select(&mut browser)?;
    fixture.list(
        &mut browser,
        &serde_json::to_vec(&json!({"applications":[one]}))?,
    )?;
    manager.page = Page::Registry(Box::new(browser));
    assert!(shows(&manager, "Installed version 2")?);

    // A separate launch leaves v2 unconfirmed while the catalog stays open.
    drop(open()?.begin_trusted_app(APP)?);
    let recovered = open()?.install_status(APP)?.unwrap();
    assert_eq!(recovered.version, Some(1));
    assert_eq!(recovered.highest, 2);
    assert!(!recovered.needs_confirmation);

    let refresh = |manager: &mut Manager| -> Result<()> {
        choose(manager, "Refresh catalog")?;
        let body = serde_json::to_vec(&json!({"applications":[one,two]}))?;
        respond(fixture.request("/v1/apps")?, "application/json", &body)?;
        wait_for_change(manager)
    };
    refresh(&mut manager)?;
    assert!(shows(&manager, "Listed version 2")?);
    assert!(shows(&manager, "Installed version 1")?);
    assert!(!shows(&manager, "Installed version 2")?);
    assert_eq!(manager.library[0].status, recovered);

    // Retry the identical signed release. The local filter must see the new
    // trial without contacting the registry, then re-evaluate it on exit.
    open()?.import_app(&second, &public)?;
    choose(&mut manager, "Show updates")?;
    assert!(shows(&manager, "No newer versions")?);
    drop(open()?.begin_trusted_app(APP)?);
    let mut child = std::process::Command::new(std::env::current_exe()?)
        .arg("--list")
        .stdout(std::process::Stdio::null())
        .spawn()?;
    assert!(child.wait()?.success());
    manager.children.insert(APP.into(), ManagedApp::unbound(child));
    assert!(manager.poll()?);
    assert!(manager.retired.is_empty());
    assert_eq!(manager.library[0].status, recovered);
    assert!(shows(&manager, "All releases")?);
    assert!(shows(&manager, "Installed version 1")?);
    assert!(shows(&manager, "Listed version 2")?);
    assert!(!shows(&manager, "Listed version 1")?);

    let busy = open()?;
    let error = refresh(&mut manager).unwrap_err();
    manager.fault(&error);
    assert!(matches!(manager.page, Page::Unavailable));
    assert!(!shows(&manager, "Installed version")?);
    assert!(!shows(&manager, "Choose v2")?);
    assert!(manager.library.is_empty());
    drop(busy);
    choose(&mut manager, "Try again")?;
    assert_eq!(manager.library[0].status, recovered);
    assert_eq!(open()?.install_status(APP)?.unwrap(), recovered);
    Ok(())
}
