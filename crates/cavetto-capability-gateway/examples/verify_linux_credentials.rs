//! Integration check for tools/e2e/run-linux-credentials.sh.
//! Refuse an ordinary login session even when the example is invoked directly.

#[cfg(not(all(target_os = "linux", feature = "linux-secret-service")))]
fn main() {
    eprintln!("This check requires Linux and the linux-secret-service feature");
    std::process::exit(1);
}

#[cfg(all(target_os = "linux", feature = "linux-secret-service"))]
fn main() {
    use cavetto_capability_gateway::{
        AppGateway, CredentialVault, GrantScope, PermissionState, StoredGrant,
    };
    use oo7::dbus::Service;
    use serde_json::json;
    use std::{collections::HashMap, env, fs, path::PathBuf};
    use uuid::Uuid;

    const CAP: &str = "credentials.secure";
    let home = PathBuf::from(env::var_os("HOME").expect("test HOME"));
    let session =
        env::var("CAVETTO_KEYRING_FIXTURE").expect("use tools/e2e/run-linux-credentials.sh");
    assert!(home.join(".cavetto-keyring-fixture").is_file());
    assert_eq!(PathBuf::from(env::var_os("TMPDIR").unwrap()), home);
    let dir = tempfile::tempdir_in(&home).unwrap();
    let root = dir.path().join("first");
    let installation = Uuid::new_v4().to_string();
    let declarations = [CAP.to_owned()];
    let open = |generation| {
        AppGateway::open_declared(&root, &installation, generation, &declarations).unwrap()
    };
    if session == "missing" {
        let gateway = open("unsupported");
        assert!(gateway
            .grant("unsupported", CAP, GrantScope::Persistent)
            .is_err());
        assert!(gateway
            .invoke(
                "unsupported",
                CAP,
                "set",
                &json!({"key":"k","value":"fixture"})
            )
            .unwrap_err()
            .contains("UNSUPPORTED_CAPABILITY"));
        assert!(gateway.permissions().pending_prompts().is_empty());
        assert_eq!(fs::read_dir(root.join("storage")).unwrap().count(), 0);
        println!("Unavailable Secret Service rejected without file fallback");
        return;
    }

    let pid = session.parse::<u32>().expect("isolated keyring PID");
    let owner = std::process::Command::new("gdbus")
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

    let retry_root = home.join("retry");
    let receipt = home.join("retry-receipt.json");
    if env::var_os("CAVETTO_KEYRING_RETRY").is_some() {
        let prior: CredentialVault = serde_json::from_slice(&fs::read(receipt).unwrap()).unwrap();
        CredentialVault::purge(&retry_root, Some(&prior)).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        rt.block_on(async {
            let service = Service::encrypted().await.unwrap();
            let collection = service
                .with_alias(Service::DEFAULT_COLLECTION)
                .await
                .unwrap()
                .unwrap();
            assert!(collection
                .search_items(&HashMap::from([("application", "cavetto")]))
                .await
                .unwrap()
                .is_empty());
        });
        println!("Pending deletion confirmed after the private keyring was unlocked");
        return;
    }

    // A grant from the retired plaintext implementation is not consent to a keyring.
    AppGateway::open_scoped(&root, &installation, "legacy")
        .unwrap()
        .shutdown();
    let old_grant = StoredGrant {
        capability_id: CAP.into(),
        state: PermissionState::Granted,
        scope: GrantScope::Persistent,
        updated_utc: "2026-01-01T00:00:00Z".into(),
    };
    fs::write(
        root.join("grants.json"),
        serde_json::to_vec(&json!({
            "grants":{(CAP):old_grant}
        }))
        .unwrap(),
    )
    .unwrap();
    let original = br#"{"fixture":"legacy"}"#;
    let legacy = root.join("storage/.secure_credentials.json");
    fs::write(&legacy, original).unwrap();

    let first = open("one");
    let key = json!({"key":"fixture"});
    let value = format!("{}\n中文\0", Uuid::new_v4());
    let record = json!({"key":"fixture","value":value});
    let get = |app: &AppGateway, generation| app.invoke(generation, CAP, "get", &key);
    assert!(get(&first, "one").is_err());
    assert_eq!(first.permissions().pending_prompts().len(), 1);
    first.grant("one", CAP, GrantScope::AllowOnce).unwrap();
    assert_eq!(get(&first, "one").unwrap()["present"], false);
    assert!(get(&first, "one").is_err());
    first.grant("one", CAP, GrantScope::Persistent).unwrap();
    first.invoke("one", CAP, "set", &record).unwrap();
    assert!(get(&first, "one").unwrap()["value"] == value);
    assert!(get(&first, "old").is_err());
    first.shutdown();

    let restarted = open("two");
    assert!(get(&restarted, "two").unwrap()["value"] == value);
    let other_id = Uuid::new_v4().to_string();
    let second =
        AppGateway::open_declared(&dir.path().join("second"), &other_id, "two", &declarations)
            .unwrap();
    second.grant("two", CAP, GrantScope::Session).unwrap();
    assert_eq!(get(&second, "two").unwrap()["present"], false);
    second
        .invoke("two", CAP, "set", &json!({"key":"fixture","value":"other"}))
        .unwrap();
    assert!(get(&restarted, "two").unwrap()["value"] == value);
    restarted
        .invoke(
            "two",
            CAP,
            "set",
            &json!({"key":"fixture","value":"updated"}),
        )
        .unwrap();
    assert!(get(&restarted, "two").unwrap()["value"] == "updated");
    assert!(get(&second, "two").unwrap()["value"] == "other");
    restarted.revoke("two", CAP).unwrap();
    assert!(get(&restarted, "two").is_err());
    restarted.shutdown();

    let third = open("three");
    assert!(get(&third, "three").is_err());
    third.grant("three", CAP, GrantScope::Session).unwrap();
    assert_eq!(
        third.invoke("three", CAP, "delete", &key).unwrap()["removed"],
        true
    );
    assert_eq!(get(&third, "three").unwrap()["present"], false);
    third.invoke("three", CAP, "set", &record).unwrap();
    third.shutdown();

    let stale = CredentialVault::snapshot(&root).unwrap().unwrap();
    let new_id = Uuid::new_v4().to_string();
    let installed = AppGateway::open_declared(&root, &new_id, "new", &declarations).unwrap();
    installed.grant("new", CAP, GrantScope::Session).unwrap();
    assert_eq!(get(&installed, "new").unwrap()["present"], false);
    installed.invoke("new", CAP, "set", &record).unwrap();
    let cleanup = CredentialVault::snapshot(&root).unwrap().unwrap();
    assert_ne!(stale, cleanup);
    assert!(CredentialVault::purge(&root, Some(&cleanup)).is_err());
    installed.shutdown();
    assert!(CredentialVault::purge(&root, Some(&stale)).is_err());
    let live = AppGateway::open_declared(&root, &new_id, "next", &declarations).unwrap();
    live.grant("next", CAP, GrantScope::Session).unwrap();
    assert!(get(&live, "next").unwrap()["value"] == value);
    live.shutdown();
    CredentialVault::purge(&root, Some(&cleanup)).unwrap();
    CredentialVault::purge(&root, Some(&cleanup)).unwrap();
    assert!(get(&second, "two").unwrap()["value"] == "other");
    assert_eq!(fs::read(legacy).unwrap(), original);
    assert_eq!(fs::read_dir(root.join("storage")).unwrap().count(), 1);

    // Inspect only our disposable keyring, then lock it to test all failure paths.
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    rt.block_on(async {
        let service = Service::encrypted().await.unwrap();
        let collection = service
            .with_alias(Service::DEFAULT_COLLECTION)
            .await
            .unwrap()
            .unwrap();
        let items = collection
            .search_items(&HashMap::from([("application", "cavetto")]))
            .await
            .unwrap();
        assert_eq!(items.len(), 1);
        for item in items {
            assert_eq!(item.label().await.unwrap(), "Cavetto");
            for attribute in item.attributes().await.unwrap().values() {
                assert!(!attribute.contains("fixture") && !attribute.contains(&value));
            }
        }
        collection.lock(None).await.unwrap();
    });
    for action in ["get", "set", "delete"] {
        let error = second.invoke("two", CAP, action, &record).unwrap_err();
        assert!(error.contains("CREDENTIALS_LOCKED"));
        assert!(!error.contains("fixture") && !error.contains(&value));
    }
    assert_eq!(
        fs::read_dir(dir.path().join("second/storage"))
            .unwrap()
            .count(),
        0
    );
    second.shutdown();
    let second_root = dir.path().join("second");
    let expected = CredentialVault::snapshot(&second_root).unwrap().unwrap();
    let failed = CredentialVault::purge(&second_root, Some(&expected)).unwrap_err();
    assert!(failed.to_string().contains("CREDENTIALS_LOCKED"));
    assert_eq!(
        CredentialVault::snapshot(&second_root).unwrap(),
        Some(expected)
    );
    fs::write(receipt, serde_json::to_vec(&expected).unwrap()).unwrap();
    fs::rename(second_root, retry_root).unwrap();
    println!("Encrypted Secret Service passed consent, restart, installation isolation, update, revoke, deletion and lock checks");
}
