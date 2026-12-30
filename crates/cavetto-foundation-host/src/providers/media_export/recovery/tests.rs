//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md.
//! An index failure must preserve the file, the old index and the distinction
//! between an earlier acknowledgement and a later read-only verification.
use super::*;
use crate::providers::tests::png_bytes;

#[test]
fn a_busy_library_stops_export_and_a_failed_index_allows_read_only_recovery() -> Result<(), String>
{
    let root = tempfile::tempdir().unwrap();
    let core = Core::open(&root.path().join("system"))?;
    let business = root.path().join("business");
    fs::create_dir(&business).unwrap();
    let excerpt = json!({"title":"Book","chapter":"Path","text":"Trail","passage":1,"revision":"a".repeat(64)});
    let mut books = BooksState {
        excerpts: vec![excerpt.clone()],
        ..Default::default()
    };
    books.save(&business)?;
    let index = business.join("books.json");
    let previous = fs::read(&index).unwrap();
    let path = business.join("books.export.json");
    let bytes = b"Trail\n";
    let file = format!("Documents/books/excerpt-{}.md", &digest(bytes)[..12]);
    let target = core.home_root().join(&file);
    let export = |books: &mut BooksState| {
        books.export_formatted(&core, &business, "books-test", bytes, |state| {
            state.check_export_snapshot(&business, 0, &excerpt)
        })
    };
    let lock = storage::lock_private_directory(&business, true).unwrap();
    assert!(export(&mut books).is_err());
    assert!(!target.exists() && !path.exists());
    drop(lock);

    storage::reject_next_replace(&index);
    export(&mut books)?;
    let receipt = books.receipt.as_ref().unwrap();
    assert_eq!(receipt["status"], "saved");
    assert_eq!(receipt["warning"], "index_update_failed");
    assert_eq!(fs::read(&index).unwrap(), previous);
    assert_eq!(core.read_home_file(&file)?, bytes);
    let proof = fs::read(&path).unwrap();
    assert!(proof.len() as u64 <= LIMIT);
    let data: Value = serde_json::from_slice(&proof).unwrap();
    assert_eq!(data["index"].as_str().unwrap().len(), 64);
    assert_eq!(
        data,
        json!({"index":data["index"],"file":file,"bytes":bytes.len(),"sha256":digest(bytes)})
    );

    let reopen = |installation: &str, permitted: bool| -> Result<Value, String> {
        let slot = Slot::for_read(&business, installation, Library::Books);
        let mut shelf = BooksState::load(&business)?;
        shelf.check_last_export(&core, slot, || permitted);
        assert!(shelf.receipt.is_none());
        Ok(shelf.payload(core.home_root(), &business)["receipt"].clone())
    };
    let recovered = reopen("books-test", true)?;
    assert_eq!(recovered["status"], "recovered");
    assert_eq!(recovered["warning"], "index_update_failed");
    assert_eq!(recovered["file"], file);
    assert_eq!(recovered["sha256"], digest(bytes));
    assert!(reopen("new-install", true)?.is_null());
    assert_eq!(reopen("books-test", false)?["status"], "unknown");
    fs::write(&target, b"Train\n").unwrap();
    assert_eq!(reopen("books-test", true)?["status"], "unknown");
    assert_eq!(fs::read(&target).unwrap(), b"Train\n");
    fs::remove_file(&target).unwrap();
    assert_eq!(reopen("books-test", true)?["status"], "unknown");
    assert!(!target.exists());
    core.write_home_file(&file, bytes)?;
    assert_eq!(reopen("books-test", true)?, recovered);
    assert_eq!(fs::read(&index).unwrap(), previous);
    assert_eq!(fs::read(&path).unwrap(), proof);

    // The same bytes in a new index cannot inherit the old receipt.
    storage::write_private(&index, &previous).unwrap();
    assert!(reopen("books-test", true)?.is_null());
    export(&mut books)?;
    assert_eq!(
        books.receipt,
        Some(json!({"status":"conflict","file":file}))
    );
    assert!(!path.exists());
    assert_eq!(core.read_home_file(&file)?, bytes);
    Ok(())
}

#[test]
fn recovery_of_an_edited_copy_cannot_authorize_another_copy() -> Result<(), String> {
    let root = tempfile::tempdir().unwrap();
    let core = Core::open(&root.path().join("system"))?;
    let business = root.path().join("business");
    let cache = root.path().join("cache");
    fs::create_dir(&business).unwrap();
    core.write_home_file("Imports/art.png", &png_bytes())?;
    let mut images = ImagesState::default();
    images.import(&business, &cache, core.home_root(), "Imports/art.png")?;
    let id = images.selected.clone().unwrap();
    let export = |images: &mut ImagesState, mode| {
        images.export_png_file(&core, &business, "images-test", &id, mode, || true)
    };
    export(&mut images, PngExport::OfferCopy)?;
    let original = format!("Documents/images/image-{id}.png");
    let first = core.read_home_file(&original)?;
    images.edit(&business, &cache, &id, "rotate")?;
    export(&mut images, PngExport::OfferCopy)?;
    let hash = images.copy_digest(&id).unwrap().to_owned();
    let alternate = format!("Documents/images/image-{}.png", &hash[..16]);
    let index = business.join("images.json");
    let previous = fs::read(&index).unwrap();
    storage::reject_next_replace(&index);
    export(&mut images, PngExport::Copy)?;
    let copy = core.read_home_file(&alternate)?;
    assert_eq!(digest(&copy), hash);
    assert_ne!(copy, first);
    let slot = Slot::for_read(&business, "images-test", Library::Images);
    let mut restored = ImagesState::load(&business)?;
    restored.check_last_export(&core, slot, || true);
    let shown = restored.payload(core.home_root());
    assert_eq!(shown["receipt"]["status"], "recovered");
    assert_eq!(shown["receipt"]["file"], alternate);
    assert_eq!(shown["receipt"]["copyOf"], id);
    assert_eq!(restored.receipt.as_ref().unwrap()["status"], "conflict");
    assert!(restored.copy_digest(&id).is_none());
    assert!(export(&mut restored, PngExport::Copy).is_err());
    assert_eq!(fs::read(&index).unwrap(), previous);
    assert_eq!(core.read_home_file(&original)?, first);
    assert_eq!(core.read_home_file(&alternate)?, copy);
    Ok(())
}

#[test]
fn revocation_after_png_publication_cannot_acknowledge_or_record_the_export() -> Result<(), String>
{
    let root = tempfile::tempdir().unwrap();
    let core = Core::open(&root.path().join("system"))?;
    let business = root.path().join("business");
    fs::create_dir(&business).unwrap();
    core.write_home_file("Imports/art.png", &png_bytes())?;
    let mut images = ImagesState::default();
    images.import(
        &business,
        &root.path().join("cache"),
        core.home_root(),
        "Imports/art.png",
    )?;
    let id = images.selected.clone().unwrap();
    let index = business.join("images.json");
    let previous = fs::read(&index).unwrap();
    let target = core
        .home_root()
        .join(format!("Documents/images/image-{id}.png"));
    images.export_png_file(
        &core,
        &business,
        "images-test",
        &id,
        PngExport::OfferCopy,
        || !target.exists(),
    )?;
    assert!(target.is_file());
    assert_eq!(images.receipt, Some(json!({"status":"unknown"})));
    assert!(!business.join("images.export.json").exists());
    assert_eq!(fs::read(&index).unwrap(), previous);
    Ok(())
}
