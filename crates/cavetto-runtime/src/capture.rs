//! Spec: docs/specs/dev-runtime-control-plane.md (CON-DEV-RUNTIME).
//! Validate geometry and pixels at the evidence boundary. A bad size must
//! never wrap to a different u32, or silently select a window screenshot.
use image::{GenericImageView, ImageFormat, ImageReader, Limits};
use serde::Deserialize;
use serde_json::Value;
use std::io::Cursor;

type Invalid = (&'static str, String, bool);
const MAX_AXIS: u32 = 16_384;
const MAX_PIXELS: u64 = 16_777_216;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Geometry {
    pub width: Option<u32>,
    pub height: Option<u32>,
    #[serde(alias = "scale_factor")]
    pub scale_factor: Option<f32>,
}

impl Geometry {
    pub fn parse(params: &Value) -> Result<Self, Invalid> {
        let geo = Self::deserialize(params).map_err(|_| {
            (
                "INVALID_ARGUMENT",
                "invalid capture dimensions or scale".into(),
                false,
            )
        })?;
        let scale = geo.scale_factor.unwrap_or(1.);
        let size = [geo.width, geo.height];
        if !params.is_object()
            || size
                .into_iter()
                .flatten()
                .any(|v| !(1..=MAX_AXIS).contains(&v))
            || !(0.25..=8.).contains(&scale)
            || f64::from(geo.width.unwrap_or(1))
                * f64::from(geo.height.unwrap_or(1))
                * f64::from(scale).powi(2)
                > MAX_PIXELS as f64
        {
            return Err((
                "INVALID_ARGUMENT",
                "capture dimensions exceed the supported range".into(),
                false,
            ));
        }
        Ok(geo)
    }

    pub fn is_explicit(&self) -> bool {
        self.width.is_some() || self.height.is_some() || self.scale_factor.is_some()
    }
}

pub(super) fn frame_source(target: &crate::DebugTargetDescriptor) -> &'static str {
    if target.is_web() {
        "canvas_readback"
    } else if target.engine.execution_mode() == "native-window" {
        "window_frame"
    } else {
        "host_frame"
    }
}

pub(super) fn render_source(web: bool) -> &'static str {
    if web {
        "canvas_readback"
    } else {
        "offscreen_scene"
    }
}

pub(super) fn dimensions(bytes: &[u8]) -> Result<(u32, u32), Invalid> {
    let invalid = || {
        (
            "INVALID_FRAME",
            "missing, corrupt or excessive PNG frame".into(),
            false,
        )
    };
    let reader = || ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
    let (w, h) = reader().into_dimensions().map_err(|_| invalid())?;
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(invalid());
    }
    // Reading only an IHDR would allow a partial transfer to become evidence.
    let mut stream = reader();
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_PIXELS * 8);
    stream.limits(limits);
    Ok(stream.decode().map_err(|_| invalid())?.dimensions())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rejects_wrapping_or_lossy_capture_sizes() {
        for request in [
            json!({"width": 4_294_967_297u64}),
            json!({"height": -1}),
            json!({"height": 42.5}),
            json!({"width": 0}),
            json!({"scaleFactor": "2"}),
            json!({"scale_factor": 0}),
            json!({"scale_factor": 1, "scaleFactor": 2}),
            json!({"width": 4096, "height": 4096, "scaleFactor": 2}),
        ] {
            assert_eq!(Geometry::parse(&request).unwrap_err().0, "INVALID_ARGUMENT");
        }
        let omitted =
            Geometry::parse(&json!({"width":null, "height":null, "scaleFactor":null})).unwrap();
        assert!(!omitted.is_explicit());
        let explicit =
            Geometry::parse(&json!({"width":2048,"height":2048,"scale_factor":2})).unwrap();
        assert!(explicit.is_explicit());
    }

    #[test]
    fn header_only_png_is_not_valid_evidence() {
        let png = crate::visual::encode_rgba_png(&image::RgbaImage::new(19, 23)).unwrap();
        assert_eq!(dimensions(&png).unwrap(), (19, 23));
        assert_eq!(dimensions(&png[..33]).unwrap_err().0, "INVALID_FRAME");
    }
}
