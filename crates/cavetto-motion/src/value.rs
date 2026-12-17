//! Typed MotionValue families, property channels, application stages,
//! and explicit RendererCapability negotiation (H01–H20).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RgbaValue {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl RgbaValue {
    pub fn lerp(self, to: Self, t: f32) -> Self {
        Self {
            r: self.r + (to.r - self.r) * t,
            g: self.g + (to.g - self.g) * t,
            b: self.b + (to.b - self.b) * t,
            a: (self.a + (to.a - self.a) * t).clamp(0.0, 1.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RectValue {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl RectValue {
    pub fn lerp(self, to: Self, t: f32) -> Self {
        Self {
            x: self.x + (to.x - self.x) * t,
            y: self.y + (to.y - self.y) * t,
            width: (self.width + (to.width - self.width) * t).max(0.0),
            height: (self.height + (to.height - self.height) * t).max(0.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BoxShadowValue {
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur_radius: f32,
    pub spread_radius: f32,
    #[serde(default)]
    pub inset: bool,
    pub color: RgbaValue,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LinearGradientStop {
    pub color: RgbaValue,
    pub percentage: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinearGradientValue {
    pub angle_deg: f32,
    pub stops: Vec<LinearGradientStop>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Transform2DValue {
    #[serde(default)]
    pub translate: [f32; 2],
    #[serde(default)]
    pub rotate_deg: f32,
    #[serde(default = "default_scale_2d")]
    pub scale: [f32; 2],
    #[serde(default)]
    pub skew_deg: [f32; 2],
    #[serde(default = "default_origin_2d")]
    pub origin: [f32; 2],
}

fn default_scale_2d() -> [f32; 2] {
    [1.0, 1.0]
}

fn default_origin_2d() -> [f32; 2] {
    [0.5, 0.5]
}

impl Default for Transform2DValue {
    fn default() -> Self {
        Self {
            translate: [0.0, 0.0],
            rotate_deg: 0.0,
            scale: [1.0, 1.0],
            skew_deg: [0.0, 0.0],
            origin: [0.5, 0.5],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Transform3DValue {
    pub translate: [f32; 3],
    pub rotate_deg: [f32; 3],
    pub scale: [f32; 3],
    pub perspective: Option<f32>,
}

impl Default for Transform3DValue {
    fn default() -> Self {
        Self {
            translate: [0.0; 3],
            rotate_deg: [0.0; 3],
            scale: [1.0; 3],
            perspective: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PathSegment {
    MoveTo { x: f32, y: f32 },
    LineTo { x: f32, y: f32 },
    CurveTo { cx: f32, cy: f32, x: f32, y: f32 },
    Close,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MotionValue {
    Scalar { value: f32 },
    Point { x: f32, y: f32 },
    Size { width: f32, height: f32 },
    Rect(RectValue),
    Color(RgbaValue),
    CornerRadii { radii: [f32; 4] },
    BoxShadow(BoxShadowValue),
    LinearGradient(LinearGradientValue),
    Transform2D(Transform2DValue),
    Transform3D(Transform3DValue),
    PathOps { segments: Vec<PathSegment> },
    ClipRect(RectValue),
    NumericText { value: f32, decimals: u8 },
}

impl MotionValue {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Scalar { .. } => "scalar",
            Self::Point { .. } => "point",
            Self::Size { .. } => "size",
            Self::Rect(_) => "rect",
            Self::Color(_) => "color",
            Self::CornerRadii { .. } => "corner_radii",
            Self::BoxShadow(_) => "box_shadow",
            Self::LinearGradient(_) => "linear_gradient",
            Self::Transform2D(_) => "transform_2d",
            Self::Transform3D(_) => "transform_3d",
            Self::PathOps { .. } => "path_ops",
            Self::ClipRect(_) => "clip_rect",
            Self::NumericText { .. } => "numeric_text",
        }
    }

    pub fn to_scalars(&self) -> Result<Vec<f32>, String> {
        match self {
            Self::Scalar { value } => Ok(vec![*value]),
            Self::Point { x, y } => Ok(vec![*x, *y]),
            Self::Size { width, height } => Ok(vec![*width, *height]),
            Self::Rect(r) | Self::ClipRect(r) => Ok(vec![r.x, r.y, r.width, r.height]),
            Self::Color(c) => Ok(vec![c.r, c.g, c.b, c.a]),
            Self::CornerRadii { radii } => Ok(radii.to_vec()),
            Self::BoxShadow(s) => Ok(vec![
                s.offset_x,
                s.offset_y,
                s.blur_radius,
                s.spread_radius,
                s.color.r,
                s.color.g,
                s.color.b,
                s.color.a,
            ]),
            Self::Transform2D(t) => Ok(vec![
                t.translate[0],
                t.translate[1],
                t.rotate_deg,
                t.scale[0],
                t.scale[1],
                t.skew_deg[0],
                t.skew_deg[1],
            ]),
            Self::Transform3D(t) => Ok(vec![
                t.translate[0],
                t.translate[1],
                t.translate[2],
                t.rotate_deg[0],
                t.rotate_deg[1],
                t.rotate_deg[2],
                t.scale[0],
                t.scale[1],
                t.scale[2],
            ]),
            Self::NumericText { value, .. } => Ok(vec![*value]),
            Self::LinearGradient(_) | Self::PathOps { .. } => Err(format!(
                "MotionValue::{} uses structured interpolation rather than scalar vector",
                self.kind_name()
            )),
        }
    }

    pub fn from_scalars(&self, scalars: &[f32]) -> Result<Self, String> {
        match self {
            Self::Scalar { .. } if scalars.len() == 1 => Ok(Self::Scalar { value: scalars[0] }),
            Self::Point { .. } if scalars.len() == 2 => Ok(Self::Point {
                x: scalars[0],
                y: scalars[1],
            }),
            Self::Size { .. } if scalars.len() == 2 => Ok(Self::Size {
                width: scalars[0].max(0.0),
                height: scalars[1].max(0.0),
            }),
            Self::Rect(_) if scalars.len() == 4 => Ok(Self::Rect(RectValue {
                x: scalars[0],
                y: scalars[1],
                width: scalars[2].max(0.0),
                height: scalars[3].max(0.0),
            })),
            Self::ClipRect(_) if scalars.len() == 4 => Ok(Self::ClipRect(RectValue {
                x: scalars[0],
                y: scalars[1],
                width: scalars[2].max(0.0),
                height: scalars[3].max(0.0),
            })),
            Self::Color(_) if scalars.len() == 4 => Ok(Self::Color(RgbaValue {
                r: scalars[0].clamp(0.0, 1.0),
                g: scalars[1].clamp(0.0, 1.0),
                b: scalars[2].clamp(0.0, 1.0),
                a: scalars[3].clamp(0.0, 1.0),
            })),
            Self::CornerRadii { .. } if scalars.len() == 4 => Ok(Self::CornerRadii {
                radii: [
                    scalars[0].max(0.0),
                    scalars[1].max(0.0),
                    scalars[2].max(0.0),
                    scalars[3].max(0.0),
                ],
            }),
            Self::BoxShadow(template) if scalars.len() == 8 => Ok(Self::BoxShadow(BoxShadowValue {
                offset_x: scalars[0],
                offset_y: scalars[1],
                blur_radius: scalars[2].max(0.0),
                spread_radius: scalars[3],
                inset: template.inset,
                color: RgbaValue {
                    r: scalars[4].clamp(0.0, 1.0),
                    g: scalars[5].clamp(0.0, 1.0),
                    b: scalars[6].clamp(0.0, 1.0),
                    a: scalars[7].clamp(0.0, 1.0),
                },
            })),
            Self::Transform2D(template) if scalars.len() == 7 => {
                Ok(Self::Transform2D(Transform2DValue {
                    translate: [scalars[0], scalars[1]],
                    rotate_deg: scalars[2],
                    scale: [scalars[3], scalars[4]],
                    skew_deg: [scalars[5], scalars[6]],
                    origin: template.origin,
                }))
            }
            Self::Transform3D(template) if scalars.len() == 9 => {
                Ok(Self::Transform3D(Transform3DValue {
                    translate: [scalars[0], scalars[1], scalars[2]],
                    rotate_deg: [scalars[3], scalars[4], scalars[5]],
                    scale: [scalars[6], scalars[7], scalars[8]],
                    perspective: template.perspective,
                }))
            }
            Self::NumericText { decimals, .. } if scalars.len() == 1 => Ok(Self::NumericText {
                value: scalars[0],
                decimals: *decimals,
            }),
            _ => Err(format!(
                "scalar slice length {} incompatible with MotionValue::{}",
                scalars.len(),
                self.kind_name()
            )),
        }
    }

    pub fn interpolate(&self, to: &Self, t: f32) -> Result<Self, String> {
        match (self, to) {
            (Self::Scalar { value: a }, Self::Scalar { value: b }) => Ok(Self::Scalar {
                value: a + (b - a) * t,
            }),
            (Self::Point { x: x0, y: y0 }, Self::Point { x: x1, y: y1 }) => Ok(Self::Point {
                x: x0 + (x1 - x0) * t,
                y: y0 + (y1 - y0) * t,
            }),
            (
                Self::Size {
                    width: w0,
                    height: h0,
                },
                Self::Size {
                    width: w1,
                    height: h1,
                },
            ) => Ok(Self::Size {
                width: (w0 + (w1 - w0) * t).max(0.0),
                height: (h0 + (h1 - h0) * t).max(0.0),
            }),
            (Self::Rect(a), Self::Rect(b)) => Ok(Self::Rect(a.lerp(*b, t))),
            (Self::ClipRect(a), Self::ClipRect(b)) => Ok(Self::ClipRect(a.lerp(*b, t))),
            (Self::Color(a), Self::Color(b)) => Ok(Self::Color(a.lerp(*b, t))),
            (Self::CornerRadii { radii: a }, Self::CornerRadii { radii: b }) => {
                Ok(Self::CornerRadii {
                    radii: [
                        (a[0] + (b[0] - a[0]) * t).max(0.0),
                        (a[1] + (b[1] - a[1]) * t).max(0.0),
                        (a[2] + (b[2] - a[2]) * t).max(0.0),
                        (a[3] + (b[3] - a[3]) * t).max(0.0),
                    ],
                })
            }
            (Self::BoxShadow(a), Self::BoxShadow(b)) => {
                if a.inset != b.inset {
                    return Err("cannot interpolate between inset and outset BoxShadow".into());
                }
                Ok(Self::BoxShadow(BoxShadowValue {
                    offset_x: a.offset_x + (b.offset_x - a.offset_x) * t,
                    offset_y: a.offset_y + (b.offset_y - a.offset_y) * t,
                    blur_radius: (a.blur_radius + (b.blur_radius - a.blur_radius) * t).max(0.0),
                    spread_radius: a.spread_radius + (b.spread_radius - a.spread_radius) * t,
                    inset: a.inset,
                    color: a.color.lerp(b.color, t),
                }))
            }
            (Self::LinearGradient(a), Self::LinearGradient(b)) => {
                if a.stops.len() != b.stops.len() {
                    return Err(format!(
                        "LinearGradient stop count mismatch: {} vs {}",
                        a.stops.len(),
                        b.stops.len()
                    ));
                }
                let stops = a
                    .stops
                    .iter()
                    .zip(&b.stops)
                    .map(|(sa, sb)| LinearGradientStop {
                        color: sa.color.lerp(sb.color, t),
                        percentage: sa.percentage + (sb.percentage - sa.percentage) * t,
                    })
                    .collect();
                Ok(Self::LinearGradient(LinearGradientValue {
                    angle_deg: a.angle_deg + (b.angle_deg - a.angle_deg) * t,
                    stops,
                }))
            }
            (Self::Transform2D(a), Self::Transform2D(b)) => Ok(Self::Transform2D(Transform2DValue {
                translate: [
                    a.translate[0] + (b.translate[0] - a.translate[0]) * t,
                    a.translate[1] + (b.translate[1] - a.translate[1]) * t,
                ],
                rotate_deg: a.rotate_deg + (b.rotate_deg - a.rotate_deg) * t,
                scale: [
                    a.scale[0] + (b.scale[0] - a.scale[0]) * t,
                    a.scale[1] + (b.scale[1] - a.scale[1]) * t,
                ],
                skew_deg: [
                    a.skew_deg[0] + (b.skew_deg[0] - a.skew_deg[0]) * t,
                    a.skew_deg[1] + (b.skew_deg[1] - a.skew_deg[1]) * t,
                ],
                origin: [
                    a.origin[0] + (b.origin[0] - a.origin[0]) * t,
                    a.origin[1] + (b.origin[1] - a.origin[1]) * t,
                ],
            })),
            (Self::Transform3D(a), Self::Transform3D(b)) => Ok(Self::Transform3D(Transform3DValue {
                translate: [
                    a.translate[0] + (b.translate[0] - a.translate[0]) * t,
                    a.translate[1] + (b.translate[1] - a.translate[1]) * t,
                    a.translate[2] + (b.translate[2] - a.translate[2]) * t,
                ],
                rotate_deg: [
                    a.rotate_deg[0] + (b.rotate_deg[0] - a.rotate_deg[0]) * t,
                    a.rotate_deg[1] + (b.rotate_deg[1] - a.rotate_deg[1]) * t,
                    a.rotate_deg[2] + (b.rotate_deg[2] - a.rotate_deg[2]) * t,
                ],
                scale: [
                    a.scale[0] + (b.scale[0] - a.scale[0]) * t,
                    a.scale[1] + (b.scale[1] - a.scale[1]) * t,
                    a.scale[2] + (b.scale[2] - a.scale[2]) * t,
                ],
                perspective: match (a.perspective, b.perspective) {
                    (Some(pa), Some(pb)) => Some(pa + (pb - pa) * t),
                    _ => b.perspective.or(a.perspective),
                },
            })),
            (Self::PathOps { segments: a }, Self::PathOps { segments: b }) => {
                let interpolated = interpolate_path_ops(a, b, t)?;
                Ok(Self::PathOps {
                    segments: interpolated,
                })
            }
            (
                Self::NumericText {
                    value: a,
                    decimals: da,
                },
                Self::NumericText {
                    value: b,
                    decimals: db,
                },
            ) => Ok(Self::NumericText {
                value: a + (b - a) * t,
                decimals: (*db).max(*da),
            }),
            _ => Err(format!(
                "incompatible MotionValue types: {} vs {}",
                self.kind_name(),
                to.kind_name()
            )),
        }
    }

    pub fn add_delta(&self, delta: &Self) -> Result<Self, String> {
        let a = self.to_scalars()?;
        let b = delta.to_scalars()?;
        if a.len() != b.len() {
            return Err("dimension mismatch in additive composition".into());
        }
        let summed: Vec<f32> = a.into_iter().zip(b).map(|(x, y)| x + y).collect();
        self.from_scalars(&summed)
    }
}

pub fn validate_path_topology(from: &[PathSegment], to: &[PathSegment]) -> Result<(), String> {
    if from.len() != to.len() {
        return Err(format!(
            "incompatible PathOps topology: {} vs {} segments",
            from.len(),
            to.len()
        ));
    }
    for (idx, (a, b)) in from.iter().zip(to.iter()).enumerate() {
        let same = matches!(
            (a, b),
            (PathSegment::MoveTo { .. }, PathSegment::MoveTo { .. })
                | (PathSegment::LineTo { .. }, PathSegment::LineTo { .. })
                | (PathSegment::CurveTo { .. }, PathSegment::CurveTo { .. })
                | (PathSegment::Close, PathSegment::Close)
        );
        if !same {
            return Err(format!("PathSegment mismatch at index {idx}"));
        }
    }
    Ok(())
}

pub fn interpolate_path_ops(
    from: &[PathSegment],
    to: &[PathSegment],
    t: f32,
) -> Result<Vec<PathSegment>, String> {
    validate_path_topology(from, to)?;
    Ok(from
        .iter()
        .zip(to.iter())
        .map(|(a, b)| match (a, b) {
            (
                PathSegment::MoveTo { x: x0, y: y0 },
                PathSegment::MoveTo { x: x1, y: y1 },
            ) => PathSegment::MoveTo {
                x: x0 + (x1 - x0) * t,
                y: y0 + (y1 - y0) * t,
            },
            (
                PathSegment::LineTo { x: x0, y: y0 },
                PathSegment::LineTo { x: x1, y: y1 },
            ) => PathSegment::LineTo {
                x: x0 + (x1 - x0) * t,
                y: y0 + (y1 - y0) * t,
            },
            (
                PathSegment::CurveTo {
                    cx: cx0,
                    cy: cy0,
                    x: x0,
                    y: y0,
                },
                PathSegment::CurveTo {
                    cx: cx1,
                    cy: cy1,
                    x: x1,
                    y: y1,
                },
            ) => PathSegment::CurveTo {
                cx: cx0 + (cx1 - cx0) * t,
                cy: cy0 + (cy1 - cy0) * t,
                x: x0 + (x1 - x0) * t,
                y: y0 + (y1 - y0) * t,
            },
            (PathSegment::Close, PathSegment::Close) => PathSegment::Close,
            _ => unreachable!("validate_path_topology guarantees matching segment kinds"),
        })
        .collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelStage {
    LayoutAffecting,
    PresentationTransform,
    PaintCompositor,
    GeometryClip,
    Spatial3D,
    ContentSpecific,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionPropertyChannel {
    Opacity,
    Left,
    Top,
    Width,
    Height,
    Rect,
    Point,
    Size,
    Padding,
    Gap,
    CornerRadius,
    CornerRadii,
    Background,
    LinearGradient,
    Color,
    BorderColor,
    BorderWidth,
    BoxShadow,
    FontSize,
    NumericValue,
    PathProgress,
    ClipRect,
    #[serde(rename = "transform_2d")]
    Transform2D,
    #[serde(rename = "transform_3d")]
    Transform3D,
    ContentBlur,
    BackdropBlur,
    ScrollOffset,
    ZIndex,
}

impl MotionPropertyChannel {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "opacity" => Some(Self::Opacity),
            "left" | "x" => Some(Self::Left),
            "top" | "y" => Some(Self::Top),
            "width" | "w" => Some(Self::Width),
            "height" | "h" => Some(Self::Height),
            "rect" | "bounds" => Some(Self::Rect),
            "point" | "translate" => Some(Self::Point),
            "size" => Some(Self::Size),
            "padding" => Some(Self::Padding),
            "gap" => Some(Self::Gap),
            "radius" | "borderRadius" => Some(Self::CornerRadius),
            "cornerRadii" | "corner_radii" => Some(Self::CornerRadii),
            "background" | "bg" => Some(Self::Background),
            "linearGradient" | "linear_gradient" => Some(Self::LinearGradient),
            "color" => Some(Self::Color),
            "borderColor" | "border_color" => Some(Self::BorderColor),
            "borderWidth" | "border_width" => Some(Self::BorderWidth),
            "boxShadow" | "box_shadow" => Some(Self::BoxShadow),
            "fontSize" | "font_size" => Some(Self::FontSize),
            "numericValue" | "numeric_value" => Some(Self::NumericValue),
            "pathProgress" | "path_progress" | "path" => Some(Self::PathProgress),
            "clipRect" | "clip_rect" => Some(Self::ClipRect),
            "transform2d" | "transform_2d" => Some(Self::Transform2D),
            "transform3d" | "transform_3d" => Some(Self::Transform3D),
            "contentBlur" | "content_blur" | "blurRadius" | "blur" => Some(Self::ContentBlur),
            "backdropBlur" | "backdrop_blur" => Some(Self::BackdropBlur),
            "scrollOffset" | "scroll_offset" => Some(Self::ScrollOffset),
            "zIndex" | "z_index" => Some(Self::ZIndex),
            _ => None,
        }
    }

    pub fn stage(self) -> ChannelStage {
        match self {
            Self::Left
            | Self::Top
            | Self::Width
            | Self::Height
            | Self::Rect
            | Self::Size
            | Self::Padding
            | Self::Gap
            | Self::FontSize
            | Self::ScrollOffset => ChannelStage::LayoutAffecting,
            Self::Point | Self::Transform2D => ChannelStage::PresentationTransform,
            Self::Opacity
            | Self::Background
            | Self::LinearGradient
            | Self::Color
            | Self::BorderColor
            | Self::BorderWidth
            | Self::BoxShadow
            | Self::ContentBlur
            | Self::BackdropBlur
            | Self::ZIndex => ChannelStage::PaintCompositor,
            Self::CornerRadius | Self::CornerRadii | Self::ClipRect => ChannelStage::GeometryClip,
            Self::Transform3D => ChannelStage::Spatial3D,
            Self::NumericValue | Self::PathProgress => ChannelStage::ContentSpecific,
        }
    }

    pub fn is_spatial(self) -> bool {
        matches!(
            self,
            Self::Left
                | Self::Top
                | Self::Width
                | Self::Height
                | Self::Rect
                | Self::Point
                | Self::Size
                | Self::Padding
                | Self::Gap
                | Self::Transform2D
                | Self::Transform3D
                | Self::ScrollOffset
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CapabilityStatus {
    Supported,
    DeclaredFallback { fallback: String, reason: String },
    Unsupported { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RendererCapabilities {
    pub renderer_id: String,
    pub supports_bounds_flip: bool,
    pub supports_live_proxy: bool,
    pub supports_resource_proxy: bool,
    pub supports_snapshot_proxy: bool,
    pub supports_compositor_layers: bool,
    pub supports_subtree_transform_2d: bool,
    pub supports_transform_3d: bool,
    pub supports_content_blur: bool,
    pub supports_backdrop_blur: bool,
    pub supports_path_morph: bool,
    pub supports_linear_gradient: bool,
    pub supports_box_shadow: bool,
}

impl RendererCapabilities {
    /// Unpatched pinned Zed GPUI v1.30.2 (commit 610ea4b8de) baseline capability matrix.
    pub fn zed_v1_30_2() -> Self {
        Self {
            renderer_id: "zed-gpui-v1.30.2".to_string(),
            supports_bounds_flip: true,
            supports_live_proxy: true,
            supports_resource_proxy: true,
            supports_snapshot_proxy: false,
            supports_compositor_layers: false,
            supports_subtree_transform_2d: false,
            supports_transform_3d: false,
            supports_content_blur: false,
            supports_backdrop_blur: false,
            supports_path_morph: true,
            supports_linear_gradient: true,
            supports_box_shadow: true,
        }
    }

    /// Patched Zed GPUI v1.30.2 + Cavetto G2-G5 WGPU compositor (Linux Vulkan, Android Vulkan/GLES, Web WebGL2/WebGPU).
    pub fn cavetto_gpui_compositor_wgpu() -> Self {
        Self {
            renderer_id: "cavetto-gpui-v1.30.2-wgpu-compositor".to_string(),
            supports_bounds_flip: true,
            supports_live_proxy: true,
            supports_resource_proxy: true,
            supports_snapshot_proxy: false,
            supports_compositor_layers: true,
            supports_subtree_transform_2d: true,
            supports_transform_3d: false,
            supports_content_blur: true,
            supports_backdrop_blur: true,
            supports_path_morph: true,
            supports_linear_gradient: true,
            supports_box_shadow: true,
        }
    }

    /// Patched Zed GPUI v1.30.2 + Cavetto G2-G5 DirectX 11 compositor (Windows).
    pub fn cavetto_gpui_compositor_dx11() -> Self {
        Self {
            renderer_id: "cavetto-gpui-v1.30.2-dx11-compositor".to_string(),
            supports_bounds_flip: true,
            supports_live_proxy: true,
            supports_resource_proxy: true,
            supports_snapshot_proxy: false,
            supports_compositor_layers: true,
            supports_subtree_transform_2d: true,
            supports_transform_3d: false,
            supports_content_blur: true,
            supports_backdrop_blur: true,
            supports_path_morph: true,
            supports_linear_gradient: true,
            supports_box_shadow: true,
        }
    }

    /// Patched Zed GPUI v1.30.2 + Cavetto G2-G5 Metal compositor (macOS, iOS).
    pub fn cavetto_gpui_compositor_metal() -> Self {
        Self {
            renderer_id: "cavetto-gpui-v1.30.2-metal-compositor".to_string(),
            supports_bounds_flip: true,
            supports_live_proxy: true,
            supports_resource_proxy: true,
            supports_snapshot_proxy: false,
            supports_compositor_layers: true,
            supports_subtree_transform_2d: true,
            supports_transform_3d: false,
            supports_content_blur: true,
            supports_backdrop_blur: true,
            supports_path_morph: true,
            supports_linear_gradient: true,
            supports_box_shadow: true,
        }
    }

    /// Authoritative verified capabilities for the active host compile target (G6 honesty rule).
    pub fn for_host_platform() -> Self {
        if cfg!(any(target_os = "linux", target_os = "android", target_family = "wasm")) {
            Self::cavetto_gpui_compositor_wgpu()
        } else if cfg!(target_os = "windows") {
            Self::cavetto_gpui_compositor_dx11()
        } else if cfg!(any(target_os = "macos", target_os = "ios")) {
            Self::cavetto_gpui_compositor_metal()
        } else {
            Self::zed_v1_30_2()
        }
    }

    pub fn check_channel(
        &self,
        channel: MotionPropertyChannel,
        declared_fallback: Option<&str>,
    ) -> CapabilityStatus {
        match channel {
            MotionPropertyChannel::Transform2D if !self.supports_subtree_transform_2d => {
                if let Some(fb) = declared_fallback {
                    CapabilityStatus::DeclaredFallback {
                        fallback: fb.to_string(),
                        reason: "active GPUI backend lacks compositor 2D subtree transform".into(),
                    }
                } else {
                    CapabilityStatus::Unsupported {
                        reason: "active GPUI backend does not support compositor 2D subtree transform"
                            .into(),
                    }
                }
            }
            MotionPropertyChannel::Transform3D if !self.supports_transform_3d => {
                if let Some(fb) = declared_fallback {
                    CapabilityStatus::DeclaredFallback {
                        fallback: fb.to_string(),
                        reason: "Zed v1.30.2 lacks 3D perspective transform".into(),
                    }
                } else {
                    CapabilityStatus::Unsupported {
                        reason: "Zed v1.30.2 does not support arbitrary 3D perspective transforms"
                            .into(),
                    }
                }
            }
            MotionPropertyChannel::ContentBlur if !self.supports_content_blur => {
                if let Some(fb) = declared_fallback {
                    CapabilityStatus::DeclaredFallback {
                        fallback: fb.to_string(),
                        reason: "active GPUI backend lacks offscreen content blur".into(),
                    }
                } else {
                    CapabilityStatus::Unsupported {
                        reason: "active GPUI backend does not expose offscreen content blur filters"
                            .into(),
                    }
                }
            }
            MotionPropertyChannel::BackdropBlur if !self.supports_backdrop_blur => {
                if let Some(fb) = declared_fallback {
                    CapabilityStatus::DeclaredFallback {
                        fallback: fb.to_string(),
                        reason: "active GPUI backend lacks backdrop filter / offscreen blur".into(),
                    }
                } else {
                    CapabilityStatus::Unsupported {
                        reason: "active GPUI backend does not expose offscreen backdrop blur filters"
                            .into(),
                    }
                }
            }
            _ => CapabilityStatus::Supported,
        }
    }
}
