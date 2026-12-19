//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md, docs/specs/capability-and-platform.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH, CON-FOUNDATION-SLICE)
use base64::{engine::general_purpose::STANDARD, Engine as _};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io::{BufRead, Cursor, Seek};

pub const EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "gif", "bmp", "webp"];
pub const MAX_FILE: u64 = 48 * 1024 * 1024;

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

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn metadata<R: BufRead + Seek>(file: &mut R, len: u64) -> Result<String, String> {
    if len > MAX_FILE {
        return Err("Image larger than 48 MiB".into());
    }
    let (w, h) = ImageReader::new(&mut *file)
        .with_guessed_format()
        .map_err(err)?
        .into_dimensions()
        .map_err(err)?;
    file.rewind().map_err(err)?;
    let mut parts = vec![format!("{w} × {h}"), format!("{} bytes", len)];
    if let Ok(meta) = exif::Reader::new().read_from_container(&mut *file) {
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

pub fn decode(data: &[u8]) -> Result<DynamicImage, String> {
    if data.len() as u64 > MAX_FILE {
        return Err("Image larger than 48 MiB".into());
    }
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

fn encode_png(image: &DynamicImage) -> Result<Vec<u8>, String> {
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png).map_err(err)?;
    Ok(png.into_inner())
}

pub fn thumbnail(data: &[u8]) -> Result<Vec<u8>, String> {
    encode_png(&decode(data)?.thumbnail(80, 80))
}

pub fn preview(data: &[u8], entry: &Entry) -> Result<(String, Vec<u8>), String> {
    let revision = digest(data);
    let edits = if revision == entry.revision {
        entry.edits.clone()
    } else {
        Edits::default()
    };
    Ok((revision, Preview::new(data, &edits)?.png()?))
}

/// Derive the cache and Scene representations from a single decode of the
/// verified original. No cache PNG has to be encoded and decoded on selection.
pub struct Preview(DynamicImage);

impl Preview {
    pub fn new(data: &[u8], edits: &Edits) -> Result<Self, String> {
        let mut image = edits.apply(decode(data)?);
        if image.width().max(image.height()) > 1280 {
            image = image.thumbnail(1280, 1280);
        }
        Ok(Self(image))
    }

    pub fn png(&self) -> Result<Vec<u8>, String> {
        encode_png(&self.0)
    }

    pub fn thumbnail(&self) -> Result<Vec<u8>, String> {
        encode_png(&self.0.thumbnail(80, 80))
    }

    /// Keep room in the application message for library metadata.
    pub fn inline(&self) -> Result<String, String> {
        const MAX_EDGE: u32 = 256;
        let pixels = if self.0.width().max(self.0.height()) > MAX_EDGE {
            self.0.thumbnail(MAX_EDGE, MAX_EDGE).into_rgba8()
        } else {
            self.0.to_rgba8()
        };
        let bytes = encode_png(&DynamicImage::ImageRgba8(pixels))?;
        if bytes.len() > 288 * 1024 {
            return Err("image preview exceeds the inline size limit".into());
        }
        Ok(format!("data:image/png;base64,{}", STANDARD.encode(bytes)))
    }
}

pub fn export_png(data: &[u8], entry: &Entry) -> Result<Vec<u8>, String> {
    encode_png(&entry.edits.apply(decode(data)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_preview_matches_edited_export_and_stays_bounded() {
        let mut image = image::RgbaImage::new(3, 2);
        image.put_pixel(0, 0, image::Rgba([10, 20, 30, 180]));
        let raw = encode_png(&DynamicImage::ImageRgba8(image)).unwrap();
        let entry = Entry {
            revision: digest(&raw),
            edits: Edits {
                brightness: 15,
                rotation: 1,
                mirror: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let (_, png) = preview(&raw, &entry).unwrap();
        let prepared = Preview::new(&raw, &entry.edits).unwrap();
        assert_eq!(prepared.png().unwrap(), png);
        let thumb = decode(&prepared.thumbnail().unwrap()).unwrap();
        assert_eq!(thumb.height(), 80);
        assert!(thumb.width() < thumb.height());
        let uri = prepared.inline().unwrap();
        let encoded = uri.strip_prefix("data:image/png;base64,").unwrap();
        let pixels = decode(&STANDARD.decode(encoded).unwrap())
            .unwrap()
            .to_rgba8();
        let export = decode(&export_png(&raw, &entry).unwrap())
            .unwrap()
            .to_rgba8();
        assert_eq!(pixels, export);
        assert_eq!(pixels.dimensions(), (2, 3));
        assert_eq!(pixels.get_pixel(0, 0).0, [25, 35, 45, 180]);
        let large = encode_png(&DynamicImage::new_rgba16(2048, 1024)).unwrap();
        let prepared = Preview::new(&large, &Edits::default()).unwrap();
        assert_eq!(decode(&prepared.png().unwrap()).unwrap().width(), 1280);
        let uri = prepared.inline().unwrap();
        let encoded = uri.strip_prefix("data:image/png;base64,").unwrap();
        assert!(encoded.len() <= 384 * 1024);
        assert_eq!(
            decode(&STANDARD.decode(encoded).unwrap()).unwrap().width(),
            256
        );
        assert!(Preview::new(b"invalid image", &Edits::default()).is_err());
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
        let mut bytes = Cursor::new(Vec::new());
        image::RgbImage::new(4, 2)
            .write_to(&mut bytes, ImageFormat::Png)
            .unwrap();
        let data = bytes.into_inner();
        let meta = metadata(&mut Cursor::new(&data), data.len() as u64).unwrap();
        assert!(meta.contains("4 × 2"));
        assert!(thumbnail(&data).is_ok());
        let mut entry = Entry::default();
        entry.revision = digest(&data);
        let (revision, png) = preview(&data, &entry).unwrap();
        assert_eq!(revision, entry.revision);
        assert!(image::load_from_memory(&png).is_ok());
    }
}
