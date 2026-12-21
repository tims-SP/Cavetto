use cavetto_core::storage::{
    CleanupScope, StorageSpaces, UninstallLevel,
};
use cavetto_core::Core;
use serde_json::{json, Value};
use std::fs;
use tempfile::tempdir;

#[test]
fn storage_spaces_rejects_overlapping_roots_and_enforces_three_space_isolation() {
    let base = tempdir().unwrap();
    let overlapping = StorageSpaces::from_roots(
        base.path().join("sys"),
        base.path().join("sys/sandboxes"),
        base.path().join("home"),
    );
    assert!(overlapping.is_err());

    let spaces = StorageSpaces::unified(base.path());
    let mut core = Core::open_spaces(spaces.clone()).unwrap();

    let app_a = "org.example.alpha";
    let app_b = "org.example.beta";
    let bytes_a = b"alpha-release-v1";
    let bytes_b = b"beta-release-v1";
    core.install(
        app_a,
        "trusted",
        1,
        1,
        bytes_a,
        &cavetto_install::sha256(bytes_a),
    )
    .unwrap();
    core.install(
        app_b,
        "trusted",
        1,
        1,
        bytes_b,
        &cavetto_install::sha256(bytes_b),
    )
    .unwrap();

    let sub_a = core.activate(app_a, |_| Ok(())).unwrap();
    let sub_b = core.activate(app_b, |_| Ok(())).unwrap();

    let sandbox_a = core.app_sandbox_dir(app_a).unwrap();
    let sandbox_b = core.app_sandbox_dir(app_b).unwrap();
    assert_ne!(sandbox_a, sandbox_b);
    assert!(sandbox_a.starts_with(&spaces.sandbox_root));
    assert!(sandbox_b.starts_with(&spaces.sandbox_root));
    assert!(!sandbox_a.starts_with(&spaces.system_root));
    assert!(!sandbox_a.starts_with(&spaces.home_root));

    // Write business data, KV storage, app cache, system cache, and Cavetto Home file.
    let biz_a = core.data_dir(&sub_a).unwrap();
    fs::write(biz_a.join("notes.db"), b"alpha-business-state").unwrap();
    let biz_b = core.data_dir(&sub_b).unwrap();
    fs::write(biz_b.join("notes.db"), b"beta-business-state").unwrap();

    core.gateway(&sub_a)
        .unwrap()
        .invoke(
            sub_a.generation(),
            "storage.app",
            "set",
            &json!({"key": "theme", "value": "solarized"}),
        )
        .unwrap();
    let b_get = core
        .gateway(&sub_b)
        .unwrap()
        .invoke(
            sub_b.generation(),
            "storage.app",
            "get",
            &json!({"key": "theme"}),
        )
        .unwrap();
    assert_eq!(b_get["value"], Value::Null);

    let cache_a = core.app_cache_dir(app_a).unwrap();
    fs::write(cache_a.join("thumb.cache"), vec![7u8; 64]).unwrap();
    fs::write(
        spaces.system_cache_dir().join("shader.bin"),
        vec![9u8; 128],
    )
    .unwrap();

    let home_entry = core
        .write_home_file("Documents/report.md", b"# User Owned\nKeep forever\n")
        .unwrap();
    assert_eq!(home_entry.relative_path, "Documents/report.md");

    let report = core.storage_usage().unwrap();
    assert!(!report.host_directory_sync_supported);
    assert!(report
        .host_directory_sync_note
        .contains("UNSUPPORTED_CAPABILITY"));
    assert_eq!(report.system.cache_bytes, 128);
    assert_eq!(report.app_sandboxes.len(), 2);
    assert_eq!(report.cavetto_home.file_count, 1);
    assert_eq!(report.cavetto_home.total_bytes, home_entry.bytes);

    // Cache cleanup reclaims system + app caches without touching business/KV or Home.
    let cache_cleanup = core.cleanup_storage(CleanupScope::AllCaches).unwrap();
    assert!(cache_cleanup.cavetto_home_untouched);
    assert_eq!(cache_cleanup.reclaimed_bytes, 192);
    assert_eq!(cache_cleanup.reclaimed_files, 2);
    assert_eq!(
        fs::read(biz_a.join("notes.db")).unwrap(),
        b"alpha-business-state"
    );
    let a_get = core
        .gateway(&sub_a)
        .unwrap()
        .invoke(
            sub_a.generation(),
            "storage.app",
            "get",
            &json!({"key": "theme"}),
        )
        .unwrap();
    assert_eq!(a_get["value"].as_str(), Some("solarized"));
    assert_eq!(
        core.read_home_file("Documents/report.md").unwrap(),
        b"# User Owned\nKeep forever\n"
    );
}

#[test]
fn tiered_uninstall_retain_delete_and_retained_purge_preserve_cavetto_home() {
    let base = tempdir().unwrap();
    let export_dest = tempdir().unwrap();
    let spaces = StorageSpaces::unified(base.path());
    let mut core = Core::open_spaces(spaces.clone()).unwrap();

    let app = "org.example.notes";
    let v1 = b"notes-v1";
    let v2 = b"notes-v2";
    core.install(app, "trusted", 2, 1, v1, &cavetto_install::sha256(v1))
        .unwrap();
    let sub1 = core.activate(app, |_| Ok(())).unwrap();
    let biz1 = core.data_dir(&sub1).unwrap();
    fs::write(biz1.join("library.json"), b"{\"count\":1}").unwrap();
    core.gateway(&sub1)
        .unwrap()
        .invoke(
            sub1.generation(),
            "storage.app",
            "set",
            &json!({"key": "draft", "value": "keep-on-retain"}),
        )
        .unwrap();
    core.write_home_file("Archive/snapshot.txt", b"user-archive-data")
        .unwrap();

    // Level 1: RetainAppData stops app, revokes active handle, preserves sandbox & Home.
    let retain_receipt = core
        .uninstall_tiered(app, UninstallLevel::RetainAppData)
        .unwrap();
    assert_eq!(retain_receipt.level, UninstallLevel::RetainAppData);
    assert!(retain_receipt.grants_revoked);
    assert!(retain_receipt.sandbox_retained);
    assert!(retain_receipt.cavetto_home_preserved);
    assert!(core.gateway(&sub1).is_err());

    let usage_retained = core.storage_usage().unwrap();
    assert_eq!(usage_retained.app_sandboxes.len(), 1);
    assert_eq!(
        usage_retained.app_sandboxes[0].install_state,
        "uninstalled_retained"
    );
    assert!(usage_retained.app_sandboxes[0].business_bytes > 0);
    assert!(usage_retained.app_sandboxes[0].storage_bytes > 0);

    // Purging retained sandbox works only while uninstalled; verify Level 3 cleanup reclaims it.
    // First reinstall to verify RetainAppData preserved KV + business across generations:
    core.install(app, "trusted", 2, 1, v1, &cavetto_install::sha256(v1))
        .unwrap();
    let sub2 = core.activate(app, |_| Ok(())).unwrap();
    assert_ne!(sub1.installation(), sub2.installation());
    let draft_get = core
        .gateway(&sub2)
        .unwrap()
        .invoke(
            sub2.generation(),
            "storage.app",
            "get",
            &json!({"key": "draft"}),
        )
        .unwrap();
    assert_eq!(draft_get["value"].as_str(), Some("keep-on-retain"));
    assert!(core
        .cleanup_storage(CleanupScope::RetainedAppSandbox {
            app: app.to_string(),
        })
        .is_err());
    // A rejected cleanup must not retire the live generation or its authority.
    assert!(sub2.is_live());
    assert_eq!(core.subject(app).unwrap(), sub2);
    let after_rejection = core
        .gateway(&sub2)
        .unwrap()
        .invoke(
            sub2.generation(),
            "storage.app",
            "get",
            &json!({"key": "draft"}),
        )
        .unwrap();
    assert_eq!(after_rejection, draft_get);

    // Uninstall again with Retain, then run Level 3 explicit purge of retained sandbox.
    core.uninstall_tiered(app, UninstallLevel::RetainAppData)
        .unwrap();
    assert!(!sub2.is_live());
    let purge_receipt = core
        .cleanup_storage(CleanupScope::RetainedAppSandbox {
            app: app.to_string(),
        })
        .unwrap();
    assert!(purge_receipt.reclaimed_bytes > 0);
    assert!(purge_receipt.cavetto_home_untouched);
    assert!(!spaces.sandbox_root.join(digest_for(app)).exists());

    // Anti-downgrade tombstone still blocks v1 (< latest v2) even after sandbox purge!
    let older = b"notes-v0";
    assert!(core
        .install(app, "trusted", 1, 1, older, &cavetto_install::sha256(older))
        .is_err());

    // Reinstall v3 cleanly, write data again, then run Level 2 DeleteAppData.
    core.install(app, "trusted", 3, 2, v2, &cavetto_install::sha256(v2))
        .unwrap();
    let sub3 = core.activate(app, |_| Ok(())).unwrap();
    fs::write(core.data_dir(&sub3).unwrap().join("extra.bin"), b"wipe-me").unwrap();
    core.gateway(&sub3)
        .unwrap()
        .invoke(
            sub3.generation(),
            "storage.app",
            "set",
            &json!({"key": "secret", "value": "ephemeral"}),
        )
        .unwrap();

    let delete_receipt = core
        .uninstall_tiered(app, UninstallLevel::DeleteAppData)
        .unwrap();
    assert_eq!(delete_receipt.level, UninstallLevel::DeleteAppData);
    assert!(!delete_receipt.sandbox_retained);
    assert!(delete_receipt.reclaimed_bytes > 0);
    assert!(delete_receipt.cavetto_home_preserved);
    assert!(!spaces.sandbox_root.join(digest_for(app)).exists());
    assert_eq!(
        core.read_home_file("Archive/snapshot.txt").unwrap(),
        b"user-archive-data"
    );

    // Export Cavetto Home cleanly and verify SHA-256 + conflict/escape guards.
    assert!(core.write_home_file("../escape.txt", b"no").is_err());
    assert!(core.export_home(None, &spaces.system_root).is_err());
    let exported = core.export_home(None, export_dest.path()).unwrap();
    assert!(exported.verified);
    assert_eq!(exported.exported_files.len(), 1);
    assert_eq!(
        fs::read(export_dest.path().join("Archive/snapshot.txt")).unwrap(),
        b"user-archive-data"
    );
    // Re-exporting to same non-empty destination fails rather than silently overwriting.
    assert!(core.export_home(None, export_dest.path()).is_err());
}

fn digest_for(app: &str) -> String {
    cavetto_install::sha256(app.as_bytes())
}
