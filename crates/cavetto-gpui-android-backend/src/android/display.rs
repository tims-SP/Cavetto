use anyhow::Result;
use gpui::{Bounds, DisplayId, Pixels, PlatformDisplay, px, size};
use std::time::Duration;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub(crate) struct AndroidDisplay {
    pub(crate) width_px: i32,
    pub(crate) height_px: i32,
    pub(crate) scale_factor: f32,
}

impl AndroidDisplay {
    pub(crate) fn new(width_px: i32, height_px: i32, scale_factor: f32) -> Self {
        Self {
            width_px: width_px.max(1),
            height_px: height_px.max(1),
            scale_factor: scale_factor.max(1.0),
        }
    }
}

impl PlatformDisplay for AndroidDisplay {
    fn id(&self) -> DisplayId {
        DisplayId::new(1)
    }

    fn uuid(&self) -> Result<Uuid> {
        let key = format!(
            "android-display-{}x{}-{}",
            self.width_px,
            self.height_px,
            (self.scale_factor * 100.0) as u32
        );
        Ok(Uuid::new_v5(&Uuid::NAMESPACE_OID, key.as_bytes()))
    }

    fn bounds(&self) -> Bounds<Pixels> {
        Bounds {
            origin: Default::default(),
            size: size(
                px((self.width_px as f32) / self.scale_factor),
                px((self.height_px as f32) / self.scale_factor),
            ),
        }
    }

    fn refresh_interval(&self) -> Option<Duration> {
        Some(Duration::from_nanos(16_666_667))
    }
}
