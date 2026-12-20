//! Real loopback reads against a controlled HTTP fixture. The distribution
//! CLI tests separately start and stop the actual registry service.
use super::*;
use cavetto_core::Core;
use serde_json::json;
use std::{
    fs,
    io::{BufRead, BufReader, ErrorKind, Write},
    net::{TcpListener, TcpStream},
    os::unix::fs::{symlink, DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::PathBuf,
    time::{Duration, Instant},
};

const APP: &str = "org.example.journal";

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

    fn download(&self, browser: &mut Browser, version: u64, body: &[u8]) -> Result<Draft> {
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

fn signed(root: &Path, version: u64) -> Result<(app::AppInfo, Vec<u8>)> {
    let source = format!("throw new Error('must not execute release {version}')");
    let digest = cavetto_install::sha256(source.as_bytes());
    let manifest = json!({
        "artifact_id":APP,"name":"Journal","version":version,"capabilities":["storage.app"],
        "build_profile":"release","artifact_format":"source_js","framework":"solid",
        "artifact_digest":digest,"code_revision":format!("rev-{}",&digest[..12]),
        "sourcemap_file":null,"sourcemap_digest":null,"modules":[]
    });
    fs::write(root.join("app.js"), source)?;
    fs::write(root.join("app.js.manifest.json"), manifest.to_string())?;
    let path = root.join(format!("v{version}.cavetto"));
    let info = app::pack(root, &root.join("secret"), &path)?;
    Ok((info, fs::read(path)?))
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
    assert!(browser.toggle_updates(&installed).is_err());
    let draft = fixture.download(&mut browser, 3, &bytes)?;
    assert_eq!(draft.review().unwrap().app(), &three);
    browser.act(Action::Back)?;
    assert!(!browser.has_key());
    assert!(browser.updates_only());
    assert_eq!(browser.start(), PAGE_SIZE);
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
