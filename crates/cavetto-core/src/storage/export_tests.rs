use super::*;

fn fixture() -> (tempfile::TempDir, StorageSpaces, PathBuf) {
    let base = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(&base.path().join("managed"));
    let dest = base.path().join("export");
    fs::create_dir(&dest).unwrap();
    write_home_file(&spaces.home_root, "docs/A", b"alpha").unwrap();
    write_home_file(&spaces.home_root, "docs/B", b"beta").unwrap();
    (base, spaces, dest)
}

#[test]
fn existing_second_target_blocks_selected_and_full_export() {
    let (_base, spaces, dest) = fixture();
    fs::create_dir(dest.join("docs")).unwrap();
    fs::write(dest.join("docs/B"), b"original").unwrap();
    let paths = ["docs/A".into(), "docs/B".into()];
    for selection in [Some(paths.as_slice()), None] {
        let err = export_home_to_destination(&spaces, selection, &dest).unwrap_err();
        assert!(err.starts_with("conflict:"), "{err}");
        assert!(!dest.join("docs/A").exists());
        assert_eq!(fs::read(dest.join("docs/B")).unwrap(), b"original");
    }
}

#[test]
fn duplicate_selection_creates_no_directories() {
    let (_base, spaces, dest) = fixture();
    for second in ["docs/A", "docs//A"] {
        let paths = ["docs/A".into(), second.into()];
        let err = export_home_to_destination(&spaces, Some(&paths), &dest).unwrap_err();
        assert!(err.starts_with("conflict:"), "{err}");
        assert!(!dest.join("docs").exists());
    }
}

#[test]
fn late_conflict_reports_verified_prefix_and_retry_preserves_both_files() {
    let (_base, spaces, dest) = fixture();
    let entries = list_home_entries(&spaces.home_root).unwrap();
    let canonical = dest.canonicalize().unwrap();
    preflight_exports(&canonical, &entries).unwrap();

    // A competing writer wins B after preflight, before publication.
    fs::create_dir(dest.join("docs")).unwrap();
    fs::write(dest.join("docs/B"), b"other").unwrap();
    let err = publish_exports(&spaces, &canonical, entries).unwrap_err();
    let (_, json) = err.split_once("; export_progress=").unwrap();
    let progress: serde_json::Value = serde_json::from_str(json).unwrap();
    let a = fs::read(dest.join("docs/A")).unwrap();
    assert_eq!(a, b"alpha");
    assert_eq!(
        progress,
        serde_json::json!({
            "failed_path": "docs/B",
            "verified_files": [{"relative_path": "docs/A", "bytes": a.len(), "sha256": sha256_hex(&a)}]
        })
    );

    fs::write(spaces.home_root.join("docs/A"), b"changed").unwrap();
    let retry = export_home_to_destination(&spaces, None, &dest).unwrap_err();
    assert!(retry.starts_with("conflict:"), "{retry}");
    assert_eq!(fs::read(dest.join("docs/A")).unwrap(), a);
    assert_eq!(fs::read(dest.join("docs/B")).unwrap(), b"other");
}

#[cfg(unix)]
#[test]
fn dangling_second_target_blocks_first_write() {
    let (_base, spaces, dest) = fixture();
    fs::create_dir(dest.join("docs")).unwrap();
    let b = dest.join("docs/B");
    std::os::unix::fs::symlink("missing", &b).unwrap();
    let err = export_home_to_destination(&spaces, None, &dest).unwrap_err();
    assert!(err.starts_with("conflict:"), "{err}");
    assert!(!dest.join("docs/A").exists());
    assert_eq!(fs::read_link(b).unwrap(), Path::new("missing"));
}

#[test]
fn successful_batch_retains_selection_order_and_verified_receipt() {
    let (_base, spaces, dest) = fixture();
    let paths = ["docs/B".into(), "docs/A".into()];
    let receipt = export_home_to_destination(&spaces, Some(&paths), &dest).unwrap();
    let mut entries = list_home_entries(&spaces.home_root).unwrap();
    entries.reverse();
    assert_eq!(receipt.exported_files, entries);
    assert!(receipt.verified);
    assert_eq!(receipt.total_bytes, 9);
    assert_eq!(fs::read(dest.join("docs/A")).unwrap(), b"alpha");
    assert_eq!(fs::read(dest.join("docs/B")).unwrap(), b"beta");
}
