//! Regression coverage for trusted screens. Use the public Core lifecycle
//! rather than mutating the profile to simulate a change from a second CLI.
use super::*;
use cavetto_core::{app, storage::UninstallLevel, Core};
use serde_json::json;
use std::{
    cell::{Cell, RefCell},
    fs,
    rc::Rc,
};

type BeforeUninstallReload = Box<dyn FnOnce(&Path) -> Result<()>>;

thread_local! {
    static UNINSTALL_ATTEMPTS: Cell<usize> = const { Cell::new(0) };
    static BEFORE_UNINSTALL_RELOAD: RefCell<Option<BeforeUninstallReload>> =
        const { RefCell::new(None) };
}

pub(super) fn record_uninstall_attempt() {
    UNINSTALL_ATTEMPTS.set(UNINSTALL_ATTEMPTS.get() + 1);
}

pub(super) fn before_uninstall_inventory_reload(root: &Path) -> Result<()> {
    if let Some(hold_inventory_lock) = BEFORE_UNINSTALL_RELOAD.take() {
        hold_inventory_lock(root)?;
    }
    Ok(())
}

pub(super) const APP: &str = "org.example.journal";

pub(super) fn signed(root: &Path, version: u64) -> Result<(app::AppInfo, Vec<u8>)> {
    let source = format!("throw new Error('must not execute release {version}')");
    signed_source(root, version, &source, &["storage.app"])
}

pub(super) fn signed_source(
    root: &Path,
    version: u64,
    source: &str,
    capabilities: &[&str],
) -> Result<(app::AppInfo, Vec<u8>)> {
    let digest = cavetto_install::sha256(source.as_bytes());
    let manifest = json!({
        "artifact_id":APP,"name":"Journal","version":version,"capabilities":capabilities,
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

fn confirm_action(manager: &Manager) -> Result<Action> {
    let (_, actions) = view::render(manager).map_err(anyhow::Error::msg)?;
    actions
        .values()
        .copied()
        .find(|action| matches!(action, Action::Confirm(_)))
        .context("No native confirmation control was rendered")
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
    let confirm = confirm_action(&manager)?;
    remove(&root);
    let file = save(&root, "B");
    assert!(manager.act(confirm).is_err());
    assert_eq!(fs::read_to_string(&file)?, "B");
    assert!(manager.act(confirm).is_err());

    remove(&root);
    manager.act(Action::Library)?;
    manager.act(Action::Details(0))?;
    manager.act(Action::Request(Change::Purge))?;
    let confirm = confirm_action(&manager)?;
    let file = save(&root, "C");
    remove(&root);
    assert!(manager.act(confirm).is_err());
    assert_eq!(fs::read_to_string(&file)?, "C");

    // A new, explicit request can still delete the reviewed retained data.
    manager.act(Action::Library)?;
    manager.act(Action::Details(0))?;
    manager.act(Action::Request(Change::Purge))?;
    manager.act(confirm_action(&manager)?)?;
    assert!(!file.try_exists()?);
    assert!(manager.library.is_empty());
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn stale_keep_data_uninstall_refreshes_the_retained_record() -> Result<()> {
    let root = profile();
    let file = save(&root, "keep");
    let mut manager = Manager::new(root.clone(), None, None)?;
    manager.act(Action::Details(0))?;
    manager.act(Action::Request(Change::Remove(
        UninstallLevel::RetainAppData,
    )))?;
    let confirm = confirm_action(&manager)?;
    remove(&root);
    assert!(manager.act(confirm).is_err());
    let Page::Details {
        index,
        pending: None,
    } = manager.page
    else {
        bail!("Expected refreshed details without a pending uninstall");
    };
    let status = &manager.library[index].status;
    assert_eq!(status.id, APP);
    assert!(!status.installed && status.sandbox_retained);
    assert!(manager.act(confirm).is_err());
    assert_eq!(fs::read_to_string(file)?, "keep");
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn rejected_purge_refreshes_the_reinstalled_app_without_reusing_consent() -> Result<()> {
    let root = profile();
    save(&root, "before");
    remove(&root);
    let mut manager = Manager::new(root.clone(), None, None)?;
    manager.act(Action::Details(0))?;
    manager.act(Action::Request(Change::Purge))?;

    let confirm = confirm_action(&manager)?;
    let file = save(&root, "after");
    assert!(manager.act(confirm).is_err());
    let Page::Details {
        index,
        pending: None,
    } = manager.page
    else {
        bail!("Expected refreshed app details without a pending action");
    };
    let status = &manager.library[index].status;
    assert_eq!(status.id, APP);
    assert!(status.installed && !status.sandbox_retained);
    let (_, actions) = view::render(&manager).map_err(anyhow::Error::msg)?;
    assert!(!actions
        .values()
        .any(|action| matches!(action, Action::Confirm(_) | Action::Request(Change::Purge))));
    assert!(manager.act(confirm).is_err());
    assert_eq!(fs::read_to_string(file)?, "after");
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
fn uninstall_receipt_survives_busy_inventory_until_read_only_retry() -> Result<()> {
    for level in [UninstallLevel::RetainAppData, UninstallLevel::DeleteAppData] {
        let root = profile();
        let file = save(&root, "saved");
        let mut manager = Manager::new(root.clone(), None, None)?;
        let entry = &manager.library[0];
        let pending = entry.request(&root, Change::Remove(level))?;
        let receipt = entry.apply(&root, pending)?;
        assert_eq!(file.exists(), level == UninstallLevel::RetainAppData);

        // Hold the store only after the real uninstall has returned success.
        let other = Core::open_apps(&root)?;
        let error = manager.refresh_after_uninstall(receipt).unwrap_err();
        manager.fault(&error);
        for attempt in 0..2 {
            if attempt == 1 {
                let error = manager.act(Action::Library).unwrap_err();
                manager.fault(&error);
            }
            assert!(matches!(manager.page, Page::Unavailable));
            assert!(manager.library.is_empty());
            let (scene, actions) = view::render(&manager).map_err(anyhow::Error::msg)?;
            assert_eq!(actions.len(), 1);
            assert!(matches!(actions.values().next(), Some(Action::Library)));
            let labels: Vec<_> = scene
                .nodes()
                .values()
                .filter_map(|node| node.attrs.get("label")?.as_str())
                .collect();
            assert!(labels.contains(&receipt));
            assert!(labels.contains(&"The application list could not be loaded."));
        }
        drop(other);
        manager.act(Action::Library)?;
        assert_eq!(manager.notice, receipt);
        assert!(!manager.error);
        assert_eq!(file.exists(), level == UninstallLevel::RetainAppData);
        manager.act(Action::Library)?;
        assert!(manager.notice.is_empty());
        fs::remove_dir_all(root)?;
    }
    Ok(())
}

#[test]
fn delete_confirmation_stays_visible_and_inventory_retry_does_not_uninstall_again() -> Result<()> {
    let root = profile();
    let file = save(&root, "private note");
    let mut manager = Manager::new(root.clone(), None, None)?;
    let receipt = "Uninstalled and deleted private app data. Home files were kept.";
    let deletion = "Uninstall and delete data";

    UNINSTALL_ATTEMPTS.set(0);
    choose(&mut manager, "Manage")?;
    choose(&mut manager, deletion)?;
    assert_eq!(UNINSTALL_ATTEMPTS.get(), 0);
    assert!(file.try_exists()?);

    // Take the real profile lease between the successful commit and its first refresh.
    let inventory_lock = Rc::new(RefCell::new(None));
    let held = Rc::clone(&inventory_lock);
    BEFORE_UNINSTALL_RELOAD.set(Some(Box::new(move |root| {
        *held.borrow_mut() = Some(Core::open_apps(root)?);
        Ok(())
    })));
    let result = choose(&mut manager, deletion);
    assert!(BEFORE_UNINSTALL_RELOAD.take().is_none());
    assert!(inventory_lock.borrow().is_some());
    let error = result.expect_err("The first inventory refresh must encounter the lease");
    assert!(format!("{error:#}").contains("installation busy"));
    manager.fault(&error);

    assert_eq!(UNINSTALL_ATTEMPTS.get(), 1);
    assert!(!file.try_exists()?);
    assert!(matches!(manager.page, Page::Unavailable));
    assert!(shows(&manager, receipt)?);
    assert!(shows(
        &manager,
        "The application list could not be loaded."
    )?);
    let (_, actions) = view::render(&manager).map_err(anyhow::Error::msg)?;
    assert_eq!(actions.len(), 1);
    assert!(matches!(actions.values().next(), Some(Action::Library)));

    drop(inventory_lock.borrow_mut().take().unwrap());
    choose(&mut manager, "Try again")?;
    assert!(matches!(manager.page, Page::Library));
    assert!(manager.library.is_empty());
    assert!(shows(&manager, receipt)?);
    assert!(!manager.error);
    assert!(!file.try_exists()?);
    assert_eq!(UNINSTALL_ATTEMPTS.get(), 1);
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
    manager.act(confirm_action(&manager)?)?;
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
fn a_second_pointer_click_cannot_cancel_or_open_a_new_target() {
    let id = ReviewIds::default().issue(()).unwrap().id();
    let now = Instant::now();
    let soon = now + Duration::from_millis(150);
    let later = soon + Duration::from_millis(500);
    let remove = Action::Request(Change::Remove(UninstallLevel::RetainAppData));
    let access = Action::Access(Permission::Storage);
    let select = Action::Select(InstallationFile::Package);
    for (first, next, start, end) in [
        (remove, Action::CancelReview(id), [62., 407.], [62., 407.]),
        (Action::CancelReview(id), remove, [62., 407.], [62., 407.]),
        (Action::Confirm(id), access, [210., 342.], [210., 342.]),
        (Action::Library, Action::Open(1), [78., 375.], [78., 375.]),
        (select, Action::Cancel, [70., 150.], [70., 142.]),
    ] {
        let mut last = None;
        assert!(!suppress_repeat(&mut last, first, now, Some(start)));
        assert!(suppress_repeat(&mut last, next, soon, Some(end)));
        assert!(!suppress_repeat(&mut last, next, later, Some(end)));
        let mut keyboard = None;
        assert!(!suppress_repeat(&mut keyboard, first, now, None));
        assert!(!suppress_repeat(&mut keyboard, next, soon, None));
    }
    let mut last = Some((now, Some([40., 30.])));
    let moved = Some([49., 30.]);
    assert!(!suppress_repeat(&mut last, Action::Open(0), soon, moved));
    assert!(!suppress_repeat(&mut last, Action::Details(0), soon, moved));
    assert!(!suppress_repeat(&mut last, remove, soon, Some([40., 30.])));
    assert!(!suppress_repeat(&mut last, access, soon, None));
    let mut keyboard = Some((now, None));
    for action in [Action::Approve, Action::Confirm(id)] {
        assert!(suppress_repeat(&mut keyboard, action, soon, None));
    }
}

#[test]
fn a_running_child_must_be_closed_before_removal_and_poll_clears_it() -> Result<()> {
    let root = profile();
    let file = save(&root, "keep");
    let mut child = std::process::Command::new(std::env::current_exe()?)
        .arg("--list")
        .stdout(std::process::Stdio::null())
        .spawn()?;
    assert!(child.wait()?.success());
    let mut manager = Manager::new(root.clone(), None, None)?;
    manager.act(Action::Details(0))?;
    manager.children.insert(APP.into(), ManagedApp::unbound(child));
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
    assert!(manager.retired.is_empty());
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
fn cancelled_permission_review_cannot_confirm_or_cancel_another_resource() -> Result<()> {
    let work = profile();
    let root = work.join("profile");
    let key = work.join("publisher.pub");
    cavetto_install::foundation::generate_key(&work.join("secret"), &key)
        .map_err(anyhow::Error::msg)?;
    let (_, package) = signed_source(&work, 1, "void 0", &["storage.app", "file.picker"])?;
    {
        let mut core = Core::open_apps(&root)?;
        core.import_app(&package, &fs::read(key)?)?;
        let installed = core.begin_trusted_app(APP)?;
        core.confirm_app(&installed)?;
    }

    let mut manager = Manager::new(root.clone(), None, None)?;
    manager.act(Action::Details(0))?;
    manager.act(Action::Access(Permission::Storage))?;
    let Action::Confirm(old) = confirm_action(&manager)? else {
        unreachable!("confirmation helper only returns a confirm action");
    };
    choose(&mut manager, "Cancel")?;

    manager.act(Action::Access(Permission::Feed))?;
    let confirm = confirm_action(&manager)?;
    assert!(manager.act(Action::Confirm(old)).is_err());
    assert!(manager.act(Action::CancelReview(old)).is_err());
    {
        let mut core = Core::open_apps(&root)?;
        assert_eq!(core.app_access_history(APP, "storage.app")?, json!([]));
        assert_eq!(core.app_access_history(APP, "file.picker")?, json!([]));
    }
    manager.act(confirm)?;
    assert!(manager.act(confirm).is_err());
    {
        let mut core = Core::open_apps(&root)?;
        assert_eq!(core.app_access_history(APP, "storage.app")?, json!([]));
        let history = core.app_access_history(APP, "file.picker")?;
        assert_eq!(history.as_array().map(Vec::len), Some(2));
        assert_eq!(
            core.review_app_access(APP, "file.picker")?.change(),
            Some(app::AccessChange::Restore)
        );
    }
    fs::remove_dir_all(work)?;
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
    assert!(entry()?.review_access(&root, Permission::Storage).is_err());
    let app = {
        let mut core = Core::open_apps(&root)?;
        let app = core.begin_trusted_app(APP)?;
        assert!(app.needs_confirmation);
        core.confirm_app(&app)?;
        app
    };
    let installed = entry()?;
    assert!(installed.review_access(&root, Permission::Storage).is_err());
    drop(app);

    assert!(!installed.can_manage(Permission::Notifications));
    assert!(!installed.can_manage(Permission::Clipboard));
    let first = installed.review_access(&root, Permission::Storage)?;
    let stale = installed.review_access(&root, Permission::Storage)?;
    assert_eq!(
        first.change,
        Change::Access(Permission::Storage, app::AccessChange::Block)
    );
    installed.apply(&root, first)?;
    assert!(installed.apply(&root, stale).is_err());
    let restore = installed.review_access(&root, Permission::Storage)?;
    assert_eq!(
        restore.change,
        Change::Access(Permission::Storage, app::AccessChange::Restore)
    );
    installed.apply(&root, restore)?;
    assert_eq!(
        installed.review_access(&root, Permission::Storage)?.change,
        Change::Access(Permission::Storage, app::AccessChange::Block)
    );
    let stale = installed.review_access(&root, Permission::Storage)?;
    let mut core = Core::open_apps(&root)?;
    let history = core.app_access_history(APP, "storage.app")?;
    assert_eq!(history.as_array().unwrap().len(), 4);
    assert_eq!(
        history[1]["envelope"]["origin"],
        json!({"actor":"user","channel":"host_ui"})
    );
    assert_eq!(history[1]["envelope"]["payload"]["reason"], "blocked");
    assert_eq!(history[3]["envelope"]["payload"]["reason"], "restored");
    let review = core.review_app_access(APP, "storage.app")?;
    let blocked =
        core.apply_app_access_from(review, app::AccessChange::Block, app::AccessOrigin::Cli)?;
    core.apply_app_access_from(blocked, app::AccessChange::Restore, app::AccessOrigin::Cli)?;
    drop(core);
    // Two CLI decisions returned to the same state while the dialog was open.
    assert!(installed.apply(&root, stale).is_err());
    assert_eq!(
        installed.review_access(&root, Permission::Storage)?.change,
        Change::Access(Permission::Storage, app::AccessChange::Block)
    );
    fs::remove_dir_all(work)?;
    Ok(())
}

#[test]
fn signed_host_binds_subject_to_the_running_installation() -> Result<()> {
    use cavetto_dev_host::{start_host, start_signed_host, BundleSource};
    use cavetto_scene_mutation::ui_backend::NullUiBackend;

    let work = profile();
    let root = work.join("profile");
    let key = work.join("publisher.pub");
    cavetto_install::foundation::generate_key(&work.join("secret"), &key)
        .map_err(anyhow::Error::msg)?;
    let source = r#"
        cavettoEmit(JSON.stringify([
            ["create", 1, "fragment", "", ""],
            ["create", 2, "text", "", "Signed host"],
            ["insert", 1, 2, null]
        ]));
    "#;
    let (info, package) = signed_source(&work, 1, source, &[])?;
    Core::open_apps(&root)?.import_app(&package, &fs::read(key)?)?;

    let launch = || -> Result<_> {
        let mut core = Core::open_apps(&root)?;
        let app = Arc::new(core.begin_trusted_app(APP)?);
        let host = start_signed_host(
            app.clone(),
            None,
            &work.join("signed-host"),
            Arc::new(NullUiBackend),
        )
        .map_err(anyhow::Error::msg)?;
        let verified = host.lifetime.signed_launch().expect("signed VM subject");
        assert!(verified.subject().is_live());
        assert_eq!(verified.subject().app(), APP);
        assert_eq!(verified.subject().installation(), app.installation);
        assert_eq!(verified.subject().version(), info.version);
        assert_eq!(verified.publisher(), info.publisher);
        assert_eq!(verified.archive_digest(), info.digest);
        let subject = verified.subject().clone();
        // Acknowledge the trial for this headless test.
        if app.needs_confirmation {
            core.confirm_app(&app)?;
        }
        Ok((host, subject))
    };

    let (host, original) = launch()?;
    drop(host);
    assert!(!original.is_live());
    let (reopened, current) = launch()?;
    assert_eq!(current.installation(), original.installation());
    assert_ne!(current.generation(), original.generation());
    assert!(!original.is_live());
    drop(reopened);

    let unsigned_path = work.join("unsigned.js");
    fs::write(&unsigned_path, source)?;
    fs::write(
        work.join("unsigned.js.manifest.json"),
        json!({
            "artifact_id": "unsigned-fixture:release",
            "artifact_digest": cavetto_install::sha256(source.as_bytes()),
        }).to_string(),
    )?;
    let unsigned = start_host(
        BundleSource::FilePath {
            path: unsigned_path,
            profile: "release".into(),
        },
        "solid".into(),
        "release".into(),
        &work.join("unsigned-host"),
        Arc::new(NullUiBackend),
    )
    .map_err(anyhow::Error::msg)?;
    assert!(unsigned.lifetime.signed_launch().is_none());
    drop(unsigned);
    fs::remove_dir_all(work)?;
    Ok(())
}

#[test]
fn signed_vm_observes_manager_decisions_and_recovers_the_private_note() -> Result<()> {
    use cavetto_spidermonkey::{Bundle, Runtime};

    let work = profile();
    let root = work.join("profile");
    let key = work.join("publisher.pub");
    cavetto_install::foundation::generate_key(&work.join("secret"), &key)
        .map_err(anyhow::Error::msg)?;
    let source = r#"
      function note(action, value) {
        const payload = JSON.stringify({ key: "note", value });
        return __cavettoCapabilityCall("storage.app", action, payload);
      }
      const saved = note("get");
      const label = saved.status === "denied" ? "Storage blocked" : saved.value ?? "New note";
      cavettoEmit(JSON.stringify([
        ["create", 1, "fragment", "", ""],
        ["create", 2, "text", "", label],
        ["insert", 1, 2, null]
      ]));
      globalThis.__cavettoReceive = value => JSON.stringify(note("set", value));
    "#;
    let (_, package) = signed_source(&work, 1, source, &["storage.app"])?;
    Core::open_apps(&root)?.import_app(&package, &fs::read(key)?)?;
    let entry = || -> Result<Entry> { Ok(Entry::list(&root)?.0.remove(0)) };
    let mut runtime =
        Runtime::new(work.join("vm"), Duration::from_secs(10)).map_err(anyhow::Error::msg)?;
    let mut launch = |expected: &str, value: &str| -> Result<serde_json::Value> {
        let mut core = Core::open_apps(&root)?;
        let app = Arc::new(core.begin_trusted_app(APP)?);
        let bundle = Bundle::from_trusted_manifest(&app.manifest_json(), app.source.clone())
            .map_err(anyhow::Error::msg)?;
        let target = runtime
            .activate_signed_app(bundle, app.clone())
            .map_err(anyhow::Error::msg)?;
        assert_eq!(
            runtime
                .scene(target)
                .map_err(anyhow::Error::msg)?
                .text_content(1),
            expected
        );
        // Exercise the Host acknowledgement here. No window or paint is claimed.
        if app.needs_confirmation {
            core.confirm_app(&app)?;
        }
        drop(core);
        assert!(entry()?.review_access(&root, Permission::Storage).is_err());
        let result = runtime
            .message(target, &json!(value))
            .map_err(anyhow::Error::msg)?;
        runtime.close(target).map_err(anyhow::Error::msg)?;
        Ok(result)
    };
    assert_eq!(launch("New note", "original")?["ok"], true);
    let installed = entry()?;
    drop(installed.review_access(&root, Permission::Storage)?);
    assert_eq!(launch("original", "revised")?["ok"], true);
    installed.apply(&root, installed.review_access(&root, Permission::Storage)?)?;
    assert_eq!(
        launch("Storage blocked", "uncommitted")?["status"],
        "denied"
    );
    installed.apply(&root, installed.review_access(&root, Permission::Storage)?)?;
    assert_eq!(launch("revised", "final")?["ok"], true);
    drop(runtime);
    fs::remove_dir_all(work)?;
    Ok(())
}

/// Click only a button actually offered by the current trusted scene.
pub(super) fn choose(manager: &mut Manager, label: &str) -> Result<()> {
    let (scene, actions) = view::render(manager).map_err(anyhow::Error::msg)?;
    let action = actions
        .into_iter()
        .find_map(|(id, action)| {
            (scene.nodes().get(&id)?.attrs.get("label")?.as_str()? == label).then_some(action)
        })
        .with_context(|| format!("missing control {label}"))?;
    manager.act(action)
}

pub(super) fn shows(manager: &Manager, expected: &str) -> Result<bool> {
    let (scene, _) = view::render(manager).map_err(anyhow::Error::msg)?;
    Ok(scene
        .nodes()
        .values()
        .filter_map(|node| node.attrs.get("label")?.as_str())
        .any(|text| text.contains(expected)))
}

#[test]
fn font_guidance_depends_on_the_verified_app_name() -> Result<()> {
    let work = profile();
    let root = work.join("profile");
    let key = work.join("publisher.pub");
    cavetto_install::foundation::generate_key(&work.join("secret"), &key)
        .map_err(anyhow::Error::msg)?;
    signed(&work, 1)?;
    let manifest = work.join("app.js.manifest.json");
    let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    data["name"] = json!("Cavetto 笔记");
    fs::write(manifest, data.to_string())?;
    app::pack(&work, &work.join("secret"), &work.join("notes.cavetto"))?;

    let hint = "If you can't read the full app name";
    for (file, name, expected) in [
        ("v1.cavetto", "Journal", false),
        ("notes.cavetto", "Cavetto 笔记", cfg!(target_os = "linux")),
    ] {
        let mut manager = Manager::new(root.clone(), Some(&work.join(file)), Some(&key))?;
        assert!(!shows(&manager, hint)?);
        choose(&mut manager, "Verify package")?;
        assert!(shows(&manager, name)?);
        assert_eq!(shows(&manager, hint)?, expected);
        assert!(shows(&manager, "Check the full fingerprint")?);
        assert!(shows(&manager, "Trust and install")?);
        choose(&mut manager, "Cancel")?;
        assert!(Core::open_apps(&root)?.review_installation(APP)?.is_none());
    }
    fs::remove_dir_all(work)?;
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn clipboard_requires_explicit_consent_and_records_only_decisions() -> Result<()> {
    use cavetto_capability_gateway::PermissionState::{Denied, Granted, NotRequested};
    let work = profile();
    let root = work.join("profile");
    let key = work.join("publisher.pub");
    cavetto_install::foundation::generate_key(&work.join("secret"), &key)
        .map_err(anyhow::Error::msg)?;
    let (_, package) = signed_source(&work, 1, "void 0", &["clipboard"])?;
    let open = || Core::open_apps(&root);
    open()?.import_app(&package, &fs::read(key)?)?;
    {
        let mut core = open()?;
        let app = core.begin_trusted_app(APP)?;
        core.confirm_app(&app)?;
    }
    let permission = || -> Result<_> { Ok(open()?.review_app_access(APP, "clipboard")?.state()) };
    let history = || open()?.app_access_history(APP, "clipboard");
    let mut manager = Manager::new(root.clone(), None, None)?;
    choose(&mut manager, "Manage")?;
    choose(&mut manager, "Clipboard")?;
    choose(&mut manager, "Cancel")?;
    assert_eq!(permission()?, NotRequested);
    assert_eq!(history()?, json!([]));
    choose(&mut manager, "Clipboard")?;
    choose(&mut manager, "Allow clipboard")?;
    assert_eq!(permission()?, Granted);
    choose(&mut manager, "Manage")?;
    choose(&mut manager, "Clipboard")?;
    choose(&mut manager, "Block clipboard")?;
    assert_eq!(permission()?, Denied);
    let mut reopened = Manager::new(root.clone(), None, None)?;
    choose(&mut reopened, "Manage")?;
    choose(&mut reopened, "Clipboard")?;
    choose(&mut reopened, "Allow clipboard")?;
    assert_eq!(permission()?, Granted);
    let records = history()?;
    assert_eq!(records.as_array().unwrap().len(), 6);
    assert!(records
        .as_array()
        .unwrap()
        .iter()
        .all(|event| event["envelope"]["payload"]["scope_summary"] == "system_clipboard_text"));
    fs::remove_dir_all(work)?;
    Ok(())
}

#[test]
fn feed_settings_cancel_block_restart_and_restore_each_time() -> Result<()> {
    use cavetto_capability_gateway::PermissionState::{Denied, NotRequested};
    use cavetto_core::{
        execution::SourceGeneration,
        file_import::{feed_limit, LibraryError, LibraryRequest},
    };
    let work = profile();
    let root = work.join("profile");
    let key = work.join("publisher.pub");
    cavetto_install::foundation::generate_key(&work.join("secret"), &key)
        .map_err(anyhow::Error::msg)?;
    let (_, package) = signed_source(&work, 1, "void 0", &["file.picker"])?;
    let open = || Core::open_apps(&root);
    open()?.import_app(&package, &fs::read(key)?)?;
    let mut manager = Manager::new(root.clone(), None, None)?;
    choose(&mut manager, "Manage")?;
    assert!(!shows(&manager, "Feed requests")?);
    {
        let mut core = open()?;
        let app = core.begin_trusted_app(APP)?;
        core.confirm_app(&app)?;
    }
    choose(&mut manager, "Back")?;
    choose(&mut manager, "Manage")?;
    assert!(!shows(&manager, "Storage access")?);
    choose(&mut manager, "Feed requests")?;
    assert!(shows(&manager, "can ask you to choose a feed")?);
    choose(&mut manager, "Cancel")?;
    assert!(shows(&manager, "No permission changes")?);
    let picker = "file.picker";
    assert_eq!(
        open()?.review_app_access(APP, picker)?.state(),
        NotRequested
    );
    assert_eq!(open()?.app_access_history(APP, picker)?, json!([]));
    let stale = manager.library[0].review_access(&root, Permission::Feed)?;
    choose(&mut manager, "Feed requests")?;
    choose(&mut manager, "Block requests")?;
    assert!(shows(&manager, "Feed requests blocked")?);
    drop(manager);

    let mut manager = Manager::new(root.clone(), None, None)?;
    choose(&mut manager, "Manage")?;
    choose(&mut manager, "Feed requests")?;
    assert!(shows(&manager, "Feed requests are blocked")?);
    choose(&mut manager, "Cancel")?;
    assert_eq!(open()?.review_app_access(APP, picker)?.state(), Denied);
    {
        let app = open()?.begin_trusted_app(APP)?;
        let (owner, _) = SourceGeneration::prepare_installed(&app)?;
        assert!(matches!(
            LibraryRequest::begin_read_only(&owner, app.protected_profile().unwrap(), feed_limit),
            Err(LibraryError::Denied)
        ));
    }
    choose(&mut manager, "Feed requests")?;
    choose(&mut manager, "Allow requests")?;
    assert!(shows(&manager, "You choose a file each time")?);
    assert!(manager.library[0].apply(&root, stale).is_err());
    assert_eq!(
        open()?.review_app_access(APP, picker)?.state(),
        NotRequested
    );
    {
        let app = open()?.begin_trusted_app(APP)?;
        let (owner, _) = SourceGeneration::prepare_installed(&app)?;
        let gateway = owner.gateway();
        gateway
            .file_dialog_support(owner.subject().generation())
            .map_err(anyhow::Error::msg)?;
        assert!(
            !gateway
                .permissions()
                .evaluate(gateway.execution_context(), picker, None, None, false)
                .allowed
        );
    }

    let events = open()?.app_access_history(APP, picker)?;
    assert_eq!(events.as_array().unwrap().len(), 4);
    for (i, reason) in [
        "block_requested",
        "blocked",
        "restore_requested",
        "ask_each_time",
    ]
    .iter()
    .enumerate()
    {
        let event = &events[i]["envelope"];
        assert_eq!(event["origin"], json!({"actor":"user","channel":"host_ui"}));
        assert_eq!(event["payload"]["capability_id"], picker);
        assert_eq!(event["payload"]["reason"], *reason);
    }
    fs::remove_dir_all(work)?;
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires an isolated X11 desktop and private Freedesktop notification daemon"]
fn signed_notifications_follow_manager_decisions_and_audit() -> Result<()> {
    use cavetto_spidermonkey::{Bundle, Runtime};
    let work = profile();
    let root = work.join("profile");
    let key = work.join("publisher.pub");
    cavetto_install::foundation::generate_key(&work.join("secret"), &key)
        .map_err(anyhow::Error::msg)?;
    let source = r#"
      cavettoEmit(JSON.stringify([
        ["create", 1, "fragment", "", ""],
        ["create", 2, "text", "", "Reminder"],
        ["insert", 1, 2, null]
      ]));
      globalThis.__cavettoReceive = () => JSON.stringify(__cavettoCapabilityCall(
        "notifications", "send", JSON.stringify({title:"Synthetic reminder", body:"Test only"})
      ));
    "#;
    let (_, package) = signed_source(&work, 1, source, &["file.picker", "notifications"])?;
    let open = || Core::open_apps(&root);
    open()?.import_app(&package, &fs::read(key)?)?;
    let mut runtime =
        Runtime::new(work.join("vm"), Duration::from_secs(10)).map_err(anyhow::Error::msg)?;
    let mut send = || -> Result<serde_json::Value> {
        let mut core = open()?;
        let app = Arc::new(core.begin_trusted_app(APP)?);
        let bundle = Bundle::from_trusted_manifest(&app.manifest_json(), app.source.clone())
            .map_err(anyhow::Error::msg)?;
        let target = runtime
            .activate_signed_app(bundle, app.clone())
            .map_err(anyhow::Error::msg)?;
        if app.needs_confirmation {
            core.confirm_app(&app)?;
        }
        let result = runtime
            .message(target, &json!("test"))
            .map_err(anyhow::Error::msg)?;
        runtime.close(target).map_err(anyhow::Error::msg)?;
        Ok(result)
    };
    assert_eq!(send()?["status"], "denied");
    let mut manager = Manager::new(root.clone(), None, None)?;
    choose(&mut manager, "Manage")?;
    assert!(shows(&manager, "Feed requests")?);
    choose(&mut manager, "Notifications")?;
    choose(&mut manager, "Cancel")?;
    assert_eq!(send()?["status"], "denied");
    let history = || open()?.app_access_history(APP, "notifications");
    assert_eq!(history()?, json!([]));
    choose(&mut manager, "Notifications")?;
    choose(&mut manager, "Allow notifications")?;
    assert!(send()?["id"].as_u64().is_some_and(|id| id > 0));
    assert_eq!(history()?.as_array().unwrap().len(), 2);
    choose(&mut manager, "Manage")?;
    choose(&mut manager, "Notifications")?;
    choose(&mut manager, "Block notifications")?;
    assert_eq!(send()?["status"], "denied");
    let records = history()?;
    assert_eq!(records.as_array().unwrap().len(), 4);
    assert!(!records.to_string().contains("Synthetic reminder"));
    assert_eq!(
        records[3]["envelope"]["payload"]["scope_summary"],
        "desktop_notifications"
    );
    assert_eq!(open()?.app_access_history(APP, "file.picker")?, json!([]));
    drop(manager);
    drop(runtime);
    fs::remove_dir_all(work)?;
    Ok(())
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "requires an isolated session bus with an active notifications service"]
fn readding_notifications_after_rollback_requires_fresh_consent() -> Result<()> {
    use cavetto_capability_gateway::PermissionState::{Denied, Granted};
    let work = profile();
    let root = work.join("profile");
    let key = work.join("publisher.pub");
    cavetto_install::foundation::generate_key(&work.join("secret"), &key)
        .map_err(anyhow::Error::msg)?;
    let (_, initial) = signed(&work, 1)?;
    signed_source(&work, 2, "void 0", &["storage.app", "notifications"])?;
    let open = || Core::open_apps(&root);
    let confirm = || -> Result<()> {
        let mut core = open()?;
        let app = core.begin_trusted_app(APP)?;
        core.confirm_app(&app)?;
        Ok(())
    };
    let review = || -> Result<Manager> {
        let mut manager = Manager::new(root.clone(), Some(&work.join("v2.cavetto")), Some(&key))?;
        choose(&mut manager, "Verify package")?;
        assert!(shows(&manager, "New requests  ·  notifications")?);
        Ok(manager)
    };
    open()?.import_app(&initial, &fs::read(&key)?)?;
    confirm()?;
    choose(&mut review()?, "Trust and update")?;
    confirm()?;
    let mut manager = Manager::new(root.clone(), None, None)?;
    choose(&mut manager, "Manage")?;
    choose(&mut manager, "Notifications")?;
    choose(&mut manager, "Allow notifications")?;
    let permission =
        || -> Result<_> { Ok(open()?.review_app_access(APP, "notifications")?.state()) };
    assert_eq!(permission()?, Granted);
    choose(&mut manager, "Manage")?;
    choose(&mut manager, "Restore previous version")?;
    choose(&mut manager, "Restore previous version")?;
    assert_eq!(open()?.trusted_app_info(APP)?.version, 1);
    // A cancellation or stale confirmation must not touch the old grant.
    let saved = || -> Result<_> {
        let app = open()?.begin_trusted_app(APP)?;
        let (owner, _) = cavetto_core::execution::SourceGeneration::prepare_installed(&app)?;
        let gateway = owner.gateway();
        Ok(gateway.permissions().decision_time("notifications"))
    };
    let before = saved()?.unwrap();
    choose(&mut review()?, "Cancel")?;
    let mut stale = review()?;
    open()?.set_app_enabled(APP, false)?;
    open()?.set_app_enabled(APP, true)?;
    assert!(choose(&mut stale, "Trust and update").is_err());
    assert_eq!(saved()?.as_deref(), Some(before.as_str()));
    choose(&mut review()?, "Trust and update")?;
    confirm()?;
    assert_eq!(permission()?, Denied);
    let mut manager = Manager::new(root.clone(), None, None)?;
    choose(&mut manager, "Manage")?;
    choose(&mut manager, "Notifications")?;
    choose(&mut manager, "Allow notifications")?;
    assert_eq!(permission()?, Granted);
    // Continuous declarations keep the user's explicit choice.
    signed_source(&work, 3, "void 0", &["storage.app", "notifications"])?;
    let mut next = Manager::new(root.clone(), Some(&work.join("v3.cavetto")), Some(&key))?;
    choose(&mut next, "Verify package")?;
    choose(&mut next, "Trust and update")?;
    confirm()?;
    assert_eq!(permission()?, Granted);
    fs::remove_dir_all(work)?;
    Ok(())
}

#[test]
fn failed_launch_suggests_closing_an_existing_window_before_retry() -> Result<()> {
    let work = profile();
    let root = work.join("profile");
    let key = work.join("publisher.pub");
    cavetto_install::foundation::generate_key(&work.join("secret"), &key)
        .map_err(anyhow::Error::msg)?;
    let (_, package) = signed_source(&work, 1, "void 0", &["storage.app"])?;
    let file = {
        let mut core = Core::open_apps(&root)?;
        core.import_app(&package, &fs::read(key)?)?;
        let installed = core.begin_trusted_app(APP)?;
        core.confirm_app(&installed)?;
        installed.sandbox_dir.join("note")
    };
    fs::write(&file, "keep")?;
    let mut manager = Manager::new(root.clone(), None, None)?;
    let app = manager.library[0].info.as_ref().context("Expected a verified app")?;
    // The unit-test executable rejects the native app arguments. Observe that
    // failed exit through the same managed handle the Manager polls.
    let mut child = ManagedApp::open(&root, &app.id, &app.digest)?;
    let deadline = Instant::now() + Duration::from_secs(5);
    let exit = loop {
        if let Some(exit) = child.poll_exit()? {
            break exit;
        }
        ensure!(Instant::now() < deadline, "The test child did not exit");
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(!exit.status.success());
    manager.children.insert(APP.into(), child);

    let error = manager.poll().unwrap_err();
    manager.fault(&error);
    assert!(manager.error);
    assert!(shows(&manager, "failed to start or closed unexpectedly")?);
    assert!(shows(
        &manager,
        "If already open, close its window and try again"
    )?);
    assert!(!shows(&manager, "Check the selected version")?);
    assert!(manager.children.is_empty());
    assert_eq!(manager.library[0].status.id, APP);
    assert_eq!(fs::read_to_string(file)?, "keep");
    fs::remove_dir_all(work)?;
    Ok(())
}
