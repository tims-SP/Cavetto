//! Portable Core/package tests. They do not claim an Android window or camera run.
use super::*;

fn install(core: &mut Core, manifest: Manifest, payload: &[u8]) -> Result<Subject, String> {
    let package = manifest.pack(payload)?;
    core.import_package(&package, &sha256_hex(&package))?;
    core.activate("images", |_| Ok(()))
}

#[test]
fn android_images_review_is_read_only_and_upgrade_preserves_private_bytes() -> Result<(), String> {
    let temp = tempfile::tempdir().map_err(|error| error.to_string())?;
    let mut core = Core::open(temp.path())?;
    let old = install(&mut core, android_images_manifest(1)?, b"images:images:foundation")?;
    let data = core.data_dir(&old)?;
    fs::write(data.join("images.json"), b"existing image index").map_err(|error| error.to_string())?;
    fs::write(data.join("original.jpg"), b"original photo").map_err(|error| error.to_string())?;
    let record = android_images_installation(&core, &old).ok_or("legacy review unavailable")?;
    assert_eq!(core.manifest("images")?.version, 1);
    assert!(!core.manifest("images")?.capabilities.iter().any(|id| id == "media.camera"));
    // Dropping/cancelling a review performs no import or data migration.
    drop(record);
    assert_eq!(fs::read(data.join("images.json")).map_err(|error| error.to_string())?, b"existing image index");
    let new = install(&mut core, android_images_manifest(2)?, b"images:images:foundation")?;
    assert!(!old.is_live());
    assert_eq!(core.data_dir(&new)?, data);
    assert_eq!(fs::read(data.join("original.jpg")).map_err(|error| error.to_string())?, b"original photo");
    assert_eq!(fs::read(data.join("images.json")).map_err(|error| error.to_string())?, b"existing image index");
    assert!(android_images_installation(&core, &new).is_none());
    for (descriptor, _, state) in core.gateway(&new)?.permissions().list_capabilities() {
        if descriptor.id == "media.camera" { assert_ne!(json!(state), json!("granted")); }
    }
    Ok(())
}

#[test]
fn android_images_review_rejects_unrelated_or_modified_roles() -> Result<(), String> {
    for mode in ["publisher", "declarations", "payload", "disabled", "removed"] {
        let temp = tempfile::tempdir().map_err(|error| error.to_string())?;
        let mut core = Core::open(temp.path())?;
        let mut manifest = android_images_manifest(1)?;
        if mode == "publisher" { manifest.publisher = "third-party".into(); }
        if mode == "declarations" { manifest.capabilities.push("clipboard".into()); }
        let payload: &[u8] = if mode == "payload" { b"different image app" } else { b"images:images:foundation" };
        let owner = install(&mut core, manifest, payload)?;
        if mode == "disabled" { core.set_app_enabled("images", false).map_err(|error| error.to_string())?; }
        if mode == "removed" { core.uninstall_tiered("images", UninstallLevel::RetainAppData)?; }
        assert!(android_images_installation(&core, &owner).is_none(), "{mode}");
    }
    Ok(())
}

#[test]
fn android_images_request_expires_on_publication_reinstall_or_retirement() -> Result<(), String> {
    let temp = tempfile::tempdir().map_err(|error| error.to_string())?;
    let mut core = Core::open(temp.path())?;
    let old = install(&mut core, android_images_manifest(1)?, b"images:images:foundation")?;
    let review = android_images_installation(&core, &old).ok_or("missing old review")?;
    for intent in [AndroidImagesCameraIntent::Review, AndroidImagesCameraIntent::Confirm, AndroidImagesCameraIntent::Cancel] {
        let request = AndroidImagesCameraUpdateRequest { intent, caller: old.clone(), revision: 42 };
        assert!(request.matches(42, Some(&old)));
        assert!(!request.matches(41, Some(&old)));
        assert!(!request.clone().matches(43, Some(&old))); // the first consumption publishes a new revision
        assert!(!request.matches(42, None));
    }
    let request = AndroidImagesCameraUpdateRequest { intent: AndroidImagesCameraIntent::Confirm, caller: old.clone(), revision: 42 };
    let data = core.data_dir(&old)?;
    fs::write(data.join("retained.txt"), b"retained image state")
        .map_err(|error| error.to_string())?;
    // Importing identical bytes is a no-op, not a reinstall of a running app.
    core.uninstall_tiered("images", UninstallLevel::RetainAppData)?;
    assert!(!old.is_live());
    assert!(!request.matches(42, Some(&old)));
    let new = install(&mut core, android_images_manifest(1)?, b"images:images:foundation")?;
    assert_eq!(core.data_dir(&new)?, data);
    assert_eq!(fs::read(data.join("retained.txt")).map_err(|error| error.to_string())?,
        b"retained image state");
    assert!(!request.matches(42, Some(&new)));
    assert!(android_images_installation(&core, &new).as_ref() != Some(&review));
    let retirement = AndroidImagesCameraUpdateRequest {
        intent: AndroidImagesCameraIntent::Confirm, caller: new.clone(), revision: 42,
    };
    assert!(retirement.matches(42, Some(&new)));
    core.close("images");
    assert!(!retirement.matches(42, Some(&new)));
    assert!(!request.matches(42, Some(&old)));
    Ok(())
}
