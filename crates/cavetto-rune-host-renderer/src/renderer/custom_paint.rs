//! Spec: docs/specs/rune-backend.md. Scene owns the drawing protocol. Both
//! desktop and Web turn the same commands into Rune vectors and shaped text.
use super::{srgb, Type};
use cavetto_motion::PathSegment;
use cavetto_scene_mutation::contract::{
    PaintCommand, PathFillRule, PathOp, StrokeLineCap, StrokeLineJoin, VisualProps,
};
use cavetto_scene_mutation::SceneNode;
use rune::{
    canvas, col, text, El, FillRule, LineCap, LineJoin, Path, Shape, StrokeStyle, TextStyle,
};
use serde_json::Value;

pub(super) fn element(node: &SceneNode, visual: &VisualProps, font: Type) -> El {
    let Some(commands) = node.attrs.get("paintCommands") else {
        return col();
    };
    let surface = col().clip_rounded(0.);
    if commands.as_array().is_some_and(Vec::is_empty) {
        return surface;
    }
    match commands.as_array().and_then(|items| draw(items, visual)) {
        Some(ink) => surface.child(ink.inert()),
        None => surface.child(font.text("Invalid or oversized paintCommands").inert()),
    }
}

// Limit work per canvas before cloning or tessellating untrusted app input.
// A motion path can replace multiple paths, so count each actual invocation.
const MAX_COMMANDS: usize = 1024;
const MAX_OPS: usize = 4096;
const MAX_TEXT_BYTES: usize = 65536;
const MAX_COORD: f32 = 65536.;

fn bounded(p: &Value) -> bool {
    p.as_object().is_some_and(|fields| {
        fields.values().all(|v| {
            v.as_f64()
                .is_none_or(|number| number.abs() <= f64::from(MAX_COORD))
        })
    })
}

fn draw(items: &[Value], visual: &VisualProps) -> Option<El> {
    let mut remaining_ops = MAX_OPS;
    let mut remaining_text = MAX_TEXT_BYTES;
    if items.len() > MAX_COMMANDS {
        return None;
    }
    let mut layer = col().absolute(0., 0.).w_full().h_full();
    let mut shape = Shape::new();
    for raw in items {
        let count = raw.get("ops").and_then(Value::as_array).map_or(0, Vec::len);
        // A motion sample only replaces a path of the same length.
        remaining_ops = remaining_ops.checked_sub(count)?;
        remaining_text = remaining_text
            .checked_sub(raw.get("text").and_then(Value::as_str).map_or(0, str::len))?;
        if !bounded(raw)
            || !bounded(raw.get("color")?)
            || raw
                .get("dash")
                .and_then(Value::as_array)
                .is_some_and(|d| d.len() > 64)
        {
            return None;
        }
        match serde_json::from_value::<PaintCommand>(raw.clone()).ok()? {
            PaintCommand::Rect {
                x,
                y,
                w,
                h,
                radius,
                color,
            } => {
                if w > 0. && h > 0. {
                    shape =
                        shape.rounded_rect([x, y, w, h], radius.unwrap_or(0.).max(0.), srgb(color));
                }
            }
            PaintCommand::Line {
                x1,
                y1,
                x2,
                y2,
                width,
                color,
            } => {
                shape = shape.line(
                    [x1, y1],
                    [x2, y2],
                    width.max(0.5),
                    LineCap::Butt,
                    srgb(color),
                );
            }
            PaintCommand::Text {
                x,
                y,
                text: content,
                size,
                color,
            } => {
                if !content.is_empty() {
                    // Text is shaped by Rune. Flush earlier vectors so later
                    // commands can overpaint glyphs in declaration order.
                    layer = flush(layer, shape).child(
                        text(content.replace(['\r', '\n'], " "))
                            .absolute(x, y)
                            .font(TextStyle::new(size.clamp(8., 512.), 400.))
                            .color(srgb(color))
                            .inert(),
                    );
                    shape = Shape::new();
                }
            }
            PaintCommand::Path {
                ops,
                fill,
                stroke_width,
                color,
                line_cap,
                line_join,
                miter_limit,
                mut dash,
                fill_rule,
            } => {
                // The sampled channel belongs to the canvas, which can
                // also contain unrelated paths. Match every command kind.
                let p = match visual.motion_path.as_deref().filter(|segments| {
                    ops.len() == segments.len()
                        && ops.iter().zip(*segments).all(|(op, segment)| {
                            std::mem::discriminant(op)
                                == std::mem::discriminant(&motion_op(segment))
                        })
                }) {
                    Some(segments) => path_from(segments.iter().map(motion_op))?,
                    None => path_from(ops.into_iter())?,
                };
                if fill && !p.is_empty() {
                    let rule = match fill_rule.unwrap_or(PathFillRule::NonZero) {
                        PathFillRule::NonZero => FillRule::NonZero,
                        PathFillRule::EvenOdd => FillRule::EvenOdd,
                    };
                    shape = shape.fill_path_with(&p, rule, srgb(color));
                }
                if !fill || stroke_width.is_some_and(|w| w > 0.) {
                    let cap = match line_cap.unwrap_or(StrokeLineCap::Butt) {
                        StrokeLineCap::Butt => LineCap::Butt,
                        StrokeLineCap::Round => LineCap::Round,
                        StrokeLineCap::Square => LineCap::Square,
                    };
                    let join = match line_join.unwrap_or(StrokeLineJoin::Miter) {
                        StrokeLineJoin::Miter => LineJoin::Miter,
                        StrokeLineJoin::Round => LineJoin::Round,
                        StrokeLineJoin::Bevel => LineJoin::Bevel,
                    };
                    for d in &mut dash {
                        if d.abs() > MAX_COORD || !d.is_finite() {
                            return None;
                        }
                        *d = d.abs().max(0.01);
                    }
                    let style = StrokeStyle::new()
                        .with_cap(cap)
                        .with_join(join)
                        .with_miter_limit(miter_limit.unwrap_or(4.).max(1.))
                        .with_dash_array(&dash);
                    if !dash.is_empty() && !style.is_dashed() {
                        return None;
                    }
                    // Invalid dash data must reject the whole canvas even
                    // when this command does not contribute any geometry.
                    if p.is_empty() {
                        continue;
                    }
                    shape = shape.stroke_path_styled(
                        &p,
                        stroke_width.unwrap_or(2.).max(0.5),
                        &style,
                        srgb(color),
                    );
                }
            }
        }
    }
    Some(flush(layer, shape))
}

fn flush(layer: El, shape: Shape) -> El {
    if shape.is_empty() {
        layer
    } else {
        layer.child(canvas(shape).absolute(0., 0.).w_full().h_full().inert())
    }
}

fn motion_op(segment: &PathSegment) -> PathOp {
    match *segment {
        PathSegment::MoveTo { x, y } => PathOp::MoveTo { x, y },
        PathSegment::LineTo { x, y } => PathOp::LineTo { x, y },
        PathSegment::CurveTo { x, y, cx, cy } => PathOp::CurveTo { x, y, cx, cy },
        PathSegment::Close => PathOp::Close,
    }
}

fn path_from(ops: impl Iterator<Item = PathOp>) -> Option<Path> {
    let at = |x: f32, y: f32| (x.abs() <= MAX_COORD && y.abs() <= MAX_COORD).then_some([x, y]);
    let mut path = Path::new();
    let mut start = None;
    for op in ops {
        // Rune stores a point allocation for each closed subpath. Delay a
        // move until it has an edge, but keep its position across a close
        // so a following line or curve starts at the same point.
        if !matches!(op, PathOp::MoveTo { .. } | PathOp::Close) {
            if let Some(point) = start.take() {
                path = path.move_to(point);
            }
        }
        path = match op {
            PathOp::MoveTo { x, y } => {
                start = Some(at(x, y)?);
                continue;
            }
            PathOp::LineTo { x, y } => path.line_to(at(x, y)?),
            PathOp::CurveTo { x, y, cx, cy } => path.quad_to(at(cx, cy)?, at(x, y)?),
            PathOp::CubicTo {
                x,
                y,
                cp1x,
                cp1y,
                cp2x,
                cp2y,
            } => path.cubic_to(at(cp1x, cp1y)?, at(cp2x, cp2y)?, at(x, y)?),
            PathOp::Close if start.is_some() => continue,
            PathOp::Close => path.close(),
        }
    }
    Some(path)
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
