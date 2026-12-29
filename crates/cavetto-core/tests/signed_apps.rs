//! Independent publisher/host contracts. Launch acknowledgements in this suite
//! exercise the state machine. Real frame confirmation belongs to the Host E2E.
use cavetto_core::{
    app::{self, InstalledApp},
    execution::{ConfirmedReadError, Execution, SourceGeneration},
    install::AppCatalog,
    package::Manifest,
    storage::{CleanupScope, UninstallLevel},
    Core,
};
use cavetto_install::sha256;
use ring::{rand::SystemRandom, signature::Ed25519KeyPair};
use serde_json::{json, Value};
use std::{fs, path::PathBuf};
use tempfile::{tempdir, TempDir};

const ID: &str = "org.example.notes";
const OTHER: &str = "org.example.mail";
const SOURCE: &str = "throw Error('打包和安装不执行源码');\n";

struct Publisher {
    dir: TempDir,
    secret: PathBuf,
    public: Vec<u8>,
}

impl Publisher {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        let document = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let secret = dir.path().join("publisher.pk8");
        let key = cavetto_install::SigningKey::from_pkcs8(document.as_ref()).unwrap();
        fs::write(&secret, document.as_ref()).unwrap();
        let public = dir.path().join("publisher.pub");
        fs::write(&public, key.public_key()).unwrap();
        Self {
            dir,
            secret,
            public: app::read_public_key(&public).unwrap(),
        }
    }

    fn sidecar(&self, id: &str, version: u64) -> Value {
        let digest = sha256(SOURCE.as_bytes());
        json!({
            "artifact_id": id, "name": "随手记", "version": version,
            "capabilities": ["storage.app"], "artifact_digest": digest,
            "code_revision": format!("rev-{}", &digest[..12]),
            "framework": "solid", "build_profile": "release", "artifact_format": "source_js",
            "sourcemap_file": null, "sourcemap_digest": null,
            "modules": [{"module_id":"src/main.tsx", "digest":digest,
                         "hmr_accepted":false, "state_policy":"preserve"}]
        })
    }

    fn build(&self, metadata: Value) {
        fs::write(self.dir.path().join("app.js"), SOURCE).unwrap();
        fs::write(
            self.dir.path().join("app.js.manifest.json"),
            metadata.to_string(),
        )
        .unwrap();
    }

    fn package(&self, id: &str, version: u64) -> Vec<u8> {
        self.package_with_sidecar(id, version, self.sidecar(id, version))
    }

    fn package_with_sidecar(&self, id: &str, version: u64, metadata: Value) -> Vec<u8> {
        self.build(metadata);
        let path = self.dir.path().join(format!("{id}-{version}.cavetto"));
        let info = app::pack(self.dir.path(), &self.secret, &path).unwrap();
        assert_eq!(info.publisher, sha256(&self.public));
        assert_eq!(info.id, id);
        assert_eq!(info.name, "随手记");
        assert_eq!(info.version, version);
        let bytes = app::read_package(&path).unwrap();
        assert_eq!(info.digest, sha256(&bytes));
        assert_eq!(app::verify(&bytes, &self.public).unwrap(), info);
        bytes
    }
}

fn endpoint(app: &InstalledApp) -> (SourceGeneration, Execution) {
    SourceGeneration::prepare_installed(app).unwrap()
}

#[test]
fn packaging_requires_a_bound_sdk_release_and_never_overwrites_files() {
    let p = Publisher::new();
    let valid = p.sidecar(ID, 1);
    let dest = p.dir.path().join("app.cavetto");
    let pack = || app::pack(p.dir.path(), &p.secret, &dest);
    for (key, value) in [
        ("artifact_id", json!("shell")),
        ("artifact_id", json!("org..app")),
        ("artifact_id", json!("org.app-")),
        ("artifact_id", json!("org.-app")),
        ("artifact_id", json!("org.Cavetto")),
        ("artifact_id", json!("org../path")),
        ("artifact_id", json!(format!("org.{}", "a".repeat(125)))),
        ("version", json!(0)),
        ("version", json!(9_007_199_254_740_992_u64)),
        ("name", json!(" \u{feff}")),
        ("name", json!("a\t")),
        ("name", json!("字".repeat(81))),
        ("capabilities", json!(["storage.app", "storage.app"])),
        ("capabilities", json!(["os.health"])),
        ("installation", json!("forged-authority")),
        ("build_profile", json!("debug")),
        ("framework", json!("foundation")),
        ("artifact_format", json!("bytecode")),
        ("artifact_digest", json!("0".repeat(64))),
        ("code_revision", json!("other")),
        ("sourcemap_file", json!("app.js.map")),
    ] {
        let mut bad = valid.clone();
        bad[key] = value.clone();
        p.build(bad);
        assert!(pack().is_err(), "{key} = {value}");
        assert!(!dest.exists());
    }
    let mut bad_module = valid.clone();
    bad_module["modules"][0]["module_id"] = json!("../outside.ts");
    p.build(bad_module);
    assert!(pack().is_err());
    p.build(valid.clone());
    fs::write(p.dir.path().join("app.js"), b"replaced after build").unwrap();
    assert!(pack().is_err());
    let mut minimal = valid;
    minimal["capabilities"] = json!([]);
    p.build(minimal);
    let original = fs::read(&p.secret).unwrap();
    assert!(app::pack(p.dir.path(), &p.secret, &p.secret).is_err());
    assert_eq!(fs::read(&p.secret).unwrap(), original);
    assert!(pack().unwrap().capabilities.is_empty());
    let bytes = fs::read(&dest).unwrap();
    assert!(pack().is_err());
    assert_eq!(fs::read(&dest).unwrap(), bytes);
    assert!(app::read_public_key(&dest).is_err());
    fs::File::create(&dest)
        .unwrap()
        .set_len(app::MAX_PACKAGE_BYTES as u64 + 1)
        .unwrap();
    assert!(app::read_package(&dest).is_err());
}

#[test]
fn confirmed_http_read_preserves_the_ordinary_installation_declaration_boundary() {
    use cavetto_capability_gateway::{GrantScope, CAP_NET_HTTP};

    let publisher = Publisher::new();
    let root = tempdir().unwrap();
    let mut core = Core::open_apps(root.path()).unwrap();
    let package = publisher.package(ID, 1);
    core.import_app(&package, &publisher.public).unwrap();
    let installed = core.begin_trusted_app(ID).unwrap();
    core.confirm_app(&installed).unwrap();
    let (owner, execution) = endpoint(&installed);
    let resource = "https://example.org/synthetic";
    assert!(!owner.declares(CAP_NET_HTTP));
    // A lower-level host grant must not substitute for a manifest declaration.
    let gateway = owner.gateway();
    let generation = owner.subject().generation();
    gateway
        .grant(
            generation,
            CAP_NET_HTTP,
            GrantScope::HostLocked {
                hosts: vec!["example.org".into()],
            },
        )
        .unwrap();
    assert_eq!(
        owner.review_http_read(resource).unwrap_err(),
        ConfirmedReadError::Denied
    );
    // This ticket is a trusted Gateway fixture, not an installed App approval.
    let request = gateway
        .review_http_read(generation, resource)
        .unwrap()
        .confirm()
        .unwrap();
    assert_eq!(
        execution.read_confirmed_http(&request, resource).unwrap_err(),
        ConfirmedReadError::Denied
    );
    assert_eq!(
        execution.cancel_confirmed_http_read(&request).unwrap_err(),
        ConfirmedReadError::Denied
    );
    assert!(gateway
        .cancel_confirmed_http_read(generation, &request)
        .unwrap());
}

// The fixture uses real signing, installation, and the native installed owner,
// with no app VM or transport started.
#[test]
fn installed_resource_review_v1_requires_a_grant_and_the_exact_approved_resource() {
    use cavetto_capability_gateway::{GrantScope, CAP_NET_HTTP};
    use std::sync::Arc;

    const RESOURCE: &str = "https://review.example.invalid/registered-a";
    const OTHER_RESOURCE: &str = "https://review.example.invalid/registered-b";

    let publisher = Publisher::new();
    let root = tempdir().unwrap();
    let mut core = Core::open_apps(root.path()).unwrap();
    let grant = |owner: &SourceGeneration| {
        owner
            .gateway()
            .grant(
                owner.subject().generation(),
                CAP_NET_HTTP,
                GrantScope::HostLocked {
                    hosts: vec!["review.example.invalid".into()],
                },
            )
            .unwrap();
    };

    let mut old = publisher.sidecar(OTHER, 2);
    old["capabilities"] = json!(["file.picker"]);
    let legacy = publisher.package_with_sidecar(OTHER, 2, old);
    core.import_app(&legacy, &publisher.public).unwrap();
    let legacy = core.begin_trusted_app(OTHER).unwrap();
    core.confirm_app(&legacy).unwrap();
    let (legacy, _) = endpoint(&legacy);
    grant(&legacy);
    assert!(!legacy.declares_resource_review_v1());
    assert_eq!(
        legacy.review_http_read(RESOURCE).unwrap_err(),
        ConfirmedReadError::Denied
    );

    let mut metadata = publisher.sidecar(ID, 2);
    metadata["capabilities"] = json!(["file.picker"]);
    metadata["resourceReview"] = json!({"version":1});
    let package = publisher.package_with_sidecar(ID, 2, metadata);
    core.import_app(&package, &publisher.public).unwrap();
    let installed = core.begin_trusted_app(ID).unwrap();
    core.confirm_app(&installed).unwrap();
    let (mut owner, execution) = endpoint(&installed);
    assert!(owner.declares_resource_review_v1());
    assert_eq!(
        owner.review_http_read(RESOURCE).unwrap_err(),
        ConfirmedReadError::Denied
    );
    grant(&owner);

    let gateway = owner.gateway();
    let generation = owner.subject().generation();
    let reviewed = owner.review_http_read(RESOURCE).unwrap();
    assert_eq!(reviewed.resource(), RESOURCE);
    // A trusted refusal drops the review without queueing a read.
    drop(reviewed);
    assert_eq!(gateway.permissions().generation_handle_count(generation), 0);

    let reviewed = owner.review_http_read(RESOURCE).unwrap();
    let confirmed = Arc::new(reviewed.confirm().unwrap());
    assert_ne!(confirmed.id(), uuid::Uuid::nil());
    // The app endpoint still needs its legacy network declaration.
    assert_eq!(
        execution.read_confirmed_http(&confirmed, RESOURCE).unwrap_err(),
        ConfirmedReadError::Denied
    );
    assert_eq!(
        owner
            .read_confirmed_http_for_delivery(&confirmed, OTHER_RESOURCE)
            .unwrap_err(),
        ConfirmedReadError::Denied
    );

    gateway.revoke(generation, CAP_NET_HTTP).unwrap();
    grant(&owner);
    assert_eq!(
        owner
            .read_confirmed_http_for_delivery(&confirmed, RESOURCE)
            .unwrap_err(),
        ConfirmedReadError::Retired
    );
    // Revocation invalidates the lease immediately. Dropping the host receipt
    // removes its inactive record.
    drop(confirmed);
    assert_eq!(gateway.permissions().generation_handle_count(generation), 0);

    let fresh = Arc::new(owner.review_http_read(RESOURCE).unwrap().confirm().unwrap());
    owner.retire();
    assert!(!owner.declares_resource_review_v1());
    assert_eq!(
        owner.read_confirmed_http_for_delivery(&fresh, RESOURCE).unwrap_err(),
        ConfirmedReadError::Denied
    );
}

#[test]
fn signed_resource_registrations_belong_to_the_verified_launch_generation() {
    use cavetto_core::execution::ResourceRegistrationError::{Denied, Stale};

    const RESOURCE: &str = "https://review.example.invalid/registered?item=1";
    let publisher = Publisher::new();
    let root = tempdir().unwrap();
    let mut core = Core::open_apps(root.path()).unwrap();

    let legacy_package = publisher.package(OTHER, 2);
    core.import_app(&legacy_package, &publisher.public).unwrap();
    let legacy_app = core.begin_trusted_app(OTHER).unwrap();
    core.confirm_app(&legacy_app).unwrap();
    let (mut legacy, _) = endpoint(&legacy_app);
    assert_eq!(
        legacy
            .replace_http_resource_registrations(&[("entry", RESOURCE)])
            .unwrap_err(),
        Denied
    );

    let mut metadata = publisher.sidecar(ID, 3);
    metadata["resourceReview"] = json!({"version":1});
    let package = publisher.package_with_sidecar(ID, 3, metadata);
    core.import_app(&package, &publisher.public).unwrap();
    let installed = core.begin_trusted_app(ID).unwrap();
    core.confirm_app(&installed).unwrap();
    let (mut owner, _) = endpoint(&installed);
    let registration = owner
        .replace_http_resource_registrations(&[("entry", RESOURCE)])
        .unwrap()
        .remove(0);
    assert_eq!(
        owner
            .registered_http_resource(registration.id())
            .unwrap()
            .exact_url(),
        RESOURCE
    );
    assert_eq!(
        owner.review_http_read(RESOURCE).unwrap_err(),
        ConfirmedReadError::Denied
    );

    owner.retire();
    assert_eq!(
        owner.registered_http_resource(registration.id()).unwrap_err(),
        Denied
    );
    let (next, _) = endpoint(&installed);
    assert_eq!(
        next.registered_http_resource(registration.id()).unwrap_err(),
        Stale
    );
}

#[test]
fn every_signed_byte_and_the_independent_publisher_pin_are_required() {
    let p = Publisher::new();
    let other = Publisher::new();
    let bytes = p.package(ID, 1);
    let root = tempdir().unwrap();
    let mut core = Core::open_apps(root.path()).unwrap();
    assert!(core.import_app(&bytes, &other.public).is_err());
    for cut in [0, 1, 64, bytes.len() / 2, bytes.len() - 1] {
        assert!(core.import_app(&bytes[..cut], &p.public).is_err());
    }
    for index in [0, 12, bytes.len() / 2, bytes.len() - 65, bytes.len() - 1] {
        let mut damaged = bytes.clone();
        damaged[index] ^= 1;
        assert!(core.import_app(&damaged, &p.public).is_err());
    }
    assert!(core.installations().unwrap().is_empty());

    let info = core.import_app(&bytes, &p.public).unwrap();
    assert!(core.begin_app(ID, &other.public).is_err());
    assert!(core.activate(ID, |_| panic!("generic binding")).is_err());
    assert!(core.install_status(ID).unwrap().unwrap().needs_confirmation);
    let launch = core.begin_app(ID, &p.public).unwrap();
    assert!(launch.needs_confirmation);
    assert_eq!(launch.source, SOURCE);
    assert!(!format!("{launch:?}").contains(SOURCE));
    assert_eq!(launch.info, info);
    let sidecar: Value = serde_json::from_str(&launch.manifest_json()).unwrap();
    assert_eq!(sidecar["installation"], launch.installation);
    assert_eq!(sidecar["artifact_digest"], sha256(SOURCE.as_bytes()));
    assert_eq!(sidecar["artifact_id"], ID);
    assert_eq!(sidecar["capabilities"], json!(["storage.app"]));
    assert!(launch
        .sandbox_dir
        .starts_with(root.path().join("installed-apps/sandboxes")));
    core.confirm_app(&launch).unwrap();
    core.confirm_app(&launch).unwrap();
    drop(launch);
    assert!(core
        .import_app(&other.package(ID, 2), &other.public)
        .is_err());
    // A trusted Rust provider import is not authority to replace a signed JS app.
    let generic = Manifest::new(ID, &info.publisher, 2, 1)
        .pack(b"generic")
        .unwrap();
    assert!(core.import_package(&generic, &sha256(&generic)).is_err());
    assert_eq!(core.install_status(ID).unwrap().unwrap().version, Some(1));
}

#[test]
fn discovering_apps_does_not_create_a_profile_or_interrupt_a_writer() {
    let root = tempdir().unwrap();
    let path = root.path().join("clean");
    let scan = |previous: &AppCatalog| AppCatalog::scan(&path, previous).unwrap();
    let empty = scan(&AppCatalog::default());
    assert!(!empty.incomplete());
    assert!(empty.entries().next().is_none());
    assert!(!path.exists());

    let p = Publisher::new();
    let mut core = Core::open_apps(&path).unwrap();
    let first = core.import_app(&p.package(ID, 1), &p.public).unwrap();
    let trial = core.begin_trusted_app(ID).unwrap();
    let selected = core.review_installation(ID).unwrap();
    let index = scan(&empty);
    assert_eq!(index.enabled_digest(ID), Some(first.digest.as_str()));
    assert!(selected == core.review_installation(ID).unwrap());
    core.confirm_app(&trial).unwrap();
    drop(trial);
    core.set_app_enabled(ID, false).unwrap();
    let disabled = scan(&index);
    assert_eq!(disabled.entries().collect::<Vec<_>>(), [(&first, false)]);
    assert_eq!(disabled.enabled_digest(ID), None);
    core.set_app_enabled(ID, true).unwrap();
    let update = core.import_app(&p.package(ID, 2), &p.public).unwrap();
    let updated = scan(&disabled);
    assert_eq!(updated.enabled_digest(ID), Some(update.digest.as_str()));
    core.rollback(ID).unwrap();
    let restored = scan(&updated);
    assert_eq!(restored.enabled_digest(ID), Some(first.digest.as_str()));
    core.uninstall_tiered(ID, UninstallLevel::RetainAppData)
        .unwrap();
    let retired = scan(&restored);
    assert!(!retired.incomplete());
    assert!(retired.entries().next().is_none());
}

#[test]
fn catalog_omits_only_the_damaged_app_and_notices_a_same_version_repair() {
    let root = tempdir().unwrap();
    let p = Publisher::new();
    let mut core = Core::open_apps(root.path()).unwrap();
    let release = p.package(ID, 1);
    let notes = core.import_app(&release, &p.public).unwrap();
    let mail = core.import_app(&p.package(OTHER, 1), &p.public).unwrap();
    let dir = core
        .spaces()
        .system_root
        .join("installs")
        .join(sha256(ID.as_bytes()));
    let path = dir.join("release-1.bin");
    let scan = |previous: &AppCatalog| AppCatalog::scan(root.path(), previous).unwrap();
    let healthy = scan(&AppCatalog::default());
    assert!(!healthy.incomplete());
    assert_eq!(
        healthy.entries().collect::<Vec<_>>(),
        [(&mail, true), (&notes, true)]
    );

    // Fault injection replaces only the bytes, leaving the public record,
    // archive size, version and pinned digest unchanged.
    let mut damaged = release.clone();
    damaged[0] ^= 1;
    let stage = dir.join("damaged");
    fs::write(&stage, damaged).unwrap();
    fs::rename(&stage, &path).unwrap();
    let partial = scan(&healthy);
    assert!(partial.incomplete());
    assert_eq!(partial.enabled_digest(ID), None);
    assert_eq!(partial.entries().collect::<Vec<_>>(), [(&mail, true)]);
    assert!(core.trusted_app_info(ID).is_err());
    fs::write(&path, release).unwrap();
    let fixed = scan(&partial);
    assert!(!fixed.incomplete());
    assert_eq!(fixed.enabled_digest(ID), Some(notes.digest.as_str()));
    let record = dir.join("record.json");
    let installed = fs::read(&record).unwrap();
    fs::write(&record, b"{}").unwrap();
    let partial = scan(&fixed);
    assert!(partial.incomplete());
    assert_eq!(partial.entries().collect::<Vec<_>>(), [(&mail, true)]);
    fs::write(&record, installed).unwrap();

    core.uninstall_tiered(ID, UninstallLevel::RetainAppData)
        .unwrap();
    let retired = scan(&fixed);
    assert!(!retired.incomplete());
    assert_eq!(retired.entries().collect::<Vec<_>>(), [(&mail, true)]);

    let removal = fs::read(&record).unwrap();
    fs::remove_file(&record).unwrap();
    let missing = scan(&retired);
    assert!(missing.incomplete());
    assert_eq!(missing.entries().collect::<Vec<_>>(), [(&mail, true)]);
    fs::write(&record, removal).unwrap();
    let restored = scan(&missing);
    assert!(!restored.incomplete());
    assert_eq!(restored.entries().collect::<Vec<_>>(), [(&mail, true)]);
}

#[test]
fn repairing_requires_the_exact_selected_bytes_and_keeps_disabled_data_and_version_pin() {
    let root = tempdir().unwrap();
    let p = Publisher::new();
    let other = Publisher::new();
    let release = p.package(ID, 1);
    let v2 = p.package(ID, 2);
    let mut core = Core::open_apps(root.path()).unwrap();
    let info = core.import_app(&release, &p.public).unwrap();
    let live = core.begin_trusted_app(ID).unwrap();
    core.confirm_app(&live).unwrap();
    let installation = live.installation.clone();
    let (mut owner, api) = endpoint(&live);
    api.invoke("storage.app", "set", &json!({"key":"draft","value":"花园"}))
        .unwrap();
    owner.retire();
    drop(owner);
    drop(live);
    core.import_app(&v2, &p.public).unwrap();
    let live = core.begin_trusted_app(ID).unwrap();
    core.confirm_app(&live).unwrap();
    drop(live);
    core.rollback(ID).unwrap();
    core.set_app_enabled(ID, false).unwrap();
    core.import_app(&p.package(OTHER, 1), &p.public).unwrap();
    let dir = core
        .spaces()
        .system_root
        .join("installs")
        .join(sha256(ID.as_bytes()));
    let selected = dir.join("release-1.bin");
    let metadata = fs::read(dir.join("record.json")).unwrap();
    assert!(core.review_app_repair(&release, &p.public).is_err());
    drop(core);

    fs::write(&selected, b"partial download").unwrap();
    let mut core = Core::open_apps(root.path()).unwrap();
    assert!(core.installations().is_err());
    assert!(core.trusted_app_info(ID).is_err());
    assert!(core.import_app(&release, &p.public).is_err());
    assert!(core
        .review_app_repair(&other.package(ID, 1), &other.public)
        .is_err());
    assert!(core.review_app_repair(&v2, &p.public).is_err());
    assert!(core.review_app_repair(&release, &other.public).is_err());
    let mut bad = release.clone();
    bad[0] ^= 1;
    assert!(core.review_app_repair(&bad, &p.public).is_err());
    let inventory = core.installation_inventory().unwrap();
    assert_eq!(inventory.unavailable, 1);
    assert_eq!(inventory.entries.len(), 1);
    assert_eq!(inventory.entries[0].id, OTHER);
    assert!(!core.set_app_enabled(OTHER, false).unwrap().enabled);
    let stale = core.review_app_repair(&release, &p.public).unwrap();
    assert_eq!(stale.app(), &info);
    drop(core);

    // A second fault while the user is looking at the prompt invalidates it.
    fs::write(&selected, b"different corruption").unwrap();
    let mut core = Core::open_apps(root.path()).unwrap();
    assert!(core.repair_app(stale, &release, &p.public).is_err());
    assert_eq!(fs::read(&selected).unwrap(), b"different corruption");
    let reviewed = core.review_app_repair(&release, &p.public).unwrap();
    assert!(core.repair_app(reviewed, &bad, &p.public).is_err());
    let reviewed = core.review_app_repair(&release, &p.public).unwrap();
    assert_eq!(
        core.repair_app(reviewed, &release, &p.public).unwrap(),
        info
    );
    assert_eq!(fs::read(dir.join("record.json")).unwrap(), metadata);
    assert_eq!(fs::read(&selected).unwrap(), release);
    assert_eq!(core.installations().unwrap().len(), 2);
    assert!(core.begin_trusted_app(ID).is_err());
    let status = core.set_app_enabled(ID, true).unwrap();
    assert_eq!((status.version, status.highest), (Some(1), 2));
    let restored = core.begin_trusted_app(ID).unwrap();
    assert_eq!(restored.installation, installation);
    assert!(!restored.needs_confirmation);
    let (_owner, api) = endpoint(&restored);
    assert_eq!(
        api.invoke("storage.app", "get", &json!({"key":"draft"}))
            .unwrap()["value"],
        "花园"
    );
}

#[test]
fn oversized_archive_is_repairable_but_oversized_metadata_stays_quarantined() {
    let root = tempdir().unwrap();
    let p = Publisher::new();
    let bytes = p.package(ID, 1);
    let open = || Core::open_apps(root.path()).unwrap();
    let mut core = open();
    core.import_app(&bytes, &p.public).unwrap();
    let live = core.begin_trusted_app(ID).unwrap();
    core.confirm_app(&live).unwrap();
    drop(live);
    let dir = core
        .spaces()
        .system_root
        .join("installs")
        .join(sha256(ID.as_bytes()));
    drop(core);
    let path = dir.join("release-1.bin");
    let resize = |path: &std::path::Path, size| {
        fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_len(size)
            .unwrap();
    };
    let over = app::MAX_PACKAGE_BYTES as u64 + 1;
    resize(&path, over);
    let mut core = open();
    assert_eq!(core.installation_inventory().unwrap().unavailable, 1);
    let stale = core.review_app_repair(&bytes, &p.public).unwrap();
    resize(&path, over + 1);
    assert!(core.repair_app(stale, &bytes, &p.public).is_err());
    assert_eq!(path.metadata().unwrap().len(), over + 1);
    let review = core.review_app_repair(&bytes, &p.public).unwrap();
    core.repair_app(review, &bytes, &p.public).unwrap();
    assert_eq!(fs::read(&path).unwrap(), bytes);
    drop(core);

    let metadata = dir.join("record.json");
    resize(&metadata, over);
    let core = open();
    assert_eq!(core.installation_inventory().unwrap().unavailable, 1);
    assert!(core.review_app_repair(&bytes, &p.public).is_err());
    assert_eq!(metadata.metadata().unwrap().len(), over);
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn missing_bytes_are_repairable_but_missing_authority_is_not() {
    let root = tempdir().unwrap();
    let p = Publisher::new();
    let bytes = p.package(ID, 1);
    let open = || Core::open_apps(root.path()).unwrap();
    let mut core = open();
    core.import_app(&bytes, &p.public).unwrap();
    let app = core.begin_trusted_app(ID).unwrap();
    core.confirm_app(&app).unwrap();
    let dir = core
        .spaces()
        .system_root
        .join("installs")
        .join(sha256(ID.as_bytes()));
    let path = dir.join("release-1.bin");
    drop(core);
    fs::remove_file(&path).unwrap();
    assert!(open().review_app_repair(&bytes, &p.public).is_err());
    drop(app);
    #[cfg(unix)]
    {
        let core = open();
        assert!(core.review_app_repair(&bytes, &p.public).is_ok());
        let original = dir.with_extension("backup");
        fs::rename(&dir, &original).unwrap();
        std::os::unix::fs::symlink(&original, &dir).unwrap();
        assert!(core.review_app_repair(&bytes, &p.public).is_err());
        fs::remove_file(&dir).unwrap();
        fs::rename(&original, &dir).unwrap();
        let lock = dir.parent().unwrap().join("store.lock");
        let saved_lock = lock.with_extension("held");
        fs::rename(&lock, &saved_lock).unwrap();
        assert!(core.review_app_repair(&bytes, &p.public).is_err());
        fs::rename(saved_lock, lock).unwrap();
        assert!(core.review_app_repair(&bytes, &p.public).is_ok());
    }
    let original = open().review_app_repair(&bytes, &p.public).unwrap();
    let record = dir.join("record.json");
    let old = fs::read(&record).unwrap();
    fs::remove_file(&record).unwrap();
    assert!(open().review_app_repair(&bytes, &p.public).is_err());
    assert!(!path.exists());
    fs::write(&record, old).unwrap();
    let mut core = open();
    assert!(core.repair_app(original, &bytes, &p.public).is_err());
    let review = core.review_app_repair(&bytes, &p.public).unwrap();
    core.repair_app(review, &bytes, &p.public).unwrap();
    drop(core);
    assert!(!open().begin_trusted_app(ID).unwrap().needs_confirmation);
    #[cfg(unix)]
    {
        let elsewhere = root.path().join("documents");
        fs::write(&elsewhere, b"private").unwrap();
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &path).unwrap();
        assert!(open().review_app_repair(&bytes, &p.public).is_err());
        assert_eq!(fs::read(&elsewhere).unwrap(), b"private");
    }
}

#[cfg(unix)]
#[test]
fn discovery_refuses_redirected_profiles_and_archive_aliases() {
    use std::os::unix::fs::symlink;
    let root = tempdir().unwrap();
    let p = Publisher::new();
    let mut core = Core::open_apps(root.path()).unwrap();
    let bytes = p.package(ID, 1);
    core.import_app(&bytes, &p.public).unwrap();
    let read = |path: &std::path::Path| AppCatalog::scan(path, &AppCatalog::default());
    let other = tempdir().unwrap();
    symlink(
        root.path().join("installed-apps"),
        other.path().join("installed-apps"),
    )
    .unwrap();
    assert!(read(other.path()).is_err());
    let archive = core
        .spaces()
        .system_root
        .join("installs")
        .join(sha256(ID.as_bytes()))
        .join("release-1.bin");
    let outside = other.path().join("foreign");
    fs::rename(&archive, &outside).unwrap();
    symlink(&outside, &archive).unwrap();
    let refused = read(root.path()).unwrap();
    assert!(refused.incomplete());
    assert!(refused.entries().next().is_none());
    assert_eq!(fs::read(outside).unwrap(), bytes);
}

#[test]
fn live_app_lease_is_per_app_and_survives_the_control_handles_drop() {
    let p = Publisher::new();
    let root = tempdir().unwrap();
    let mut core = Core::open_apps(root.path()).unwrap();
    let v1 = p.package(ID, 1);
    core.import_app(&v1, &p.public).unwrap();
    let live = core.begin_app(ID, &p.public).unwrap();
    assert!(core.begin_app(ID, &p.public).is_err());
    let v2 = p.package(ID, 2);
    assert!(core.import_app(&v2, &p.public).is_err());
    assert!(core.rollback(ID).is_err());
    assert!(core
        .uninstall_tiered(ID, UninstallLevel::DeleteAppData)
        .is_err());
    core.confirm_app(&live).unwrap();
    assert!(core.set_app_enabled(ID, false).is_err());
    let second = p.package(OTHER, 1);
    core.import_app(&second, &p.public).unwrap();
    let mail = core.begin_app(OTHER, &p.public).unwrap();
    core.confirm_app(&mail).unwrap();
    assert_ne!(live.sandbox_dir, mail.sandbox_dir);
    let independent = tempdir().unwrap();
    let mut foreign = Core::open_apps(independent.path()).unwrap();
    assert!(foreign.confirm_app(&live).is_err());
    drop(core);
    drop(mail);
    let mut manager = Core::open_apps(root.path()).unwrap();
    assert_eq!(manager.trusted_app_info(ID).unwrap().version, 1);
    assert!(manager.confirm_app(&live).is_err());
    assert!(manager.begin_trusted_app(ID).is_err());
    assert!(manager.import_app(&v2, &p.public).is_err());
    assert!(manager.set_app_enabled(ID, false).is_err());
    assert!(manager.rollback(ID).is_err());
    assert!(manager
        .uninstall_tiered(ID, UninstallLevel::DeleteAppData)
        .is_err());
    assert!(manager.app_sandbox_dir(ID).is_err());
    assert!(manager.app_cache_dir(ID).is_err());
    let system = manager.spaces().system_cache_dir();
    fs::create_dir_all(&system).unwrap();
    let system_entry = system.join("keep");
    let other_entry = manager.app_cache_dir(OTHER).unwrap().join("keep");
    fs::write(&system_entry, b"system").unwrap();
    fs::write(&other_entry, b"other").unwrap();
    for scope in [
        CleanupScope::AppCaches {
            app: Some(ID.into()),
        },
        CleanupScope::AppCaches { app: None },
        CleanupScope::AllCaches,
    ] {
        assert!(manager.cleanup_storage(scope).is_err());
        assert!(system_entry.exists());
        assert!(other_entry.exists());
    }
    manager
        .cleanup_storage(CleanupScope::AppCaches {
            app: Some(OTHER.into()),
        })
        .unwrap();
    assert!(!other_entry.exists());
    let mail = manager.begin_trusted_app(OTHER).unwrap();
    manager.confirm_app(&mail).unwrap();
    drop(live);
    let _restarted = manager.begin_trusted_app(ID).unwrap();
    assert!(manager.begin_trusted_app(OTHER).is_err());
}

#[test]
fn aborted_trials_and_explicit_rollback_preserve_the_last_confirmed_compatible_release() {
    let p = Publisher::new();
    let root = tempdir().unwrap();
    let open = || Core::open_apps(root.path()).unwrap();
    let v1 = p.package(ID, 1);
    let v2 = p.package(ID, 2);
    let v3 = p.package(ID, 3);
    let mut core = open();
    core.import_app(&v1, &p.public).unwrap();
    let first = core.begin_app(ID, &p.public).unwrap();
    let first_id = first.installation.clone();
    drop(core);
    {
        let mut observer = open();
        let status = observer.install_status(ID).unwrap().unwrap();
        assert!(status.installed && status.needs_confirmation);
        assert!(observer.confirm_app(&first).is_err());
        assert!(observer.begin_trusted_app(ID).is_err());
        assert!(observer.set_app_enabled(ID, false).is_err());
    }
    drop(first);

    let mut core = open();
    assert!(!core.install_status(ID).unwrap().unwrap().installed);
    assert!(core.begin_app(ID, &p.public).is_err());
    core.import_app(&v1, &p.public).unwrap();
    let launch = core.begin_app(ID, &p.public).unwrap();
    assert_ne!(first_id, launch.installation);
    core.confirm_app(&launch).unwrap();
    let installation = launch.installation.clone();
    drop(launch);

    core.import_app(&v2, &p.public).unwrap();
    core.import_app(&v3, &p.public).unwrap();
    let trial = core.begin_app(ID, &p.public).unwrap();
    assert_eq!(trial.info.version, 3);
    assert!(trial.needs_confirmation);
    drop(trial);
    drop(core);
    let mut core = open();
    let fallback = core.begin_app(ID, &p.public).unwrap();
    assert_eq!(fallback.info.version, 1);
    assert_eq!(fallback.installation, installation);
    assert!(!fallback.needs_confirmation);
    drop(fallback);

    assert!(core.import_app(&v2, &p.public).is_err());
    core.import_app(&v3, &p.public).unwrap();
    let approved = core.begin_app(ID, &p.public).unwrap();
    core.confirm_app(&approved).unwrap();
    drop(approved);
    core.rollback(ID).unwrap();
    let rolled_back = core.install_status(ID).unwrap().unwrap();
    assert_eq!(rolled_back.version, Some(1));
    assert_eq!(rolled_back.highest, 3);
    assert!(!rolled_back.needs_confirmation);
}

#[test]
fn signed_authority_corruption_keeps_denial() {
    let p = Publisher::new();
    let root = tempdir().unwrap();
    let mut core = Core::open_apps(root.path()).unwrap();
    core.import_app(&p.package(ID, 1), &p.public).unwrap();
    let sandbox = core.app_sandbox_dir(ID).unwrap();
    let grants = sandbox.join("grants.json");
    let app = core.begin_app(ID, &p.public).unwrap();
    core.confirm_app(&app).unwrap();
    let (mut owner, _api) = endpoint(&app);
    owner
        .gateway()
        .revoke(owner.subject().generation(), "storage.app")
        .unwrap();
    owner.retire();
    let marker = fs::read(&grants).unwrap();
    let record = sandbox.join("grant-owner");
    fs::remove_file(&record).unwrap();
    assert_eq!(
        SourceGeneration::prepare_installed(&app)
            .err()
            .unwrap()
            .kind(),
        std::io::ErrorKind::InvalidData
    );
    assert_eq!(fs::read(&grants).unwrap(), marker);
    fs::write(&record, "gen-forged").unwrap();
    assert_eq!(
        SourceGeneration::prepare_installed(&app)
            .err()
            .unwrap()
            .kind(),
        std::io::ErrorKind::InvalidData
    );
    assert_eq!(fs::read(&grants).unwrap(), marker);
}

#[test]
fn signed_drafts_follow_the_provider_when_surface_slots_swap() {
    use cavetto_core::presentation::{MountId, Presentation, Skin};
    use cavetto_scene_mutation::Scene;

    fn editor() -> Scene {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "button", ""]),
                json!(["insert", 1, 2, null]),
                json!(["event", 2, "click", true, {"listenerId":"save","generation":1}]),
            ])
            .unwrap();
        scene
    }

    let p = Publisher::new();
    let root = tempdir().unwrap();
    let open = || Core::open_apps(root.path()).unwrap();
    {
        let mut core = open();
        for id in [ID, OTHER] {
            core.import_app(&p.package(id, 1), &p.public).unwrap();
        }
        let notes = core.begin_app(ID, &p.public).unwrap();
        core.confirm_app(&notes).unwrap();
        let mail = core.begin_app(OTHER, &p.public).unwrap();
        core.confirm_app(&mail).unwrap();
        let (_notes_owner, notes_api) = endpoint(&notes);
        let (_mail_owner, mail_api) = endpoint(&mail);

        let chrome = tempdir().unwrap();
        let (shell, _) =
            SourceGeneration::prepare("shell", "test", 1, None, chrome.path().join("data"), &[])
                .unwrap();
        let host = core.presentation();
        host.switch_skin(shell.subject(), Skin::columns(), |_| Ok(()))
            .unwrap();
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "row", ""]),
                json!(["insert", 1, 2, null]),
                json!(["create", 3, "element", "column", ""]),
                json!(["attr", 3, "id", "left"]),
                json!(["insert", 2, 3, null]),
                json!(["create", 4, "element", "column", ""]),
                json!(["attr", 4, "id", "right"]),
                json!(["insert", 2, 4, null]),
            ])
            .unwrap();
        let home = host.mount_home(shell.subject(), scene).unwrap();
        let a = host.mount(notes_api.subject(), editor(), true).unwrap();
        let b = host.mount(mail_api.subject(), editor(), true).unwrap();
        let left = (1u64 << 32) | 2;
        let right = (2u64 << 32) | 2;

        // Resolve the input before choosing an endpoint. Both editors use node 2.
        let draft = |host: &Presentation,
                     slots: &[(&str, MountId, u16)],
                     target: u64,
                     input: &Scene,
                     current: &Scene,
                     value: Option<&str>| {
            assert!(input.node(target).is_some());
            let (subject, mount, local) = host.route_slot(
                home,
                slots,
                target,
                input.revision(),
                current.revision(),
                "click",
            )?;
            assert_eq!(local, 2);
            let api = if mount == a {
                &notes_api
            } else {
                assert_eq!(mount, b);
                &mail_api
            };
            assert_eq!(subject, api.subject());
            match value {
                Some(v) => api.invoke("storage.app", "set", &json!({"key":"draft","value":v})),
                None => api.invoke("storage.app", "get", &json!({"key":"draft"})),
            }
        };
        let slots = [("left", a, 1), ("right", b, 2)];
        let first = host.compose_active(home, &slots, 10).unwrap();
        draft(host, &slots, left, &first, &first, Some("A")).unwrap();
        draft(host, &slots, right, &first, &first, Some("B")).unwrap();

        // Both target numbers still exist, but the same slot now holds the other app.
        let swapped = [("left", b, 1), ("right", a, 2)];
        let next = host.compose_active(home, &swapped, 11).unwrap();
        for (target, expected) in [(left, "B"), (right, "A")] {
            assert_eq!(
                draft(host, &swapped, target, &first, &next, Some("late")),
                Err("stale composed scene revision".into())
            );
            let read = draft(host, &swapped, target, &next, &next, None).unwrap();
            assert_eq!(read["value"], expected);
        }
    }

    let mut core = open();
    for (id, expected) in [(ID, "A"), (OTHER, "B")] {
        let app = core.begin_app(id, &p.public).unwrap();
        core.confirm_app(&app).unwrap();
        let (_owner, api) = endpoint(&app);
        let read = api
            .invoke("storage.app", "get", &json!({"key":"draft"}))
            .unwrap();
        assert_eq!(read["value"], expected, "{id}");
    }
}

#[test]
fn signed_storage_denial_survives_restart_until_restored() {
    let p = Publisher::new();
    let root = tempdir().unwrap();
    let open = || Core::open_apps(root.path()).unwrap();
    let mut core = open();
    core.import_app(&p.package(ID, 1), &p.public).unwrap();
    {
        let app = core.begin_app(ID, &p.public).unwrap();
        core.confirm_app(&app).unwrap();
        let (mut owner, api) = endpoint(&app);
        api.invoke("storage.app", "set", &json!({"key":"draft","value":"待续"}))
            .unwrap();
        owner
            .gateway()
            .revoke(owner.subject().generation(), "storage.app")
            .unwrap();
        assert!(api
            .invoke("storage.app", "get", &json!({"key":"draft"}))
            .is_err());
        assert!(api
            .invoke("storage.app", "set", &json!({"key":"draft","value":"改"}))
            .is_err());
        owner.retire();
    }
    drop(core);

    let mut core = open();
    {
        let app = core.begin_app(ID, &p.public).unwrap();
        core.confirm_app(&app).unwrap();
        let (mut owner, api) = endpoint(&app);
        assert!(api
            .invoke("storage.app", "get", &json!({"key":"draft"}))
            .is_err());
        assert!(api
            .invoke("storage.app", "set", &json!({"key":"draft","value":"改"}))
            .is_err());
        owner
            .gateway()
            .grant(
                owner.subject().generation(),
                "storage.app",
                cavetto_capability_gateway::GrantScope::Persistent,
            )
            .unwrap();
        owner.retire();
    }
    drop(core);

    let mut core = open();
    {
        let app = core.begin_app(ID, &p.public).unwrap();
        core.confirm_app(&app).unwrap();
        let (_owner, api) = endpoint(&app);
        assert_eq!(
            api.invoke("storage.app", "get", &json!({"key":"draft"}))
                .unwrap()["value"],
            "待续"
        );
    }
    drop(core);
}

#[test]
fn gateway_state_survives_restart_update_and_retain_but_delete_removes_it() {
    let p = Publisher::new();
    let root = tempdir().unwrap();
    let open = || Core::open_apps(root.path()).unwrap();
    let mut core = open();
    core.write_home_file("Documents/keep.txt", b"user").unwrap();
    core.import_app(&p.package(ID, 1), &p.public).unwrap();
    let app = core.begin_app(ID, &p.public).unwrap();
    core.confirm_app(&app).unwrap();
    let (mut owner, api) = endpoint(&app);
    api.invoke("storage.app", "set", &json!({"key":"draft","value":"待续"}))
        .unwrap();
    assert!(api.invoke("os.health", "probe", &json!({})).is_err());
    owner.retire();
    assert!(api
        .invoke("storage.app", "get", &json!({"key":"draft"}))
        .is_err());
    drop(owner);
    drop(app);
    drop(core);

    let mut core = open();
    let v2 = p.package(ID, 2);
    core.import_app(&v2, &p.public).unwrap();
    let previous_installation = {
        let app = core.begin_app(ID, &p.public).unwrap();
        core.confirm_app(&app).unwrap();
        let (_owner, api) = endpoint(&app);
        assert_eq!(
            api.invoke("storage.app", "get", &json!({"key":"draft"}))
                .unwrap()["value"],
            "待续"
        );
        app.installation.clone()
    };
    core.set_app_enabled(ID, false).unwrap();
    assert!(core.begin_app(ID, &p.public).is_err());
    core.set_app_enabled(ID, true).unwrap();
    core.uninstall_tiered(ID, UninstallLevel::RetainAppData)
        .unwrap();
    core.import_app(&v2, &p.public).unwrap();
    {
        let app = core.begin_app(ID, &p.public).unwrap();
        assert_ne!(app.installation, previous_installation);
        core.confirm_app(&app).unwrap();
        let (_owner, api) = endpoint(&app);
        assert_eq!(
            api.invoke("storage.app", "get", &json!({"key":"draft"}))
                .unwrap()["value"],
            "待续"
        );
    }
    core.uninstall_tiered(ID, UninstallLevel::DeleteAppData)
        .unwrap();
    core.import_app(&v2, &p.public).unwrap();
    let fresh = core.begin_app(ID, &p.public).unwrap();
    let (_owner, api) = endpoint(&fresh);
    assert_eq!(
        api.invoke("storage.app", "get", &json!({"key":"draft"}))
            .unwrap()["value"],
        Value::Null
    );
    assert_eq!(core.read_home_file("Documents/keep.txt").unwrap(), b"user");
}

#[test]
fn reinstall_resets_storage_denial_but_keeps_business_data() {
    let p = Publisher::new();
    let root = tempdir().unwrap();
    let mut core = Core::open_apps(root.path()).unwrap();
    core.import_app(&p.package(ID, 1), &p.public).unwrap();
    let app = core.begin_app(ID, &p.public).unwrap();
    core.confirm_app(&app).unwrap();
    let (owner, api) = endpoint(&app);
    api.invoke("storage.app", "set", &json!({"key":"draft","value":"待续"}))
        .unwrap();
    owner
        .gateway()
        .revoke(owner.subject().generation(), "storage.app")
        .unwrap();
    assert!(api
        .invoke("storage.app", "get", &json!({"key":"draft"}))
        .is_err());
    drop(owner);
    drop(app);
    drop(core);

    let mut core = Core::open_apps(root.path()).unwrap();
    let v2 = p.package(ID, 2);
    core.import_app(&v2, &p.public).unwrap();
    {
        let app = core.begin_app(ID, &p.public).unwrap();
        core.confirm_app(&app).unwrap();
        let (_owner, api) = endpoint(&app);
        assert!(api
            .invoke("storage.app", "get", &json!({"key":"draft"}))
            .is_err());
    }
    core.rollback(ID).unwrap();
    {
        let app = core.begin_app(ID, &p.public).unwrap();
        assert_eq!(app.info.version, 1);
        let (_owner, api) = endpoint(&app);
        assert!(api
            .invoke("storage.app", "get", &json!({"key":"draft"}))
            .is_err());
    }
    core.uninstall_tiered(ID, UninstallLevel::RetainAppData)
        .unwrap();
    core.import_app(&v2, &p.public).unwrap();
    {
        let app = core.begin_app(ID, &p.public).unwrap();
        core.confirm_app(&app).unwrap();
        let (_owner, api) = endpoint(&app);
        assert_eq!(
            api.invoke("storage.app", "get", &json!({"key":"draft"}))
                .unwrap()["value"],
            "待续"
        );
    }
}

#[test]
fn damaged_pending_archive_is_not_launched_and_wrong_metadata_does_not_get_auto_approved() {
    let p = Publisher::new();
    let root = tempdir().unwrap();
    let mut core = Core::open_apps(root.path()).unwrap();
    core.import_app(&p.package(ID, 1), &p.public).unwrap();
    let app = core.begin_app(ID, &p.public).unwrap();
    core.confirm_app(&app).unwrap();
    drop(app);
    core.import_app(&p.package(ID, 2), &p.public).unwrap();
    let pending = core
        .spaces()
        .system_root
        .join("installs")
        .join(sha256(ID.as_bytes()))
        .join("release-2.bin");
    drop(core);
    fs::write(pending, b"interrupted download").unwrap();
    let mut core = Core::open_apps(root.path()).unwrap();
    let fallback = core.begin_app(ID, &p.public).unwrap();
    assert_eq!(fallback.info.version, 1);
    assert!(!fallback.needs_confirmation);
}

#[test]
fn debug_and_release_build_checks_bind_source_identity_and_explicit_permissions() {
    let p = Publisher::new();
    let mut release = p.sidecar(ID, 1);
    let mut debug = release.clone();
    debug["build_profile"] = json!("debug");
    debug["sourcemap_file"] = json!("app.debug.js.map");
    debug["sourcemap_digest"] = json!(sha256(b"map"));
    let declared = app::inspect_build(&release.to_string(), SOURCE, "release").unwrap();
    assert_eq!(
        app::inspect_build(&debug.to_string(), SOURCE, "debug").unwrap(),
        declared
    );
    assert_eq!(declared.capabilities, ["storage.app"]);
    assert!(app::inspect_build(&debug.to_string(), SOURCE, "release").is_err());
    assert!(app::inspect_build(&release.to_string(), SOURCE, "debug").is_err());
    assert!(app::inspect_build(&debug.to_string(), "changed", "debug").is_err());
    for permissions in [
        vec!["file.picker"],
        vec!["clipboard"],
        vec!["clipboard", "notifications", "file.picker", "storage.app"],
        vec!["notifications"],
        vec!["notifications", "file.picker", "storage.app"],
        vec!["file.picker", "storage.app"],
        vec!["storage.app", "file.picker"],
    ] {
        debug["capabilities"] = json!(permissions);
        release["capabilities"] = json!(permissions);
        for (build, mode) in [(&debug, "debug"), (&release, "release")] {
            assert_eq!(
                app::inspect_build(&build.to_string(), SOURCE, mode)
                    .unwrap()
                    .capabilities,
                permissions
            );
        }
    }
    for permissions in [
        vec!["clipboard", "clipboard"],
        vec!["notifications", "notifications"],
        vec!["file.picker", "file.picker"],
        vec!["file.picker", "storage.app", "file.picker"],
        vec!["file.read"],
    ] {
        debug["capabilities"] = json!(permissions);
        assert!(app::inspect_build(&debug.to_string(), SOURCE, "debug").is_err());
    }
    debug["capabilities"] = json!([]);
    assert!(app::inspect_build(&debug.to_string(), SOURCE, "debug")
        .unwrap()
        .capabilities
        .is_empty());
    debug.as_object_mut().unwrap().remove("capabilities");
    assert!(app::inspect_build(&debug.to_string(), SOURCE, "debug").is_err());
    debug["capabilities"] = json!(["storage.app"]);
    debug["sourcemap_file"] = json!("../outside.map");
    assert!(app::inspect_build(&debug.to_string(), SOURCE, "debug").is_err());
}

#[test]
fn unconfirmed_launch_writes_are_isolated_but_rollback_keeps_confirmed_edits() {
    let p = Publisher::new();
    let root = tempdir().unwrap();
    let open = || Core::open_apps(root.path()).unwrap();
    let mut core = open();
    let set = |app: &InstalledApp, value: &str| {
        let (_owner, api) = endpoint(app);
        api.invoke("storage.app", "set", &json!({"key":"note","value":value}))
            .unwrap();
    };
    let get = |app: &InstalledApp| {
        let (_owner, api) = endpoint(app);
        api.invoke("storage.app", "get", &json!({"key":"note"}))
            .unwrap()["value"]
            .clone()
    };
    core.import_app(&p.package(ID, 1), &p.public).unwrap();
    let stable = core.begin_app(ID, &p.public).unwrap();
    core.confirm_app(&stable).unwrap();
    set(&stable, "v1 saved");
    let known_good = stable.sandbox_dir.clone();
    drop(stable);

    let v2 = p.package(ID, 2);
    core.import_app(&v2, &p.public).unwrap();
    let trial = core.begin_app(ID, &p.public).unwrap();
    let abandoned = trial.sandbox_dir.clone();
    assert_ne!(known_good, abandoned);
    assert_eq!(get(&trial), "v1 saved");
    set(&trial, "v2 partial");
    assert_eq!(get(&trial), "v2 partial");
    drop(core);
    {
        let mut observer = open();
        let status = observer.install_status(ID).unwrap().unwrap();
        assert!(status.needs_confirmation);
        assert_eq!(status.version, Some(2));
        assert!(observer.rollback(ID).is_err());
        assert!(observer
            .uninstall_tiered(ID, UninstallLevel::RetainAppData)
            .is_err());
        assert!(observer.confirm_app(&trial).is_err());
        assert!(known_good.exists());
        assert_eq!(get(&trial), "v2 partial");
    }
    drop(trial);

    let mut core = open();
    let restored = core.begin_app(ID, &p.public).unwrap();
    assert_eq!(restored.sandbox_dir, known_good);
    assert_eq!(restored.info.version, 1);
    assert_eq!(get(&restored), "v1 saved");
    assert!(!abandoned.exists());
    drop(restored);
    core.import_app(&v2, &p.public).unwrap();
    let upgraded = core.begin_app(ID, &p.public).unwrap();
    set(&upgraded, "v2 confirmed");
    core.confirm_app(&upgraded).unwrap();
    assert!(!known_good.exists());
    drop(upgraded);
    core.rollback(ID).unwrap();
    let rolled_back = core.begin_app(ID, &p.public).unwrap();
    assert_eq!(rolled_back.info.version, 1);
    assert_eq!(get(&rolled_back), "v2 confirmed");
}

#[cfg(unix)]
#[test]
fn redirected_profile_and_nested_snapshot_paths_are_not_followed() {
    use std::os::unix::fs::symlink;
    let p = Publisher::new();
    let root = tempdir().unwrap();
    let other = tempdir().unwrap();
    let base = root.path().join("installed-apps");
    fs::create_dir_all(&base).unwrap();
    let alias = base.join("sandboxes");
    symlink(other.path(), &alias).unwrap();
    assert!(Core::open_apps(root.path()).is_err());
    assert!(other.path().read_dir().unwrap().next().is_none());
    fs::remove_file(alias).unwrap();
    let mut core = Core::open_apps(root.path()).unwrap();
    core.import_app(&p.package(ID, 1), &p.public).unwrap();
    let launch = core.begin_app(ID, &p.public).unwrap();
    core.confirm_app(&launch).unwrap();
    drop(launch);
    let versions = core.app_sandbox_dir(ID).unwrap().join("versions");
    drop(core);
    let redirected = other.path().join(".stage-user-owned");
    fs::create_dir(&redirected).unwrap();
    fs::write(redirected.join("keep"), b"private").unwrap();
    fs::rename(&versions, versions.with_file_name("old-versions")).unwrap();
    symlink(other.path(), &versions).unwrap();
    let mut core = Core::open_apps(root.path()).unwrap();
    assert!(core.install_status(ID).is_err());
    assert!(core.begin_app(ID, &p.public).is_err());
    assert!(core
        .uninstall_tiered(ID, UninstallLevel::DeleteAppData)
        .is_err());
    assert_eq!(fs::read(redirected.join("keep")).unwrap(), b"private");
}

#[test]
fn first_publication_is_retryable_and_an_oversized_upgrade_does_not_change_the_selection() {
    let p = Publisher::new();
    let root = tempdir().unwrap();
    let mut core = Core::open_apps(root.path()).unwrap();
    let source = p.package(ID, 1);
    let sandbox = core.spaces().sandbox_root.join(sha256(ID.as_bytes()));
    fs::create_dir(&sandbox).unwrap();
    // An unowned file must not be adopted or removed to make the install work.
    let user = sandbox.join("original.txt");
    fs::write(&user, b"private").unwrap();
    assert!(core.import_app(&source, &p.public).is_err());
    assert_eq!(fs::read(&user).unwrap(), b"private");
    assert!(core.install_status(ID).unwrap().is_none());
    fs::rename(user, root.path().join("original.txt")).unwrap();
    core.import_app(&source, &p.public).unwrap();
    assert!(sandbox.read_dir().unwrap().next().is_none());
    let launch = core.begin_app(ID, &p.public).unwrap();
    core.confirm_app(&launch).unwrap();
    let folder = launch.sandbox_dir.clone();
    drop(launch);

    let oversized = folder.join("large.bin");
    fs::File::create(&oversized)
        .unwrap()
        .set_len((32 << 20) + 1)
        .unwrap();
    let v2 = p.package(ID, 2);
    assert!(core.import_app(&v2, &p.public).is_err());
    assert_eq!(core.install_status(ID).unwrap().unwrap().highest, 1);
    let preserved = core.begin_app(ID, &p.public).unwrap();
    assert_eq!(preserved.sandbox_dir, folder);
    assert_eq!(preserved.info.version, 1);
    assert_eq!(fs::metadata(&oversized).unwrap().len(), (32 << 20) + 1);
}

#[test]
fn offline_launch_uses_only_the_public_key_pinned_outside_the_archive() {
    let root = tempdir().unwrap();
    let mut core = Core::open_apps(root.path()).unwrap();
    let publisher = Publisher::new();
    let secret = fs::read(&publisher.secret).unwrap();
    let trusted = publisher.package(ID, 1);
    let info = core.import_app(&trusted, &publisher.public).unwrap();
    drop(core);
    drop(publisher);
    let mut core = Core::open_apps(root.path()).unwrap();
    assert_eq!(core.trusted_app_info(ID).unwrap(), info);
    assert!(core.install_status(ID).unwrap().unwrap().needs_confirmation);
    let app = core.begin_trusted_app(ID).unwrap();
    assert_eq!(app.info, info);
    core.confirm_app(&app).unwrap();
    drop(app);
    core.set_app_enabled(ID, false).unwrap();
    assert_eq!(core.trusted_app_info(ID).unwrap(), info);
    assert!(core.begin_trusted_app(ID).is_err());
    core.set_app_enabled(ID, true).unwrap();
    let record = core
        .spaces()
        .system_root
        .join("installs")
        .join(sha256(ID.as_bytes()))
        .join("record.json");
    assert!(!fs::read(&record)
        .unwrap()
        .windows(secret.len())
        .any(|data| data == secret));
    drop(core);
    // Loss of the pinned key must not enroll a new key or adopt an archive.
    let mut metadata: Value = serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
    metadata["latest"]["publisher_key"] = json!(vec![0u8; 32]);
    fs::write(&record, metadata.to_string()).unwrap();
    let mut damaged = Core::open_apps(root.path()).unwrap();
    assert!(damaged.trusted_app_info(ID).is_err());
    assert!(damaged.begin_trusted_app(ID).is_err());
    assert!(damaged.install_status(ID).is_err());
}

#[test]
fn even_valid_signatures_cannot_authorize_conflicting_envelopes_or_new_capabilities() {
    let publisher = Publisher::new();
    let valid = publisher.package(ID, 1);
    let key =
        cavetto_install::SigningKey::from_pkcs8(&fs::read(&publisher.secret).unwrap()).unwrap();
    let payload_start = valid
        .windows(b"Cavetto/App/v1\n".len())
        .position(|chunk| chunk == b"Cavetto/App/v1\n")
        .unwrap();
    let payload = &valid[payload_start..valid.len() - cavetto_install::SIGNATURE_LEN];
    let auth = sha256(&publisher.public);
    let mut fields = Manifest::new(ID, &auth, 1, 1);
    fields.capabilities = vec!["storage.app".into()];
    for field in ["id", "capabilities", "version", "publisher", "schema"] {
        let mut manifest = fields.clone();
        match field {
            "id" => manifest.app = OTHER.into(),
            "capabilities" => manifest.capabilities.push("os.health".into()),
            "version" => manifest.version = 2,
            "publisher" => manifest.publisher = "other-publisher".into(),
            _ => manifest.schema = 2,
        }
        let mut package = manifest.pack(payload).unwrap();
        package.extend_from_slice(&key.sign(&package));
        assert!(app::verify(&package, &publisher.public).is_err(), "{field}");
    }
}

#[cfg(unix)]
#[test]
fn redirects_at_profile_storage_or_staging_cannot_overwrite_user_files() {
    use std::os::unix::fs::symlink;
    let p = Publisher::new();
    let root = tempdir().unwrap();
    let destination = tempdir().unwrap();
    let profile = root.path().join("redirect");
    symlink(destination.path(), &profile).unwrap();
    assert!(Core::open_apps(&profile).is_err());
    assert!(fs::read_dir(destination.path()).unwrap().next().is_none());

    let mut core = Core::open_apps(root.path()).unwrap();
    core.import_app(&p.package(ID, 1), &p.public).unwrap();
    let installed = core.begin_trusted_app(ID).unwrap();
    core.confirm_app(&installed).unwrap();
    let sandbox = installed.sandbox_dir.clone();
    drop(installed);
    let private = destination.path().join("user.txt");
    fs::write(&private, b"user data").unwrap();
    let dir = core
        .spaces()
        .system_root
        .join("installs")
        .join(sha256(ID.as_bytes()));
    symlink(&private, dir.join(".pending")).unwrap();
    core.set_app_enabled(ID, false).unwrap();
    core.set_app_enabled(ID, true).unwrap();
    assert_eq!(fs::read(&private).unwrap(), b"user data");
    symlink(destination.path(), sandbox.join("storage")).unwrap();
    assert!(core.begin_trusted_app(ID).is_err());
    assert!(core
        .uninstall_tiered(ID, UninstallLevel::DeleteAppData)
        .is_err());
    assert_eq!(fs::read(private).unwrap(), b"user data");
}

#[test]
fn signed_metadata_cannot_fall_back_to_a_legacy_unchecked_record() {
    let p = Publisher::new();
    let root = tempdir().unwrap();
    let mut core = Core::open_apps(root.path()).unwrap();
    core.import_app(&p.package(ID, 1), &p.public).unwrap();
    let path = core
        .spaces()
        .system_root
        .join("installs")
        .join(sha256(ID.as_bytes()))
        .join("record.json");
    drop(core);
    let mut metadata: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let fields = metadata.as_object_mut().unwrap();
    fields.remove("format");
    fields.remove("checksum");
    fields.insert("health".into(), json!("Stable"));
    fs::write(path, metadata.to_string()).unwrap();
    let mut core = Core::open_apps(root.path()).unwrap();
    assert!(core.install_status(ID).is_err());
    assert!(core.begin_trusted_app(ID).is_err());
}

#[cfg(unix)]
#[test]
fn misdirected_vm_lease_blocks_only_its_own_application() {
    use std::os::unix::fs::symlink;
    let p = Publisher::new();
    let root = tempdir().unwrap();
    let mut core = Core::open_apps(root.path()).unwrap();
    core.import_app(&p.package(ID, 1), &p.public).unwrap();
    core.import_app(&p.package(OTHER, 1), &p.public).unwrap();
    let lock = core
        .spaces()
        .system_root
        .join("installs")
        .join(sha256(ID.as_bytes()))
        .join("runtime.lock");
    let missing = root.path().join("user.file");
    symlink(&missing, &lock).unwrap();
    assert!(core.begin_trusted_app(ID).is_err());
    assert!(core.set_app_enabled(ID, false).is_err());
    drop(core);
    let mut core = Core::open_apps(root.path()).unwrap();
    assert!(core.install_status(ID).is_err());
    assert!(core.begin_trusted_app(ID).is_err());
    let live = core.begin_trusted_app(OTHER).unwrap();
    core.confirm_app(&live).unwrap();
    assert!(!missing.exists());
}

#[cfg(unix)]
#[test]
fn profile_leases_reject_redirects_without_creating_or_changing_external_files() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let root = tempdir().unwrap();
    let core = Core::open_apps(root.path()).unwrap();
    let lease = core.spaces().system_root.join("installs/store.lock");
    assert_eq!(lease.metadata().unwrap().permissions().mode() & 0o077, 0);
    assert!(Core::open_apps(root.path()).is_err());
    drop(core);
    fs::remove_file(&lease).unwrap();
    let user_file = root.path().join("user.file");
    symlink(&user_file, &lease).unwrap();
    assert!(Core::open_apps(root.path()).is_err());
    assert!(!user_file.exists());
    fs::write(&user_file, b"important").unwrap();
    assert!(Core::open_apps(root.path()).is_err());
    fs::remove_file(&lease).unwrap();
    fs::hard_link(&user_file, &lease).unwrap();
    assert!(Core::open_apps(root.path()).is_err());
    assert_eq!(fs::read(&user_file).unwrap(), b"important");
    fs::remove_file(lease).unwrap();
    assert!(Core::open_apps(root.path()).is_ok());
}

#[test]
fn file_dialog_admission_reads_the_selected_handles_from_the_start_with_strict_limits() {
    use std::io::{Read, Seek, SeekFrom};
    let p = Publisher::new();
    let expected = p.package(ID, 1);
    let archive = p.dir.path().join(format!("{ID}-1.cavetto"));
    let key = p.dir.path().join("publisher.pub");
    let open = |path: &std::path::Path| fs::File::open(path).unwrap();
    let mut package_file = open(&archive);
    let mut public_file = open(&key);
    package_file.read_exact(&mut [0_u8; 8]).unwrap();
    public_file.seek(SeekFrom::End(0)).unwrap();
    fs::rename(&archive, archive.with_extension("selected")).unwrap();
    fs::rename(&key, key.with_extension("selected")).unwrap();
    fs::write(&archive, b"replaced").unwrap();
    fs::write(&key, [0_u8; 32]).unwrap();
    let bytes = app::read_package_file(package_file).unwrap();
    let public = app::read_public_key_file(public_file).unwrap();
    assert_eq!(bytes, expected);
    assert_eq!(public, p.public);
    assert_eq!(app::verify(&bytes, &public).unwrap().id, ID);
    assert!(app::verify(&bytes, &app::read_public_key(&key).unwrap()).is_err());

    for length in [0, 31, 33] {
        fs::File::create(&key).unwrap().set_len(length).unwrap();
        assert!(app::read_public_key_file(open(&key)).is_err());
        assert!(app::read_public_key(&key).is_err());
    }
    let max = app::MAX_PACKAGE_BYTES;
    let file = fs::File::create(&archive).unwrap();
    file.set_len(max as u64).unwrap();
    assert_eq!(app::read_package_file(open(&archive)).unwrap().len(), max);
    file.set_len(max as u64 + 1).unwrap();
    assert!(app::read_package_file(open(&archive)).is_err());
    assert!(app::read_package(&archive).is_err());
    #[cfg(unix)]
    {
        assert!(app::read_package_file(open(p.dir.path())).is_err());
        assert!(app::read_public_key_file(open(p.dir.path())).is_err());
    }
}

#[test]
fn installation_names_allow_rtl_and_joined_emoji_without_direction_overrides_or_extra_lines() {
    let p = Publisher::new();
    let inspect = |name: &str| {
        let mut sidecar = p.sidecar(ID, 1);
        sidecar["name"] = json!(name);
        app::inspect_build(&sidecar.to_string(), SOURCE, "release")
    };
    for name in ["ملاحظاتي", "笔记 👩‍💻", "עברית", &"📘".repeat(80)] {
        assert_eq!(inspect(name).unwrap().name, name);
    }
    for name in [
        "",
        "\u{200b}\u{200c}\u{200d}\u{2060} \u{feff}",
        &"📘".repeat(81),
    ] {
        assert!(inspect(name).is_err());
    }
    for code in [
        0x1b, 0x85, 0x061c, 0x200e, 0x200f, 0x2028, 0x2029, 0x202a, 0x202b, 0x202c, 0x202d, 0x202e,
        0x2066, 0x2067, 0x2068, 0x2069,
    ] {
        let name = format!("Notes{}publisher", char::from_u32(code).unwrap());
        assert!(inspect(&name).is_err(), "U+{code:X}");
    }
}

#[test]
fn host_access_review_rechecks_installation_decision_and_idle_state() {
    use app::AccessChange::{Block, Restore};
    use cavetto_capability_gateway::PermissionState::{Denied, Granted};

    let p = Publisher::new();
    let root = tempdir().unwrap();
    let open = || Core::open_apps(root.path()).unwrap();
    let package = p.package(ID, 1);
    let cap = "storage.app";
    let mut core = open();
    core.import_app(&package, &p.public).unwrap();
    assert!(core.review_app_access(ID, cap).is_err());
    assert!(core.install_status(ID).unwrap().unwrap().needs_confirmation);
    {
        let app = core.begin_trusted_app(ID).unwrap();
        core.confirm_app(&app).unwrap();
        let (_owner, api) = endpoint(&app);
        api.invoke(cap, "set", &json!({"key":"draft","value":"resume"}))
            .unwrap();
    }
    assert!(core.review_app_access(ID, "file.picker").is_err());
    assert!(core.review_app_access(ID, "os.health").is_err());
    let canceled = core.review_app_access(ID, cap).unwrap();
    assert_eq!(canceled.state(), Granted);
    assert_eq!(canceled.change(), Some(Block));
    drop(canceled);

    let busy = core.review_app_access(ID, cap).unwrap();
    let app = core.begin_trusted_app(ID).unwrap();
    assert!(core.apply_app_access(busy, Block).is_err());
    drop(app);
    let changed = core.review_app_access(ID, cap).unwrap();
    let duplicate = core.review_app_access(ID, cap).unwrap();
    assert!(core.apply_app_access(duplicate, Restore).is_err());
    drop(core);

    let denied = open().apply_app_access(changed, Block).unwrap();
    assert_eq!(denied.state(), Denied);
    assert_eq!(denied.change(), Some(Restore));
    {
        let app = open().begin_trusted_app(ID).unwrap();
        let (_owner, api) = endpoint(&app);
        assert!(api.invoke(cap, "get", &json!({"key":"draft"})).is_err());
        assert!(api
            .invoke(cap, "set", &json!({"key":"draft","value":"new"}))
            .is_err());
    }
    let stale = open().review_app_access(ID, cap).unwrap();
    let restored = open().apply_app_access(denied, Restore).unwrap();
    assert!(open().apply_app_access(stale, Restore).is_err());
    assert_eq!(restored.state(), Granted);
    {
        let app = open().begin_trusted_app(ID).unwrap();
        let (_owner, api) = endpoint(&app);
        assert_eq!(
            api.invoke(cap, "get", &json!({"key":"draft"})).unwrap()["value"],
            "resume"
        );
    }

    let mut core = open();
    core.uninstall_tiered(ID, UninstallLevel::RetainAppData)
        .unwrap();
    core.import_app(&package, &p.public).unwrap();
    let app = core.begin_trusted_app(ID).unwrap();
    core.confirm_app(&app).unwrap();
    drop(app);
    assert_eq!(core.app_access_history(ID, cap).unwrap(), json!([]));
    let fresh = core.review_app_access(ID, cap).unwrap();
    assert_ne!(fresh.review_id(), restored.review_id());
    assert!(core.apply_app_access(restored, Block).is_err());
    assert_eq!(core.review_app_access(ID, cap).unwrap().state(), Granted);
}

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
#[test]
fn restored_feed_selection_requires_new_consent_and_preserves_storage_block() {
    use app::AccessChange::{Block, Restore};
    use cavetto_capability_gateway::PermissionState::{Denied, NotRequested};
    use cavetto_core::file_import::{feed_limit, LibraryError, LibraryRequest};

    let p = Publisher::new();
    let mut sidecar = p.sidecar(ID, 1);
    sidecar["capabilities"] = json!(["storage.app", "file.picker"]);
    p.build(sidecar);
    let file = p.dir.path().join("reader.cavetto");
    app::pack(p.dir.path(), &p.secret, &file).unwrap();
    let root = tempdir().unwrap();
    let open = || Core::open_apps(root.path()).unwrap();
    let picker = "file.picker";
    let storage = "storage.app";
    {
        let mut core = open();
        core.import_app(&app::read_package(&file).unwrap(), &p.public)
            .unwrap();
        let app = core.begin_trusted_app(ID).unwrap();
        core.confirm_app(&app).unwrap();
    }

    let files = open().review_app_access(ID, picker).unwrap();
    assert_eq!(files.state(), NotRequested);
    let denied = open().apply_app_access(files, Block).unwrap();
    assert_eq!(denied.state(), Denied);
    {
        let app = open().begin_trusted_app(ID).unwrap();
        let (owner, api) = endpoint(&app);
        assert!(matches!(
            LibraryRequest::begin_read_only(&owner, app.protected_profile().unwrap(), feed_limit),
            Err(LibraryError::Denied)
        ));
        api.invoke(storage, "set", &json!({"key":"feed","value":"local"}))
            .unwrap();
    }
    let storage_review = open().review_app_access(ID, storage).unwrap();
    open().apply_app_access(storage_review, Block).unwrap();
    let reset = open().apply_app_access(denied, Restore).unwrap();
    assert_eq!(reset.state(), NotRequested);
    let history = open().app_access_history(ID, picker).unwrap();
    let events = history.as_array().unwrap();
    assert_eq!(events.len(), 4);
    for event in events {
        let payload = &event["envelope"]["payload"];
        assert_eq!(payload["scope_summary"], "user_file_selection_requests");
        assert_ne!(payload["decision"], "allow");
    }
    assert_eq!(events[1]["envelope"]["payload"]["permission_state"], "denied");
    let restored = &events[3]["envelope"]["payload"];
    assert_eq!(restored["permission_state"], "not_requested");
    assert_eq!(restored["decision"], "prompt");
    assert_eq!(restored["reason"], "ask_each_time");
    assert_eq!(
        open().review_app_access(ID, picker).unwrap().state(),
        NotRequested
    );
    assert_eq!(
        open().review_app_access(ID, storage).unwrap().state(),
        Denied
    );
    let app = open().begin_trusted_app(ID).unwrap();
    let (owner, api) = endpoint(&app);
    // Noninteractive admission cannot open a chooser or confer a path.
    let gateway = owner.gateway();
    gateway
        .file_dialog_support(owner.subject().generation())
        .unwrap();
    assert!(
        !gateway
            .permissions()
            .evaluate(gateway.execution_context(), picker, None, None, false)
            .allowed
    );
    assert!(api.invoke(storage, "get", &json!({"key":"feed"})).is_err());
}


#[test]
fn unavailable_evidence_never_prevents_blocking_or_silently_restores_access() {
    use app::AccessChange::{Block, Restore};
    use cavetto_capability_gateway::PermissionState::{Denied, Granted};

    let p = Publisher::new();
    let root = tempdir().unwrap();
    let open = || Core::open_apps(root.path()).unwrap();
    let cap = "storage.app";
    let mut core = open();
    core.import_app(&p.package(ID, 1), &p.public).unwrap();
    let app = core.begin_trusted_app(ID).unwrap();
    core.confirm_app(&app).unwrap();
    drop(app);
    let evidence = core.spaces().system_root.join("evidence-v2");
    // A non-directory makes even privileged test runners observe the same I/O failure.
    fs::write(&evidence, b"unavailable").unwrap();
    let block = core.review_app_access(ID, cap).unwrap();
    assert!(core.apply_app_access(block, Block).is_err());
    assert!(core.app_access_history(ID, cap).is_err());
    drop(core);

    let restore = open().review_app_access(ID, cap).unwrap();
    assert_eq!(restore.state(), Denied);
    assert!(open().apply_app_access(restore, Restore).is_err());
    let retry = open().review_app_access(ID, cap).unwrap();
    assert_eq!(retry.state(), Denied);
    assert_eq!(fs::read(&evidence).unwrap(), b"unavailable");
    fs::remove_file(evidence).unwrap();
    assert_eq!(open().apply_app_access(retry, Restore).unwrap().state(), Granted);
    let events = open().app_access_history(ID, cap).unwrap();
    assert_eq!(events.as_array().unwrap().len(), 2);
    assert_eq!(events[1]["envelope"]["origin"], json!({"actor":"user","channel":"host_ui"}));
    assert_eq!(events[1]["envelope"]["payload"]["reason"], "restored");
}

// Register synthetic support only: these tests never call a desktop service.
fn synthetic_decision(
    core: &mut Core,
    capability: &str,
    decision: Option<bool>,
) -> cavetto_capability_gateway::PermissionState {
    use cavetto_capability_gateway::{CapabilityDescriptor, CapabilitySupport, GrantScope};
    let app = core.begin_trusted_app(ID).unwrap();
    let (owner, _) = endpoint(&app);
    let gateway = owner.gateway();
    gateway.permissions().register_capability(
        CapabilityDescriptor {
            id: capability.into(),
            category: "test".into(),
            requires_permission: true,
            description: "synthetic upgrade consent".into(),
        },
        CapabilitySupport::Supported {
            backend: "synthetic".into(),
        },
    );
    if let Some(allow) = decision {
        if allow {
            gateway
                .grant(
                    owner.subject().generation(),
                    capability,
                    GrantScope::Persistent,
                )
                .unwrap();
        } else {
            gateway
                .revoke(owner.subject().generation(), capability)
                .unwrap();
        }
    }
    gateway
        .permissions()
        .list_capabilities()
        .into_iter()
        .find(|(desc, _, _)| desc.id == capability)
        .unwrap()
        .2
}

fn consent_package(publisher: &Publisher, version: u64, capabilities: &[&str]) -> Vec<u8> {
    let mut metadata = publisher.sidecar(ID, version);
    metadata["capabilities"] = json!(capabilities);
    publisher.build(metadata);
    let file = publisher
        .dir
        .path()
        .join(format!("consent-{version}.cavetto"));
    app::pack(publisher.dir.path(), &publisher.secret, &file).unwrap();
    app::read_package(&file).unwrap()
}

fn confirm_consent_release(core: &mut Core) {
    let app = core.begin_trusted_app(ID).unwrap();
    core.confirm_app(&app).unwrap();
}

#[test]
fn upgrade_consent_continuity_and_reintroduction_use_the_common_install_boundary() {
    use cavetto_capability_gateway::PermissionState::{Denied, Granted};
    for capability in ["notifications", "clipboard"] {
        for allow in [true, false] {
            let publisher = Publisher::new();
            let root = tempdir().unwrap();
            let mut core = Core::open_apps(root.path()).unwrap();
            let declared = ["storage.app", capability];
            let first = consent_package(&publisher, 1, &declared);
            core.import_app(&first, &publisher.public).unwrap();
            confirm_consent_release(&mut core);
            let expected = if allow { Granted } else { Denied };
            assert_eq!(
                synthetic_decision(&mut core, capability, Some(allow)),
                expected
            );
            let continuous = consent_package(&publisher, 2, &declared);
            core.import_app(&continuous, &publisher.public).unwrap();
            confirm_consent_release(&mut core);
            assert_eq!(synthetic_decision(&mut core, capability, None), expected);
            let omitted = consent_package(&publisher, 3, &["storage.app"]);
            core.import_app(&omitted, &publisher.public).unwrap();
            confirm_consent_release(&mut core);
            let reintroduced = consent_package(&publisher, 4, &declared);
            core.import_app(&reintroduced, &publisher.public).unwrap();
            confirm_consent_release(&mut core);
            assert_eq!(
                synthetic_decision(&mut core, capability, None),
                Denied,
                "{capability}: reintroduced request inherited an old decision"
            );
        }
    }
}

#[test]
fn canceled_and_failed_upgrade_selection_preserve_both_desktop_decisions() {
    for allow in [true, false] {
        let publisher = Publisher::new();
        let root = tempdir().unwrap();
        let mut core = Core::open_apps(root.path()).unwrap();
        let declared = ["storage.app", "notifications", "clipboard"];
        let first = consent_package(&publisher, 1, &declared);
        core.import_app(&first, &publisher.public).unwrap();
        confirm_consent_release(&mut core);
        for capability in ["notifications", "clipboard"] {
            synthetic_decision(&mut core, capability, Some(allow));
        }
        let omitted = consent_package(&publisher, 2, &["storage.app"]);
        core.import_app(&omitted, &publisher.public).unwrap();
        confirm_consent_release(&mut core);
        let grants = core
            .spaces()
            .sandbox_root
            .join(sha256(ID.as_bytes()))
            .join("grants.json");
        let before = fs::read(&grants).unwrap();
        let candidate = consent_package(&publisher, 3, &declared);
        // Verification followed by cancellation does not enter the installer.
        app::verify(&candidate, &publisher.public).unwrap();
        assert_eq!(fs::read(&grants).unwrap(), before);
        assert!(core
            .import_app(&candidate[..candidate.len() - 1], &publisher.public)
            .is_err());
        assert_eq!(fs::read(&grants).unwrap(), before);
        let app = core.begin_trusted_app(ID).unwrap();
        let oversized = app.sandbox_dir.join("upgrade-fixture-large.bin");
        fs::File::create(&oversized)
            .unwrap()
            .set_len((32 << 20) + 1)
            .unwrap();
        drop(app);
        assert!(core.import_app(&candidate, &publisher.public).is_err());
        assert_eq!(core.trusted_app_info(ID).unwrap().version, 2);
        assert_eq!(fs::read(&grants).unwrap(), before);
        fs::remove_file(oversized).unwrap();
        core.import_app(&candidate, &publisher.public).unwrap();
        confirm_consent_release(&mut core);
        for capability in ["notifications", "clipboard"] {
            assert_eq!(
                synthetic_decision(&mut core, capability, None),
                cavetto_capability_gateway::PermissionState::Denied
            );
        }
    }
}
