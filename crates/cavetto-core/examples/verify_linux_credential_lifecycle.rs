//! Spec: docs/specs/capability-and-platform.md, docs/specs/runtime-and-core.md.
//! Run only via tools/e2e/run-linux-credentials.sh with an isolated GNOME keyring.

use cavetto_capability_gateway::GrantScope;
use cavetto_core::{
    package::Manifest,
    storage::{CleanupScope, StorageSpaces, UninstallLevel},
    Core, Subject,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{env, path::PathBuf, process::Command};
use uuid::Uuid;

const APP: &str = "org.example.credentials";
const OTHER: &str = "org.example.notes";
const SECURE: &str = "credentials.secure";
const STORAGE: &str = "storage.app";

fn main() {
    let phase = env::args().nth(1).expect("missing test phase");
    let home = PathBuf::from(env::var_os("HOME").expect("test HOME"));
    assert!(home.join(".cavetto-keyring-fixture").is_file());
    assert_eq!(PathBuf::from(env::var_os("TMPDIR").unwrap()), home);
    let fixture = env::var("CAVETTO_KEYRING_FIXTURE").expect("use run-linux-credentials.sh");
    if phase == "offline" {
        assert_eq!(fixture, "missing");
        assert_eq!(
            env::var("DBUS_SESSION_BUS_ADDRESS").unwrap(),
            format!("unix:path={}/not-a-bus", home.display())
        );
    } else {
        // A caller must prove this bus is owned by its disposable daemon.
        let pid = fixture.parse::<u32>().unwrap();
        let owner = Command::new("gdbus")
            .args([
                "call",
                "--session",
                "--dest",
                "org.freedesktop.DBus",
                "--object-path",
                "/org/freedesktop/DBus",
                "--method",
                "org.freedesktop.DBus.GetConnectionUnixProcessID",
                "org.freedesktop.secrets",
            ])
            .output()
            .unwrap();
        assert!(owner.status.success());
        assert_eq!(
            String::from_utf8(owner.stdout).unwrap().trim(),
            format!("(uint32 {pid},)")
        );
    }
    let spaces = StorageSpaces::unified(&home.join("lifecycle"));
    match phase.as_str() {
        "prepare" => prepare(&spaces),
        "offline" => offline(&spaces),
        "recover" => recover(&spaces),
        _ => panic!("unknown test phase"),
    }
}

fn install(core: &mut Core, app: &str, version: u64) -> Result<(), String> {
    let mut manifest = Manifest::new(app, "fixture-publisher", version, 1);
    manifest.capabilities.push(STORAGE.into());
    if app == APP {
        manifest.capabilities.push(SECURE.into());
    }
    let bytes = manifest.pack(b"fixture")?;
    let pin = format!("{:x}", Sha256::digest(&bytes));
    core.import_package(&bytes, &pin)?;
    Ok(())
}

fn activate(core: &mut Core, app: &str) -> Subject {
    core.activate(app, |release| {
        assert_eq!(release.artifact, b"fixture");
        Ok(())
    })
    .unwrap()
}

fn grant(core: &Core, subject: &Subject) {
    core.gateway(subject)
        .unwrap()
        .grant(subject.generation(), SECURE, GrantScope::Persistent)
        .unwrap();
}

fn get(core: &Core, subject: &Subject, capability: &str) -> Result<Value, String> {
    core.gateway(subject)?.invoke(
        subject.generation(),
        capability,
        "get",
        &json!({"key":"entry"}),
    )
}

fn put(core: &Core, subject: &Subject, capability: &str, value: &str) {
    core.gateway(subject)
        .unwrap()
        .invoke(
            subject.generation(),
            capability,
            "set",
            &json!({"key":"entry", "value": value}),
        )
        .unwrap();
}

fn check_inventory(core: &Core, state: &str, on_disk: bool) {
    let inventory = core.storage_usage().unwrap();
    let sandbox = inventory
        .app_sandboxes
        .iter()
        .find(|item| item.app == APP)
        .unwrap();
    assert_eq!(sandbox.install_state, state);
    assert_eq!(
        PathBuf::from(&sandbox.sandbox_dir).try_exists().unwrap(),
        on_disk
    );
}

fn prepare(spaces: &StorageSpaces) {
    let mut core = Core::open_spaces(spaces.clone()).unwrap();
    install(&mut core, OTHER, 1).unwrap();
    let other = activate(&mut core, OTHER);
    assert!(core
        .gateway(&other)
        .unwrap()
        .grant(other.generation(), SECURE, GrantScope::Persistent)
        .is_err());
    put(&core, &other, STORAGE, "separate");
    install(&mut core, APP, 1).unwrap();
    let first = activate(&mut core, APP);
    assert!(get(&core, &first, SECURE).is_err());
    grant(&core, &first);
    let secret = Uuid::new_v4().to_string();
    put(&core, &first, SECURE, &secret);
    put(&core, &first, STORAGE, "retained");
    drop(core);

    let mut core = Core::open_spaces(spaces.clone()).unwrap();
    let restarted = activate(&mut core, APP);
    assert!(get(&core, &restarted, SECURE).unwrap()["value"] == secret);
    install(&mut core, APP, 2).unwrap();
    assert!(get(&core, &restarted, SECURE).is_err());
    let update = activate(&mut core, APP);
    assert_eq!(first.installation(), update.installation());
    assert!(get(&core, &update, SECURE).unwrap()["value"] == secret);
    core.uninstall_tiered(APP, UninstallLevel::RetainAppData)
        .unwrap();
    check_inventory(&core, "uninstalled_retained", true);
    install(&mut core, APP, 2).unwrap();
    let new = activate(&mut core, APP);
    assert_ne!(new.installation(), first.installation());
    assert!(get(&core, &new, SECURE).is_err());
    assert_eq!(get(&core, &new, STORAGE).unwrap()["value"], "retained");
    grant(&core, &new);
    assert_eq!(get(&core, &new, SECURE).unwrap()["present"], false);
    put(&core, &new, SECURE, &Uuid::new_v4().to_string());
    println!("Core preserved grants across restart and update, not across reinstall");
}

fn offline(spaces: &StorageSpaces) {
    let mut core = Core::open_spaces(spaces.clone()).unwrap();
    let error = core
        .uninstall_tiered(APP, UninstallLevel::DeleteAppData)
        .unwrap_err();
    assert!(error.contains("cleanup pending") && error.contains("UNSUPPORTED_CAPABILITY"));
    check_inventory(&core, "uninstalled_cleanup_pending", true);
    assert!(core.activate(APP, |_| Ok(())).is_err());
    drop(core);

    let mut core = Core::open_spaces(spaces.clone()).unwrap();
    assert!(!core.recovery_issues().is_empty());
    assert!(install(&mut core, APP, 3).is_err());
    check_inventory(&core, "uninstalled_cleanup_pending", true);
    let other = activate(&mut core, OTHER);
    assert_eq!(get(&core, &other, STORAGE).unwrap()["value"], "separate");
    put(&core, &other, STORAGE, "available offline");
    println!("Core held offline deletion for retry and kept a separate storage-only app usable");
}

fn recover(spaces: &StorageSpaces) {
    let mut core = Core::open_spaces(spaces.clone()).unwrap();
    assert!(core.recovery_issues().is_empty());
    check_inventory(&core, "uninstalled_deleted", false);
    let status = core.install_status(APP).unwrap().unwrap();
    assert!(!status.installed && !status.sandbox_retained);
    let other = activate(&mut core, OTHER);
    assert_eq!(
        get(&core, &other, STORAGE).unwrap()["value"],
        "available offline"
    );
    install(&mut core, APP, 3).unwrap();
    let new = activate(&mut core, APP);
    assert!(get(&core, &new, SECURE).is_err());
    assert!(get(&core, &new, STORAGE).unwrap()["value"].is_null());
    grant(&core, &new);
    assert_eq!(get(&core, &new, SECURE).unwrap()["present"], false);
    put(&core, &new, SECURE, &Uuid::new_v4().to_string());
    core.uninstall_tiered(APP, UninstallLevel::RetainAppData)
        .unwrap();
    core.cleanup_storage(CleanupScope::RetainedAppSandbox {
        app: APP.to_owned(),
    })
    .unwrap();
    check_inventory(&core, "uninstalled_deleted", false);
    println!("Core completed pending deletion and purged an explicitly cleared retained sandbox");
}
