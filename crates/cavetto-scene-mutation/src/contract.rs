//! P0 GPUI Framework Host Contract: node categories, typed layout/visual/recipe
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
    pub exit_duration_ms: u32,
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
    if let Some(inner) = s.strip_prefix("rgb(").and_then(|x| x.strip_suffix(')')) {
        let parts: Vec<&str> = inner.split(',').collect();
        if parts.len() == 3 {
            let p = |t: &str| t.trim().parse::<f32>().map_err(|_| format!("invalid rgb: {s}"));
            return Ok(RgbaColor {
                r: (p(parts[0])? / 255.0).clamp(0.0, 1.0),
                g: (p(parts[1])? / 255.0).clamp(0.0, 1.0),
                b: (p(parts[2])? / 255.0).clamp(0.0, 1.0),
                a: 1.0,
            });
        }
    }
    if let Some(inner) = s.strip_prefix("rgba(").and_then(|x| x.strip_suffix(')')) {
        let parts: Vec<&str> = inner.split(',').collect();
        if parts.len() == 4 {
            let p = |t: &str| t.trim().parse::<f32>().map_err(|_| format!("invalid rgba: {s}"));
            return Ok(RgbaColor {
                r: (p(parts[0])? / 255.0).clamp(0.0, 1.0),
                g: (p(parts[1])? / 255.0).clamp(0.0, 1.0),
                b: (p(parts[2])? / 255.0).clamp(0.0, 1.0),
                a: p(parts[3])?.clamp(0.0, 1.0),
            });
        }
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct LayoutProps {
    pub direction: Option<DirectionProp>,
    pub hidden: bool,
    pub width: Option<LengthValue>,
    pub height: Option<LengthValue>,
    pub min_width: Option<LengthValue>,
    pub max_width: Option<LengthValue>,
    pub min_height: Option<LengthValue>,
    pub max_height: Option<LengthValue>,
    pub flex: Option<f32>,
    pub flex_grow: Option<f32>,
    pub flex_shrink: Option<f32>,
    pub gap: Option<f32>,
    pub padding: Option<[f32; 4]>,
    pub align: Option<AlignProp>,
    pub justify: Option<JustifyProp>,
    pub overflow: Option<OverflowProp>,
    pub clip: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct VisualProps {
    pub background: Option<RgbaColor>,
    pub color: Option<RgbaColor>,
    pub border_color: Option<RgbaColor>,
    pub border_width: Option<f32>,
    pub radius: Option<f32>,
    pub opacity: Option<f32>,
    pub font_size: Option<f32>,
    pub font_weight: Option<FontWeightProp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct StyleRecipe {
    pub variant: Option<String>,
    pub size: Option<String>,
    pub state_styles: BTreeMap<String, VisualProps>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum AnimationAction {
    Start,
    Pause,
    Resume,
    Cancel,
    Finish,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnimationCommand {
    pub track_id: String,
    pub action: AnimationAction,
    pub property: String,
    pub from: f32,
    pub to: f32,
    pub duration_ms: u32,
    pub easing: Option<String>,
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
    pub target_node_id: u64,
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

pub fn extract_public_id(attrs: &Map<String, Value>) -> Option<String> {
    for key in ["id", "testId", "testid"] {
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

pub fn parse_layout_and_visual(
    node_id: u64,
    public_id: Option<&str>,
    attrs: &Map<String, Value>,
    diagnostics: &mut Vec<HostDiagnostic>,
) -> (LayoutProps, VisualProps, Option<OverlaySpec>, StyleRecipe) {
    let mut layout = LayoutProps::default();
    let mut visual = VisualProps::default();
    let mut recipe = StyleRecipe::default();
    let mut overlay: Option<OverlaySpec> = None;

    for (k, v) in attrs {
        match k.as_str() {
            "id" | "testId" | "testid" | "role" | "name" | "label" | "placeholder"
            | "description" | "value" | "checked" | "selected" | "disabled" | "readOnly"
            | "expanded" | "busy" | "required" | "invalid" | "inputType" | "src" | "alt"
            | "fit" | "theme" | "surfaceId" | "paintCommands" | "itemCount" | "itemHeight"
            | "overscan" | "scrollToIndex" => {}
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
            "borderWidth" => visual.border_width = v.as_f64().map(|n| n as f32),
            "radius" | "borderRadius" => visual.radius = v.as_f64().map(|n| n as f32),
            "opacity" => visual.opacity = v.as_f64().map(|n| n as f32),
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
            "overlay_scope" | "overlayScope" | "modal" | "open" | "anchor_ref" | "anchorRef" => {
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
                    "anchor_ref" | "anchorRef" => {
                        spec.anchor_ref = v.as_str().map(str::to_string);
                        spec.anchor_node_id = v.as_u64();
                    }
                    _ => {}
                }
            }
            other => {
                if !other.to_ascii_lowercase().starts_with("on") && !other.starts_with("data-") {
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
