//! Regression coverage for trusted screens. Use the public Core lifecycle
//! rather than mutating the profile to simulate a change from a second CLI.
use super::*;
use cavetto_core::{app, storage::UninstallLevel, Core};
use serde_json::json;
use std::fs;

pub(super) const APP: &str = "org.example.journal";

pub(super) fn signed(root: &Path, version: u64) -> Result<(app::AppInfo, Vec<u8>)> {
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

fn profile() -> PathBuf {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&root).unwrap();
    root
}

fn save(root: &Path, note: &str) -> PathBuf {
    let mut core = Core::open_apps(root).unwrap();
    let bytes = b"release";
    core.install(
        APP,
        "publisher",
        1,
        1,
        bytes,
        &cavetto_install::sha256(bytes),
    )
    .unwrap();
    let subject = core.activate(APP, |_| Ok(())).unwrap();
    let file = core.data_dir(&subject).unwrap().join("note");
    fs::write(&file, note).unwrap();
    file
}

fn remove(root: &Path) {
    Core::open_apps(root)
        .unwrap()
        .uninstall_tiered(APP, UninstallLevel::RetainAppData)
        .unwrap();
}

#[test]
fn stale_confirmations_cannot_remove_reinstalled_data_or_a_new_tombstone() -> Result<()> {
    let root = profile();
    save(&root, "A");
    let mut manager = Manager::new(root.clone(), None, None)?;
    manager.act(Action::Details(0))?;
    manager.act(Action::Request(Change::Remove(
        UninstallLevel::DeleteAppData,
    )))?;
    remove(&root);
    let file = save(&root, "B");
    assert!(manager.act(Action::Confirm).is_err());
    assert_eq!(fs::read_to_string(&file)?, "B");
    assert!(manager.act(Action::Confirm).is_err());

    remove(&root);
    manager.act(Action::Library)?;
    manager.act(Action::Details(0))?;
    manager.act(Action::Request(Change::Purge))?;
    let file = save(&root, "C");
    remove(&root);
    assert!(manager.act(Action::Confirm).is_err());
    assert_eq!(fs::read_to_string(&file)?, "C");

    // A new, explicit request can still delete the reviewed retained data.
    manager.act(Action::Library)?;
    manager.act(Action::Details(0))?;
    manager.act(Action::Request(Change::Purge))?;
    manager.act(Action::Confirm)?;
    assert!(!file.try_exists()?);
    assert!(manager.library.is_empty());
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn failed_refresh_requires_a_new_read_before_any_actions() -> Result<()> {
    let root = profile();
    save(&root, "A");
    let mut manager = Manager::new(root.clone(), None, None)?;
    let other = Core::open_apps(&root)?;
    assert!(manager.act(Action::Library).is_err());
    assert!(matches!(manager.page, Page::Unavailable));
    assert!(manager.library.is_empty());
    let (_, actions) = view::render(&manager).map_err(anyhow::Error::msg)?;
    assert!(matches!(actions.values().next(), Some(Action::Library)));
    assert_eq!(actions.len(), 1);
    drop(other);
    manager.act(Action::Library)?;
    assert_eq!(manager.library.len(), 1);
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn partial_inventory_never_claims_the_user_has_no_apps() -> Result<()> {
    let root = profile();
    let installations = Core::open_apps(&root)?
        .spaces()
        .system_root
        .join("installs");
    let damaged = installations.join(cavetto_install::sha256(b"org.example.lost"));
    fs::create_dir(&damaged)?;
    let mut manager = Manager::new(root.clone(), None, None)?;
    assert_eq!(manager.unavailable, 1);
    let (scene, actions) = view::render(&manager).map_err(anyhow::Error::msg)?;
    let labels: Vec<_> = scene
        .nodes()
        .values()
        .filter_map(|node| node.attrs.get("label")?.as_str())
        .collect();
    assert!(labels.contains(&"Unavailable installations: 1"));
    assert!(!labels.contains(&"No installed apps"));
    assert!(!actions
        .values()
        .any(|action| matches!(action, Action::Details(_) | Action::Open(_))));

    let note = save(&root, "keep");
    manager.act(Action::Library)?;
    assert_eq!(manager.unavailable, 1);
    assert_eq!(manager.library.len(), 1);
    assert_eq!(manager.library[0].status.id, APP);
    manager.act(Action::Details(0))?;
    manager.act(Action::Request(Change::Availability))?;
    manager.act(Action::Confirm)?;
    assert!(!manager.library[0].status.enabled);
    assert_eq!(fs::read_to_string(note)?, "keep");
    fs::remove_dir(damaged)?;
    manager.act(Action::Library)?;
    assert_eq!(manager.unavailable, 0);
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn a_failed_replacement_cannot_reuse_the_old_selection() -> Result<()> {
    let root = profile();
    let key = root.join("key.pub");
    let package = root.join("public\u{202e}\u{2028}name.cavetto");
    fs::write(&key, [0u8; 32])?;
    fs::write(&package, b"example")?;
    let mut draft = Draft::from_paths(&package, Some(&key))?;
    assert_eq!(draft.key_name(), Some("key.pub"));
    assert_eq!(draft.package_name(), Some("public��name.cavetto"));
    assert!(draft
        .select(InstallationFile::PublisherKey, &package)
        .is_err());
    assert!(draft.key_name().is_none());
    assert!(draft.package_name().is_some());
    assert!(draft
        .select(InstallationFile::Package, &root.join("missing"))
        .is_err());
    assert!(draft.package_name().is_none());
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn a_double_click_is_not_a_second_confirmation() {
    let now = Instant::now();
    let last = Some((now, Some([50., 27.])));
    assert!(repeated_activation(
        last,
        now + Duration::from_millis(150),
        Some([51., 29.])
    ));
    assert!(!repeated_activation(last, now, Some([105., 27.])));
    assert!(!repeated_activation(
        last,
        now + Duration::from_secs(1),
        Some([50., 27.])
    ));
    assert!(repeated_activation(Some((now, None)), now, None));
}

#[test]
fn a_running_child_must_be_closed_before_removal_and_poll_clears_it() -> Result<()> {
    let root = profile();
    let file = save(&root, "keep");
    let mut child = std::process::Command::new(std::env::current_exe()?)
        .arg("--list")
        .stdout(std::process::Stdio::null())
        .spawn()?;
    child.wait()?;
    let mut manager = Manager::new(root.clone(), None, None)?;
    manager.act(Action::Details(0))?;
    manager.children.insert(APP.into(), child);
    // A still-running child leaves the cached entry stale in memory.
    manager.library[0].status.needs_confirmation = true;

    let (_, actions) = view::render(&manager).map_err(anyhow::Error::msg)?;
    assert!(!actions
        .values()
        .any(|action| matches!(action, Action::Request(_))));
    assert!(manager
        .act(Action::Request(Change::Remove(
            UninstallLevel::RetainAppData
        )))
        .is_err());
    assert_eq!(fs::read_to_string(&file)?, "keep");

    assert!(manager.poll()?);
    assert!(manager.children.is_empty());
    // Polling re-reads the profile and refreshes the stale in-memory entry.
    assert!(!manager.library[0].status.needs_confirmation);
    let (_, actions) = view::render(&manager).map_err(anyhow::Error::msg)?;
    assert!(actions
        .values()
        .any(|action| matches!(action, Action::Request(_))));

    // The refreshed entry accepts a valid removal request that stays unapplied.
    manager.act(Action::Request(Change::Remove(
        UninstallLevel::RetainAppData,
    )))?;
    assert_eq!(manager.library.len(), 1);
    assert_eq!(fs::read_to_string(&file)?, "keep");

    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn storage_review_requires_a_confirmed_idle_app_and_current_permission() -> Result<()> {
    let work = profile();
    let root = work.join("profile");
    let key = work.join("publisher.pub");
    cavetto_install::foundation::generate_key(&work.join("secret"), &key)
        .map_err(anyhow::Error::msg)?;
    let (_, package) = signed(&work, 1)?;
    Core::open_apps(&root)?.import_app(&package, &fs::read(key)?)?;
    let entry = || -> Result<Entry> { Ok(Entry::list(&root)?.0.remove(0)) };
    assert!(entry()?.review_storage(&root).is_err());
    let app = {
        let mut core = Core::open_apps(&root)?;
        let app = core.begin_trusted_app(APP)?;
        assert!(app.needs_confirmation);
        core.confirm_app(&app)?;
        app
    };
    let installed = entry()?;
    assert!(installed.review_storage(&root).is_err());
    drop(app);

    let first = installed.review_storage(&root)?;
    let stale = installed.review_storage(&root)?;
    assert_eq!(first.change, Change::BlockStorage);
    installed.apply(&root, first)?;
    assert!(installed.apply(&root, stale).is_err());
    let restore = installed.review_storage(&root)?;
    assert_eq!(restore.change, Change::AllowStorage);
    installed.apply(&root, restore)?;
    assert_eq!(
        installed.review_storage(&root)?.change,
        Change::BlockStorage
    );
    fs::remove_dir_all(work)?;
    Ok(())
}
