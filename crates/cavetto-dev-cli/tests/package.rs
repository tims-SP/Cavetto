//! Invoke the real CLI without a development server. Core launch calls below
//! model host acknowledgements only, not a GUI or JS execution test.
use cavetto_core::Core;
use cavetto_install::sha256;
use serde_json::{json, Value};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::tempdir;

const ID: &str = "org.example.notes";

fn command(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cavetto-dev"));
    command
        .current_dir(root)
        .env_remove("CAVETTO_DEV_RUNTIME_ENDPOINT")
        .env_remove("CAVETTO_DEV_RUNTIME_TOKEN")
        .arg("package");
    command
}

fn data(output: Output) -> Value {
    assert!(
        output.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["ok"], true);
    result["data"].clone()
}

fn build(root: &Path, version: u64) {
    let source = format!("throw new Error('never run when packaging v{version}');");
    let digest = sha256(source.as_bytes());
    fs::create_dir_all(root.join("dist")).unwrap();
    fs::write(root.join("dist/app.js"), source).unwrap();
    let manifest = json!({
        "artifact_id": ID, "name": "Notes", "version": version,
        "capabilities": ["storage.app"], "artifact_digest": digest,
        "code_revision": format!("rev-{}", &digest[..12]),
        "framework": "solid", "build_profile": "release", "artifact_format": "source_js",
        "sourcemap_file": null, "sourcemap_digest": null, "modules": []
    });
    fs::write(root.join("dist/app.js.manifest.json"), manifest.to_string()).unwrap();
}

#[test]
fn local_cli_manages_signed_releases_and_offline_trust_with_no_rpc() {
    let work = tempdir().unwrap();
    let root = work.path();
    let run = |args: &[&str]| data(command(root).args(args).output().unwrap());
    let reject = |args: &[&str]| {
        let output = command(root).args(args).output().unwrap();
        assert!(!output.status.success(), "{args:?}");
        assert!(output.stdout.is_empty());
    };
    let manage = |operation: &str| run(&[operation, "--id", ID, "--data-dir", "user"]);
    let install = |package: &str| {
        run(&[
            "install",
            "--package",
            package,
            "--public",
            "publisher.pub",
            "--data-dir",
            "user",
        ])
    };
    let user = root.join("user");
    build(root, 1);
    let keygen = [
        "keygen",
        "--public",
        "publisher.pub",
        "--secret",
        "secret.pk8",
    ];
    let identity = run(&keygen);
    assert_eq!(identity.as_object().unwrap().len(), 1);
    reject(&keygen);
    run(&["keygen", "--public", "other.pub", "--secret", "other.pk8"]);
    let v1 = run(&[
        "pack",
        "--dist",
        "dist",
        "--secret",
        "secret.pk8",
        "--out",
        "v1.cavetto",
    ]);
    assert_eq!(v1["id"], ID);
    assert_eq!(v1["publisher"], identity["publisher"]);
    assert_eq!(
        run(&[
            "verify",
            "--package",
            "v1.cavetto",
            "--public",
            "publisher.pub"
        ]),
        v1
    );
    reject(&["verify", "--package", "v1.cavetto", "--public", "other.pub"]);
    assert!(!user.exists());
    assert_eq!(install("v1.cavetto"), v1);
    let first = manage("status");
    assert_eq!(first["name"], "Notes");
    assert_eq!(first["needs_confirmation"], true);
    assert_eq!(first["version"], 1);
    assert_eq!(first["previous"], Value::Null);
    assert_eq!(first["capabilities"], json!(["storage.app"]));
    assert_eq!(
        run(&["list", "--data-dir", "user"])["applications"],
        json!([first])
    );

    {
        let mut core = Core::open_apps(&user).unwrap();
        let app = core.begin_trusted_app(ID).unwrap();
        core.confirm_app(&app).unwrap();
        drop(core);
        assert_eq!(manage("status")["needs_confirmation"], false);
        assert_eq!(
            run(&["list", "--data-dir", "user"])["applications"][0]["id"],
            ID
        );
        reject(&["disable", "--id", ID, "--data-dir", "user"]);
        reject(&["uninstall", "--id", ID, "--data-dir", "user"]);
        reject(&[
            "install",
            "--package",
            "v1.cavetto",
            "--public",
            "publisher.pub",
            "--data-dir",
            "user",
        ]);
        drop(app);
    }
    assert_eq!(manage("disable")["enabled"], false);
    assert!(Core::open_apps(&user)
        .unwrap()
        .begin_trusted_app(ID)
        .is_err());
    assert_eq!(manage("enable")["enabled"], true);
    build(root, 2);
    run(&["pack", "--secret", "secret.pk8", "--out", "v2.cavetto"]);
    assert_eq!(install("v2.cavetto")["version"], 2);
    assert_eq!(manage("status")["previous"], 1);
    let rollback = manage("rollback");
    assert_eq!(rollback["version"], 1);
    assert_eq!(rollback["highest"], 2);

    let selected = Core::open_apps(&user)
        .unwrap()
        .spaces()
        .system_root
        .join("installs")
        .join(sha256(ID.as_bytes()))
        .join("release-1.bin");
    let repair = |package, key| {
        [
            "repair",
            "--package",
            package,
            "--public",
            key,
            "--data-dir",
            "user",
        ]
    };
    let original = repair("v1.cavetto", "publisher.pub");
    reject(&original);
    fs::write(&selected, b"incomplete").unwrap();
    reject(&["list", "--data-dir", "user"]);
    reject(&repair("v2.cavetto", "publisher.pub"));
    reject(&repair("v1.cavetto", "other.pub"));
    assert_eq!(fs::read(&selected).unwrap(), b"incomplete");
    assert_eq!(run(&original), v1);
    assert_eq!(manage("status"), rollback);
    reject(&original);

    reject(&[
        "uninstall",
        "--id",
        ID,
        "--data-dir",
        "user",
        "--level",
        "unsafe",
    ]);
    assert_eq!(manage("status")["installed"], true);
    let retain = manage("uninstall");
    assert_eq!(retain["sandbox_retained"], true);
    assert_eq!(manage("status")["installed"], false);
    reject(&[
        "install",
        "--package",
        "v1.cavetto",
        "--public",
        "publisher.pub",
        "--data-dir",
        "user",
    ]);
    assert_eq!(install("v2.cavetto")["version"], 2);
    fs::remove_file(root.join("publisher.pub")).unwrap();
    fs::remove_file(root.join("secret.pk8")).unwrap();
    // User launches solely with the independently pinned public key. No
    // publisher files or command-line trust inputs are needed at restart.
    {
        let mut core = Core::open_apps(&user).unwrap();
        let app = core.begin_trusted_app(ID).unwrap();
        assert_eq!(app.info.version, 2);
        core.confirm_app(&app).unwrap();
    }
    let deleted = run(&[
        "uninstall",
        "--id",
        ID,
        "--data-dir",
        "user",
        "--level",
        "delete-app-data",
    ]);
    assert_eq!(deleted["sandbox_retained"], false);
    assert_eq!(deleted["cavetto_home_preserved"], true);
    assert_eq!(manage("status")["highest"], 2);
    reject(&["status", "--id", "org.unknown.app", "--data-dir", "user"]);
}

#[cfg(target_os = "linux")]
#[test]
fn linux_defaults_ignore_relative_xdg_paths_and_reject_missing_home() {
    let root = tempdir().unwrap();
    let base = root.path();
    let home = base.join("user home");
    let xdg = base.join("data");
    let list = |path: &Path| {
        data(
            command(base)
                .env("HOME", &home)
                .env("XDG_DATA_HOME", path)
                .arg("list")
                .output()
                .unwrap(),
        )
    };
    assert_eq!(list(&xdg)["applications"], json!([]));
    assert!(xdg.join("cavetto/installed-apps/system").is_dir());
    assert_eq!(list(Path::new("relative"))["applications"], json!([]));
    assert!(home
        .join(".local/share/cavetto/installed-apps/system")
        .is_dir());
    assert!(!base.join("relative").exists());
    let output = command(base)
        .env_remove("HOME")
        .env_remove("XDG_DATA_HOME")
        .arg("list")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--data-dir"));
}

#[test]
fn retained_storage_can_be_purged_without_reinstall_or_original_publisher_files() {
    use cavetto_core::execution::SourceGeneration;

    let work = tempdir().unwrap();
    let root = work.path();
    let run = |args: &[&str]| data(command(root).args(args).output().unwrap());
    let purge = || {
        command(root)
            .args(["purge", "--id", ID, "--data-dir", "user"])
            .output()
            .unwrap()
    };
    build(root, 1);
    run(&["keygen", "--secret", "key.pk8", "--public", "key.pub"]);
    run(&["pack", "--secret", "key.pk8", "--out", "pkg.cavetto"]);
    run(&[
        "install",
        "--package",
        "pkg.cavetto",
        "--public",
        "key.pub",
        "--data-dir",
        "user",
    ]);
    for file in ["key.pub", "key.pk8", "pkg.cavetto"] {
        fs::remove_file(root.join(file)).unwrap();
    }
    let user = root.join("user");
    {
        let mut core = Core::open_apps(&user).unwrap();
        core.write_home_file("Documents/keep.txt", b"saved by user")
            .unwrap();
        let launch = core.begin_trusted_app(ID).unwrap();
        core.confirm_app(&launch).unwrap();
        let (_generation, execution) = SourceGeneration::prepare(
            ID,
            &launch.installation,
            launch.info.version,
            None,
            launch.sandbox_dir.join("storage"),
            &["storage.app"],
        )
        .unwrap();
        execution
            .invoke(
                "storage.app",
                "set",
                &json!({"key":"note","value":"private draft"}),
            )
            .unwrap();
    }
    assert!(!purge().status.success());
    let retained = run(&[
        "uninstall",
        "--level",
        "retain",
        "--id",
        ID,
        "--data-dir",
        "user",
    ]);
    assert_eq!(retained["sandbox_retained"], true);
    let receipt = data(purge());
    assert!(receipt["reclaimed_files"].as_u64().unwrap() > 0);
    assert_eq!(receipt["cavetto_home_preserved"], true);
    assert!(receipt.get("cleared_paths").is_none());
    assert!(!purge().status.success());
    let core = Core::open_apps(&user).unwrap();
    let status = core.install_status(ID).unwrap().unwrap();
    assert!(!status.sandbox_retained);
    assert_eq!(status.highest, 1);
    assert_eq!(
        core.read_home_file("Documents/keep.txt").unwrap(),
        b"saved by user"
    );
}

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
#[test]
fn package_access_scopes_each_review_to_one_installed_capability() {
    use cavetto_core::execution::SourceGeneration;

    let work = tempdir().unwrap();
    let root = work.path();
    let user = root.join("user");
    build(root, 1);
    let manifest = root.join("dist/app.js.manifest.json");
    let mut metadata: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    metadata["capabilities"] = json!(["storage.app", "file.picker"]);
    fs::write(manifest, metadata.to_string()).unwrap();
    let run = |args: &[&str]| data(command(root).args(args).output().unwrap());
    run(&["keygen", "--public", "local.pub", "--secret", "test.pk8"]);
    run(&["pack", "--secret", "test.pk8", "--out", "reader.cavetto"]);
    let info = run(&[
        "install",
        "--package",
        "reader.cavetto",
        "--public",
        "local.pub",
        "--data-dir",
        "user",
    ]);
    let access = |capability: &str, args: &[&str]| {
        command(root)
            .args([
                "access",
                "--data-dir",
                "user",
                "--id",
                ID,
                "--capability",
                capability,
            ])
            .args(args)
            .output()
            .unwrap()
    };
    let storage = "storage.app";
    let picker = "file.picker";
    assert!(!access(storage, &[]).status.success());
    {
        let mut core = Core::open_apps(&user).unwrap();
        let app = core.begin_trusted_app(ID).unwrap();
        core.confirm_app(&app).unwrap();
        drop(core);
        assert!(!access(storage, &[]).status.success());
        let (_owner, endpoint) = SourceGeneration::prepare_installed(&app).unwrap();
        endpoint
            .invoke(storage, "set", &json!({"key":"draft","value":"kept"}))
            .unwrap();
    }
    let read = data(access(storage, &[]));
    assert_eq!(read["changed"], false);
    assert_eq!(read["permission_target"], "installed_app");
    assert_eq!(read["review"]["app"], info);
    assert_eq!(read["review"]["state"], "granted");
    let review_id = read["review"]["review_id"].as_str().unwrap();
    assert!(!access(picker, &["--block", review_id]).status.success());
    assert!(!access(storage, &["--restore", review_id]).status.success());
    let denied = data(access(storage, &["--block", review_id]));
    assert_eq!(denied["changed"], true);
    assert_eq!(denied["review"]["state"], "denied");
    assert!(!access(storage, &["--block", review_id]).status.success());
    {
        let app = Core::open_apps(&user)
            .unwrap()
            .begin_trusted_app(ID)
            .unwrap();
        let (_owner, endpoint) = SourceGeneration::prepare_installed(&app).unwrap();
        assert!(endpoint
            .invoke(storage, "get", &json!({"key":"draft"}))
            .is_err());
    }
    let restore = denied["review"]["review_id"].as_str().unwrap();
    assert_eq!(
        data(access(storage, &["--restore", restore]))["review"]["state"],
        "granted"
    );
    let review = data(access(picker, &[]));
    let id = review["review"]["review_id"].as_str().unwrap();
    let denied = data(access(picker, &["--block", id]));
    assert_eq!(denied["review"]["state"], "denied");
    let restore = denied["review"]["review_id"].as_str().unwrap();
    assert_eq!(
        data(access(picker, &["--restore", restore]))["review"]["state"],
        "not_requested"
    );
    let history = data(access(picker, &["--history"]));
    assert_eq!(history["changed"], false);
    let events = history["history"].as_array().unwrap();
    assert_eq!(events.len(), 4);
    for (event, expected) in events.iter().zip([
        "block_requested",
        "blocked",
        "restore_requested",
        "ask_each_time",
    ]) {
        let record = &event["envelope"];
        assert_eq!(record["origin"], json!({"actor":"agent","channel":"cli"}));
        assert_eq!(record["payload"]["capability_id"], picker);
        assert_eq!(record["payload"]["reason"], expected);
        assert_eq!(record["persistence_class"], "critical");
        assert!(record["context"]["generation_id"].is_string());
        assert!(record["context"]["operation_id"].is_string());
    }
    let context = |i: usize| &events[i]["envelope"]["context"];
    assert_eq!(context(0), context(1));
    assert_ne!(context(0)["operation_id"], context(2)["operation_id"]);
    assert_eq!(context(0)["session_id"], context(2)["session_id"]);
    let storage_history = data(access(storage, &["--history"]));
    let persisted = storage_history["history"].to_string();
    for private in ["draft", "kept", root.to_str().unwrap(), review_id] {
        assert!(!persisted.contains(private));
    }
    assert_ne!(
        storage_history["history"][0]["envelope"]["context"]["session_id"],
        context(0)["session_id"]
    );
    assert!(!access(storage, &["--history", "--block", review_id]).status.success());
    let app = Core::open_apps(&user)
        .unwrap()
        .begin_trusted_app(ID)
        .unwrap();
    let (owner, endpoint) = SourceGeneration::prepare_installed(&app).unwrap();
    owner
        .gateway()
        .file_dialog_support(owner.subject().generation())
        .unwrap();
    assert_eq!(
        endpoint
            .invoke(storage, "get", &json!({"key":"draft"}))
            .unwrap()["value"],
        "kept"
    );
}
