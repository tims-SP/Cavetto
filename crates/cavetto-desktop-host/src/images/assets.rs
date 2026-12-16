use crate::library::{digest, err, Library};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io::Cursor;
use std::path::Path;
use tempfile::NamedTempFile;

pub const EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "gif", "bmp", "webp"];
const MAX_FILE: u64 = 48 * 1024 * 1024;

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Edits {
    pub rotation: u8,
    pub mirror: bool,
    pub monochrome: bool,
    pub brightness: i32,
    pub square: bool,
}

impl Edits {
    pub fn apply(&self, image: DynamicImage) -> DynamicImage {
        let mut output = match self.rotation % 4 {
            1 => image.rotate90(),
            2 => image.rotate180(),
            3 => image.rotate270(),
            _ => image,
        };
        if self.square {
            let size = output.width().min(output.height());
            output = output.crop_imm(
                (output.width() - size) / 2,
                (output.height() - size) / 2,
                size,
                size,
            );
        }
        if self.mirror {
            output = output.fliph();
        }
        if self.monochrome {
            output = output.grayscale();
        }
        if self.brightness != 0 {
            output = output.brighten(self.brightness.clamp(-90, 90));
        }
        output
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Entry {
    pub albums: BTreeSet<String>,
    pub collections: BTreeSet<String>,
    pub tags: BTreeSet<String>,
    pub favorite: bool,
    pub hidden: bool,
    pub edits: Edits,
    pub revision: String,
}

impl Entry {
    pub fn labels(&self) -> String {
        let mut labels = Vec::new();
        if self.favorite {
            labels.push("Favorite".into());
        }
        if self.hidden {
            labels.push("Hidden".into());
        }
        for (prefix, items) in [
            ("Album", &self.albums),
            ("Collection", &self.collections),
            ("Tag", &self.tags),
        ] {
            labels.extend(items.iter().map(|name| format!("{prefix} · {name}")));
        }
        labels.join("    ")
    }
}

pub fn metadata(library: &Library, name: &str) -> Result<String, String> {
    use std::io::Seek;
    let mut file = std::io::BufReader::new(library.open_file(name)?);
    let len = file.get_ref().metadata().map_err(err)?.len();
    if len > MAX_FILE {
        return Err("Image larger than 48 MiB".into());
    }
    let (w, h) = ImageReader::new(&mut file)
        .with_guessed_format()
        .map_err(err)?
        .into_dimensions()
        .map_err(err)?;
    file.rewind().map_err(err)?;
    let mut parts = vec![format!("{w} × {h}"), format!("{} bytes", len)];
    if let Ok(meta) = exif::Reader::new().read_from_container(&mut file) {
        use exif::Tag;
        for tag in [
            Tag::Make,
            Tag::Model,
            Tag::DateTimeOriginal,
            Tag::LensModel,
            Tag::FNumber,
            Tag::ExposureTime,
            Tag::FocalLength,
        ] {
            if let Some(field) = meta.get_field(tag, exif::In::PRIMARY) {
                parts.push(
                    format!("{tag} {}", field.display_value().with_unit(&meta))
                        .chars()
                        .take(96)
                        .collect(),
                );
            }
        }
    }
    Ok(parts.join("   ·   "))
}

fn decode(data: &[u8]) -> Result<DynamicImage, String> {
    let mut reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(err)?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(192 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(err)?;
    if decoder.total_bytes() > 128 * 1024 * 1024 {
        return Err("Decoded image exceeds 128 MiB".into());
    }
    let orientation = decoder.orientation().map_err(err)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(err)?;
    image.apply_orientation(orientation);
    Ok(image)
}

pub fn thumbnail(library: &Library, name: &str) -> Result<Vec<u8>, String> {
    let image = decode(&library.read(name, MAX_FILE)?)?.thumbnail(80, 80);
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png).map_err(err)?;
    Ok(png.into_inner())
}

pub fn preview(library: &Library, name: &str, entry: &Entry) -> Result<(String, Vec<u8>), String> {
    let data = library.read(name, MAX_FILE)?;
    let revision = digest(&data);
    let mut image = decode(&data)?;
    if image.width().max(image.height()) > 1280 {
        image = image.thumbnail(1280, 1280);
    }
    if revision == entry.revision {
        image = entry.edits.apply(image);
    }
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png).map_err(err)?;
    Ok((revision, png.into_inner()))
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
    let image = entry.edits.apply(decode(&data)?);
    let stem = Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("Missing source name")?;
    let out = format!("{stem}-edited.png");
    let mut temp = NamedTempFile::new_in(&library.root).map_err(err)?;
    image.write_to(&mut temp, ImageFormat::Png).map_err(err)?;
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

    #[test]
    fn transforms_work_and_bad_input_fails() {
        let mut source = image::RgbImage::new(4, 2);
        source.put_pixel(1, 0, image::Rgb([240, 230, 220]));
        let output = Edits {
            rotation: 0,
            mirror: true,
            monochrome: true,
            brightness: 20,
            square: true,
        }
        .apply(DynamicImage::ImageRgb8(source))
        .to_rgb8();
        assert_eq!(output.dimensions(), (2, 2));
        let p = output.get_pixel(1, 0).0;
        assert!(p[0] > 230 && p[0] == p[1] && p[1] == p[2]);
        assert!(decode(b"not an image").is_err());
    }
}
