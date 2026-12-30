//! Scene Host Contract v0.1: node categories, typed layout/visual/recipe
//! properties, overlay scopes, animation tracks, virtual lists, custom paint /
//! native surfaces, diagnostics, Target+Bubble events, and GCP 0.1 projection.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeCategory {
    Container,
    Text,
    Button,
    Input,
    Textarea,
    Checkbox,
    Switch,
    Image,
    List,
    VirtualList,
    Row,
    Column,
    Scroll,
    Divider,
    Spacer,
    OverlayScope,
    CustomPaint,
    Surface,
    Fragment,
    Comment,
    Unsupported,
}

impl NodeCategory {
    pub fn from_node(kind: &str, name: &str) -> Self {
        match kind {
            "fragment" => return Self::Fragment,
            "text" => return Self::Text,
            "comment" => return Self::Comment,
            "element" => {}
            _ => return Self::Unsupported,
        }
        match name.to_ascii_lowercase().as_str() {
            "panel" | "div" | "section" | "container" | "box" | "card" => Self::Container,
            "label" | "text" | "span" | "paragraph" | "p" => Self::Text,
            "button" | "btn" => Self::Button,
            "input" => Self::Input,
            "textarea" => Self::Textarea,
            "checkbox" => Self::Checkbox,
            "switch" => Self::Switch,
            "image" | "img" => Self::Image,
            "list" => Self::List,
            "virtual_list" | "virtual-list" | "virtuallist" => Self::VirtualList,
            "row" => Self::Row,
            "column" | "col" => Self::Column,
            "scroll" | "scroll_area" | "scroll-area" => Self::Scroll,
            "divider" | "hr" | "separator" => Self::Divider,
            "spacer" => Self::Spacer,
            "overlay_scope" | "overlay-scope" | "overlay" | "dialog" | "popover" | "tooltip" | "menu" | "sheet" | "drawer" => Self::OverlayScope,
            "custom_paint" | "custom-paint" | "canvas" | "chart" => Self::CustomPaint,
            "surface" | "media_surface" | "media-surface" => Self::Surface,
            _ => Self::Unsupported,
        }
    }

    pub fn default_role(self) -> &'static str {
        match self {
            Self::Container | Self::Row | Self::Column | Self::Scroll | Self::Spacer => "generic",
            Self::Text => "text",
            Self::Button => "button",
            Self::Input | Self::Textarea => "textbox",
            Self::Checkbox => "checkbox",
            Self::Switch => "switch",
            Self::Image => "image",
            Self::List | Self::VirtualList => "list",
            Self::Divider => "separator",
            Self::OverlayScope => "dialog",
            Self::CustomPaint => "img",
            Self::Surface => "region",
            Self::Fragment | Self::Comment | Self::Unsupported => "generic",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum InteractionState {
    #[default]
    Normal,
    Hover,
    Pressed,
    Focused,
    Disabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EventPhase {
    Capture,
    #[default]
    Target,
    Bubble,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OverlayIntent {
    #[default]
    Normal,
    Tooltip,
    Menu,
    Popover,
    Modal,
    Sheet,
    Drawer,
    Toast,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct OverlaySpec {
    pub scope: OverlayIntent,
    pub anchor_ref: Option<String>,
    pub anchor_node_id: Option<u64>,
    pub modal: bool,
    pub open: bool,
    pub dismiss_on_outside: bool,
    pub dismiss_on_escape: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LengthValue {
    Px(f32),
    Percent(f32),
    Auto,
    Full,
}

pub fn parse_length(val: &Value) -> Result<LengthValue, String> {
    match val {
        Value::Number(n) => {
            let f = n.as_f64().ok_or_else(|| "non-finite number".to_string())? as f32;
            if !f.is_finite() {
                return Err("length must be finite".to_string());
            }
            Ok(LengthValue::Px(f))
        }
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.eq_ignore_ascii_case("auto") {
                return Ok(LengthValue::Auto);
            }
            if trimmed == "100%" || trimmed.eq_ignore_ascii_case("full") {
                return Ok(LengthValue::Full);
            }
            if let Some(px_str) = trimmed.strip_suffix("px") {
                let f: f32 = px_str
                    .trim()
                    .parse()
                    .map_err(|_| format!("invalid px length: {trimmed}"))?;
                if !f.is_finite() {
                    return Err("length must be finite".to_string());
                }
                return Ok(LengthValue::Px(f));
            }
            if let Some(pct_str) = trimmed.strip_suffix('%') {
                let f: f32 = pct_str
                    .trim()
                    .parse()
                    .map_err(|_| format!("invalid % length: {trimmed}"))?;
                if !f.is_finite() {
                    return Err("length must be finite".to_string());
                }
                return Ok(LengthValue::Percent(f / 100.0));
            }
            if let Ok(f) = trimmed.parse::<f32>() {
                if f.is_finite() {
                    return Ok(LengthValue::Px(f));
                }
            }
            Err(format!("unsupported length unit: {trimmed}"))
        }
        _ => Err(format!("invalid length value type: {val}")),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RgbaColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl RgbaColor {
    pub fn from_hex_u32(hex: u32, a: f32) -> Self {
        Self {
            r: ((hex >> 16) & 0xff) as f32 / 255.0,
            g: ((hex >> 8) & 0xff) as f32 / 255.0,
            b: (hex & 0xff) as f32 / 255.0,
            a,
        }
    }

    pub fn to_u32_argb(self) -> u32 {
        let a = (self.a.clamp(0.0, 1.0) * 255.0).round() as u32;
        let r = (self.r.clamp(0.0, 1.0) * 255.0).round() as u32;
        let g = (self.g.clamp(0.0, 1.0) * 255.0).round() as u32;
        let b = (self.b.clamp(0.0, 1.0) * 255.0).round() as u32;
        (r << 24) | (g << 16) | (b << 8) | a
    }
}

pub fn parse_color(val: &Value) -> Result<RgbaColor, String> {
    let s = val
        .as_str()
        .ok_or_else(|| format!("color must be string, got {val}"))?
        .trim();
    if let Some(hex) = s.strip_prefix('#') {
        // Short forms are indexed one digit at a time. Reject invalid UTF-8
        // boundaries and signs before treating any byte offset as a digit.
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("invalid hex color: {s}"));
        }
        match hex.len() {
            3 => {
                let d = |i| u8::from_str_radix(&hex[i..i + 1], 16).map(|v| (v * 17) as f32 / 255.0);
                return Ok(RgbaColor {
                    r: d(0).map_err(|_| format!("invalid hex color: {s}"))?,
                    g: d(1).map_err(|_| format!("invalid hex color: {s}"))?,
                    b: d(2).map_err(|_| format!("invalid hex color: {s}"))?,
                    a: 1.0,
                });
            }
            4 => {
                let d = |i| u8::from_str_radix(&hex[i..i + 1], 16).map(|v| (v * 17) as f32 / 255.0);
                return Ok(RgbaColor {
                    r: d(0).map_err(|_| format!("invalid hex color: {s}"))?,
                    g: d(1).map_err(|_| format!("invalid hex color: {s}"))?,
                    b: d(2).map_err(|_| format!("invalid hex color: {s}"))?,
                    a: d(3).map_err(|_| format!("invalid hex color: {s}"))?,
                });
            }
            6 => {
                let rgb = u32::from_str_radix(hex, 16)
                    .map_err(|_| format!("invalid hex color: {s}"))?;
                return Ok(RgbaColor::from_hex_u32(rgb, 1.0));
            }
            8 => {
                let rgba = u32::from_str_radix(hex, 16)
                    .map_err(|_| format!("invalid hex color: {s}"))?;
                return Ok(RgbaColor {
                    r: ((rgba >> 24) & 0xff) as f32 / 255.0,
                    g: ((rgba >> 16) & 0xff) as f32 / 255.0,
                    b: ((rgba >> 8) & 0xff) as f32 / 255.0,
                    a: (rgba & 0xff) as f32 / 255.0,
                });
            }
            _ => return Err(format!("invalid hex color length: {s}")),
        }
    }
    if let Some((function @ ("rgb" | "rgba"), inner)) =
        s.strip_suffix(')').and_then(|value| value.split_once('('))
    {
        let invalid = || format!("invalid {function}: {s}");
        let mut parts = inner.split(',');
        let mut channel = |max: f32| {
            let value = parts.next()?.trim().parse::<f32>().ok()?;
            value.is_finite().then(|| (value / max).clamp(0., 1.))
        };
        let color = RgbaColor {
            r: channel(255.).ok_or_else(invalid)?,
            g: channel(255.).ok_or_else(invalid)?,
            b: channel(255.).ok_or_else(invalid)?,
            a: if function == "rgba" { channel(1.).ok_or_else(invalid)? } else { 1. },
        };
        if parts.next().is_some() {
            return Err(invalid());
        }
        return Ok(color);
    }
    match s.to_ascii_lowercase().as_str() {
        "transparent" => Ok(RgbaColor { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }),
        "black" => Ok(RgbaColor { r: 0.0, g: 0.0, b: 0.0, a: 1.0 }),
        "white" => Ok(RgbaColor { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }),
        "red" => Ok(RgbaColor::from_hex_u32(0xef4444, 1.0)),
        "green" => Ok(RgbaColor::from_hex_u32(0x22c55e, 1.0)),
        "blue" => Ok(RgbaColor::from_hex_u32(0x3b82f6, 1.0)),
        "yellow" => Ok(RgbaColor::from_hex_u32(0xeab308, 1.0)),
        "gray" | "grey" => Ok(RgbaColor::from_hex_u32(0x6b7280, 1.0)),
        _ => Err(format!("unsupported color: {s}")),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectionProp {
    Row,
    Column,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlignProp {
    Start,
    Center,
    End,
    Stretch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JustifyProp {
    Start,
    Center,
    End,
    Between,
    Around,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverflowProp {
    Visible,
    Hidden,
    Scroll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FontWeightProp {
    Normal,
    Medium,
    Semibold,
    Bold,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PositionProp {
    Relative,
    Absolute,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct LayoutProps {
    pub direction: Option<DirectionProp>,
    pub hidden: bool,
    pub position: Option<PositionProp>,
    pub top: Option<LengthValue>,
    pub right: Option<LengthValue>,
    pub bottom: Option<LengthValue>,
    pub left: Option<LengthValue>,
    pub width: Option<LengthValue>,
    pub height: Option<LengthValue>,
    pub min_width: Option<LengthValue>,
    pub max_width: Option<LengthValue>,
    pub min_height: Option<LengthValue>,
    pub max_height: Option<LengthValue>,
    pub flex: Option<f32>,
    pub flex_grow: Option<f32>,
    pub flex_shrink: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flex_wrap: Option<bool>,
    /// Preferred width divided by height, when one dimension is automatic.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aspect_ratio: Option<f32>,
    pub gap: Option<f32>,
    pub padding: Option<[f32; 4]>,
    pub align: Option<AlignProp>,
    pub justify: Option<JustifyProp>,
    pub overflow: Option<OverflowProp>,
    pub clip: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextRenderingModeProp {
    PlatformDefault,
    Subpixel,
    Grayscale,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinearGradientStopSpec {
    pub color: RgbaColor,
    #[serde(default)]
    pub percentage: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinearGradientSpec {
    #[serde(default)]
    pub angle: f32,
    pub from: LinearGradientStopSpec,
    pub to: LinearGradientStopSpec,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoxShadowSpec {
    pub color: RgbaColor,
    #[serde(default)]
    pub offset_x: f32,
    #[serde(default)]
    pub offset_y: f32,
    #[serde(default)]
    pub blur_radius: f32,
    #[serde(default)]
    pub spread_radius: f32,
    #[serde(default)]
    pub inset: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct FocusProps {
    pub focusable: Option<bool>,
    /// Initial focus inside a newly opened modal, never a global focus request.
    #[serde(default)]
    pub auto_focus: bool,
    pub tab_index: Option<i32>,
    pub focus_scope: bool,
    pub restore_focus: Option<bool>,
    /// Reserved directional focus hint slots (parsed per INTERACTION_MODEL.md; no-op until TV unfreezes).
    pub focus_up: Option<String>,
    pub focus_down: Option<String>,
    pub focus_left: Option<String>,
    pub focus_right: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BlendModeProp {
    #[default]
    Normal,
    Multiply,
    Screen,
}

fn default_scale_one() -> f32 {
    1.0
}

fn default_origin_half() -> f32 {
    0.5
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Transform2DSpec {
    #[serde(default)]
    pub translate_x: f32,
    #[serde(default)]
    pub translate_y: f32,
    #[serde(default)]
    pub rotate_deg: f32,
    #[serde(default = "default_scale_one")]
    pub scale_x: f32,
    #[serde(default = "default_scale_one")]
    pub scale_y: f32,
    #[serde(default)]
    pub skew_x_deg: f32,
    #[serde(default)]
    pub skew_y_deg: f32,
    #[serde(default = "default_origin_half")]
    pub origin_x: f32,
    #[serde(default = "default_origin_half")]
    pub origin_y: f32,
    #[serde(default)]
    pub origin_is_pixels: bool,
}

impl Default for Transform2DSpec {
    fn default() -> Self {
        Self {
            translate_x: 0.0,
            translate_y: 0.0,
            rotate_deg: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            skew_x_deg: 0.0,
            skew_y_deg: 0.0,
            origin_x: 0.5,
            origin_y: 0.5,
            origin_is_pixels: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct VisualProps {
    pub background: Option<RgbaColor>,
    pub gradient: Option<LinearGradientSpec>,
    pub box_shadow: Option<Vec<BoxShadowSpec>>,
    pub color: Option<RgbaColor>,
    pub border_color: Option<RgbaColor>,
    pub border_width: Option<f32>,
    pub radius: Option<f32>,
    /// Per-corner radii in `[top_left, top_right, bottom_right, bottom_left]` order.
    /// When present it takes precedence over the uniform `radius`.
    pub corner_radii: Option<[f32; 4]>,
    pub opacity: Option<f32>,
    pub group_opacity: Option<f32>,
    pub blend_mode: Option<BlendModeProp>,
    pub transform_2d: Option<Transform2DSpec>,
    pub content_blur: Option<f32>,
    pub backdrop_blur: Option<f32>,
    pub backdrop_tint: Option<RgbaColor>,
    pub font_size: Option<f32>,
    pub font_weight: Option<FontWeightProp>,
    pub text_rendering_mode: Option<TextRenderingModeProp>,
    /// Motion `ClipRect` channel result in `[x, y, width, height]` relative to the
    /// node's laid-out bounds. Applied by the host renderer as a content mask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip_rect: Option<[f32; 4]>,
    /// Motion `PathProgress` channel result: replaces the `Path` command's ops in
    /// custom-paint nodes while the track is active.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_path: Option<Vec<cavetto_motion::PathSegment>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct StyleRecipe {
    pub variant: Option<String>,
    pub size: Option<String>,
    pub state_styles: BTreeMap<String, VisualProps>,
}

fn default_proxy_live() -> cavetto_motion::ProxyKind {
    cavetto_motion::ProxyKind::LiveProxy
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum MotionOp {
    RegisterIdentity {
        identity: cavetto_motion::MotionIdentity,
        #[serde(default)]
        source: Option<cavetto_motion::SourceLocation>,
    },
    SubmitTrack {
        track: cavetto_motion::MotionTrackDescriptor,
    },
    ControlTrack {
        track_id: String,
        action: cavetto_motion::TrackControlOp,
    },
    // Only the renderer knows whether a later submission displaced a
    // previous clip. A Scene journal can request that exact owner check.
    #[serde(skip)]
    ControlAcceptedClip {
        track_id: String,
        action: cavetto_motion::TrackControlOp,
    },
    // A detached candidate may never have acquired the element.
    #[serde(skip)]
    EvictAcceptedClip {
        element_id: String,
        reason: String,
    },
    RegisterGroup {
        group: cavetto_motion::CompositionNode,
    },
    // Only the committed Scene can retire a group. A delayed client cleanup
    // cannot address a newer panel which happens to use the same group ID.
    #[serde(skip)]
    RetireGroup {
        group_id: String,
    },
    StateMachine {
        #[serde(default)]
        machine: Option<cavetto_motion::StateMachineSpec>,
        #[serde(default)]
        machine_id: Option<String>,
        #[serde(default)]
        event: Option<String>,
    },
    SharedTransition {
        session_id: String,
        shared_id: String,
        source_element_id: String,
        target_element_id: String,
        #[serde(default = "default_proxy_live")]
        proxy_kind: cavetto_motion::ProxyKind,
        #[serde(default)]
        preset: cavetto_motion::SpringPreset,
    },
    EvictElement {
        element_id: String,
        reason: String,
    },
    UpdateEnvironment {
        #[serde(default)]
        reduce_motion: Option<cavetto_motion::ReduceMotionPolicy>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PathOp {
    MoveTo { x: f32, y: f32 },
    LineTo { x: f32, y: f32 },
    CurveTo { x: f32, y: f32, cx: f32, cy: f32 },
    CubicTo { x: f32, y: f32, cp1x: f32, cp1y: f32, cp2x: f32, cp2y: f32 },
    Close,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PaintCommand {
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: RgbaColor,
        radius: Option<f32>,
    },
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        width: f32,
        color: RgbaColor,
    },
    Text {
        x: f32,
        y: f32,
        text: String,
        size: f32,
        color: RgbaColor,
    },
    Path {
        #[serde(default)]
        ops: Vec<PathOp>,
        /// When `true`, paints the fill. If a positive `stroke_width` is also
        /// supplied, the same path is stroked after the fill (fill + stroke in
        /// one command).
        #[serde(default)]
        fill: bool,
        /// Stroke width. Stroke-only commands (`fill: false`) default to 2.0
        /// when omitted. Filled commands stroke only when a positive width is
        /// supplied; `None` or a non-positive value stays fill-only.
        #[serde(default)]
        stroke_width: Option<f32>,
        color: RgbaColor,
        #[serde(default)]
        line_cap: Option<StrokeLineCap>,
        #[serde(default)]
        line_join: Option<StrokeLineJoin>,
        #[serde(default)]
        miter_limit: Option<f32>,
        #[serde(default)]
        dash: Vec<f32>,
        #[serde(default)]
        fill_rule: Option<PathFillRule>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrokeLineCap {
    Butt,
    Round,
    Square,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrokeLineJoin {
    Miter,
    Round,
    Bevel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PathFillRule {
    #[serde(rename = "nonzero", alias = "non_zero")]
    NonZero,
    #[serde(rename = "evenodd", alias = "even_odd")]
    EvenOdd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticCode {
    UnsupportedElement,
    UnsupportedProperty,
    InvalidPropertyType,
    InvalidLength,
    InvalidColor,
    MissingImageSource,
    DuplicatePublicId,
    StaleGeometry,
    NodeNotLaidOut,
    EventListenerMissing,
    EventTargetRemoved,
    FrameCaptureUnsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticSeverity {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostDiagnostic {
    pub code: DiagnosticCode,
    pub severity: DiagnosticSeverity,
    pub scene_node_id: Option<u64>,
    pub public_id: Option<String>,
    pub target: String,
    pub explanation: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoundsRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(rename = "coordinateSpace")]
    pub coordinate_space: String,
    #[serde(rename = "scaleFactor", skip_serializing_if = "Option::is_none")]
    pub scale_factor: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GcpStates {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focused: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visible: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expanded: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub busy: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required: Option<bool>,
    #[serde(rename = "readOnly", skip_serializing_if = "Option::is_none")]
    pub read_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invalid: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GcpElement {
    pub id: String,
    #[serde(rename = "instanceId", skip_serializing_if = "Option::is_none")]
    pub instance_id: Option<String>,
    #[serde(rename = "parentId", skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    pub states: GcpStates,
    pub actions: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounds: Option<BoundsRect>,
    pub children: Vec<GcpElement>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostEvent {
    pub event_id: u64,
    pub event_type: String,
    /// Registered listener. For a bubbling event this may be an ancestor.
    pub target_node_id: u64,
    /// Original node inside the same mounted root. Metadata for JS delegation
    /// only. Never use this field to grant host authority or user activation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_node_id: Option<u64>,
    pub public_id: Option<String>,
    pub window_id: String,
    pub scene_revision: u64,
    pub frame_id: Option<String>,
    pub phase: EventPhase,
    pub point: Option<[f32; 2]>,
    pub key: Option<String>,
    pub modifiers: Option<u32>,
    pub text: Option<String>,
    pub value: Option<Value>,
    pub checked: Option<bool>,
    pub input_epoch: Option<u64>,
    pub scroll_delta: Option<[f32; 2]>,
    pub scroll_offset: Option<[f32; 2]>,
    pub pointer_capture: bool,
    pub sequence: u64,
    pub timestamp_monotonic_ns: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListenerRegistration {
    pub event: String,
    pub enabled: bool,
    pub listener_id: Option<String>,
    pub generation: Option<u64>,
    pub phase: EventPhase,
}

pub(super) const PUBLIC_ID_KEYS: [&str; 3] = ["id", "testId", "testid"];

pub fn extract_public_id(attrs: &Map<String, Value>) -> Option<String> {
    for key in PUBLIC_ID_KEYS {
        if let Some(val) = attrs.get(key).and_then(Value::as_str) {
            if !val.is_empty() {
                return Some(val.to_string());
            }
        }
    }
    None
}

pub fn parse_padding(val: &Value) -> Result<[f32; 4], String> {
    if let Ok(len) = parse_length(val) {
        if let LengthValue::Px(p) = len {
            return Ok([p, p, p, p]);
        }
        return Err("padding requires px length".to_string());
    }
    if let Some(obj) = val.as_object() {
        let get = |k: &str| -> Result<f32, String> {
            match obj.get(k) {
                None => Ok(0.0),
                Some(v) => match parse_length(v)? {
                    LengthValue::Px(p) => Ok(p),
                    _ => Err(format!("padding.{k} requires px")),
                },
            }
        };
        return Ok([get("top")?, get("right")?, get("bottom")?, get("left")?]);
    }
    Err(format!("invalid padding value: {val}"))
}

/// A controlled horizontal slider. Values use the same JSON numbers on every host.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SliderProps {
    /// Inclusive lower endpoint.
    pub min: f64,
    /// Inclusive upper endpoint.
    pub max: f64,
    /// Increment for one arrow key press.
    pub step: f64,
    /// Current application value.
    pub value: f64,
}

/// Parse the attributes of a `role="slider"` track.
///
/// # Errors
/// The track cannot accept input if its numeric domain is missing, invalid,
/// or too fine to advance by one representable step at either endpoint.
pub fn parse_slider_props(attrs: &Map<String, Value>) -> Result<SliderProps, &'static str> {
    let number = |key: &str| {
        attrs.get(key).and_then(Value::as_f64).filter(|v| v.is_finite())
            .ok_or("slider requires finite numeric min, max, step and value")
    };
    let (min, max) = (number("min")?, number("max")?);
    let (step, value) = (number("step")?, number("value")?);
    if min >= max || !(max - min).is_finite() {
        return Err("slider requires a finite positive range");
    }
    if step <= 0. || min + step <= min || max - step >= max {
        return Err("slider requires a positive representable step");
    }
    if !(min..=max).contains(&value) {
        return Err("slider value is outside its range");
    }
    Ok(SliderProps { min, max, step, value })
}

/// A progress indicator reports a percentage. An absent value is indeterminate.
pub fn parse_progress_value(attrs: &Map<String, Value>) -> Option<f64> {
    if attrs.get("role")?.as_str()? != "progressbar" {
        return None;
    }
    attrs.get("value")?.as_f64().filter(|v| (0.0..=100.0).contains(v))
}

/// An explicit heading level is semantic metadata, independent of font size.
pub fn parse_heading_level(attrs: &Map<String, Value>) -> Option<u32> {
    if attrs.get("role")?.as_str()? != "heading" {
        return None;
    }
    let level = u32::try_from(attrs.get("aria-level")?.as_u64()?).ok()?;
    (1..=6).contains(&level).then_some(level)
}

fn table_minimum(role: &str, key: &str) -> Option<i64> {
    match (role, key) {
        ("table" | "grid", "aria-rowcount" | "aria-colcount") => Some(0),
        ("row" | "cell" | "gridcell" | "columnheader", "aria-rowindex" | "aria-colindex") => {
            Some(1)
        }
        _ => None,
    }
}

/// Read a table count or one-based index on an explicit, compatible role.
/// Linux AT-SPI exposes signed 32-bit table dimensions. Keep Web and Linux in the same range.
pub fn parse_table_attribute(attrs: &Map<String, Value>, key: &str) -> Option<usize> {
    let min = table_minimum(attrs.get("role")?.as_str()?, key)?;
    let value = attrs.get(key)?.as_i64()?;
    if !(min..=i64::from(i32::MAX)).contains(&value) {
        return None;
    }
    usize::try_from(value).ok()
}

pub fn parse_focus_props(attrs: &Map<String, Value>) -> FocusProps {
    let mut focus = FocusProps::default();
    if let Some(b) = attrs.get("focusable").and_then(Value::as_bool) {
        focus.focusable = Some(b);
    }
    focus.auto_focus = attrs.get("autoFocus").or_else(|| attrs.get("auto_focus"))
        .and_then(Value::as_bool).unwrap_or(false);
    if let Some(ti) = attrs
        .get("tabIndex")
        .or_else(|| attrs.get("tab_index"))
        .and_then(Value::as_i64)
    {
        focus.tab_index = i32::try_from(ti).ok();
    }
    if let Some(b) = attrs
        .get("focusScope")
        .or_else(|| attrs.get("focus_scope"))
        .and_then(Value::as_bool)
    {
        focus.focus_scope = b;
    }
    if let Some(b) = attrs
        .get("restoreFocus")
        .or_else(|| attrs.get("restore_focus"))
        .and_then(Value::as_bool)
    {
        focus.restore_focus = Some(b);
    }
    focus.focus_up = attrs.get("focusUp").and_then(Value::as_str).map(str::to_string);
    focus.focus_down = attrs.get("focusDown").and_then(Value::as_str).map(str::to_string);
    focus.focus_left = attrs.get("focusLeft").and_then(Value::as_str).map(str::to_string);
    focus.focus_right = attrs.get("focusRight").and_then(Value::as_str).map(str::to_string);
    focus
}

fn parse_text_rendering_mode(val: &Value) -> Result<TextRenderingModeProp, String> {
    match val.as_str().map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("default" | "platform_default" | "platformdefault") => {
            Ok(TextRenderingModeProp::PlatformDefault)
        }
        Some("subpixel") => Ok(TextRenderingModeProp::Subpixel),
        Some("grayscale") => Ok(TextRenderingModeProp::Grayscale),
        _ => Err(format!("unsupported textRenderingMode: {val}")),
    }
}

fn parse_gradient_stop(val: &Value, default_pct: f32) -> Result<LinearGradientStopSpec, String> {
    if let Some(obj) = val.as_object() {
        let color_val = obj
            .get("color")
            .ok_or_else(|| "gradient stop missing 'color'".to_string())?;
        let pct = obj
            .get("percentage")
            .or_else(|| obj.get("stop"))
            .and_then(Value::as_f64)
            .map(|n| n as f32)
            .unwrap_or(default_pct)
            .clamp(0.0, 1.0);
        return Ok(LinearGradientStopSpec {
            color: parse_color(color_val)?,
            percentage: pct,
        });
    }
    Ok(LinearGradientStopSpec {
        color: parse_color(val)?,
        percentage: default_pct,
    })
}

fn parse_linear_gradient(val: &Value) -> Result<LinearGradientSpec, String> {
    let obj = val
        .as_object()
        .ok_or_else(|| format!("gradient must be an object: {val}"))?;
    if obj.get("kind").and_then(Value::as_str) == Some("radial") {
        return Err("Scene v0.1 supports only linear gradients".to_string());
    }
    let angle = obj
        .get("angle")
        .and_then(Value::as_f64)
        .map(|n| n as f32)
        .unwrap_or(180.0);
    if let Some(colors) = obj.get("colors").and_then(Value::as_array) {
        if colors.len() >= 2 {
            return Ok(LinearGradientSpec {
                angle,
                from: parse_gradient_stop(&colors[0], 0.0)?,
                to: parse_gradient_stop(&colors[colors.len() - 1], 1.0)?,
            });
        }
    }
    let from_val = obj
        .get("from")
        .ok_or_else(|| "gradient missing 'from' stop or 'colors' pair".to_string())?;
    let to_val = obj
        .get("to")
        .ok_or_else(|| "gradient missing 'to' stop or 'colors' pair".to_string())?;
    Ok(LinearGradientSpec {
        angle,
        from: parse_gradient_stop(from_val, 0.0)?,
        to: parse_gradient_stop(to_val, 1.0)?,
    })
}

fn parse_one_box_shadow(val: &Value) -> Result<BoxShadowSpec, String> {
    let obj = val
        .as_object()
        .ok_or_else(|| format!("boxShadow entry must be an object: {val}"))?;
    let color = match obj.get("color") {
        Some(c) => parse_color(c)?,
        None => RgbaColor {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.35,
        },
    };
    let offset_x = obj
        .get("offsetX")
        .or_else(|| obj.get("offset_x"))
        .or_else(|| obj.get("x"))
        .and_then(Value::as_f64)
        .map(|n| n as f32)
        .unwrap_or(0.0);
    let offset_y = obj
        .get("offsetY")
        .or_else(|| obj.get("offset_y"))
        .or_else(|| obj.get("y"))
        .and_then(Value::as_f64)
        .map(|n| n as f32)
        .unwrap_or(4.0);
    let blur_radius = obj
        .get("blurRadius")
        .or_else(|| obj.get("blur_radius"))
        .or_else(|| obj.get("blur"))
        .and_then(Value::as_f64)
        .map(|n| n as f32)
        .unwrap_or(12.0)
        .max(0.0);
    let spread_radius = obj
        .get("spreadRadius")
        .or_else(|| obj.get("spread_radius"))
        .or_else(|| obj.get("spread"))
        .and_then(Value::as_f64)
        .map(|n| n as f32)
        .unwrap_or(0.0);
    let inset = obj.get("inset").and_then(Value::as_bool).unwrap_or(false);
    Ok(BoxShadowSpec {
        color,
        offset_x,
        offset_y,
        blur_radius,
        spread_radius,
        inset,
    })
}

fn parse_box_shadows(val: &Value) -> Result<Vec<BoxShadowSpec>, String> {
    if let Some(arr) = val.as_array() {
        let mut out = Vec::with_capacity(arr.len());
        for entry in arr {
            out.push(parse_one_box_shadow(entry)?);
        }
        return Ok(out);
    }
    Ok(vec![parse_one_box_shadow(val)?])
}

fn parse_transform_origin(val: &Value) -> Result<(f32, f32, bool), String> {
    if let Some(s) = val.as_str() {
        return match s.trim().to_ascii_lowercase().as_str() {
            "center" | "50% 50%" => Ok((0.5, 0.5, false)),
            "top-left" | "top_left" | "left top" | "0 0" => Ok((0.0, 0.0, false)),
            "top-right" | "top_right" | "right top" => Ok((1.0, 0.0, false)),
            "bottom-left" | "bottom_left" | "left bottom" => Ok((0.0, 1.0, false)),
            "bottom-right" | "bottom_right" | "right bottom" => Ok((1.0, 1.0, false)),
            "top" => Ok((0.5, 0.0, false)),
            "bottom" => Ok((0.5, 1.0, false)),
            "left" => Ok((0.0, 0.5, false)),
            "right" => Ok((1.0, 0.5, false)),
            other => Err(format!("invalid transformOrigin preset '{other}'")),
        };
    }
    if let Some(arr) = val.as_array() {
        if arr.len() == 2 {
            let x = arr[0].as_f64().ok_or("origin[0] must be number")? as f32;
            let y = arr[1].as_f64().ok_or("origin[1] must be number")? as f32;
            return Ok((x, y, false));
        }
    }
    if let Some(obj) = val.as_object() {
        let x = obj.get("x").and_then(Value::as_f64).ok_or("origin.x must be number")? as f32;
        let y = obj.get("y").and_then(Value::as_f64).ok_or("origin.y must be number")? as f32;
        let is_px = obj
            .get("unit")
            .and_then(Value::as_str)
            .is_some_and(|u| u.eq_ignore_ascii_case("px"));
        return Ok((x, y, is_px));
    }
    Err("transformOrigin expects preset string, [ox, oy], or {x, y, unit}".into())
}

fn parse_transform_2d(val: &Value) -> Result<Transform2DSpec, String> {
    if val.is_string() {
        return Err("arbitrary CSS transform string is unsupported; pass typed transform2d object".into());
    }
    let obj = val
        .as_object()
        .ok_or_else(|| "transform2d expects a typed object".to_string())?;
    for bad in ["perspective", "rotateX", "rotateY", "translateZ", "scaleZ"] {
        if obj.contains_key(bad) {
            return Err(format!("3D transform field '{bad}' is unsupported in G2-G5 2D compositor"));
        }
    }
    let mut spec = Transform2DSpec::default();
    if let Some(tx) = obj.get("translateX").or_else(|| obj.get("translate_x")).and_then(Value::as_f64) {
        spec.translate_x = tx as f32;
    }
    if let Some(ty) = obj.get("translateY").or_else(|| obj.get("translate_y")).and_then(Value::as_f64) {
        spec.translate_y = ty as f32;
    }
    if let Some(tr) = obj.get("translate") {
        if let Some(arr) = tr.as_array() {
            if arr.len() >= 2 {
                if let (Some(x), Some(y)) = (arr[0].as_f64(), arr[1].as_f64()) {
                    spec.translate_x = x as f32;
                    spec.translate_y = y as f32;
                }
            }
        } else if let Some(to) = tr.as_object() {
            if let Some(x) = to.get("x").and_then(Value::as_f64) {
                spec.translate_x = x as f32;
            }
            if let Some(y) = to.get("y").and_then(Value::as_f64) {
                spec.translate_y = y as f32;
            }
        }
    }
    if let Some(r) = obj
        .get("rotateDeg")
        .or_else(|| obj.get("rotate_deg"))
        .or_else(|| obj.get("rotate"))
        .and_then(Value::as_f64)
    {
        spec.rotate_deg = r as f32;
    }
    if let Some(s) = obj.get("scale") {
        if let Some(u) = s.as_f64() {
            spec.scale_x = u as f32;
            spec.scale_y = u as f32;
        } else if let Some(arr) = s.as_array() {
            if arr.len() >= 2 {
                if let (Some(sx), Some(sy)) = (arr[0].as_f64(), arr[1].as_f64()) {
                    spec.scale_x = sx as f32;
                    spec.scale_y = sy as f32;
                }
            }
        }
    }
    if let Some(sx) = obj.get("scaleX").or_else(|| obj.get("scale_x")).and_then(Value::as_f64) {
        spec.scale_x = sx as f32;
    }
    if let Some(sy) = obj.get("scaleY").or_else(|| obj.get("scale_y")).and_then(Value::as_f64) {
        spec.scale_y = sy as f32;
    }
    if let Some(kx) = obj
        .get("skewXDeg")
        .or_else(|| obj.get("skew_x_deg"))
        .or_else(|| obj.get("skewX"))
        .and_then(Value::as_f64)
    {
        spec.skew_x_deg = kx as f32;
    }
    if let Some(ky) = obj
        .get("skewYDeg")
        .or_else(|| obj.get("skew_y_deg"))
        .or_else(|| obj.get("skewY"))
        .and_then(Value::as_f64)
    {
        spec.skew_y_deg = ky as f32;
    }
    if let Some(orig) = obj.get("origin").or_else(|| obj.get("transformOrigin")) {
        let (ox, oy, is_px) = parse_transform_origin(orig)?;
        spec.origin_x = ox;
        spec.origin_y = oy;
        spec.origin_is_pixels = is_px;
    }
    Ok(spec)
}

pub fn parse_layout_and_visual(
    node_id: u64,
    public_id: Option<&str>,
    attrs: &Map<String, Value>,
    diagnostics: &mut Vec<HostDiagnostic>,
) -> (LayoutProps, VisualProps, Option<OverlaySpec>, StyleRecipe) {
    parse_with_text_context(node_id, public_id, attrs, diagnostics, None)
}

pub(super) fn validates_value(attrs: &Map<String, Value>) -> bool {
    matches!(attrs.get("role").and_then(Value::as_str), Some("slider" | "progressbar"))
}

// Callers without a node retain the v0.1 unknown-property behavior. With a
// Scene, only an independently laid out plain text run can own selection.
pub(super) fn parse_with_text_context(
    node_id: u64,
    public_id: Option<&str>,
    attrs: &Map<String, Value>,
    diagnostics: &mut Vec<HostDiagnostic>,
    plain_text: Option<bool>,
) -> (LayoutProps, VisualProps, Option<OverlaySpec>, StyleRecipe) {
    let mut layout = LayoutProps::default();
    let mut visual = VisualProps::default();
    let mut recipe = StyleRecipe::default();
    let mut overlay: Option<OverlaySpec> = None;
    let role = attrs.get("role").and_then(Value::as_str);
    let invalid = match role {
        Some("slider") => parse_slider_props(attrs).err().map(|message| ("slider", message)),
        Some("heading") if attrs.contains_key("aria-level") && parse_heading_level(attrs).is_none() => {
            Some(("aria-level", "heading aria-level must be an integer from 1 to 6"))
        }
        Some("progressbar") if attrs.contains_key("value") && parse_progress_value(attrs).is_none() => {
            Some(("value", "progressbar value must be a number from 0 to 100"))
        }
        _ => None,
    };
    if let Some((target, explanation)) = invalid {
        diagnostics.push(HostDiagnostic {
            code: DiagnosticCode::InvalidPropertyType,
            severity: DiagnosticSeverity::Warning,
            scene_node_id: Some(node_id),
            public_id: public_id.map(str::to_owned),
            target: target.into(),
            explanation: explanation.into(),
        });
    }

    for (k, v) in attrs {
        match k.as_str() {
            "min" | "max" | "step" if role == Some("slider") => {}
            "aria-level" if role == Some("heading") => {}
            "selectable" if plain_text.is_some() => {
                if !v.is_boolean() || plain_text == Some(false) {
                    let (code, message) = if v.is_boolean() {
                        (DiagnosticCode::UnsupportedProperty, "selectable requires a plain text element")
                    } else {
                        (DiagnosticCode::InvalidPropertyType, "selectable must be a boolean")
                    };
                    diagnostics.push(HostDiagnostic {
                        code,
                        severity: DiagnosticSeverity::Warning,
                        scene_node_id: Some(node_id),
                        public_id: public_id.map(str::to_owned),
                        target: k.clone(),
                        explanation: message.into(),
                    });
                }
            }
            "id" | "testId" | "testid" | "role" | "name" | "label" | "placeholder"
            | "description" | "value" | "checked" | "selected" | "disabled" | "readOnly"
            | "expanded" | "busy" | "required" | "invalid" | "inputType" | "src" | "alt"
            | "inputEpoch" | "itemOffset" | "fit" | "theme" | "surfaceId" | "paintCommands" | "itemCount" | "itemHeight"
            | "overscan" | "scrollToIndex" | "focusable" | "tabIndex" | "tab_index"
            | "autoFocus" | "auto_focus" | "focusScope" | "focus_scope" | "restoreFocus" | "restore_focus"
            | "focusUp" | "focusDown" | "focusLeft" | "focusRight"
            | "sharedId" | "shared_id" | "motionScope" | "motion_scope"
            | "motionGroup" | "motion_group" | "motionId" | "motion_id" => {}
            "hidden" => {
                if let Some(b) = v.as_bool() {
                    layout.hidden = b;
                }
            }
            "display" => {
                if v.as_str() == Some("none") {
                    layout.hidden = true;
                }
            }
            "direction" | "flexDirection" => match v.as_str() {
                Some("row") => layout.direction = Some(DirectionProp::Row),
                Some("column") | Some("col") => layout.direction = Some(DirectionProp::Column),
                _ => diagnostics.push(HostDiagnostic {
                    code: DiagnosticCode::InvalidPropertyType,
                    severity: DiagnosticSeverity::Warning,
                    scene_node_id: Some(node_id),
                    public_id: public_id.map(str::to_string),
                    target: k.clone(),
                    explanation: format!("expected row/column, got {v}"),
                }),
            },
            "width" | "w" => match parse_length(v) {
                Ok(l) => layout.width = Some(l),
                Err(e) => diagnostics.push(HostDiagnostic {
                    code: DiagnosticCode::InvalidLength,
                    severity: DiagnosticSeverity::Warning,
                    scene_node_id: Some(node_id),
                    public_id: public_id.map(str::to_string),
                    target: k.clone(),
                    explanation: e,
                }),
            },
            "height" | "h" => match parse_length(v) {
                Ok(l) => layout.height = Some(l),
                Err(e) => diagnostics.push(HostDiagnostic {
                    code: DiagnosticCode::InvalidLength,
                    severity: DiagnosticSeverity::Warning,
                    scene_node_id: Some(node_id),
                    public_id: public_id.map(str::to_string),
                    target: k.clone(),
                    explanation: e,
                }),
            },
            "position" => match v.as_str() {
                Some("absolute") => layout.position = Some(PositionProp::Absolute),
                Some("relative") => layout.position = Some(PositionProp::Relative),
                _ => {}
            },
            "top" => {
                if let Ok(l) = parse_length(v) { layout.top = Some(l); }
            }
            "right" => {
                if let Ok(l) = parse_length(v) { layout.right = Some(l); }
            }
            "bottom" => {
                if let Ok(l) = parse_length(v) { layout.bottom = Some(l); }
            }
            "left" => {
                if let Ok(l) = parse_length(v) { layout.left = Some(l); }
            }
            "minWidth" => {
                if let Ok(l) = parse_length(v) { layout.min_width = Some(l); }
            }
            "maxWidth" => {
                if let Ok(l) = parse_length(v) { layout.max_width = Some(l); }
            }
            "minHeight" => {
                if let Ok(l) = parse_length(v) { layout.min_height = Some(l); }
            }
            "maxHeight" => {
                if let Ok(l) = parse_length(v) { layout.max_height = Some(l); }
            }
            "flex" => layout.flex = v.as_f64().map(|n| n as f32),
            "flexGrow" => layout.flex_grow = v.as_f64().map(|n| n as f32),
            "flexShrink" => layout.flex_shrink = v.as_f64().map(|n| n as f32),
            "flexWrap" => layout.flex_wrap = v.as_bool(),
            "aspectRatio" => {
                layout.aspect_ratio = v.as_f64().map(|n| n as f32)
                    .filter(|n| n.is_finite() && *n > 0.0);
            }
            "gap" => layout.gap = v.as_f64().map(|n| n as f32),
            "padding" | "p" => match parse_padding(v) {
                Ok(p) => layout.padding = Some(p),
                Err(e) => diagnostics.push(HostDiagnostic {
                    code: DiagnosticCode::InvalidLength,
                    severity: DiagnosticSeverity::Warning,
                    scene_node_id: Some(node_id),
                    public_id: public_id.map(str::to_string),
                    target: k.clone(),
                    explanation: e,
                }),
            },
            "align" => match v.as_str() {
                Some("start") => layout.align = Some(AlignProp::Start),
                Some("center") => layout.align = Some(AlignProp::Center),
                Some("end") => layout.align = Some(AlignProp::End),
                Some("stretch") => layout.align = Some(AlignProp::Stretch),
                _ => {}
            },
            "justify" => match v.as_str() {
                Some("start") => layout.justify = Some(JustifyProp::Start),
                Some("center") => layout.justify = Some(JustifyProp::Center),
                Some("end") => layout.justify = Some(JustifyProp::End),
                Some("between") => layout.justify = Some(JustifyProp::Between),
                Some("around") => layout.justify = Some(JustifyProp::Around),
                _ => {}
            },
            "overflow" => match v.as_str() {
                Some("visible") => layout.overflow = Some(OverflowProp::Visible),
                Some("hidden") => layout.overflow = Some(OverflowProp::Hidden),
                Some("scroll") => layout.overflow = Some(OverflowProp::Scroll),
                _ => {}
            },
            "clip" => layout.clip = v.as_bool(),
            "background" | "bg" => match parse_color(v) {
                Ok(c) => visual.background = Some(c),
                Err(e) => diagnostics.push(HostDiagnostic {
                    code: DiagnosticCode::InvalidColor,
                    severity: DiagnosticSeverity::Warning,
                    scene_node_id: Some(node_id),
                    public_id: public_id.map(str::to_string),
                    target: k.clone(),
                    explanation: e,
                }),
            },
            "color" => match parse_color(v) {
                Ok(c) => visual.color = Some(c),
                Err(e) => diagnostics.push(HostDiagnostic {
                    code: DiagnosticCode::InvalidColor,
                    severity: DiagnosticSeverity::Warning,
                    scene_node_id: Some(node_id),
                    public_id: public_id.map(str::to_string),
                    target: k.clone(),
                    explanation: e,
                }),
            },
            "borderColor" => match parse_color(v) {
                Ok(c) => visual.border_color = Some(c),
                Err(e) => diagnostics.push(HostDiagnostic {
                    code: DiagnosticCode::InvalidColor,
                    severity: DiagnosticSeverity::Warning,
                    scene_node_id: Some(node_id),
                    public_id: public_id.map(str::to_string),
                    target: k.clone(),
                    explanation: e,
                }),
            },
            "gradient" | "linearGradient" => match parse_linear_gradient(v) {
                Ok(g) => visual.gradient = Some(g),
                Err(e) => diagnostics.push(HostDiagnostic {
                    code: DiagnosticCode::UnsupportedProperty,
                    severity: DiagnosticSeverity::Warning,
                    scene_node_id: Some(node_id),
                    public_id: public_id.map(str::to_string),
                    target: k.clone(),
                    explanation: e,
                }),
            },
            "radialGradient" => diagnostics.push(HostDiagnostic {
                code: DiagnosticCode::UnsupportedProperty,
                severity: DiagnosticSeverity::Warning,
                scene_node_id: Some(node_id),
                public_id: public_id.map(str::to_string),
                target: k.clone(),
                explanation: "Scene v0.1 supports only linear gradients".into(),
            }),
            "boxShadow" | "shadow" => match parse_box_shadows(v) {
                Ok(shadows) => visual.box_shadow = Some(shadows),
                Err(e) => diagnostics.push(HostDiagnostic {
                    code: DiagnosticCode::InvalidPropertyType,
                    severity: DiagnosticSeverity::Warning,
                    scene_node_id: Some(node_id),
                    public_id: public_id.map(str::to_string),
                    target: k.clone(),
                    explanation: e,
                }),
            },
            "textRenderingMode" | "textRendering" => match parse_text_rendering_mode(v) {
                Ok(mode) => visual.text_rendering_mode = Some(mode),
                Err(e) => diagnostics.push(HostDiagnostic {
                    code: DiagnosticCode::UnsupportedProperty,
                    severity: DiagnosticSeverity::Warning,
                    scene_node_id: Some(node_id),
                    public_id: public_id.map(str::to_string),
                    target: k.clone(),
                    explanation: e,
                }),
            },
            "borderWidth" => visual.border_width = v.as_f64().map(|n| n as f32),
            "radius" | "borderRadius" => visual.radius = v.as_f64().map(|n| n as f32),
            "cornerRadii" | "corner_radii" => {
                if let Some(values) = v.as_array() {
                    if values.len() == 4 {
                        if let Some(radii) = values
                            .iter()
                            .map(|item| item.as_f64().map(|n| (n as f32).max(0.0)))
                            .collect::<Option<Vec<_>>>()
                            .and_then(|values| <[f32; 4]>::try_from(values).ok())
                        {
                            visual.corner_radii = Some(radii);
                        } else {
                            diagnostics.push(HostDiagnostic {
                                code: DiagnosticCode::InvalidPropertyType,
                                severity: DiagnosticSeverity::Warning,
                                scene_node_id: Some(node_id),
                                public_id: public_id.map(str::to_string),
                                target: k.clone(),
                                explanation: "expected cornerRadii to be an array of four finite numbers".to_string(),
                            });
                        }
                    } else {
                        diagnostics.push(HostDiagnostic {
                            code: DiagnosticCode::InvalidPropertyType,
                            severity: DiagnosticSeverity::Warning,
                            scene_node_id: Some(node_id),
                            public_id: public_id.map(str::to_string),
                            target: k.clone(),
                            explanation: format!("expected cornerRadii to contain 4 values, got {}", values.len()),
                        });
                    }
                } else {
                    diagnostics.push(HostDiagnostic {
                        code: DiagnosticCode::InvalidPropertyType,
                        severity: DiagnosticSeverity::Warning,
                        scene_node_id: Some(node_id),
                        public_id: public_id.map(str::to_string),
                        target: k.clone(),
                        explanation: format!("expected cornerRadii to be an array, got {v}"),
                    });
                }
            }
            "opacity" => visual.opacity = v.as_f64().map(|n| n as f32),
            "groupOpacity" | "group_opacity" => match v.as_f64() {
                Some(n) if n.is_finite() => {
                    visual.group_opacity = Some((n as f32).clamp(0.0, 1.0));
                }
                _ => diagnostics.push(HostDiagnostic {
                    code: DiagnosticCode::InvalidPropertyType,
                    severity: DiagnosticSeverity::Warning,
                    scene_node_id: Some(node_id),
                    public_id: public_id.map(str::to_string),
                    target: k.clone(),
                    explanation: "groupOpacity expects a finite number in 0.0..=1.0".into(),
                }),
            },
            "blendMode" | "blend_mode" => match v.as_str().map(|s| s.trim().to_ascii_lowercase()).as_deref() {
                Some("normal") => visual.blend_mode = Some(BlendModeProp::Normal),
                Some("multiply") => visual.blend_mode = Some(BlendModeProp::Multiply),
                Some("screen") => visual.blend_mode = Some(BlendModeProp::Screen),
                Some(other) => diagnostics.push(HostDiagnostic {
                    code: DiagnosticCode::UnsupportedProperty,
                    severity: DiagnosticSeverity::Warning,
                    scene_node_id: Some(node_id),
                    public_id: public_id.map(str::to_string),
                    target: k.clone(),
                    explanation: format!("blendMode '{other}' is unsupported (supported: normal, multiply, screen)"),
                }),
                None => diagnostics.push(HostDiagnostic {
                    code: DiagnosticCode::InvalidPropertyType,
                    severity: DiagnosticSeverity::Warning,
                    scene_node_id: Some(node_id),
                    public_id: public_id.map(str::to_string),
                    target: k.clone(),
                    explanation: "blendMode expects string".into(),
                }),
            },
            "transform2d" | "transform_2d" | "transform" => match parse_transform_2d(v) {
                Ok(mut t) => {
                    if let Some(prev) = visual.transform_2d {
                        t.origin_x = prev.origin_x;
                        t.origin_y = prev.origin_y;
                        t.origin_is_pixels = prev.origin_is_pixels;
                    }
                    visual.transform_2d = Some(t);
                }
                Err(e) => diagnostics.push(HostDiagnostic {
                    code: DiagnosticCode::UnsupportedProperty,
                    severity: DiagnosticSeverity::Warning,
                    scene_node_id: Some(node_id),
                    public_id: public_id.map(str::to_string),
                    target: k.clone(),
                    explanation: e,
                }),
            },
            "transformOrigin" | "transform_origin" => match parse_transform_origin(v) {
                Ok((ox, oy, is_px)) => {
                    let mut t = visual.transform_2d.unwrap_or_default();
                    t.origin_x = ox;
                    t.origin_y = oy;
                    t.origin_is_pixels = is_px;
                    visual.transform_2d = Some(t);
                }
                Err(e) => diagnostics.push(HostDiagnostic {
                    code: DiagnosticCode::InvalidPropertyType,
                    severity: DiagnosticSeverity::Warning,
                    scene_node_id: Some(node_id),
                    public_id: public_id.map(str::to_string),
                    target: k.clone(),
                    explanation: e,
                }),
            },
            "transform3d" | "transform_3d" => diagnostics.push(HostDiagnostic {
                code: DiagnosticCode::UnsupportedProperty,
                severity: DiagnosticSeverity::Warning,
                scene_node_id: Some(node_id),
                public_id: public_id.map(str::to_string),
                target: k.clone(),
                explanation: "Scene v0.1 supports only 2D transforms".into(),
            }),
            "contentBlur" | "content_blur" | "blurRadius" | "blur" => match v.as_f64() {
                Some(n) if n.is_finite() && n >= 0.0 => visual.content_blur = Some(n as f32),
                _ => diagnostics.push(HostDiagnostic {
                    code: DiagnosticCode::InvalidLength,
                    severity: DiagnosticSeverity::Warning,
                    scene_node_id: Some(node_id),
                    public_id: public_id.map(str::to_string),
                    target: k.clone(),
                    explanation: "contentBlur expects a non-negative finite number".into(),
                }),
            },
            "blurAlgorithm" | "blur_algorithm" => diagnostics.push(HostDiagnostic {
                code: DiagnosticCode::UnsupportedProperty,
                severity: DiagnosticSeverity::Warning,
                scene_node_id: Some(node_id),
                public_id: public_id.map(str::to_string),
                target: k.clone(),
                explanation: "the active renderer selects its blur implementation".into(),
            }),
            "backdropBlur" | "backdrop_blur" => match v.as_f64() {
                Some(n) if n.is_finite() && n >= 0.0 => visual.backdrop_blur = Some(n as f32),
                _ => diagnostics.push(HostDiagnostic {
                    code: DiagnosticCode::InvalidLength,
                    severity: DiagnosticSeverity::Warning,
                    scene_node_id: Some(node_id),
                    public_id: public_id.map(str::to_string),
                    target: k.clone(),
                    explanation: "backdropBlur expects a non-negative finite number".into(),
                }),
            },
            "backdropTint" | "backdrop_tint" => match parse_color(v) {
                Ok(c) => visual.backdrop_tint = Some(c),
                Err(e) => diagnostics.push(HostDiagnostic {
                    code: DiagnosticCode::InvalidColor,
                    severity: DiagnosticSeverity::Warning,
                    scene_node_id: Some(node_id),
                    public_id: public_id.map(str::to_string),
                    target: k.clone(),
                    explanation: e,
                }),
            },
            "fontSize" => visual.font_size = v.as_f64().map(|n| n as f32),
            "fontWeight" => match v.as_str() {
                Some("normal") => visual.font_weight = Some(FontWeightProp::Normal),
                Some("medium") => visual.font_weight = Some(FontWeightProp::Medium),
                Some("semibold") => visual.font_weight = Some(FontWeightProp::Semibold),
                Some("bold") => visual.font_weight = Some(FontWeightProp::Bold),
                _ => {}
            },
            "variant" => recipe.variant = v.as_str().map(str::to_string),
            "size" => recipe.size = v.as_str().map(str::to_string),
            "stateRecipes" | "styleRecipe" => {
                if let Some(obj) = v.as_object() {
                    for (state_key, state_val) in obj {
                        if let Some(so) = state_val.as_object() {
                            let mut sv = VisualProps::default();
                            if let Some(bg) = so.get("background").or_else(|| so.get("bg")) {
                                if let Ok(c) = parse_color(bg) { sv.background = Some(c); }
                            }
                            if let Some(col) = so.get("color") {
                                if let Ok(c) = parse_color(col) { sv.color = Some(c); }
                            }
                            if let Some(bc) = so.get("borderColor") {
                                if let Ok(c) = parse_color(bc) { sv.border_color = Some(c); }
                            }
                            if let Some(op) = so.get("opacity").and_then(Value::as_f64) {
                                sv.opacity = Some(op as f32);
                            }
                            recipe.state_styles.insert(state_key.clone(), sv);
                        }
                    }
                }
            }
            "overlay_scope" | "overlayScope" | "modal" | "open" | "anchor_ref" | "anchorRef"
            | "dismissOnEscape" | "dismiss_on_escape" | "dismissOnOutside" | "dismiss_on_outside" => {
                let spec = overlay.get_or_insert_with(|| OverlaySpec {
                    open: true,
                    dismiss_on_outside: true,
                    dismiss_on_escape: true,
                    ..Default::default()
                });
                match k.as_str() {
                    "overlay_scope" | "overlayScope" => {
                        spec.scope = match v.as_str().unwrap_or("popover") {
                            "tooltip" => OverlayIntent::Tooltip,
                            "menu" => OverlayIntent::Menu,
                            "popover" => OverlayIntent::Popover,
                            "modal" => OverlayIntent::Modal,
                            "sheet" => OverlayIntent::Sheet,
                            "drawer" => OverlayIntent::Drawer,
                            "toast" => OverlayIntent::Toast,
                            _ => OverlayIntent::Normal,
                        };
                    }
                    "modal" => {
                        if let Some(b) = v.as_bool() { spec.modal = b; }
                    }
                    "open" => {
                        if let Some(b) = v.as_bool() { spec.open = b; }
                    }
                    "dismissOnEscape" | "dismiss_on_escape" => {
                        if let Some(b) = v.as_bool() { spec.dismiss_on_escape = b; }
                    }
                    "dismissOnOutside" | "dismiss_on_outside" => {
                        if let Some(b) = v.as_bool() { spec.dismiss_on_outside = b; }
                    }
                    "anchor_ref" | "anchorRef" => {
                        spec.anchor_ref = v.as_str().map(str::to_string);
                        spec.anchor_node_id = v.as_u64();
                    }
                    _ => {}
                }
            }
            other => {
                if let Some(min) = table_minimum(role.unwrap_or_default(), other) {
                    if parse_table_attribute(attrs, other).is_none() {
                        diagnostics.push(HostDiagnostic {
                            code: DiagnosticCode::InvalidPropertyType,
                            severity: DiagnosticSeverity::Warning,
                            scene_node_id: Some(node_id),
                            public_id: public_id.map(str::to_owned),
                            target: other.to_owned(),
                            explanation: format!(
                                "{other} must be an integer from {min} to {}",
                                i32::MAX
                            ),
                        });
                    }
                } else if !other.to_ascii_lowercase().starts_with("on")
                    && !other.starts_with("data-")
                {
                    diagnostics.push(HostDiagnostic {
                        code: DiagnosticCode::UnsupportedProperty,
                        severity: DiagnosticSeverity::Info,
                        scene_node_id: Some(node_id),
                        public_id: public_id.map(str::to_string),
                        target: other.to_string(),
                        explanation: format!("property '{other}' is not part of Host Contract v0.1"),
                    });
                }
            }
        }
    }
    (layout, visual, overlay, recipe)
}

#[cfg(test)]
mod color_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn invalid_colors_report_the_field_without_interrupting_the_scene() {
        for value in [
            "#蓝", "#0蓝", "#🟦", "#+12345", "#xyz", "rgb(1,2,3,4)",
            "rgb(NaN, 0, 1)", "rgba(0,0,0,inf)", "rgba(1e999,0,0,1)", "rgba(1,2,3)",
        ] {
            let attrs = json!({"background": value, "color": "#0af", "width": 32});
            let mut diagnostics = Vec::new();
            let (layout, visual, _, _) = parse_layout_and_visual(
                7, Some("tile"), attrs.as_object().unwrap(), &mut diagnostics,
            );
            assert_eq!(diagnostics.len(), 1, "{value}");
            assert_eq!(diagnostics[0].code, DiagnosticCode::InvalidColor);
            assert_eq!(diagnostics[0].target, "background");
            assert_eq!(layout.width, Some(LengthValue::Px(32.)));
            assert_eq!(visual.background, None);
            assert_eq!(visual.color, Some(RgbaColor::from_hex_u32(0x00aaff, 1.)));
        }
    }

    #[test]
    fn colors_preserve_shorthand_alpha_and_clamp_finite_channels() {
        for (short, full) in [
            ("#eA3", "#eeaa33"), ("#a0f8", "#aa00ff88"),
            ("rgb(255, -8, 300)", "#ff00ff"), ("rgba(1,2,3,2)", "#010203ff"),
        ] {
            assert_eq!(parse_color(&json!(short)).unwrap(), parse_color(&json!(full)).unwrap());
        }
    }
}

#[cfg(test)]
mod overlay_tests {
    use super::*;

    #[test]
    fn slider_bounds_and_value_survive_both_json_hops() {
        // JSON.stringify uses these spellings at the exponent boundary.
        let mut wire = r#"{"min":-1e+21,"max":1.0000000000000003e+21,"step":200000,"value":999999999999999900000}"#.to_owned();
        for _ in 0..2 {
            let attrs: Map<String, Value> = serde_json::from_str(&wire).unwrap();
            let slider = parse_slider_props(&attrs).unwrap();
            assert_eq!(slider.min, -1e21);
            assert_eq!(slider.max, 1e21 + 262144.);
            assert_eq!(slider.value, 1e21 - 131072.);
            assert_eq!(slider.step, 200000.);
            wire = serde_json::to_string(&attrs).unwrap();
        }
    }

    #[test]
    fn slider_requires_a_well_defined_numeric_range() {
        let valid = serde_json::json!({
            "role": "slider", "min": -1.25, "max": 0.75, "step": 0.05, "value": -0.15
        });
        let attrs = valid.as_object().unwrap();
        let props = parse_slider_props(attrs).unwrap();
        assert_eq!(props.step, 0.05);
        let mut diagnostics = Vec::new();
        let _ = parse_layout_and_visual(7, Some("rate"), attrs, &mut diagnostics);
        assert!(diagnostics.is_empty());
        for (key, value) in [
            ("step", Value::from(0)),
            ("step", Value::from(-1)),
            ("step", Value::from(1e-25)),
            ("min", Value::from("0")),
            ("max", Value::from(-1.25)),
            ("value", Value::Null),
            ("value", Value::from(1)),
        ] {
            let mut bad = attrs.clone();
            bad.insert(key.into(), value);
            assert!(parse_slider_props(&bad).is_err());
            diagnostics.clear();
            let _ = parse_layout_and_visual(7, Some("rate"), &bad, &mut diagnostics);
            assert_eq!(diagnostics.len(), 1);
            assert_eq!(diagnostics[0].code, DiagnosticCode::InvalidPropertyType);
            assert_eq!(diagnostics[0].target, "slider");
        }
    }

    #[test]
    fn autofocus_is_opt_in_and_requires_a_boolean() {
        let mut attrs = Map::new();
        assert!(!parse_focus_props(&attrs).auto_focus);
        for key in ["autoFocus", "auto_focus"] {
            attrs.insert(key.into(), Value::Bool(true));
            assert!(parse_focus_props(&attrs).auto_focus);
            let mut diagnostics = Vec::new();
            let _ = parse_layout_and_visual(1, None, &attrs, &mut diagnostics);
            assert!(diagnostics.is_empty());
            attrs.insert(key.into(), Value::String("true".into()));
            assert!(!parse_focus_props(&attrs).auto_focus);
            attrs.clear();
        }
    }

    #[test]
    fn dismiss_policies_are_independent_and_default_to_allowed() {
        for (escape, outside) in [
            ("dismissOnEscape", "dismissOnOutside"),
            ("dismiss_on_escape", "dismiss_on_outside"),
        ] {
            let mut attrs = Map::new();
            attrs.insert("overlayScope".into(), "modal".into());
            let parse = |attrs: &Map<String, Value>| {
                let mut diagnostics = Vec::new();
                let spec = parse_layout_and_visual(1, None, attrs, &mut diagnostics).2.unwrap();
                assert!(diagnostics.is_empty());
                assert_eq!(spec.scope, OverlayIntent::Modal);
                (spec.dismiss_on_escape, spec.dismiss_on_outside)
            };
            assert_eq!(parse(&attrs), (true, true));
            attrs.insert(outside.into(), false.into());
            assert_eq!(parse(&attrs), (true, false));
            attrs.insert(escape.into(), false.into());
            assert_eq!(parse(&attrs), (false, false));
            attrs.insert(outside.into(), true.into());
            assert_eq!(parse(&attrs), (false, true));
        }
    }
}
