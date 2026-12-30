//! Selection, availability and tombstone behavior through the public host API.
use cavetto_core::storage::{StorageSpaces, UninstallLevel};
use cavetto_core::Core;
use std::fs;
use tempfile::tempdir;

const APP: &str = "org.example.notes";

fn install(core: &mut Core, id: &str, version: u64) {
    let payload = format!("release-{version}");
    let digest = cavetto_install::sha256(payload.as_bytes());
    core.install(id, "trusted", version, 1, payload.as_bytes(), &digest)
        .unwrap();
}

#[test]
fn confirmations_pin_exact_installations_and_retained_data_across_reopens() {
    let dir = tempdir().unwrap();
    let open = || Core::open_spaces(StorageSpaces::unified(dir.path())).unwrap();
    let mut core = open();
    assert!(core.review_installation(APP).unwrap().is_none());
    assert!(core.review_installation("../bad").is_err());
    install(&mut core, APP, 1);
    let first = core.review_installation(APP).unwrap().unwrap();
    drop(core);

    let mut core = open();
    let current = |core: &Core| core.review_installation(APP).unwrap().unwrap();
    assert!(first == current(&core));
    install(&mut core, "org.example.mail", 1);
    assert!(first == current(&core));
    core.uninstall_tiered(APP, UninstallLevel::RetainAppData)
        .unwrap();
    let retired = current(&core);
    drop(core);
    let mut core = open();
    assert!(retired == current(&core));

    install(&mut core, APP, 1);
    assert_eq!(first.status(), current(&core).status());
    assert!(first != current(&core));
    let relaunched = core.activate(APP, |_| Ok(())).unwrap();
    fs::write(core.data_dir(&relaunched).unwrap().join("note"), "new").unwrap();
    core.uninstall_tiered(APP, UninstallLevel::RetainAppData)
        .unwrap();
    assert_eq!(retired.status(), current(&core).status());
    assert!(retired != current(&core));
}

#[test]
fn disabled_install_stays_stopped_across_restart_and_update_and_keeps_data() {
    let dir = tempdir().unwrap();
    let spaces = StorageSpaces::unified(dir.path());
    let mut core = Core::open_spaces(spaces.clone()).unwrap();
    assert_eq!(core.install_status(APP).unwrap(), None);
    assert!(core.install_status("../bad").is_err());
    assert!(core.set_app_enabled(APP, false).is_err());
    install(&mut core, APP, 1);
    install(&mut core, "org.example.mail", 1);
    let live = core.activate(APP, |_| Ok(())).unwrap();
    let other = core.activate("org.example.mail", |_| Ok(())).unwrap();
    fs::write(core.data_dir(&live).unwrap().join("draft"), b"keep").unwrap();

    let stopped = core.set_app_enabled(APP, false).unwrap();
    assert!(stopped.installed);
    assert!(!stopped.enabled);
    assert!(!live.is_live());
    assert!(other.is_live());
    assert!(core.gateway(&live).is_err());
    assert_eq!(core.set_app_enabled(APP, false).unwrap(), stopped);
    drop(core);

    let mut core = Core::open_spaces(spaces).unwrap();
    assert_eq!(core.install_status(APP).unwrap(), Some(stopped));
    assert!(core.activate(APP, |_| panic!("disabled app ran")).is_err());
    install(&mut core, APP, 2);
    assert!(core
        .activate(APP, |_| panic!("disabled update ran"))
        .is_err());
    let enabled = core.set_app_enabled(APP, true).unwrap();
    assert!(enabled.enabled);
    assert_eq!(enabled.version, Some(2));
    assert_eq!(enabled.previous, Some(1));
    assert_eq!(enabled.highest, 2);
    assert!(core.subject(APP).is_err());
    let resumed = core.activate(APP, |_| Ok(())).unwrap();
    assert_eq!(resumed.installation(), live.installation());
    assert_ne!(resumed.generation(), live.generation());
    assert_eq!(
        fs::read(core.data_dir(&resumed).unwrap().join("draft")).unwrap(),
        b"keep"
    );

    core.uninstall_tiered(APP, UninstallLevel::RetainAppData)
        .unwrap();
    let list = core.installations().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].id, "org.example.mail");
    assert_eq!(list[1].id, APP);
    assert!(!list[1].installed);
    assert!(!list[1].enabled);
    assert!(list[1].sandbox_retained);
    assert_eq!(list[1].version, None);
    assert_eq!(list[1].highest, 2);
    assert_eq!(core.install_status(APP).unwrap().as_ref(), Some(&list[1]));
    assert!(core.set_app_enabled(APP, true).is_err());

    install(&mut core, APP, 2);
    core.uninstall_tiered(APP, UninstallLevel::DeleteAppData)
        .unwrap();
    let deleted = core.install_status(APP).unwrap().unwrap();
    assert!(!deleted.sandbox_retained);
    assert_eq!(deleted.highest, 2);
}

#[cfg(unix)]
#[test]
fn unavailable_inventory_is_never_a_first_install() {
    use std::os::unix::fs::symlink;
    let root = tempdir().unwrap();
    let mut core = Core::open_spaces(StorageSpaces::unified(root.path())).unwrap();
    install(&mut core, APP, 1);
    let original = core.install_status(APP).unwrap().unwrap();
    let installs = core.spaces().system_root.join("installs");
    let parked = installs.with_file_name("parked");
    let unavailable = || {
        assert!(core.install_status(APP).is_err());
        assert!(core.review_installation("org.example.mail").is_err());
        assert!(core.installation_inventory().is_err());
    };

    fs::rename(&installs, &parked).unwrap();
    unavailable();
    fs::create_dir(&installs).unwrap();
    unavailable();
    fs::remove_dir(&installs).unwrap();
    symlink(&parked, &installs).unwrap();
    unavailable();
    fs::remove_file(&installs).unwrap();
    fs::rename(parked, installs).unwrap();

    assert_eq!(core.install_status(APP).unwrap(), Some(original));
    assert!(core
        .review_installation("org.example.mail")
        .unwrap()
        .is_none());
    assert_eq!(core.installation_inventory().unwrap().entries.len(), 1);
}

#[test]
fn missing_install_metadata_is_not_confused_with_a_new_application() {
    let dir = tempdir().unwrap();
    let spaces = StorageSpaces::unified(dir.path());
    let mut core = Core::open_spaces(spaces.clone()).unwrap();
    install(&mut core, APP, 1);
    install(&mut core, "org.example.mail", 1);
    drop(core);
    let path = spaces
        .system_root
        .join("installs")
        .join(cavetto_install::sha256(APP.as_bytes()))
        .join("record.json");
    fs::remove_file(path).unwrap();
    let core = Core::open_spaces(spaces).unwrap();
    assert!(core.install_status(APP).is_err());
    assert!(core.installations().is_err());
    assert!(core.install_status("org.example.mail").unwrap().is_some());
    let inventory = core.installation_inventory().unwrap();
    assert_eq!(inventory.unavailable, 1);
    assert_eq!(inventory.entries.len(), 1);
    assert_eq!(inventory.entries[0].id, "org.example.mail");
}
