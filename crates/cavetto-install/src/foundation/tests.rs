use super::*;
use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;

struct Fixture {
    root: TempDir,
    install: PathBuf,
    key: PathBuf,
    secret: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let key = root.path().join("publisher.pub");
        let secret = root.path().join("signing.pk8");
        generate_key(&secret, &key).unwrap();
        let install = root.path().join("installation");
        for role in ROLES {
            // This would throw if staging evaluated the target application.
            let source = format!("throw Error('{role}');");
            let manifest = serde_json::json!({"artifact_id":format!("{role}:release"),
                "build_profile":"release","artifact_digest":hash(source.as_bytes())});
            fs::write(root.path().join(format!("{role}.js")), source).unwrap();
            fs::write(
                root.path().join(format!("{role}.js.manifest.json")),
                manifest.to_string(),
            )
            .unwrap();
        }
        Self {
            root,
            install,
            key,
            secret,
        }
    }

    fn package(&self, version: u64) -> PathBuf {
        let output = self.root.path().join(format!("v{version}.cavetto"));
        pack(self.root.path(), version, &self.secret, &output).unwrap();
        output
    }

    fn stage(&self, version: u64) -> PathBuf {
        let file = self.package(version);
        stage(&self.install, &self.key, &file).unwrap();
        file
    }

    fn open(&self) -> Session {
        Session::begin(&self.install, &self.key).unwrap()
    }

    fn status(&self) -> serde_json::Value {
        status(&self.install).unwrap()
    }
}

#[test]
fn untrusted_modified_or_incompatible_artifacts_never_register() {
    let f = Fixture::new();
    let stranger = Fixture::new();
    let archive = f.package(1);
    assert!(stage(&f.install, &stranger.key, &archive).is_err());
    let mut content = fs::read(&archive).unwrap();
    let mut package = verify(&fs::read(&f.key).unwrap(), &content).unwrap();
    content[HEADER.len() + 1] ^= 1;
    fs::write(&archive, content).unwrap();
    assert!(stage(&f.install, &f.key, &archive).is_err());
    let signer = Ed25519KeyPair::from_pkcs8(&fs::read(&f.secret).unwrap()).unwrap();
    for mutation in ["schema", "feature", "role", "source", "engine"] {
        let original = serde_json::to_vec(&package).unwrap();
        match mutation {
            "schema" => package.data_schema = 2,
            "feature" => package.apps[2].requires[0] = "files.save@2".into(),
            "role" => package.apps.swap(0, 1),
            "source" => package.apps[1].source.push(' '),
            _ => package.engine = "unsupported".into(),
        }
        fs::write(&archive, sign(&signer, &package).unwrap()).unwrap();
        assert!(stage(&f.install, &f.key, &archive).is_err(), "{mutation}");
        assert!(!f.install.exists());
        package = serde_json::from_slice(&original).unwrap();
    }
}

#[test]
fn a_trial_is_not_an_activation_and_cannot_outlive_its_lease() {
    let f = Fixture::new();
    f.stage(1);
    assert!(f.status()["active"].is_null());
    {
        let session = f.open();
        assert!(session.needs_confirmation());
        assert_eq!(f.status()["trial"]["version"], 1);
        assert!(Session::begin(&f.install, &f.key).is_err());
        assert!(uninstall(&f.install, &f.key).is_err());
        session.confirm_first_frame().unwrap();
        session.confirm_first_frame().unwrap();
        assert!(!session.needs_confirmation());
    }
    let v2 = f.stage(2);
    assert_eq!(f.open().version(), 2);
    assert_eq!(f.open().version(), 1);
    assert!(f.status()["recovery"]
        .as_str()
        .unwrap()
        .contains("before first frame"));
    stage(&f.install, &f.key, &v2).unwrap();
    f.open().confirm_first_frame().unwrap();
    assert_eq!(f.status()["active"]["version"], 2);
    rollback(&f.install, &f.key).unwrap();
    assert_eq!(f.status()["active"]["version"], 2);
    f.open().confirm_first_frame().unwrap();
    assert_eq!(f.status()["active"]["version"], 1);
    assert_eq!(f.status()["highest"]["version"], 2);
    assert!(stage(&f.install, &f.key, &v2).is_err());
}

#[test]
fn corrupt_pending_release_falls_back_without_reopening_active_source() {
    let f = Fixture::new();
    f.stage(1);
    f.open().confirm_first_frame().unwrap();
    f.stage(2);
    let digest = f.status()["pending"]["digest"].as_str().unwrap().to_owned();
    let path = f.install.join("releases").join(format!("{digest}.cavetto"));
    fs::write(path, "changed").unwrap();
    let live = f.open();
    assert_eq!(live.version(), 1);
    assert!(f.status()["recovery"]
        .as_str()
        .unwrap()
        .contains("digest mismatch"));
    let digest = f.status()["active"]["digest"].as_str().unwrap().to_owned();
    fs::write(
        f.install.join("releases").join(format!("{digest}.cavetto")),
        "invalid",
    )
    .unwrap();
    assert!(live.source("shell").unwrap().0.contains("throw Error"));
    assert!(live.source("../shell").is_err());
    drop(live);
    assert!(Session::begin(&f.install, &f.key).is_err());
}

#[test]
fn uninstall_retains_independent_files_and_only_same_publisher_can_restore() {
    let f = Fixture::new();
    let other = Fixture::new();
    let original = f.stage(1);
    let authority = |session: &Session, role| {
        let (_, manifest) = session.source(role).unwrap();
        serde_json::from_str::<serde_json::Value>(&manifest).unwrap()["installation"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let (dir, original_grants, old_authority) = {
        let live = f.open();
        live.confirm_first_frame().unwrap();
        assert_ne!(authority(&live, "shell"), authority(&live, "feed-reader"));
        (
            live.data_dir(),
            live.grants_path(),
            authority(&live, "shell"),
        )
    };
    fs::create_dir_all(&dir).unwrap();
    fs::write(&original_grants, b"old authority").unwrap();
    let copy = dir.join("user-copy.txt");
    fs::write(&copy, b"export").unwrap();
    let stranger = other.package(2);
    let external = f
        .install
        .join(format!("{}.cavetto", hash(&fs::read(&original).unwrap())));
    fs::copy(&original, &external).unwrap();
    assert!(uninstall(&f.install, &other.key).is_err());
    assert_eq!(
        uninstall(&f.install, &f.key).unwrap()["packages_removed"],
        1
    );
    assert!(external.exists());
    assert!(Session::begin(&f.install, &f.key).is_err());
    assert!(stage(&f.install, &other.key, &stranger).is_err());
    stage(&f.install, &f.key, &original).unwrap();
    let restored = f.open();
    assert_eq!(restored.data_dir(), dir);
    assert_ne!(authority(&restored, "shell"), old_authority);
    assert_ne!(restored.grants_path(), original_grants);
    assert!(!restored.grants_path().exists());
    assert_eq!(fs::read(copy).unwrap(), b"export");
}

#[test]
fn signing_refuses_to_overwrite_keys_or_mismatched_build_output() {
    let f = Fixture::new();
    let before = fs::read(&f.secret).unwrap();
    assert!(generate_key(&f.secret, &f.key).is_err());
    assert_eq!(fs::read(&f.secret).unwrap(), before);
    fs::write(f.root.path().join("shell.js"), "modified").unwrap();
    let dest = f.root.path().join("out.cavetto");
    assert!(pack(f.root.path(), 1, &f.secret, &dest).is_err());
    assert!(!dest.exists());
}

#[test]
fn inconsistent_pins_and_epochs_cannot_change_selection() {
    let f = Fixture::new();
    f.stage(2);
    f.open().confirm_first_frame().unwrap();
    f.stage(3);
    let record = f.install.join("installation.json");
    let saved = f.status();
    let version4 = f.package(4);
    for field in ["highest", "grant_epoch", "trial", "pending", "digest"] {
        let mut bad = saved.clone();
        match field {
            "highest" => bad[field] = serde_json::Value::Null,
            "grant_epoch" => bad[field] = 0.into(),
            "trial" => bad[field] = bad["pending"].clone(),
            "pending" => bad[field]["version"] = 1.into(),
            _ => bad["highest"]["digest"] = "a".repeat(64).into(),
        }
        let bytes = serde_json::to_vec(&bad).unwrap();
        fs::write(&record, &bytes).unwrap();
        assert!(Session::begin(&f.install, &f.key).is_err(), "{field}");
        assert!(stage(&f.install, &f.key, &version4).is_err(), "{field}");
        assert_eq!(fs::read(&record).unwrap(), bytes);
    }
    fs::write(record, serde_json::to_vec(&saved).unwrap()).unwrap();
    assert_eq!(f.open().version(), 3);
}

#[test]
fn delete_app_data_reclaims_sandbox_and_system_while_preserving_cavetto_home() {
    let f = Fixture::new();
    f.stage(1);
    let data_dir = {
        let s = f.open();
        s.confirm_first_frame().unwrap();
        s.data_dir()
    };
    let foundation_root = data_dir.join("apps/foundation");
    fs::create_dir_all(data_dir.join("system")).unwrap();
    fs::create_dir_all(data_dir.join("sandboxes/app1")).unwrap();
    fs::create_dir_all(foundation_root.join("Documents")).unwrap();
    fs::create_dir_all(foundation_root.join("Archive")).unwrap();
    fs::create_dir_all(foundation_root.join("Exports")).unwrap();
    fs::write(data_dir.join("system/cache.bin"), b"sys-cache").unwrap();
    fs::write(data_dir.join("sandboxes/app1/kv.json"), b"sandbox-kv").unwrap();
    fs::write(foundation_root.join("board.json"), b"[\"a\"]").unwrap();
    fs::write(foundation_root.join("last-save.json"), b"{}").unwrap();
    fs::write(foundation_root.join("Documents/doc.txt"), b"keep-doc").unwrap();
    fs::write(foundation_root.join("Archive/arc.txt"), b"keep-arc").unwrap();
    fs::write(foundation_root.join("Exports/exp.txt"), b"keep-exp").unwrap();

    let receipt =
        uninstall_with_policy(&f.install, &f.key, UninstallPolicy::DeleteAppData).unwrap();
    assert_eq!(receipt["data_policy"], "delete");
    assert_eq!(receipt["app_data_deleted"], true);
    assert_eq!(receipt["cavetto_home_preserved"], true);
    assert!(receipt["reclaimed_bytes"].as_u64().unwrap() > 0);
    assert!(!data_dir.join("system").exists());
    assert!(!data_dir.join("sandboxes").exists());
    assert!(!foundation_root.join("board.json").exists());
    assert!(!foundation_root.join("last-save.json").exists());
    assert_eq!(
        fs::read(foundation_root.join("Documents/doc.txt")).unwrap(),
        b"keep-doc"
    );
    assert_eq!(
        fs::read(foundation_root.join("Archive/arc.txt")).unwrap(),
        b"keep-arc"
    );
    assert_eq!(
        fs::read(foundation_root.join("Exports/exp.txt")).unwrap(),
        b"keep-exp"
    );
    assert_eq!(f.status()["active"], serde_json::Value::Null);
    assert!(stage(&f.install, &f.key, &f.package(2)).is_ok());
}
