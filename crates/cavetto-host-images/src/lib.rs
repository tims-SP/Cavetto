//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md, docs/specs/capability-and-platform.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH, CON-FOUNDATION-SLICE)
use base64::{engine::general_purpose::STANDARD, Engine as _};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io::{BufRead, Cursor, Seek};

pub const EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "gif", "bmp", "webp"];
pub const MAX_FILE: u64 = 48 * 1024 * 1024;
pub const INLINE_PNG_LIMIT: usize = 288 * 1024;
const INLINE_EDGE: u32 = 256;
const INLINE_PREFIX: &str = "data:image/png;base64,";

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

// The decoder reads the first frame. Walk the declared chunk boundaries so
// a second IEND cannot hide trailing bytes and payload bytes stay opaque.
fn ends_at_first_iend(mut chunks: &[u8]) -> bool {
    while let Some(length) = chunks.first_chunk::<4>() {
        if chunks.get(4..8) == Some(b"IEND".as_slice()) {
            return chunks == b"\0\0\0\0IEND\xaeB\x60\x82";
        }
        // Each payload is framed by a length, a type and a CRC.
        let size = u32::from_be_bytes(*length) as usize;
        let Some(rest) = size.checked_add(12).and_then(|end| chunks.get(end..)) else {
            return false;
        };
        chunks = rest;
    }
    false
}

/// Validate a private preview in the PNG representation emitted by this crate.
/// The caller owns file access, bounded reading and authorization checks.
pub fn checked_inline_png(data: &[u8]) -> Result<String, String> {
    if data.is_empty() || data.len() > INLINE_PNG_LIMIT {
        return Err("invalid inline PNG size".into());
    }
    if !data.starts_with(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR")
        || !ends_at_first_iend(&data[8..])
    {
        return Err("invalid inline PNG header".into());
    }
    let mut reader = ImageReader::with_format(Cursor::new(data), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(INLINE_EDGE);
    limits.max_image_height = Some(INLINE_EDGE);
    limits.max_alloc = Some(2 * 1024 * 1024);
    reader.limits(limits);
    let decoder = reader.into_decoder().map_err(err)?;
    let (width, height) = decoder.dimensions();
    if !(1..=INLINE_EDGE).contains(&width)
        || !(1..=INLINE_EDGE).contains(&height)
        || decoder.color_type() != image::ColorType::Rgba8
        || decoder.total_bytes() > u64::from(INLINE_EDGE).pow(2) * 4
    {
        return Err("inline PNG exceeds decoded limits".into());
    }
    // Validate the complete image, then keep the exact bytes. A change of
    // encoder compression settings must not invalidate existing previews.
    DynamicImage::from_decoder(decoder).map_err(err)?;
    Ok(format!("{INLINE_PREFIX}{}", STANDARD.encode(data)))
}

/// Extract the already-rendered preview without re-encoding or opening a file.
pub fn inline_png_bytes(uri: &str) -> Result<Vec<u8>, String> {
    let body = uri
        .strip_prefix(INLINE_PREFIX)
        .ok_or("invalid preview type")?;
    if body.len() > INLINE_PNG_LIMIT.div_ceil(3) * 4 {
        return Err("invalid inline PNG size".into());
    }
    let bytes = STANDARD.decode(body).map_err(err)?;
    if checked_inline_png(&bytes)? != uri {
        return Err("invalid inline preview".into());
    }
    Ok(bytes)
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
        let pixels = if self.0.width().max(self.0.height()) > INLINE_EDGE {
            self.0.thumbnail(INLINE_EDGE, INLINE_EDGE).into_rgba8()
        } else {
            self.0.to_rgba8()
        };
        let bytes = encode_png(&DynamicImage::ImageRgba8(pixels))?;
        if bytes.len() > INLINE_PNG_LIMIT {
            return Err("image preview exceeds the inline size limit".into());
        }
        Ok(format!("{INLINE_PREFIX}{}", STANDARD.encode(bytes)))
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
    fn checked_inline_png_accepts_producer_output_and_rejects_invalid_files() {
        let image = DynamicImage::new_rgba8(256, 256);
        let png = encode_png(&image).unwrap();
        let uri = Preview(image).inline().unwrap();
        assert_eq!(checked_inline_png(&png).unwrap(), uri);
        assert_eq!(inline_png_bytes(&uri).unwrap(), png);
        assert!(inline_png_bytes("data:image/jpeg;base64,AAAA").is_err());
        assert!(checked_inline_png(&[]).is_err());
        assert!(checked_inline_png(uri.as_bytes()).is_err());
        assert!(checked_inline_png(&png[..png.len() - 1]).is_err());
        let mut damaged = png.clone();
        let last = damaged.len() - 1;
        damaged[last] ^= 1;
        assert!(checked_inline_png(&damaged).is_err());
        let (body, end) = png.split_at(png.len() - 12);
        let duplicate = [png.as_slice(), end].concat();
        assert!(checked_inline_png(&duplicate).is_err());
        let duplicate_uri = format!("{INLINE_PREFIX}{}", STANDARD.encode(&duplicate));
        assert!(inline_png_bytes(&duplicate_uri).is_err());
        // A private ancillary chunk with a complete IEND as payload.
        // The last four bytes are the CRC32 of the type and payload.
        let chunk = [b"\0\0\0\x0cruSt".as_slice(), end, b"\xa0\xa0\xe9\xe2"].concat();
        let embedded = [body, chunk.as_slice(), end].concat();
        let encoded = checked_inline_png(&embedded).unwrap();
        assert_eq!(inline_png_bytes(&encoded).unwrap(), embedded);
        for cut in [3, 7, 19, chunk.len() - 1] {
            let truncated = [body, &chunk[..cut], end].concat();
            assert!(checked_inline_png(&truncated).is_err());
        }
        let unbounded = [b"\xff\xff\xff\xffIDAT".as_slice(), end].concat();
        assert!(!ends_at_first_iend(&unbounded));
        let mut trailing = png.clone();
        trailing.push(0);
        assert!(checked_inline_png(&trailing).is_err());
        trailing.resize(288 * 1024 + 1, 0);
        assert!(checked_inline_png(&trailing).is_err());
        for (width, height) in [(257, 1), (1, 257)] {
            let oversized = encode_png(&DynamicImage::new_rgba8(width, height)).unwrap();
            assert!(checked_inline_png(&oversized).is_err());
        }
        let mut bmp = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(2, 2)
            .write_to(&mut bmp, ImageFormat::Bmp)
            .unwrap();
        assert!(checked_inline_png(bmp.get_ref()).is_err());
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
