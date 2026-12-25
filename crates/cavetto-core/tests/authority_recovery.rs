//! FTR-ECO-005: a failed launch rolls back data, not the user's denial.
//! Real signed Core installation. Process exit substitutes for a failed Host trial.
use cavetto_capability_gateway::PermissionState::Denied;
use cavetto_core::{
    app::{self, AppError},
    execution::SourceGeneration,
    storage::UninstallLevel,
    Core,
};
use cavetto_install::{sha256, SigningKey};
use ring::{rand::SystemRandom, signature::Ed25519KeyPair};
use serde_json::json;
use std::{error::Error, fs, io, path::Path, process::Command};

const ID: &str = "org.example.recovery";
const CAP: &str = "storage.app";
const CHILD: &str = "CAVETTO_TEST_UNCONFIRMED_PROFILE";

fn release(dir: &Path, version: u64) -> Vec<u8> {
    let source = format!("globalThis.version = {version};");
    let digest = sha256(source.as_bytes());
    let metadata = json!({
        "artifact_id": ID, "name":"Recovery", "version":version, "capabilities":[CAP],
        "artifact_digest":digest, "code_revision":format!("rev-{}", &digest[..12]),
        "framework":"solid", "build_profile":"release", "artifact_format":"source_js",
        "sourcemap_file":null, "sourcemap_digest":null,
        "modules":[{"module_id":"src/main.tsx","digest":digest,
                    "hmr_accepted":false,"state_policy":"preserve"}]
    });
    fs::write(dir.join("app.js"), source).unwrap();
    fs::write(dir.join("app.js.manifest.json"), metadata.to_string()).unwrap();
    let archive = dir.join(format!("{version}.cavetto"));
    app::pack(dir, &dir.join("publisher.pk8"), &archive).unwrap();
    app::read_package(&archive).unwrap()
}

fn invalid_owner(error: AppError) {
    let cause = error.source().unwrap().downcast_ref::<io::Error>().unwrap();
    assert_eq!(cause.kind(), io::ErrorKind::InvalidData);
    assert!(matches!(error, AppError::Io(_)));
}

#[test]
fn retained_authority_after_exit() {
    let key = json!({"key":"draft"});
    if let Some(dir) = std::env::var_os(CHILD) {
        let mut core = Core::open_apps(Path::new(&dir)).unwrap();
        let trial = core.begin_trusted_app(ID).unwrap();
        assert!(trial.needs_confirmation);
        assert_eq!(trial.info.version, 2);
        let (owner, api) = SourceGeneration::prepare_installed(&trial).unwrap();
        assert_eq!(api.invoke(CAP, "get", &key).unwrap()["value"], "stable");
        api.invoke(CAP, "set", &json!({"key":"draft","value":"partial"}))
            .unwrap();
        assert_eq!(api.invoke(CAP, "get", &key).unwrap()["value"], "partial");
        owner
            .gateway()
            .revoke(owner.subject().generation(), CAP)
            .unwrap();
        assert!(api.invoke(CAP, "get", &key).is_err());
        // Leave the live generation and the unconfirmed trial without Drop.
        std::process::exit(73);
    }

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let root = dir.join("profile");
    let open = || Core::open_apps(&root).unwrap();
    let document = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    let publisher = SigningKey::from_pkcs8(document.as_ref()).unwrap();
    fs::write(dir.join("publisher.pk8"), document.as_ref()).unwrap();
    let public = publisher.public_key();
    let v2 = release(dir, 2);
    let original = {
        let mut core = open();
        core.import_app(&release(dir, 1), public).unwrap();
        let app = core.begin_trusted_app(ID).unwrap();
        core.confirm_app(&app).unwrap();
        let (_owner, api) = SourceGeneration::prepare_installed(&app).unwrap();
        api.invoke(CAP, "set", &json!({"key":"draft","value":"stable"}))
            .unwrap();
        app.installation.clone()
    };
    open().import_app(&v2, public).unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "retained_authority_after_exit", "--nocapture"])
        .env(CHILD, &root)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(73));

    println!("v2 exited unconfirmed (73) after write and revoke");
    let mut core = open();
    {
        let restored = core.begin_trusted_app(ID).unwrap();
        assert_eq!(restored.info.version, 1);
        assert!(!restored.needs_confirmation);
        assert_eq!(restored.installation, original);
        let (_owner, api) = SourceGeneration::prepare_installed(&restored).unwrap();
        assert!(api.invoke(CAP, "get", &key).is_err());
    }
    assert_eq!(core.review_app_access(ID, CAP).unwrap().state(), Denied);
    println!("v1 recovered with same installation and denial");
    let authority = core.app_sandbox_dir(ID).unwrap();
    let owner = authority.join("grant-owner");
    let grants = authority.join("grants.json");
    let marker = fs::read(&grants).unwrap();
    assert_eq!(fs::read_to_string(&owner).unwrap(), original);
    fs::write(&owner, [0xff]).unwrap();
    invalid_owner(core.review_app_access(ID, CAP).unwrap_err());
    assert_eq!(fs::read(&grants).unwrap(), marker);
    fs::write(&owner, &original).unwrap();
    core.uninstall_tiered(ID, UninstallLevel::RetainAppData)
        .unwrap();
    drop(core);

    fs::write(&owner, [0xff]).unwrap();
    invalid_owner(open().import_app(&v2, public).unwrap_err());
    assert_eq!(fs::read(&owner).unwrap(), [0xff]);
    assert_eq!(fs::read(&grants).unwrap(), marker);
    assert!(open().begin_trusted_app(ID).is_err());
    fs::write(&owner, &original).unwrap();
    let mut core = open();
    core.import_app(&v2, public).unwrap();
    let app = core.begin_trusted_app(ID).unwrap();
    assert_ne!(app.installation, original);
    assert_eq!(fs::read_to_string(&owner).unwrap(), app.installation);
    core.confirm_app(&app).unwrap();
    let (generation, api) = SourceGeneration::prepare_installed(&app).unwrap();
    assert_eq!(api.invoke(CAP, "get", &key).unwrap()["value"], "stable");

    println!("owner read failures preserved both IO causes; reinstall rebound and read stable");
    // An app sees the same stable error for unreadable, malformed and
    // unwritable stores. Check the distinct disk outcomes independently.
    const UNAVAILABLE: &str = "STORAGE_ERROR: app store unavailable";
    let storage = app.sandbox_dir.join("storage");
    let store = storage.join("kv.json");
    let saved = fs::read(&store).unwrap();
    let edit = json!({"key":"draft","value":"must not persist"});
    let backup = storage.join("saved.json");
    fs::rename(&store, &backup).unwrap();
    fs::create_dir(&store).unwrap();
    for (action, args) in [("get", &key), ("set", &edit)] {
        assert_eq!(api.invoke(CAP, action, args).unwrap_err(), UNAVAILABLE);
        assert!(store.is_dir());
        assert_eq!(fs::read(&backup).unwrap(), saved);
    }
    fs::remove_dir(&store).unwrap();
    fs::rename(&backup, &store).unwrap();
    fs::write(&store, b"{").unwrap();
    for (action, args) in [("get", &key), ("set", &edit)] {
        assert_eq!(api.invoke(CAP, action, args).unwrap_err(), UNAVAILABLE);
        assert_eq!(fs::read(&store).unwrap(), b"{");
    }
    fs::write(&store, &saved).unwrap();
    let lock = storage.join("kv.lock");
    fs::rename(&lock, storage.join("saved.lock")).unwrap();
    fs::create_dir(&lock).unwrap();
    assert_eq!(api.invoke(CAP, "set", &edit).unwrap_err(), UNAVAILABLE);
    assert_eq!(fs::read(&store).unwrap(), saved);
    fs::remove_dir(&lock).unwrap();
    fs::rename(storage.join("saved.lock"), &lock).unwrap();
    drop(api);
    drop(generation);
    drop(app);
    drop(core);
    let reopened = open().begin_trusted_app(ID).unwrap();
    assert_eq!(reopened.info.version, 2);
    assert!(!reopened.needs_confirmation);
    let (_owner, api) = SourceGeneration::prepare_installed(&reopened).unwrap();
    println!("storage read, parse and write errors rejected; reopened confirmed v2");
    assert_eq!(api.invoke(CAP, "get", &key).unwrap()["value"], "stable");
}
