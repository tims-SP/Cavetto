use crate::library::{digest, err, Library};
pub use cavetto_host_images::{Entry, EXTENSIONS};
use std::io::{BufReader, Write};
use std::path::Path;
use tempfile::NamedTempFile;

pub const MAX_FILE: u64 = cavetto_host_images::MAX_FILE;

pub fn metadata(library: &Library, name: &str) -> Result<String, String> {
    let mut file = BufReader::new(library.open_file(name)?);
    let len = file.get_ref().metadata().map_err(err)?.len();
    cavetto_host_images::metadata(&mut file, len)
}

pub fn thumbnail(library: &Library, name: &str) -> Result<Vec<u8>, String> {
    cavetto_host_images::thumbnail(&library.read(name, MAX_FILE)?)
}

pub fn preview(library: &Library, name: &str, entry: &Entry) -> Result<(String, Vec<u8>), String> {
    cavetto_host_images::preview(&library.read(name, MAX_FILE)?, entry)
}

pub fn original(library: &Library, name: &str, revision: &str) -> Result<Vec<u8>, String> {
    let data = library.read(name, MAX_FILE)?;
    if digest(&data) != revision {
        return Err("Source changed. Refresh before sharing or exporting.".into());
    }
    Ok(data)
}

pub fn export(library: &Library, name: &str, entry: &Entry) -> Result<String, String> {
    let data = original(library, name, &entry.revision)?;
    let bytes = cavetto_host_images::export_png(&data, entry)?;
    let stem = Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("Missing source name")?;
    let out = format!("{stem}-edited.png");
    let mut temp = NamedTempFile::new_in(&library.root).map_err(err)?;
    temp.write_all(&bytes).map_err(err)?;
    temp.as_file().sync_all().map_err(err)?;
    temp.persist_noclobber(library.root.join(&out))
        .map_err(|e| format!("Cannot create {out}: {e}"))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_stays_pristine_and_export_is_revision_bound() {
        let tmp = tempfile::tempdir().unwrap();
        let lib = Library::new(tmp.path().join("private"), tmp.path().into()).unwrap();
        let path = lib.root.join("a.png");
        let mut img = image::RgbImage::new(4, 2);
        img.put_pixel(0, 0, image::Rgb([250, 0, 0]));
        img.save(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        let tile = image::load_from_memory(&thumbnail(&lib, "a.png").unwrap()).unwrap();
        assert!(tile.width() <= 80 && tile.height() <= 80);
        let mut entry = Entry::default();
        entry.edits.rotation = 1;
        entry.revision = digest(&original);
        let (revision, preview) = preview(&lib, "a.png", &entry).unwrap();
        assert_eq!(revision, entry.revision);
        let dst = export(&lib, "a.png", &entry).unwrap();
        let out = image::open(lib.path(&dst).unwrap()).unwrap().into_rgb8();
        assert_eq!(out.dimensions(), (2, 4));
        assert_eq!(out.get_pixel(1, 0).0, [250, 0, 0]);
        assert_eq!(out, image::load_from_memory(&preview).unwrap().into_rgb8());
        assert_eq!(original, std::fs::read(&path).unwrap());
        assert!(export(&lib, "a.png", &entry).is_err());
        assert!(metadata(&lib, "a.png").unwrap().contains("4 × 2"));
        std::fs::write(&path, b"changed").unwrap();
        assert!(export(&lib, "a.png", &entry)
            .unwrap_err()
            .starts_with("Source changed"));
    }
}
