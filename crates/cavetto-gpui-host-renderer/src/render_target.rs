//! Public reusable offscreen render-target and texture-sampling contract.
//!
//! A [`RenderTarget`] owns a validated RGBA8 pixel buffer produced by an
//! offscreen renderer (for example [`headless_capture`](crate::headless_capture)).
//! It provides explicit descriptor validation, pixel-region capture, and
//! deterministic CPU texture sampling so callers can reuse captured output
//! without depending on GPU-internal compositor types.

use std::fmt;

/// Maximum supported render-target edge in pixels.
pub const MAX_RENDER_TARGET_DIMENSION: u32 = 16_384;
/// Maximum supported render-target pixel count.
pub const MAX_RENDER_TARGET_PIXELS: u64 = 64 * 1024 * 1024;

/// Pixel storage format of a [`RenderTarget`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderPixelFormat {
    /// 8-bit RGBA with sRGB-encoded color channels.
    Rgba8UnormSrgb,
    /// 8-bit RGBA with linear color channels.
    Rgba8Unorm,
}

/// Validated description of an offscreen render target.
///
/// Width and height are physical pixels; `scale_factor` records the device
/// scale used to render logical content into those pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderTargetDescriptor {
    width: u32,
    height: u32,
    scale_factor: f32,
    format: RenderPixelFormat,
}

impl RenderTargetDescriptor {
    /// Creates a descriptor with device scale factor `1.0` and sRGB RGBA8 format.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            scale_factor: 1.0,
            format: RenderPixelFormat::Rgba8UnormSrgb,
        }
    }

    /// Sets the device scale factor used for rendering.
    #[must_use]
    pub fn with_scale_factor(mut self, scale_factor: f32) -> Self {
        self.scale_factor = scale_factor;
        self
    }

    /// Sets the pixel format.
    #[must_use]
    pub fn with_format(mut self, format: RenderPixelFormat) -> Self {
        self.format = format;
        self
    }

    /// Width in physical pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height in physical pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Device scale factor recorded in the descriptor.
    pub fn scale_factor(&self) -> f32 {
        self.scale_factor
    }

    /// Pixel format recorded in the descriptor.
    pub fn format(&self) -> RenderPixelFormat {
        self.format
    }

    /// Validates dimensions, scale factor, and total allocation size.
    pub fn validate(&self) -> Result<(), RenderTargetError> {
        if self.width == 0 || self.height == 0 {
            return Err(RenderTargetError::InvalidDescriptor(
                "width and height must be greater than zero".into(),
            ));
        }
        if self.width > MAX_RENDER_TARGET_DIMENSION || self.height > MAX_RENDER_TARGET_DIMENSION {
            return Err(RenderTargetError::InvalidDescriptor(format!(
                "dimensions exceed maximum edge of {MAX_RENDER_TARGET_DIMENSION}"
            )));
        }
        if !self.scale_factor.is_finite() || self.scale_factor <= 0.0 {
            return Err(RenderTargetError::InvalidDescriptor(
                "scale_factor must be finite and greater than zero".into(),
            ));
        }
        let pixels = u64::from(self.width) * u64::from(self.height);
        if pixels > MAX_RENDER_TARGET_PIXELS {
            return Err(RenderTargetError::InvalidDescriptor(format!(
                "pixel count {pixels} exceeds maximum of {MAX_RENDER_TARGET_PIXELS}"
            )));
        }
        Ok(())
    }

    /// Returns the expected RGBA8 byte length for this descriptor.
    pub fn byte_len(&self) -> Option<usize> {
        let pixels = u64::from(self.width) * u64::from(self.height);
        usize::try_from(pixels.checked_mul(4)?).ok()
    }
}

/// A pixel-space rectangular region inside a render target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderTargetRegion {
    /// Left edge in pixels.
    pub x: u32,
    /// Top edge in pixels.
    pub y: u32,
    /// Region width in pixels.
    pub width: u32,
    /// Region height in pixels.
    pub height: u32,
}

impl RenderTargetRegion {
    /// Creates a pixel-space region.
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// Filtering used when sampling a render target as a texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureFilter {
    /// Selects the nearest texel.
    Nearest,
    /// Linearly interpolates the four surrounding texels.
    Bilinear,
}

/// Behavior for sample coordinates outside the `[0, 1]` texture range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureAddressMode {
    /// Repeats the nearest edge texels.
    ClampToEdge,
    /// Returns transparent black outside the texture.
    ClampToTransparent,
}

/// Texture sampling parameters for [`RenderTarget::sample`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextureSampler {
    /// Filtering mode.
    pub filter: TextureFilter,
    /// Out-of-range addressing mode.
    pub address_mode: TextureAddressMode,
}

impl TextureSampler {
    /// Creates a sampler with the given filter and address mode.
    pub const fn new(filter: TextureFilter, address_mode: TextureAddressMode) -> Self {
        Self {
            filter,
            address_mode,
        }
    }

    /// Nearest-neighbor sampling with edge clamping.
    pub const NEAREST_CLAMP: Self =
        Self::new(TextureFilter::Nearest, TextureAddressMode::ClampToEdge);
    /// Bilinear sampling with edge clamping.
    pub const BILINEAR_CLAMP: Self =
        Self::new(TextureFilter::Bilinear, TextureAddressMode::ClampToEdge);
    /// Nearest-neighbor sampling with transparent borders.
    pub const NEAREST_TRANSPARENT: Self =
        Self::new(TextureFilter::Nearest, TextureAddressMode::ClampToTransparent);
    /// Bilinear sampling with transparent borders.
    pub const BILINEAR_TRANSPARENT: Self =
        Self::new(TextureFilter::Bilinear, TextureAddressMode::ClampToTransparent);
}

impl Default for TextureSampler {
    fn default() -> Self {
        Self::BILINEAR_CLAMP
    }
}

/// Errors from render-target validation, capture, or sampling setup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderTargetError {
    /// Descriptor fields are invalid.
    InvalidDescriptor(String),
    /// Pixel buffer length does not match descriptor dimensions.
    InvalidPixelLength {
        /// Expected RGBA8 byte length.
        expected: usize,
        /// Actual byte length supplied.
        actual: usize,
    },
    /// Capture region is empty or exceeds target bounds.
    InvalidRegion {
        /// Requested region.
        region: RenderTargetRegion,
        /// Target width in pixels.
        target_width: u32,
        /// Target height in pixels.
        target_height: u32,
    },
    /// Offscreen rendering failed.
    Render(String),
}

impl fmt::Display for RenderTargetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDescriptor(message) => write!(f, "invalid render target: {message}"),
            Self::InvalidPixelLength { expected, actual } => write!(
                f,
                "invalid RGBA8 pixel length: expected {expected} bytes, got {actual}"
            ),
            Self::InvalidRegion {
                region,
                target_width,
                target_height,
            } => write!(
                f,
                "invalid capture region {}x{} at ({}, {}) for {target_width}x{target_height} target",
                region.width, region.height, region.x, region.y
            ),
            Self::Render(message) => write!(f, "render target capture failed: {message}"),
        }
    }
}

impl std::error::Error for RenderTargetError {}

/// Owned offscreen render target with RGBA8 pixels and sampling helpers.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderTarget {
    descriptor: RenderTargetDescriptor,
    pixels: Vec<u8>,
}

impl RenderTarget {
    /// Creates a render target from validated RGBA8 pixels.
    ///
    /// # Errors
    ///
    /// Returns an error when the descriptor is invalid or `pixels` does not
    /// contain exactly `width * height * 4` bytes.
    pub fn from_rgba8(
        descriptor: RenderTargetDescriptor,
        pixels: Vec<u8>,
    ) -> Result<Self, RenderTargetError> {
        descriptor.validate()?;
        let expected = descriptor
            .byte_len()
            .ok_or_else(|| RenderTargetError::InvalidDescriptor("byte length overflow".into()))?;
        if pixels.len() != expected {
            return Err(RenderTargetError::InvalidPixelLength {
                expected,
                actual: pixels.len(),
            });
        }
        Ok(Self { descriptor, pixels })
    }

    /// Descriptor describing this target.
    pub fn descriptor(&self) -> &RenderTargetDescriptor {
        &self.descriptor
    }

    /// Width in physical pixels.
    pub fn width(&self) -> u32 {
        self.descriptor.width
    }

    /// Height in physical pixels.
    pub fn height(&self) -> u32 {
        self.descriptor.height
    }

    /// Immutable view of the RGBA8 pixel buffer.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Consumes the target and returns its RGBA8 pixel buffer.
    pub fn into_pixels(self) -> Vec<u8> {
        self.pixels
    }

    /// Returns the RGBA pixel at `(x, y)`, or `None` when out of bounds.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.descriptor.width || y >= self.descriptor.height {
            return None;
        }
        let index = ((y as usize) * (self.descriptor.width as usize) + (x as usize)) * 4;
        Some([
            self.pixels[index],
            self.pixels[index + 1],
            self.pixels[index + 2],
            self.pixels[index + 3],
        ])
    }

    /// Captures a pixel-space region as a new owned render target.
    ///
    /// # Errors
    ///
    /// Returns an error when the region is empty or extends past the target.
    pub fn capture_region(
        &self,
        region: RenderTargetRegion,
    ) -> Result<RenderTarget, RenderTargetError> {
        let x_end = region.x.checked_add(region.width);
        let y_end = region.y.checked_add(region.height);
        let in_bounds = region.width > 0
            && region.height > 0
            && x_end.is_some_and(|end| end <= self.descriptor.width)
            && y_end.is_some_and(|end| end <= self.descriptor.height);
        if !in_bounds {
            return Err(RenderTargetError::InvalidRegion {
                region,
                target_width: self.descriptor.width,
                target_height: self.descriptor.height,
            });
        }
        let mut pixels =
            Vec::with_capacity((region.width as usize) * (region.height as usize) * 4);
        for y in region.y..(region.y + region.height) {
            let start = ((y as usize) * (self.descriptor.width as usize) + (region.x as usize)) * 4;
            let end = start + (region.width as usize) * 4;
            pixels.extend_from_slice(&self.pixels[start..end]);
        }
        let descriptor = RenderTargetDescriptor {
            width: region.width,
            height: region.height,
            ..self.descriptor
        };
        Self::from_rgba8(descriptor, pixels)
    }

    /// Samples the target at normalized top-left-origin coordinates `(u, v)`.
    ///
    /// Texel centers sit at `((x + 0.5) / width, (y + 0.5) / height)`.
    /// Non-finite coordinates sample as transparent black.
    pub fn sample(&self, u: f32, v: f32, sampler: TextureSampler) -> [u8; 4] {
        if !u.is_finite() || !v.is_finite() {
            return [0, 0, 0, 0];
        }
        match sampler.filter {
            TextureFilter::Nearest => self.sample_nearest(u, v, sampler.address_mode),
            TextureFilter::Bilinear => self.sample_bilinear(u, v, sampler.address_mode),
        }
    }

    fn texel(&self, x: i64, y: i64, address_mode: TextureAddressMode) -> [u8; 4] {
        let width = i64::from(self.descriptor.width);
        let height = i64::from(self.descriptor.height);
        let (sx, sy) = match address_mode {
            TextureAddressMode::ClampToEdge => (x.clamp(0, width - 1), y.clamp(0, height - 1)),
            TextureAddressMode::ClampToTransparent => {
                if x < 0 || y < 0 || x >= width || y >= height {
                    return [0, 0, 0, 0];
                }
                (x, y)
            }
        };
        let index = ((sy as usize) * (width as usize) + (sx as usize)) * 4;
        [
            self.pixels[index],
            self.pixels[index + 1],
            self.pixels[index + 2],
            self.pixels[index + 3],
        ]
    }

    fn sample_nearest(&self, u: f32, v: f32, address_mode: TextureAddressMode) -> [u8; 4] {
        let px = (u * self.descriptor.width as f32).floor() as i64;
        let py = (v * self.descriptor.height as f32).floor() as i64;
        self.texel(px, py, address_mode)
    }

    fn sample_bilinear(&self, u: f32, v: f32, address_mode: TextureAddressMode) -> [u8; 4] {
        let fx = u * self.descriptor.width as f32 - 0.5;
        let fy = v * self.descriptor.height as f32 - 0.5;
        let x0 = fx.floor() as i64;
        let y0 = fy.floor() as i64;
        let tx = fx - (x0 as f32);
        let ty = fy - (y0 as f32);
        if address_mode == TextureAddressMode::ClampToTransparent
            && (u < 0.0 || u > 1.0 || v < 0.0 || v > 1.0)
        {
            return [0, 0, 0, 0];
        }
        let c00 = self.texel(x0, y0, address_mode);
        let c10 = self.texel(x0 + 1, y0, address_mode);
        let c01 = self.texel(x0, y0 + 1, address_mode);
        let c11 = self.texel(x0 + 1, y0 + 1, address_mode);
        let mut out = [0u8; 4];
        for channel in 0..4 {
            let top = f32::from(c00[channel]) * (1.0 - tx) + f32::from(c10[channel]) * tx;
            let bottom = f32::from(c01[channel]) * (1.0 - tx) + f32::from(c11[channel]) * tx;
            let value = top * (1.0 - ty) + bottom * ty;
            out[channel] = value.round().clamp(0.0, 255.0) as u8;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_by_two() -> RenderTarget {
        let pixels = vec![
            255, 0, 0, 255, // (0,0) red
            0, 255, 0, 255, // (1,0) green
            0, 0, 255, 255, // (0,1) blue
            255, 255, 255, 255, // (1,1) white
        ];
        RenderTarget::from_rgba8(RenderTargetDescriptor::new(2, 2), pixels).unwrap()
    }

    #[test]
    fn descriptor_validates_dimensions_scale_and_byte_length() {
        assert!(RenderTargetDescriptor::new(0, 1).validate().is_err());
        assert!(RenderTargetDescriptor::new(1, 0).validate().is_err());
        assert!(RenderTargetDescriptor::new(2, 2)
            .with_scale_factor(f32::NAN)
            .validate()
            .is_err());
        assert!(RenderTargetDescriptor::new(2, 2)
            .with_scale_factor(0.0)
            .validate()
            .is_err());
        assert!(RenderTargetDescriptor::new(2, 2)
            .with_scale_factor(2.0)
            .validate()
            .is_ok());
        let err = RenderTarget::from_rgba8(RenderTargetDescriptor::new(2, 2), vec![0; 12])
            .unwrap_err();
        assert_eq!(
            err,
            RenderTargetError::InvalidPixelLength {
                expected: 16,
                actual: 12
            }
        );
    }

    #[test]
    fn region_capture_preserves_pixels_and_descriptor() {
        let target = two_by_two();
        let captured = target
            .capture_region(RenderTargetRegion::new(1, 0, 1, 2))
            .unwrap();
        assert_eq!(captured.descriptor().width(), 1);
        assert_eq!(captured.descriptor().height(), 2);
        assert_eq!(captured.pixel(0, 0), Some([0, 255, 0, 255]));
        assert_eq!(captured.pixel(0, 1), Some([255, 255, 255, 255]));
        assert!(target
            .capture_region(RenderTargetRegion::new(2, 0, 1, 1))
            .is_err());
        assert!(target
            .capture_region(RenderTargetRegion::new(0, 0, 0, 1))
            .is_err());
    }

    #[test]
    fn nearest_sampling_and_address_modes_are_deterministic() {
        let target = two_by_two();
        assert_eq!(
            target.sample(0.25, 0.25, TextureSampler::NEAREST_CLAMP),
            [255, 0, 0, 255]
        );
        assert_eq!(
            target.sample(0.75, 0.75, TextureSampler::NEAREST_CLAMP),
            [255, 255, 255, 255]
        );
        assert_eq!(
            target.sample(-1.0, 0.25, TextureSampler::NEAREST_CLAMP),
            [255, 0, 0, 255]
        );
        assert_eq!(
            target.sample(-1.0, 0.25, TextureSampler::NEAREST_TRANSPARENT),
            [0, 0, 0, 0]
        );
        assert_eq!(
            target.sample(f32::NAN, 0.5, TextureSampler::NEAREST_CLAMP),
            [0, 0, 0, 0]
        );
    }

    #[test]
    fn bilinear_sampling_interpolates_texel_centers() {
        let target = two_by_two();
        assert_eq!(
            target.sample(0.25, 0.25, TextureSampler::BILINEAR_CLAMP),
            [255, 0, 0, 255]
        );
        assert_eq!(
            target.sample(0.75, 0.25, TextureSampler::BILINEAR_CLAMP),
            [0, 255, 0, 255]
        );
        assert_eq!(
            target.sample(0.5, 0.25, TextureSampler::BILINEAR_CLAMP),
            [128, 128, 0, 255]
        );
        assert_eq!(
            target.sample(0.5, 0.5, TextureSampler::BILINEAR_CLAMP),
            [128, 128, 128, 255]
        );
        assert_eq!(
            target.sample(-0.5, 0.5, TextureSampler::BILINEAR_TRANSPARENT),
            [0, 0, 0, 0]
        );
    }
}