//! Spec: docs/product/features/FTR-TST-009-visual-regression-testing.md (CON-VISUAL-TESTING, FTR-TST-009)
//! DT3 (`FTR-TST-009`): Visual Regression Testing, Golden Manifest Validation, and RGBA Pixel Diffing.

use image::{
    error::{LimitError, LimitErrorKind},
    DynamicImage, ImageError, ImageFormat, ImageReader, ImageResult, Limits, Rgba, RgbaImage,
};
use serde::{Deserialize, Serialize};
use std::io::Cursor;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisualProfile {
    pub os: String,
    #[serde(default)]
    pub gpu_renderer: Option<String>,
    pub width: u32,
    pub height: u32,
    #[serde(default = "default_scale")]
    pub scale_factor: f32,
}

fn default_scale() -> f32 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoldenManifestEntry {
    pub name: String,
    pub png_file: String,
    #[serde(default)]
    pub max_channel_diff: u8,
    #[serde(default)]
    pub max_mismatch_ratio: f64,
    #[serde(default)]
    pub profile: Option<VisualProfile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoldenManifest {
    pub schema: String,
    pub suite_id: String,
    pub profile: VisualProfile,
    pub entries: Vec<GoldenManifestEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoldenCompareOutcome {
    pub matched: bool,
    pub width: u32,
    pub height: u32,
    pub expected_width: u32,
    pub expected_height: u32,
    pub total_pixels: u64,
    pub mismatched_pixels: u64,
    pub mismatch_ratio: f64,
    pub max_channel_delta: u8,
    pub max_channel_diff_allowed: u8,
    pub max_mismatch_ratio_allowed: f64,
    pub reason: Option<String>,
    #[serde(skip_serializing)]
    pub diff_png_bytes: Vec<u8>,
}

pub fn verify_visual_profile(
    expected: &VisualProfile,
    actual: &VisualProfile,
) -> Result<(), String> {
    if expected.os.trim().is_empty() || expected.os != actual.os {
        return Err(format!(
            "PROFILE_MISMATCH: expected os '{}', got '{}'",
            expected.os, actual.os
        ));
    }
    if let Some(renderer) = expected.gpu_renderer.as_deref() {
        if renderer.trim().is_empty() || actual.gpu_renderer.as_deref() != Some(renderer) {
            return Err("PROFILE_MISMATCH: renderer differs from the reviewed baseline".into());
        }
    }
    if expected.width == 0
        || expected.height == 0
        || expected.width != actual.width
        || expected.height != actual.height
    {
        return Err(format!(
            "PROFILE_MISMATCH: expected resolution {}x{}, got {}x{}",
            expected.width, expected.height, actual.width, actual.height
        ));
    }
    if !(0.25..=8.).contains(&expected.scale_factor)
        || !(0.25..=8.).contains(&actual.scale_factor)
        || (expected.scale_factor - actual.scale_factor).abs() > 0.01
    {
        return Err(format!(
            "PROFILE_MISMATCH: expected scale_factor {}, got {}",
            expected.scale_factor, actual.scale_factor
        ));
    }
    Ok(())
}

/// Shared maximum area for a decoded evidence image.
pub const MAX_CAPTURE_PIXELS: u64 = 16_777_216;

/// Inspect size and reject oversized inputs before allocating pixel storage.
/// A valid header alone does not attest to a complete image.
pub fn png_header_size(bytes: &[u8]) -> ImageResult<(u32, u32)> {
    let (width, height) =
        ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png).into_dimensions()?;
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MAX_CAPTURE_PIXELS {
        return Err(ImageError::Limits(LimitError::from_kind(
            LimitErrorKind::DimensionError,
        )));
    }
    Ok((width, height))
}

/// Decode only PNG, with the same bounds for live captures and caller inputs.
pub fn decode_capture_png(bytes: &[u8]) -> ImageResult<DynamicImage> {
    png_header_size(bytes)?;
    let mut stream = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_CAPTURE_PIXELS * 8);
    stream.limits(limits);
    stream.decode()
}

pub fn encode_rgba_png(img: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let dyn_img = image::DynamicImage::ImageRgba8(img.clone());
    dyn_img
        .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .map_err(|e| format!("encode PNG: {e}"))?;
    Ok(out)
}

pub fn compare_png_bytes(
    expected_png: &[u8],
    actual_png: &[u8],
    max_channel_diff: u8,
    max_mismatch_ratio: f64,
) -> Result<GoldenCompareOutcome, String> {
    if !(0.0..=1.0).contains(&max_mismatch_ratio) {
        return Err("max_mismatch_ratio must be between zero and one".into());
    }
    let exp = decode_capture_png(expected_png)
        .map_err(|e| format!("decode expected PNG: {e}"))?
        .into_rgba8();
    let act = decode_capture_png(actual_png)
        .map_err(|e| format!("decode actual PNG: {e}"))?
        .into_rgba8();

    let (ew, eh) = exp.dimensions();
    let (aw, ah) = act.dimensions();
    if ew != aw || eh != ah {
        let mut diff_img = RgbaImage::new(aw.max(1), ah.max(1));
        for px in diff_img.pixels_mut() {
            *px = Rgba([255, 0, 128, 255]);
        }
        let diff_png = encode_rgba_png(&diff_img)?;
        return Ok(GoldenCompareOutcome {
            matched: false,
            width: aw,
            height: ah,
            expected_width: ew,
            expected_height: eh,
            total_pixels: (ew as u64) * (eh as u64),
            mismatched_pixels: (ew as u64) * (eh as u64),
            mismatch_ratio: 1.0,
            max_channel_delta: 255,
            max_channel_diff_allowed: max_channel_diff,
            max_mismatch_ratio_allowed: max_mismatch_ratio,
            reason: Some(format!(
                "IMAGE_DIMENSION_MISMATCH: expected {ew}x{eh}, got {aw}x{ah}"
            )),
            diff_png_bytes: diff_png,
        });
    }

    let mut diff_img = RgbaImage::new(aw, ah);
    let mut mismatched_pixels = 0u64;
    let mut max_delta = 0u8;
    let total_pixels = (aw as u64) * (ah as u64);

    for (x, y, ep) in exp.enumerate_pixels() {
        let ap = act.get_pixel(x, y);
        let delta =
            ep.0.iter()
                .zip(ap.0.iter())
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap_or(0);
        if delta > max_delta {
            max_delta = delta;
        }
        if delta > max_channel_diff {
            mismatched_pixels += 1;
            diff_img.put_pixel(x, y, Rgba([255, 32, 32, 255]));
        } else {
            // Dimmed monochrome reference pixel so mismatches pop cleanly in Evidence diff artifacts
            let luma = ((ap.0[0] as u16 + ap.0[1] as u16 + ap.0[2] as u16) / 6) as u8;
            diff_img.put_pixel(x, y, Rgba([luma, luma, luma, 255]));
        }
    }

    let mismatch_ratio = if total_pixels == 0 {
        0.0
    } else {
        (mismatched_pixels as f64) / (total_pixels as f64)
    };
    let matched = mismatch_ratio <= max_mismatch_ratio;
    let reason = if matched {
        None
    } else {
        Some(format!(
            "VISUAL_REGRESSION: mismatch_ratio={mismatch_ratio:.6} > allowed={max_mismatch_ratio:.6} (mismatched_pixels={mismatched_pixels}/{total_pixels}, max_channel_delta={max_delta}, allowed_channel_diff={max_channel_diff})"
        ))
    };
    let diff_png = encode_rgba_png(&diff_img)?;

    Ok(GoldenCompareOutcome {
        matched,
        width: aw,
        height: ah,
        expected_width: ew,
        expected_height: eh,
        total_pixels,
        mismatched_pixels,
        mismatch_ratio,
        max_channel_delta: max_delta,
        max_channel_diff_allowed: max_channel_diff,
        max_mismatch_ratio_allowed: max_mismatch_ratio,
        reason,
        diff_png_bytes: diff_png,
    })
}
