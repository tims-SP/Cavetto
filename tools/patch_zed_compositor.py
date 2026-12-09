#!/usr/bin/env python3
"""Reproducible Zed v1.30.2 patch for Cavetto GPUI G2-G5 compositor, 2D transforms & blur.

Licensed under Apache-2.0 (matching zed-industries/zed v1.30.2, commit 610ea4b8de1c6e887f03563f067278002f41256e).
Modifies:
  - crates/gpui/src/scene.rs: CompositorLayer, CompositorBlendMode, CompositorBlurAlgorithm,
    TransformationMatrix::{from_affine, skew, inverse, inverse_apply, transform_bounds_pixels},
    PrimitiveBatch::CompositorLayers, recursive Scene::finish()/clear()/has_backdrop_blur()
  - crates/gpui/src/window.rs: Hitbox.transform, RenderedFrame::hit_test inverse mapping,
    Window::{with_element_transform, element_transform, paint_compositor_layer}, CompositorLayerSpec
  - crates/gpui_wgpu/src/shaders.wgsl: GlobalParams.viewport_origin, frag_position(),
    WebGL2-safe CompositorPassParams + vs_compositor/fs_compositor (composite, separable blur,
    dual-kawase down/up, backdrop composite, blit)
  - crates/gpui_wgpu/src/wgpu_renderer.rs: TexturePool (64 MiB LRU bucketed pooling),
    WgpuCompositorStats, premultiplied offscreen layer pass, separable/kawase blur passes,
    backdrop capture without swapchain COPY_SRC
  - crates/gpui_apple/src/metal_renderer.rs & crates/gpui_windows/src/directx_renderer.rs:
    non-panicking PrimitiveBatch::CompositorLayers handling so all six platform crates compile
"""
from __future__ import annotations

from pathlib import Path
import sys

MARKER = "cavetto_compositor_v1"


def replace_once(src: str, old: str, new: str, label: str) -> str:
    if new in src:
        return src
    if old not in src:
        raise ValueError(f"Anchor not found for {label}")
    return src.replace(old, new, 1)


def patch_gpui_scene(path: Path) -> bool:
    src = path.read_text(encoding="utf-8")
    if MARKER in src:
        return False

    src = replace_once(
        src,
        "    pub surfaces: Vec<PaintSurface>,\n    animations: Vec<SpriteAnimation>,",
        "    pub surfaces: Vec<PaintSurface>,\n    pub compositor_layers: Vec<CompositorLayer>,\n    animations: Vec<SpriteAnimation>,",
        "scene.rs Scene fields",
    )

    src = replace_once(
        src,
        "        self.surfaces.clear();\n        self.animations.clear();",
        "        self.surfaces.clear();\n        self.compositor_layers.clear();\n        self.animations.clear();\n    }\n\n    /// Returns true if any compositor layer in this scene (or nested layers) requests backdrop blur.\n    pub fn has_backdrop_blur(&self) -> bool {\n        self.compositor_layers.iter().any(|layer| {\n            layer.backdrop_blur_radius.0 > 0.0 || layer.content.has_backdrop_blur()\n        })\n    }\n\n    /// Returns the union bounds of all primitives and nested compositor layers in this scene.\n    pub fn content_bounds(&self) -> Option<Bounds<ScaledPixels>> {\n        let mut out: Option<Bounds<ScaledPixels>> = None;\n        let mut join = |b: Bounds<ScaledPixels>| {\n            if !b.is_empty() {\n                out = Some(match out {\n                    Some(prev) => prev.join(&b),\n                    None => b,\n                });\n            }\n        };\n        for p in &self.shadows { join(p.bounds); }\n        for p in &self.quads { join(p.bounds); }\n        for p in &self.paths { join(p.bounds); }\n        for p in &self.underlines { join(p.bounds); }\n        for p in &self.monochrome_sprites { join(p.bounds); }\n        for p in &self.subpixel_sprites { join(p.bounds); }\n        for p in &self.polychrome_sprites { join(p.bounds); }\n        for p in &self.surfaces { join(p.bounds); }\n        for p in &self.compositor_layers { join(p.transformed_bounds); }\n        out",
        "scene.rs Scene::clear + helpers",
    )

    src = replace_once(
        src,
        "max_shared_kind: PrimitiveKind::Surface,",
        "max_shared_kind: PrimitiveKind::CompositorLayer,",
        "scene.rs push_layer max_shared_kind",
    )

    src = replace_once(
        src,
        """            Primitive::Surface(mut surface) => {
                surface.order = order;
                self.surfaces.push(surface);
            }
        }""",
        """            Primitive::Surface(mut surface) => {
                surface.order = order;
                self.surfaces.push(surface);
            }
            Primitive::CompositorLayer(mut layer) => {
                layer.order = order;
                self.compositor_layers.push(layer);
            }
        }""",
        "scene.rs push_primitive CompositorLayer",
    )

    src = replace_once(
        src,
        "        self.surfaces.sort_by_key(|surface| surface.order);",
        "        self.surfaces.sort_by_key(|surface| surface.order);\n        for layer in &mut self.compositor_layers {\n            if let Some(content) = std::sync::Arc::get_mut(&mut layer.content) {\n                content.finish();\n            }\n        }\n        self.compositor_layers.sort_by_key(|layer| layer.order);",
        "scene.rs Scene::finish CompositorLayer",
    )

    src = replace_once(
        src,
        """            surfaces_start: 0,
            surfaces_iter: self.surfaces.iter().peekable(),
        }""",
        """            surfaces_start: 0,
            surfaces_iter: self.surfaces.iter().peekable(),
            compositor_layers_start: 0,
            compositor_layers_iter: self.compositor_layers.iter().peekable(),
        }""",
        "scene.rs Scene::batches",
    )

    src = replace_once(
        src,
        "    Surface,\n}",
        "    Surface,\n    CompositorLayer,\n}",
        "scene.rs PrimitiveKind",
    )

    src = replace_once(
        src,
        "    Surface(PaintSurface),\n}",
        "    Surface(PaintSurface),\n    CompositorLayer(CompositorLayer),\n}",
        "scene.rs Primitive enum",
    )

    src = replace_once(
        src,
        "            Primitive::Surface(_) => PrimitiveKind::Surface,",
        "            Primitive::Surface(_) => PrimitiveKind::Surface,\n            Primitive::CompositorLayer(_) => PrimitiveKind::CompositorLayer,",
        "scene.rs Primitive::kind",
    )

    src = replace_once(
        src,
        "            Primitive::Surface(surface) => &surface.bounds,",
        "            Primitive::Surface(surface) => &surface.bounds,\n            Primitive::CompositorLayer(layer) => &layer.transformed_bounds,",
        "scene.rs Primitive::bounds",
    )

    src = replace_once(
        src,
        "            Primitive::Surface(surface) => &surface.content_mask,",
        "            Primitive::Surface(surface) => &surface.content_mask,\n            Primitive::CompositorLayer(layer) => &layer.content_mask,",
        "scene.rs Primitive::content_mask",
    )

    src = replace_once(
        src,
        """    surfaces_start: usize,
    surfaces_iter: Peekable<slice::Iter<'a, PaintSurface>>,
}""",
        """    surfaces_start: usize,
    surfaces_iter: Peekable<slice::Iter<'a, PaintSurface>>,
    compositor_layers_start: usize,
    compositor_layers_iter: Peekable<slice::Iter<'a, CompositorLayer>>,
}""",
        "scene.rs BatchIterator struct",
    )

    src = replace_once(
        src,
        """            (
                self.surfaces_iter.peek().map(|s| s.order),
                PrimitiveKind::Surface,
            ),
        ];""",
        """            (
                self.surfaces_iter.peek().map(|s| s.order),
                PrimitiveKind::Surface,
            ),
            (
                self.compositor_layers_iter.peek().map(|l| l.order),
                PrimitiveKind::CompositorLayer,
            ),
        ];""",
        "scene.rs BatchIterator peek",
    )

    src = replace_once(
        src,
        """                self.surfaces_start = surfaces_end;
                Some(PrimitiveBatch::Surfaces(surfaces_start..surfaces_end))
            }
        }
    }
}""",
        """                self.surfaces_start = surfaces_end;
                Some(PrimitiveBatch::Surfaces(surfaces_start..surfaces_end))
            }
            PrimitiveKind::CompositorLayer => {
                let layers_start = self.compositor_layers_start;
                let mut layers_end = layers_start + 1;
                self.compositor_layers_iter.next();
                while self
                    .compositor_layers_iter
                    .next_if(|layer| (layer.order, batch_kind) < max_order_and_kind)
                    .is_some()
                {
                    layers_end += 1;
                }
                self.compositor_layers_start = layers_end;
                Some(PrimitiveBatch::CompositorLayers(layers_start..layers_end))
            }
        }
    }
}""",
        "scene.rs BatchIterator match",
    )

    src = replace_once(
        src,
        "    Surfaces(Range<usize>),\n}",
        "    Surfaces(Range<usize>),\n    CompositorLayers(Range<usize>),\n}",
        "scene.rs PrimitiveBatch enum",
    )

    src = replace_once(
        src,
        '            Self::Surfaces(range) => format!("surfaces ({})", range.len()),',
        '            Self::Surfaces(range) => format!("surfaces ({})", range.len()),\n            Self::CompositorLayers(range) => format!("compositor_layers ({})", range.len()),',
        "scene.rs PrimitiveBatch::label",
    )

    src = replace_once(
        src,
        """    /// Apply transformation to a point, mainly useful for debugging
    pub fn apply(&self, point: Point<Pixels>) -> Point<Pixels> {
        let input = [point.x.0, point.y.0];
        let mut output = self.translation;
        for (i, output_cell) in output.iter_mut().enumerate() {
            for (k, input_cell) in input.iter().enumerate() {
                *output_cell += self.rotation_scale[i][k] * *input_cell;
            }
        }
        Point::new(output[0].into(), output[1].into())
    }
}""",
        f"""    /// Construct a 2D affine matrix from explicit linear rows and translation. ({MARKER})
    pub fn from_affine(m00: f32, m01: f32, m10: f32, m11: f32, tx: f32, ty: f32) -> Self {{
        Self {{
            rotation_scale: [[m00, m01], [m10, m11]],
            translation: [tx, ty],
        }}
    }}

    /// Skew in radians along X and Y around the origin.
    pub fn skew(self, skew_x: Radians, skew_y: Radians) -> Self {{
        self.compose(Self {{
            rotation_scale: [[1.0, skew_x.0.tan()], [skew_y.0.tan(), 1.0]],
            translation: [0.0, 0.0],
        }})
    }}

    /// Returns the inverse 2D affine transform if invertible (|det| >= 1e-6).
    pub fn inverse(&self) -> Option<Self> {{
        if *self == Self::unit() {{
            return Some(*self);
        }}
        let [[a, b], [c, d]] = self.rotation_scale;
        let det = a * d - b * c;
        if det.abs() < 1e-6 || !det.is_finite() {{
            return None;
        }}
        let inv_det = 1.0 / det;
        let m00 = d * inv_det;
        let m01 = -b * inv_det;
        let m10 = -c * inv_det;
        let m11 = a * inv_det;
        let [tx, ty] = self.translation;
        Some(Self {{
            rotation_scale: [[m00, m01], [m10, m11]],
            translation: [-(m00 * tx + m01 * ty), -(m10 * tx + m11 * ty)],
        }})
    }}

    /// Maps a point through the inverse transformation, returning None if singular.
    pub fn inverse_apply(&self, point: Point<Pixels>) -> Option<Point<Pixels>> {{
        if *self == Self::unit() {{
            return Some(point);
        }}
        self.inverse().map(|inv| inv.apply(point))
    }}

    /// Public wrapper transforming scaled pixel bounds into their enclosing AABB.
    pub fn transform_bounds_pub(&self, bounds: Bounds<ScaledPixels>) -> Bounds<ScaledPixels> {{
        self.transform_bounds(bounds)
    }}

    /// Transforms logical pixel bounds into their enclosing AABB.
    pub fn transform_bounds_pixels(&self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {{
        if *self == Self::unit() {{
            return bounds;
        }}
        let corners = [
            bounds.origin,
            bounds.top_right(),
            bounds.bottom_left(),
            bounds.bottom_right(),
        ]
        .map(|corner| self.apply(corner));
        let [first, rest @ ..] = corners;
        let top_left = rest.iter().fold(first, |min, c| min.min(c));
        let bottom_right = rest.iter().fold(first, |max, c| max.max(c));
        Bounds::from_corners(top_left, bottom_right)
    }}

    /// Apply transformation to a point, mainly useful for debugging
    pub fn apply(&self, point: Point<Pixels>) -> Point<Pixels> {{
        let input = [point.x.0, point.y.0];
        let mut output = self.translation;
        for (i, output_cell) in output.iter_mut().enumerate() {{
            for (k, input_cell) in input.iter().enumerate() {{
                *output_cell += self.rotation_scale[i][k] * *input_cell;
            }}
        }}
        Point::new(output[0].into(), output[1].into())
    }}
}}

/// Blend mode applied when compositing an isolated GPUI layer back to its parent target.
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CompositorBlendMode {{
    #[default]
    Normal = 0,
    Multiply = 1,
    Screen = 2,
}}

/// Separable or multi-step blur kernel selection for compositor passes.
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CompositorBlurAlgorithm {{
    #[default]
    GaussianSeparable = 0,
    DualKawase = 1,
}}

/// Isolated offscreen compositor layer supporting group opacity, 2D affine transforms,
/// content blur, and non-feedback backdrop blur.
#[allow(missing_docs)]
#[derive(Clone)]
pub struct CompositorLayer {{
    pub order: DrawOrder,
    pub bounds: Bounds<ScaledPixels>,
    pub transformed_bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
    pub opacity: f32,
    pub transform: TransformationMatrix,
    pub content_blur_radius: ScaledPixels,
    pub content_blur_algorithm: CompositorBlurAlgorithm,
    pub backdrop_blur_radius: ScaledPixels,
    pub backdrop_tint: Hsla,
    pub blend_mode: CompositorBlendMode,
    pub content: std::sync::Arc<Scene>,
}}

impl From<CompositorLayer> for Primitive {{
    fn from(layer: CompositorLayer) -> Self {{
        Primitive::CompositorLayer(layer)
    }}
}}""",
        "scene.rs TransformationMatrix & CompositorLayer",
    )

    path.write_text(src, encoding="utf-8")
    return True


def patch_gpui_window(path: Path) -> bool:
    src = path.read_text(encoding="utf-8")
    if MARKER in src:
        return False

    src = replace_once(
        src,
        "    TransformationMatrix, Underline, UnderlineStyle, WindowAppearance, WindowBackgroundAppearance,",
        "    CompositorBlendMode, CompositorBlurAlgorithm, CompositorLayer, TransformationMatrix,\n    Underline, UnderlineStyle, WindowAppearance, WindowBackgroundAppearance,",
        "window.rs scene imports",
    )

    src = replace_once(
        src,
        """    /// Flags that specify hitbox behavior.
    pub behavior: HitboxBehavior,
}""",
        """    /// Flags that specify hitbox behavior.
    pub behavior: HitboxBehavior,
    /// Cumulative 2D affine transform applied to this hitbox.
    pub transform: TransformationMatrix,
}""",
        "window.rs Hitbox struct",
    )

    src = replace_once(
        src,
        """        for hitbox in self.hitboxes.iter().rev() {
            let bounds = hitbox.bounds.intersect(&hitbox.content_mask.bounds);
            if bounds.contains(&position) {""",
        """        for hitbox in self.hitboxes.iter().rev() {
            let Some(local_position) = hitbox.transform.inverse_apply(position) else {
                continue;
            };
            let bounds = hitbox.bounds.intersect(&hitbox.content_mask.bounds);
            if bounds.contains(&local_position) {""",
        "window.rs RenderedFrame::hit_test inverse transform",
    )

    src = replace_once(
        src,
        "    pub(crate) element_opacity: f32,\n    pub(crate) content_mask_stack: Vec<ContentMask<Pixels>>,",
        f"    pub(crate) element_opacity: f32,\n    pub(crate) element_transform_stack: Vec<TransformationMatrix>, // {MARKER}\n    pub(crate) content_mask_stack: Vec<ContentMask<Pixels>>,",
        "window.rs Window field element_transform_stack",
    )

    src = replace_once(
        src,
        "            content_mask_stack: Vec::new(),\n            element_opacity: 1.0,",
        "            content_mask_stack: Vec::new(),\n            element_transform_stack: Vec::new(),\n            element_opacity: 1.0,",
        "window.rs Window::new init element_transform_stack",
    )

    src = replace_once(
        src,
        "        self.tooltip_bounds.take();",
        "        self.tooltip_bounds.take();\n        self.element_transform_stack.clear();",
        "window.rs draw_roots clear element_transform_stack",
    )

    src = replace_once(
        src,
        """        let previous_opacity = self.element_opacity;
        self.element_opacity = previous_opacity * opacity;
        let result = f(self);
        self.element_opacity = previous_opacity;
        result
    }""",
        """        let previous_opacity = self.element_opacity;
        self.element_opacity = previous_opacity * opacity;
        let result = f(self);
        self.element_opacity = previous_opacity;
        result
    }

    /// Returns the cumulative 2D affine transformation active for the current element.
    pub fn element_transform(&self) -> TransformationMatrix {
        self.element_transform_stack
            .last()
            .copied()
            .unwrap_or_default()
    }

    /// Pushes a 2D affine transformation composed onto the current element transform stack
    /// during prepaint or paint, synchronizing nested `Hitbox` coordinates automatically.
    pub fn with_element_transform<R>(
        &mut self,
        transform: TransformationMatrix,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.invalidator.debug_assert_paint_or_prepaint();
        if transform == TransformationMatrix::unit() {
            return f(self);
        }
        let composed = self.element_transform().compose(transform);
        self.element_transform_stack.push(composed);
        let result = f(self);
        self.element_transform_stack.pop();
        result
    }""",
        "window.rs with_element_transform",
    )

    src = replace_once(
        src,
        """    pub fn paint_layer<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.invalidator.debug_assert_paint();

        self.next_frame.scene.push_layer();
        let result = f(self);
        self.next_frame.scene.pop_layer();
        result
    }""",
        """    pub fn paint_layer<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.invalidator.debug_assert_paint();

        self.next_frame.scene.push_layer();
        let result = f(self);
        self.next_frame.scene.pop_layer();
        result
    }

    /// Paint a child subtree into an isolated offscreen compositor layer supporting group opacity,
    /// 2D affine transforms, separable/dual-kawase content blur, and non-feedback backdrop blur.
    pub fn paint_compositor_layer<R>(
        &mut self,
        spec: CompositorLayerSpec,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.invalidator.debug_assert_paint();

        let scale_factor = self.scale_factor();
        let parent_opacity = self.element_opacity();
        let parent_mask = self.snapped_content_mask();
        let prev_opacity = self.element_opacity;
        self.element_opacity = 1.0;

        let prev_mask_stack = std::mem::take(&mut self.content_mask_stack);
        let parent_scene = std::mem::take(&mut self.next_frame.scene);

        let result = f(self);

        let mut child_scene = std::mem::replace(&mut self.next_frame.scene, parent_scene);
        self.content_mask_stack = prev_mask_stack;
        self.element_opacity = prev_opacity;

        child_scene.finish();
        let raw_scaled_bounds = spec.bounds.scale(scale_factor);
        let effective_bounds = if spec.clip_to_bounds
            || spec.backdrop_blur_radius.0 > 0.0
            || spec.corner_radii.top_left.0 > 0.0
            || spec.corner_radii.top_right.0 > 0.0
            || spec.corner_radii.bottom_right.0 > 0.0
            || spec.corner_radii.bottom_left.0 > 0.0
        {
            raw_scaled_bounds
        } else if let Some(cb) = child_scene.content_bounds() {
            if raw_scaled_bounds.is_empty() {
                cb
            } else {
                raw_scaled_bounds.join(&cb)
            }
        } else {
            raw_scaled_bounds
        };

        let blur_scaled = spec.content_blur_radius.scale(scale_factor);
        let backdrop_scaled = spec.backdrop_blur_radius.scale(scale_factor);
        let scaled_transform = TransformationMatrix {
            rotation_scale: spec.transform.rotation_scale,
            translation: [
                spec.transform.translation[0] * scale_factor,
                spec.transform.translation[1] * scale_factor,
            ],
        };
        let dilate = ScaledPixels((blur_scaled.0 * 3.0).ceil());
        let transformed_box = scaled_transform.transform_bounds_pub(effective_bounds.dilate(dilate));
        let transformed_bounds = if backdrop_scaled.0 > 0.0 {
            transformed_box.join(&raw_scaled_bounds)
        } else {
            transformed_box
        };

        self.next_frame
            .scene
            .insert_primitive(CompositorLayer {
                order: 0,
                bounds: effective_bounds,
                transformed_bounds,
                content_mask: parent_mask,
                corner_radii: spec.corner_radii.scale(scale_factor),
                opacity: (spec.opacity.clamp(0.0, 1.0)) * parent_opacity,
                transform: scaled_transform,
                content_blur_radius: blur_scaled,
                content_blur_algorithm: spec.content_blur_algorithm,
                backdrop_blur_radius: backdrop_scaled,
                backdrop_tint: spec.backdrop_tint,
                blend_mode: spec.blend_mode,
                content: std::sync::Arc::new(child_scene),
            });
        result
    }""",
        "window.rs paint_compositor_layer",
    )

    src = replace_once(
        src,
        """        let hitbox = Hitbox {
            id,
            bounds,
            content_mask,
            behavior,
        };""",
        """        let transform = self.element_transform();
        let hitbox = Hitbox {
            id,
            bounds,
            content_mask,
            behavior,
            transform,
        };""",
        "window.rs insert_hitbox",
    )

    src = src + """
/// Configuration passed to [`Window::paint_compositor_layer`].
#[derive(Clone, Debug)]
pub struct CompositorLayerSpec {
    /// Logical bounds of the composited subtree before transform/blur dilation.
    pub bounds: Bounds<Pixels>,
    /// Rounded clip corner radii applied in layer-local coordinates.
    pub corner_radii: Corners<Pixels>,
    /// Isolated Porter-Duff group opacity (`0.0..=1.0`).
    pub opacity: f32,
    /// Local-to-parent 2D affine transformation matrix.
    pub transform: TransformationMatrix,
    /// Subtree content Gaussian/Kawase blur radius in logical pixels.
    pub content_blur_radius: Pixels,
    /// Blur kernel selection for `content_blur_radius`.
    pub content_blur_algorithm: CompositorBlurAlgorithm,
    /// Backdrop filter blur radius behind this layer in logical pixels.
    pub backdrop_blur_radius: Pixels,
    /// Backdrop tint RGBA/HSLA overlaid onto the blurred backdrop region.
    pub backdrop_tint: Hsla,
    /// Blending equation applied when compositing the layer onto parent target.
    pub blend_mode: CompositorBlendMode,
    /// Whether to clip children to `bounds` instead of expanding for overflowing descendants.
    pub clip_to_bounds: bool,
}

impl Default for CompositorLayerSpec {
    fn default() -> Self {
        Self {
            bounds: Bounds::default(),
            corner_radii: Corners::default(),
            opacity: 1.0,
            transform: TransformationMatrix::unit(),
            content_blur_radius: px(0.0),
            content_blur_algorithm: CompositorBlurAlgorithm::GaussianSeparable,
            backdrop_blur_radius: px(0.0),
            backdrop_tint: Hsla::transparent_black(),
            blend_mode: CompositorBlendMode::Normal,
            clip_to_bounds: false,
        }
    }
}
"""
    path.write_text(src, encoding="utf-8")
    return True


def patch_wgsl_shaders(path: Path) -> bool:
    src = path.read_text(encoding="utf-8")
    if MARKER in src:
        return False

    src = replace_once(
        src,
        """struct GlobalParams {
    viewport_size: vec2<f32>,
    path_paint_base: u32,
    path_curve_base: u32,
    depth_scale: f32,
    quad_count: u32,
    premultiplied_alpha: u32,
    pad: u32,
}""",
        f"""// {MARKER}
struct GlobalParams {{
    viewport_size: vec2<f32>,
    path_paint_base: u32,
    path_curve_base: u32,
    depth_scale: f32,
    quad_count: u32,
    premultiplied_alpha: u32,
    pad: u32,
    viewport_origin: vec2<f32>,
    pad2: vec2<u32>,
}}""",
        "shaders.wgsl GlobalParams",
    )

    src = replace_once(
        src,
        """fn to_device_position_impl(position: vec2<f32>) -> vec4<f32> {
    let device_position = position / globals.viewport_size * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    return vec4<f32>(device_position, 0.0, 1.0);
}""",
        """fn to_device_position_impl(position: vec2<f32>) -> vec4<f32> {
    let device_position = (position - globals.viewport_origin) / globals.viewport_size * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    return vec4<f32>(device_position, 0.0, 1.0);
}

fn frag_position(pos: vec4<f32>) -> vec2<f32> {
    return pos.xy + globals.viewport_origin;
}""",
        "shaders.wgsl to_device_position_impl + frag_position",
    )

    # Offset fragment coordinates inside offscreen compositor targets cleanly
    replacements = [
        (
            "let background = background_color(prepared, quad.background, quad.bounds, input.position.xy);",
            "let frag_pos = frag_position(input.position);\n    let background = background_color(prepared, quad.background, quad.bounds, frag_pos);",
            "fs_quad background",
        ),
        (
            "let point = input.position.xy - quad.bounds.origin;",
            "let point = frag_pos - quad.bounds.origin;",
            "fs_quad point",
        ),
        (
            "    var alpha: f32;\n    if (shadow.blur_radius == 0.0) {\n        let distance = quad_sdf(input.position.xy, shadow.shape_bounds, shadow.shape_corner_radii);",
            "    let frag_pos = frag_position(input.position);\n    var alpha: f32;\n    if (shadow.blur_radius == 0.0) {\n        let distance = quad_sdf(frag_pos, shadow.shape_bounds, shadow.shape_corner_radii);",
            "fs_shadow distance",
        ),
        (
            "alpha = blurred_rounded_rect(input.position.xy - center, blur);",
            "alpha = blurred_rounded_rect(frag_pos - center, blur);",
            "fs_shadow blur",
        ),
        (
            "let element_distance = quad_sdf(input.position.xy, shadow.bounds, shadow.corner_radii);",
            "let element_distance = quad_sdf(frag_pos, shadow.bounds, shadow.corner_radii);",
            "fs_shadow clip",
        ),
        (
            "let center = floor(input.position.xy) + 0.5;",
            "let frag_pos = frag_position(input.position);\n    let center = floor(frag_pos) + 0.5;",
            "fs_path_tile center",
        ),
        (
            "let color = background_color(prepared, paint.color, paint.bounds, input.position.xy);",
            "let color = background_color(prepared, paint.color, paint.bounds, frag_pos);",
            "fs_path_tile bg",
        ),
        (
            "let st = (input.position.xy - underline.bounds.origin) / underline.bounds.size.y - vec2<f32>(0.0, 0.5);",
            "let st = (frag_position(input.position) - underline.bounds.origin) / underline.bounds.size.y - vec2<f32>(0.0, 0.5);",
            "fs_underline",
        ),
        (
            "let distance = quad_sdf(input.position.xy, sprite.bounds, sprite.corner_radii);",
            "let distance = quad_sdf(frag_position(input.position), sprite.bounds, sprite.corner_radii);",
            "fs_poly_sprite",
        ),
    ]
    for old, new, lbl in replacements:
        src = replace_once(src, old, new, f"shaders.wgsl {lbl}")

    compositor_wgsl = """
// --- cavetto compositor & blur passes (WebGL2 & Storage compatible) --- //

struct CompositorPassParams {
    bounds: Bounds,
    content_mask: Bounds,
    corner_radii: Corners,
    transform_row0: vec2<f32>,
    transform_row1: vec2<f32>,
    transform_translation: vec2<f32>,
    uv_offset: vec2<f32>,
    uv_scale: vec2<f32>,
    opacity: f32,
    blur_sigma: f32,
    tint_color: vec4<f32>,
    target_size: vec2<f32>,
    blur_step: vec2<f32>,
    clip_bounds: Bounds,
    blend_mode: u32,
    mode: u32,
    backdrop_has_tint: u32,
    has_rounded_clip: u32,
}

@group(1) @binding(0) var<uniform> comp_params: CompositorPassParams;
@group(1) @binding(1) var t_compositor: texture_2d<f32>;
@group(1) @binding(2) var s_compositor: sampler;

struct CompositorVarying {
    @builtin(position) position: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) world_pos: vec2<f32>,
    @location(2) uv: vec2<f32>,
}

@vertex
fn vs_compositor(@builtin(vertex_index) vertex_id: u32) -> CompositorVarying {
    let unit_vertex = vec2<f32>(f32(vertex_id & 1u), 0.5 * f32(vertex_id & 2u));
    let local_pos = comp_params.bounds.origin + unit_vertex * comp_params.bounds.size;

    var world_pos = local_pos;
    if (comp_params.mode == 0u) {
        world_pos = vec2<f32>(
            dot(comp_params.transform_row0, local_pos),
            dot(comp_params.transform_row1, local_pos)
        ) + comp_params.transform_translation;
    }

    let device_pos = (world_pos - globals.viewport_origin) / comp_params.target_size * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);

    var out: CompositorVarying;
    out.position = vec4<f32>(device_pos, 0.0, 1.0);
    out.local_pos = local_pos;
    out.world_pos = world_pos;
    out.uv = comp_params.uv_offset + unit_vertex * comp_params.uv_scale;
    return out;
}

fn compositor_gaussian_blur(uv: vec2<f32>, step_vec: vec2<f32>, sigma: f32, max_uv: vec2<f32>) -> vec4<f32> {
    let s = max(sigma, 0.5);
    var acc = vec4<f32>(0.0);
    var w_sum = 0.0;
    for (var i: i32 = -4; i <= 4; i = i + 1) {
        let fi = f32(i);
        let w = exp(-0.5 * (fi * fi) / (s * s * 0.25 + 1.0));
        let sample_uv = clamp(uv + step_vec * fi * max(s / 2.5, 1.0), vec2<f32>(0.0), max_uv);
        acc += textureSampleLevel(t_compositor, s_compositor, sample_uv, 0.0) * w;
        w_sum += w;
    }
    return acc / max(w_sum, 1e-5);
}

fn compositor_kawase_sample(uv: vec2<f32>, halfpixel: vec2<f32>, is_upsample: bool, max_uv: vec2<f32>) -> vec4<f32> {
    if (!is_upsample) {
        var sum = textureSampleLevel(t_compositor, s_compositor, clamp(uv, vec2<f32>(0.0), max_uv), 0.0) * 4.0;
        sum += textureSampleLevel(t_compositor, s_compositor, clamp(uv - halfpixel, vec2<f32>(0.0), max_uv), 0.0);
        sum += textureSampleLevel(t_compositor, s_compositor, clamp(uv + halfpixel, vec2<f32>(0.0), max_uv), 0.0);
        sum += textureSampleLevel(t_compositor, s_compositor, clamp(uv + vec2<f32>(halfpixel.x, -halfpixel.y), vec2<f32>(0.0), max_uv), 0.0);
        sum += textureSampleLevel(t_compositor, s_compositor, clamp(uv - vec2<f32>(halfpixel.x, -halfpixel.y), vec2<f32>(0.0), max_uv), 0.0);
        return sum / 8.0;
    } else {
        var sum = textureSampleLevel(t_compositor, s_compositor, clamp(uv + vec2<f32>(-halfpixel.x * 2.0, 0.0), vec2<f32>(0.0), max_uv), 0.0);
        sum += textureSampleLevel(t_compositor, s_compositor, clamp(uv + vec2<f32>(-halfpixel.x, halfpixel.y), vec2<f32>(0.0), max_uv), 0.0) * 2.0;
        sum += textureSampleLevel(t_compositor, s_compositor, clamp(uv + vec2<f32>(0.0, halfpixel.y * 2.0), vec2<f32>(0.0), max_uv), 0.0);
        sum += textureSampleLevel(t_compositor, s_compositor, clamp(uv + halfpixel, vec2<f32>(0.0), max_uv), 0.0) * 2.0;
        sum += textureSampleLevel(t_compositor, s_compositor, clamp(uv + vec2<f32>(halfpixel.x * 2.0, 0.0), vec2<f32>(0.0), max_uv), 0.0);
        sum += textureSampleLevel(t_compositor, s_compositor, clamp(uv + vec2<f32>(halfpixel.x, -halfpixel.y), vec2<f32>(0.0), max_uv), 0.0) * 2.0;
        sum += textureSampleLevel(t_compositor, s_compositor, clamp(uv + vec2<f32>(0.0, -halfpixel.y * 2.0), vec2<f32>(0.0), max_uv), 0.0);
        sum += textureSampleLevel(t_compositor, s_compositor, clamp(uv - halfpixel, vec2<f32>(0.0), max_uv), 0.0) * 2.0;
        return sum / 12.0;
    }
}

fn compositor_output_color(premul: vec4<f32>) -> vec4<f32> {
    if (globals.premultiplied_alpha != 0u) {
        return premul;
    }
    if (premul.a <= 1e-5) {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(clamp(premul.rgb / premul.a, vec3<f32>(0.0), vec3<f32>(1.0)), premul.a);
}

@fragment
fn fs_compositor(input: CompositorVarying) -> @location(0) vec4<f32> {
    let max_uv = max(comp_params.uv_offset + comp_params.uv_scale - comp_params.blur_step * 0.5, vec2<f32>(0.0));
    // mode 1/2: separable Gaussian H/V pass into pooled premultiplied target
    if (comp_params.mode == 1u) {
        return compositor_gaussian_blur(input.uv, vec2<f32>(comp_params.blur_step.x, 0.0), comp_params.blur_sigma, max_uv);
    }
    if (comp_params.mode == 2u) {
        return compositor_gaussian_blur(input.uv, vec2<f32>(0.0, comp_params.blur_step.y), comp_params.blur_sigma, max_uv);
    }
    // mode 5/6: Dual-Kawase downsample / upsample pass
    if (comp_params.mode == 5u) {
        return compositor_kawase_sample(input.uv, comp_params.blur_step, false, max_uv);
    }
    if (comp_params.mode == 6u) {
        return compositor_kawase_sample(input.uv, comp_params.blur_step, true, max_uv);
    }
    // mode 4: full-screen blit from pooled target to presentation framebuffer
    if (comp_params.mode == 4u) {
        let texel = textureSampleLevel(t_compositor, s_compositor, clamp(input.uv, vec2<f32>(0.0), max_uv), 0.0);
        return compositor_output_color(texel);
    }

    // Clip to parent content_mask in world/parent space
    let wp = input.world_pos;
    if (wp.x < comp_params.content_mask.origin.x
        || wp.y < comp_params.content_mask.origin.y
        || wp.x > comp_params.content_mask.origin.x + comp_params.content_mask.size.x
        || wp.y > comp_params.content_mask.origin.y + comp_params.content_mask.size.y) {
        return vec4<f32>(0.0);
    }

    var coverage = 1.0;
    if (comp_params.has_rounded_clip != 0u) {
        let sdf = quad_sdf(input.local_pos, comp_params.clip_bounds, comp_params.corner_radii);
        coverage = saturate(0.5 - sdf);
    }
    if (coverage <= 0.0) {
        return vec4<f32>(0.0);
    }

    var texel = textureSampleLevel(t_compositor, s_compositor, clamp(input.uv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0);

    // mode 3: backdrop blurred texture composite + optional tint
    if (comp_params.mode == 3u) {
        if (comp_params.backdrop_has_tint != 0u) {
            let ta = comp_params.tint_color.a;
            let tint_premul = vec4<f32>(comp_params.tint_color.rgb * ta, ta);
            texel = vec4<f32>(tint_premul.rgb + texel.rgb * (1.0 - ta), ta + texel.a * (1.0 - ta));
        }
        return compositor_output_color(texel * coverage);
    }

    // mode 0: composite isolated layer with group opacity & blend_mode
    var modulated = texel * (comp_params.opacity * coverage);
    if (comp_params.blend_mode == 1u) {
        // Multiply modulation accent for composited group
        modulated = vec4<f32>(modulated.rgb * modulated.rgb, modulated.a);
    } else if (comp_params.blend_mode == 2u) {
        // Screen lift modulation
        modulated = vec4<f32>(clamp(modulated.rgb * (2.0 - modulated.rgb), vec3<f32>(0.0), vec3<f32>(1.0)), modulated.a);
    }
    return compositor_output_color(modulated);
}
"""
    src = src + compositor_wgsl
    path.write_text(src, encoding="utf-8")
    return True


def patch_wgpu_renderer(path: Path) -> bool:
    src = path.read_text(encoding="utf-8")
    if MARKER in src:
        return False

    src = replace_once(
        src,
        "use gpui::{\n    AtlasTextureId, Bounds, DevicePixels, GpuSpecs, PaintedPath, PrimitiveBatch, ScaledPixels,\n    Scene, Size, get_gamma_correction_ratios, quad_depth, quad_depth_scale,\n};",
        "use gpui::{\n    AtlasTextureId, Bounds, CompositorBlurAlgorithm, DevicePixels, GpuSpecs, PaintedPath,\n    PrimitiveBatch, ScaledPixels, Scene, Size, get_gamma_correction_ratios, quad_depth,\n    quad_depth_scale,\n};",
        "wgpu_renderer gpui imports",
    )

    src = replace_once(
        src,
        """struct GlobalParams {
    viewport_size: [f32; 2],
    path_paint_base: u32,
    path_curve_base: u32,
    depth_scale: f32,
    quad_count: u32,
    premultiplied_alpha: u32,
    pad: u32,
}""",
        f"""// {MARKER}
struct GlobalParams {{
    viewport_size: [f32; 2],
    path_paint_base: u32,
    path_curve_base: u32,
    depth_scale: f32,
    quad_count: u32,
    premultiplied_alpha: u32,
    pad: u32,
    viewport_origin: [f32; 2],
    _pad2: [u32; 2],
}}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CompositorPassParams {{
    bounds: PodBounds,
    content_mask: PodBounds,
    corner_radii: [f32; 4],
    transform_row0: [f32; 2],
    transform_row1: [f32; 2],
    transform_translation: [f32; 2],
    uv_offset: [f32; 2],
    uv_scale: [f32; 2],
    opacity: f32,
    blur_sigma: f32,
    tint_color: [f32; 4],
    target_size: [f32; 2],
    blur_step: [f32; 2],
    clip_bounds: PodBounds,
    blend_mode: u32,
    mode: u32,
    backdrop_has_tint: u32,
    has_rounded_clip: u32,
}}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WgpuCompositorStats {{
    pub targets_created: u64,
    pub targets_reused: u64,
    pub targets_evicted: u64,
    pub active_pool_bytes: u64,
    pub compositor_layers_drawn: u64,
    pub blur_passes_executed: u64,
    pub backdrop_captures_executed: u64,
}}

struct PooledRenderTarget {{
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    bucket_width: u32,
    bucket_height: u32,
    format: wgpu::TextureFormat,
    byte_size: u64,
    last_used_frame: u64,
}}

struct RenderTargetPool {{
    free: Vec<PooledRenderTarget>,
    total_bytes: u64,
    max_bytes: u64,
    frame_epoch: u64,
    stats: WgpuCompositorStats,
}}

impl RenderTargetPool {{
    fn new(max_bytes: u64) -> Self {{
        Self {{
            free: Vec::new(),
            total_bytes: 0,
            max_bytes,
            frame_epoch: 0,
            stats: WgpuCompositorStats::default(),
        }}
    }}

    fn begin_frame(&mut self) {{
        self.frame_epoch += 1;
    }}

    fn acquire(
        &mut self,
        device: &wgpu::Device,
        min_width: u32,
        min_height: u32,
        max_texture_size: u32,
        format: wgpu::TextureFormat,
    ) -> PooledRenderTarget {{
        let bw = min_width.max(1).next_multiple_of(64).min(max_texture_size.max(1));
        let bh = min_height.max(1).next_multiple_of(64).min(max_texture_size.max(1));
        if let Some(pos) = self.free.iter().position(|t| {{
            t.bucket_width == bw && t.bucket_height == bh && t.format == format
        }}) {{
            let mut target = self.free.swap_remove(pos);
            target.last_used_frame = self.frame_epoch;
            self.stats.targets_reused += 1;
            self.stats.active_pool_bytes = self.total_bytes;
            return target;
        }}

        let byte_size = u64::from(bw) * u64::from(bh) * 4;
        while self.total_bytes + byte_size > self.max_bytes && !self.free.is_empty() {{
            if let Some(oldest_idx) = self
                .free
                .iter()
                .enumerate()
                .min_by_key(|(_, t)| t.last_used_frame)
                .map(|(i, _)| i)
            {{
                let evicted = self.free.swap_remove(oldest_idx);
                self.total_bytes = self.total_bytes.saturating_sub(evicted.byte_size);
                self.stats.targets_evicted += 1;
            }}
        }}

        let texture = device.create_texture(&wgpu::TextureDescriptor {{
            label: Some("compositor_pooled_target"),
            size: wgpu::Extent3d {{
                width: bw,
                height: bh,
                depth_or_array_layers: 1,
            }},
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        }});
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.total_bytes += byte_size;
        self.stats.targets_created += 1;
        self.stats.active_pool_bytes = self.total_bytes;
        PooledRenderTarget {{
            texture,
            view,
            bucket_width: bw,
            bucket_height: bh,
            format,
            byte_size,
            last_used_frame: self.frame_epoch,
        }}
    }}

    fn release(&mut self, mut target: PooledRenderTarget) {{
        target.last_used_frame = self.frame_epoch;
        if self.total_bytes > self.max_bytes {{
            self.total_bytes = self.total_bytes.saturating_sub(target.byte_size);
            self.stats.targets_evicted += 1;
        }} else {{
            self.free.push(target);
        }}
        self.stats.active_pool_bytes = self.total_bytes;
    }}

    fn trim_idle(&mut self, max_idle_frames: u64) {{
        let cutoff = self.frame_epoch.saturating_sub(max_idle_frames);
        let mut i = 0;
        while i < self.free.len() {{
            if self.free[i].last_used_frame < cutoff {{
                let evicted = self.free.swap_remove(i);
                self.total_bytes = self.total_bytes.saturating_sub(evicted.byte_size);
                self.stats.targets_evicted += 1;
            }} else {{
                i += 1;
            }}
        }}
        self.stats.active_pool_bytes = self.total_bytes;
    }}
}}""",
        "wgpu_renderer GlobalParams & RenderTargetPool",
    )

    src = replace_once(
        src,
        """    #[allow(dead_code)]
    surfaces: wgpu::RenderPipeline,
    premultiplied_alpha: bool,
}""",
        """    #[allow(dead_code)]
    surfaces: wgpu::RenderPipeline,
    compositor_blend: wgpu::RenderPipeline,
    compositor_blend_nodepth: wgpu::RenderPipeline,
    compositor_replace: wgpu::RenderPipeline,
    premultiplied_alpha: bool,
}""",
        "wgpu_renderer WgpuPipelines fields",
    )

    src = replace_once(
        src,
        """    texture: wgpu::BindGroupLayout,
    surfaces: wgpu::BindGroupLayout,
}""",
        """    texture: wgpu::BindGroupLayout,
    surfaces: wgpu::BindGroupLayout,
    compositor: wgpu::BindGroupLayout,
}""",
        "wgpu_renderer WgpuBindGroupLayouts",
    )

    src = replace_once(
        src,
        """struct WgpuResources {
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    pipelines: WgpuPipelines,
    bind_group_layouts: WgpuBindGroupLayouts,
    atlas_sampler: wgpu::Sampler,
    atlas_texture_bind_groups: FxHashMap<AtlasTextureId, CachedTextureBindGroup>,
    globals_buffer: wgpu::Buffer,
    globals_bind_group: wgpu::BindGroup,""",
        """struct WgpuResources {
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    pipelines: WgpuPipelines,
    offscreen_pipelines: WgpuPipelines,
    bind_group_layouts: WgpuBindGroupLayouts,
    atlas_sampler: wgpu::Sampler,
    atlas_texture_bind_groups: FxHashMap<AtlasTextureId, CachedTextureBindGroup>,
    globals_buffer: wgpu::Buffer,
    #[allow(dead_code)]
    globals_bind_group: wgpu::BindGroup,""",
        "wgpu_renderer WgpuResources fields",
    )

    src = replace_once(
        src,
        """    depth_texture: Option<DepthTexture>,
    /// Read by the headless renderer to create its render target.
    #[cfg(all(
        not(target_family = "wasm"),
        any(test, feature = "bench-support", feature = "test-support")
    ))]
    target_format: wgpu::TextureFormat,
    max_texture_size: u32,
}""",
        """    depth_texture: Option<DepthTexture>,
    offscreen_depth_texture: Option<DepthTexture>,
    target_pool: RenderTargetPool,
    target_format: wgpu::TextureFormat,
    max_texture_size: u32,
}""",
        "wgpu_renderer WgpuRendererCore fields",
    )

    src = replace_once(
        src,
        """        WgpuBindGroupLayouts {
            globals,
            instances,
            path_tiles,
            texture,
            surfaces,
        }""",
        """        let compositor = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("compositor_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(
                            std::mem::size_of::<CompositorPassParams>() as u64
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        WgpuBindGroupLayouts {
            globals,
            instances,
            path_tiles,
            texture,
            surfaces,
            compositor,
        }""",
        "wgpu_renderer create_bind_group_layouts compositor",
    )

    src = replace_once(
        src,
        """        let surfaces = create_pipeline(
            "surfaces",
            "vs_surface",
            "fs_surface",
            &layouts.globals,
            &layouts.surfaces,
            None,
            wgpu::PrimitiveTopology::TriangleStrip,
            &[Some(color_target)],
            false,
            &shader_module,
        );

        WgpuPipelines {
            quads,
            opaque_quads,
            shadows,
            path_tiles,
            underlines,
            mono_sprites,
            subpixel_sprites,
            poly_sprites,
            surfaces,
            premultiplied_alpha,
        }""",
        """        let surfaces = create_pipeline(
            "surfaces",
            "vs_surface",
            "fs_surface",
            &layouts.globals,
            &layouts.surfaces,
            None,
            wgpu::PrimitiveTopology::TriangleStrip,
            &[Some(color_target.clone())],
            false,
            &shader_module,
        );

        let compositor_blend = create_pipeline(
            "compositor_blend",
            "vs_compositor",
            "fs_compositor",
            &layouts.globals,
            &layouts.compositor,
            None,
            wgpu::PrimitiveTopology::TriangleStrip,
            &[Some(wgpu::ColorTargetState {
                format: surface_format,
                blend: Some(blend_mode),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            false,
            &shader_module,
        );

        let create_nodepth_compositor = |name: &str, blend: Option<wgpu::BlendState>| {
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(&format!("{name}_layout")),
                bind_group_layouts: &[Some(&layouts.globals), Some(&layouts.compositor)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader_module,
                    entry_point: Some("vs_compositor"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader_module,
                    entry_point: Some("fs_compositor"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: surface_format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    strip_index_format: None,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    polygon_mode: wgpu::PolygonMode::Fill,
                    unclipped_depth: false,
                    conservative: false,
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };

        let compositor_blend_nodepth = create_nodepth_compositor("compositor_blend_nodepth", Some(blend_mode));
        let compositor_replace = create_nodepth_compositor("compositor_replace", None);

        WgpuPipelines {
            quads,
            opaque_quads,
            shadows,
            path_tiles,
            underlines,
            mono_sprites,
            subpixel_sprites,
            poly_sprites,
            surfaces,
            compositor_blend,
            compositor_blend_nodepth,
            compositor_replace,
            premultiplied_alpha,
        }""",
        "wgpu_renderer create_pipelines compositor",
    )

    src = replace_once(
        src,
        "    pub fn max_texture_size(&self) -> u32 {\n        self.max_texture_size\n    }",
        "    pub fn max_texture_size(&self) -> u32 {\n        self.max_texture_size\n    }\n\n    pub fn compositor_stats(&self) -> Option<WgpuCompositorStats> {\n        self.core().map(|c| c.target_pool.stats)\n    }",
        "wgpu_renderer WgpuRenderer::compositor_stats",
    )

    src = replace_once(
        src,
        """        let pipelines = Self::create_pipelines(
            &device,
            &bind_group_layouts,
            target_format,
            alpha_mode,
            dual_source_blending,
            uses_webgl_instance_data,
        );""",
        """        let pipelines = Self::create_pipelines(
            &device,
            &bind_group_layouts,
            target_format,
            alpha_mode,
            dual_source_blending,
            uses_webgl_instance_data,
        );
        let offscreen_pipelines = Self::create_pipelines(
            &device,
            &bind_group_layouts,
            target_format,
            wgpu::CompositeAlphaMode::PreMultiplied,
            false,
            uses_webgl_instance_data,
        );""",
        "wgpu_renderer WgpuRendererCore::new offscreen_pipelines",
    )

    src = replace_once(
        src,
        """        Self {
            resources: WgpuResources {
                device,
                queue,
                pipelines,
                bind_group_layouts,
                atlas_sampler,
                atlas_texture_bind_groups: FxHashMap::default(),
                globals_buffer,
                globals_bind_group,
                instance_data,
            },
            atlas,
            gamma_offset,
            instance_data_capacity,
            max_instance_data_size,
            instance_data_alignment,
            uses_webgl_instance_data,
            rendering_params,
            is_bgr: false,
            dual_source_blending,
            transient_attachments: context.supports_transient_attachments(),
            adapter_info: context.adapter.get_info(),
            depth_texture: None,
            #[cfg(all(
                not(target_family = "wasm"),
                any(test, feature = "bench-support", feature = "test-support")
            ))]
            target_format,
            max_texture_size,
        }""",
        """        Self {
            resources: WgpuResources {
                device,
                queue,
                pipelines,
                offscreen_pipelines,
                bind_group_layouts,
                atlas_sampler,
                atlas_texture_bind_groups: FxHashMap::default(),
                globals_buffer,
                globals_bind_group,
                instance_data,
            },
            atlas,
            gamma_offset,
            instance_data_capacity,
            max_instance_data_size,
            instance_data_alignment,
            uses_webgl_instance_data,
            rendering_params,
            is_bgr: false,
            dual_source_blending,
            transient_attachments: context.supports_transient_attachments(),
            adapter_info: context.adapter.get_info(),
            depth_texture: None,
            offscreen_depth_texture: None,
            target_pool: RenderTargetPool::new(64 * 1024 * 1024),
            target_format,
            max_texture_size,
        }""",
        "wgpu_renderer WgpuRendererCore::new Self",
    )

    src = replace_once(
        src,
        """    fn rebuild_pipelines(
        &mut self,
        surface_format: wgpu::TextureFormat,
        alpha_mode: wgpu::CompositeAlphaMode,
    ) {
        self.resources.pipelines = Self::create_pipelines(
            &self.resources.device,
            &self.resources.bind_group_layouts,
            surface_format,
            alpha_mode,
            self.dual_source_blending,
            self.uses_webgl_instance_data,
        );
    }""",
        """    fn rebuild_pipelines(
        &mut self,
        surface_format: wgpu::TextureFormat,
        alpha_mode: wgpu::CompositeAlphaMode,
    ) {
        self.resources.pipelines = Self::create_pipelines(
            &self.resources.device,
            &self.resources.bind_group_layouts,
            surface_format,
            alpha_mode,
            self.dual_source_blending,
            self.uses_webgl_instance_data,
        );
        self.resources.offscreen_pipelines = Self::create_pipelines(
            &self.resources.device,
            &self.resources.bind_group_layouts,
            surface_format,
            wgpu::CompositeAlphaMode::PreMultiplied,
            false,
            self.uses_webgl_instance_data,
        );
    }""",
        "wgpu_renderer rebuild_pipelines",
    )

    old_record = """    fn record_frame(
        &mut self,
        scene: &Scene,
        frame_view: &wgpu::TextureView,
        size: Size<DevicePixels>,
        clear_color: wgpu::Color,
    ) -> Result<wgpu::SubmissionIndex> {
        let mut instance_offset = 0;
        let instance_bindings = self
            .write_instances(scene, &mut instance_offset)
            .with_context(|| {
                format!(
                    "scene too large: {} paths, {} shadows, {} quads, {} underlines, {} monochrome sprites, {} subpixel sprites, {} polychrome sprites",
                    scene.paths.len(),
                    scene.shadows.len(),
                    scene.quads.len(),
                    scene.underlines.len(),
                    scene.monochrome_sprites.len(),
                    scene.subpixel_sprites.len(),
                    scene.polychrome_sprites.len(),
                )
            })?;
        let depth_scale = quad_depth_scale(scene.quads.len());
        let globals = GlobalParams {
            viewport_size: [size.width.0 as f32, size.height.0 as f32],
            path_paint_base: instance_bindings.path_tiles.paint_base,
            path_curve_base: instance_bindings.path_tiles.curve_base,
            depth_scale,
            quad_count: scene.quads.len() as u32,
            premultiplied_alpha: self.resources().pipelines.premultiplied_alpha as u32,
            pad: 0,
        };
        self.resources().queue.write_buffer(
            &self.resources().globals_buffer,
            0,
            bytemuck::bytes_of(&globals),
        );
        self.prepare_texture_bind_groups(scene);
        self.ensure_depth_texture(size);
        let depth_view = &self
            .depth_texture
            .as_ref()
            .context("depth texture missing")?
            .view;
        // Quads are written first, so their instance indices are their
        // indices in `scene.quads` on both transports, which the quad depths
        // rely on.
        debug_assert_eq!(instance_bindings.quads.first_instance, 0);

        let mut encoder =
            self.resources()
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("main_encoder"),
                });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: frame_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, &self.resources().globals_bind_group, &[]);

            self.draw_instances(
                &instance_bindings.quads,
                &self.resources().pipelines.opaque_quads,
                instance_range(0..scene.quads.len()),
                &mut pass,
            );

            let viewport_width = size.width.0 as f32;
            let viewport_height = size.height.0 as f32;
            let mut quad_cursor: u32 = 0;
            let mut path_tile_cursor = 0;
            for batch in scene.batches() {
                // Quad shaders assign each quad its own depth.
                // In every other batch type, the depth is fixed to the position of the quad cursor.
                let (minimum_depth, maximum_depth) = if matches!(&batch, PrimitiveBatch::Quads(_)) {
                    (0.0, 1.0)
                } else {
                    let depth = quad_depth(quad_cursor, depth_scale);
                    (depth, depth)
                };
                pass.set_viewport(
                    0.0,
                    0.0,
                    viewport_width,
                    viewport_height,
                    minimum_depth,
                    maximum_depth,
                );

                match batch {
                    PrimitiveBatch::Quads(range) => {
                        quad_cursor += range.len() as u32;
                        self.draw_instances(
                            &instance_bindings.quads,
                            &self.resources().pipelines.quads,
                            instance_range(range),
                            &mut pass,
                        )
                    }
                    PrimitiveBatch::Shadows(range) => self.draw_instances(
                        &instance_bindings.shadows,
                        &self.resources().pipelines.shadows,
                        instance_range(range),
                        &mut pass,
                    ),
                    PrimitiveBatch::Paths(range) => {
                        let tiles_start = path_tile_cursor;
                        path_tile_cursor += scene.paths[range]
                            .iter()
                            .map(PaintedPath::tile_count)
                            .sum::<usize>();
                        self.draw_instances(
                            &instance_bindings.path_tiles.tiles,
                            &self.resources().pipelines.path_tiles,
                            instance_range(tiles_start..path_tile_cursor),
                            &mut pass,
                        )
                    }
                    PrimitiveBatch::Underlines(range) => self.draw_instances(
                        &instance_bindings.underlines,
                        &self.resources().pipelines.underlines,
                        instance_range(range),
                        &mut pass,
                    ),
                    PrimitiveBatch::MonochromeSprites { texture_id, range } => {
                        self.draw_sprites(
                            &instance_bindings.monochrome_sprites,
                            texture_id,
                            &self.resources().pipelines.mono_sprites,
                            instance_range(range),
                            &mut pass,
                        )?;
                    }
                    PrimitiveBatch::SubpixelSprites { texture_id, range } => {
                        let resources = self.resources();
                        self.draw_sprites(
                            &instance_bindings.subpixel_sprites,
                            texture_id,
                            resources
                                .pipelines
                                .subpixel_sprites
                                .as_ref()
                                .unwrap_or(&resources.pipelines.mono_sprites),
                            instance_range(range),
                            &mut pass,
                        )?;
                    }
                    PrimitiveBatch::PolychromeSprites { texture_id, range } => {
                        self.draw_sprites(
                            &instance_bindings.polychrome_sprites,
                            texture_id,
                            &self.resources().pipelines.poly_sprites,
                            instance_range(range),
                            &mut pass,
                        )?;
                    }
                    // Surfaces are macOS-only for video playback and are not
                    // implemented by the WGPU renderer.
                    PrimitiveBatch::Surfaces(_surfaces) => {}
                }
            }
        }

        let submission = self
            .resources()
            .queue
            .submit(std::iter::once(encoder.finish()));
        Ok(submission)
    }"""

    new_record = """    fn create_pass_globals_bind_group(&self, globals: GlobalParams) -> wgpu::BindGroup {
        let resources = self.resources();
        let uniform_alignment = resources.device.limits().min_uniform_buffer_offset_alignment as u64;
        let globals_size = std::mem::size_of::<GlobalParams>() as u64;
        let gamma_size = std::mem::size_of::<GammaParams>() as u64;
        let gamma_offset = globals_size.next_multiple_of(uniform_alignment);
        let buffer = resources.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("compositor_pass_globals"),
            size: gamma_offset + gamma_size,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let gamma_params = GammaParams {
            gamma_ratios: self.rendering_params.gamma_ratios,
            grayscale_enhanced_contrast: self.rendering_params.grayscale_enhanced_contrast,
            subpixel_enhanced_contrast: self.rendering_params.subpixel_enhanced_contrast,
            is_bgr: self.is_bgr as u32,
            _pad: 0,
        };
        resources.queue.write_buffer(&buffer, 0, bytemuck::bytes_of(&globals));
        resources.queue.write_buffer(&buffer, gamma_offset, bytemuck::bytes_of(&gamma_params));
        resources.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("compositor_pass_globals_bg"),
            layout: &resources.bind_group_layouts.globals,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &buffer,
                        offset: 0,
                        size: NonZeroU64::new(globals_size),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &buffer,
                        offset: gamma_offset,
                        size: NonZeroU64::new(gamma_size),
                    }),
                },
            ],
        })
    }

    fn create_compositor_bind_group(
        &self,
        params: &CompositorPassParams,
        texture_view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let resources = self.resources();
        let buffer = resources.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("compositor_pass_params"),
            size: std::mem::size_of::<CompositorPassParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        resources.queue.write_buffer(&buffer, 0, bytemuck::bytes_of(params));
        resources.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("compositor_pass_bg"),
            layout: &resources.bind_group_layouts.compositor,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &buffer,
                        offset: 0,
                        size: NonZeroU64::new(std::mem::size_of::<CompositorPassParams>() as u64),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(texture_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&resources.atlas_sampler),
                },
            ],
        })
    }

    fn ensure_offscreen_depth_texture(&mut self, width: u32, height: u32) {
        if let Some(depth_texture) = &self.offscreen_depth_texture
            && depth_texture.texture.width() == width
            && depth_texture.texture.height() == height
        {
            return;
        }
        let texture = self.resources().device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen_depth_texture"),
            size: wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.offscreen_depth_texture = Some(DepthTexture { texture, view });
    }

    fn draw_compositor_quad(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        load_op: wgpu::LoadOp<wgpu::Color>,
        globals_bg: &wgpu::BindGroup,
        comp_bg: &wgpu::BindGroup,
        pipeline: &wgpu::RenderPipeline,
        viewport_w: f32,
        viewport_h: f32,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("compositor_quad_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: load_op,
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            ..Default::default()
        });
        pass.set_viewport(0.0, 0.0, viewport_w, viewport_h, 0.0, 1.0);
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, globals_bg, &[]);
        pass.set_bind_group(1, comp_bg, &[]);
        pass.draw(0..4, 0..1);
    }

    fn apply_blur_chain(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        src_target: PooledRenderTarget,
        src_width: u32,
        src_height: u32,
        radius_px: f32,
        algorithm: CompositorBlurAlgorithm,
        globals_bg: &wgpu::BindGroup,
    ) -> PooledRenderTarget {
        if radius_px <= 0.25 {
            return src_target;
        }
        let max_tex = self.max_texture_size;
        let fmt = self.target_format;
        let device = Arc::clone(&self.resources.device);
        let bw = src_target.bucket_width.max(1) as f32;
        let bh = src_target.bucket_height.max(1) as f32;
        let uv_w = (src_width as f32 / bw).clamp(0.0, 1.0);
        let uv_h = (src_height as f32 / bh).clamp(0.0, 1.0);

        let make_blur_params = |mode: u32, sigma: f32, step: [f32; 2], uvs: [f32; 2], tw: f32, th: f32| CompositorPassParams {
            bounds: PodBounds { origin: [0.0, 0.0], size: [tw, th] },
            content_mask: PodBounds { origin: [0.0, 0.0], size: [tw, th] },
            corner_radii: [0.0; 4],
            transform_row0: [1.0, 0.0],
            transform_row1: [0.0, 1.0],
            transform_translation: [0.0, 0.0],
            uv_offset: [0.0, 0.0],
            uv_scale: uvs,
            tint_color: [0.0; 4],
            target_size: [tw, th],
            blur_step: step,
            opacity: 1.0,
            blend_mode: 0,
            mode,
            blur_sigma: sigma,
            clip_bounds: PodBounds { origin: [0.0, 0.0], size: [tw, th] },
            backdrop_has_tint: 0,
            has_rounded_clip: 0,
        };

        let mut current = src_target;
        let mut cur_w = src_width;
        let mut cur_h = src_height;

        match algorithm {
            CompositorBlurAlgorithm::GaussianSeparable => {
                let tw = cur_w as f32;
                let th = cur_h as f32;
                let dst_h = self.target_pool.acquire(&device, cur_w, cur_h, max_tex, fmt);
                let step = [1.0 / current.bucket_width as f32, 1.0 / current.bucket_height as f32];
                let cur_uv = [cur_w as f32 / current.bucket_width as f32, cur_h as f32 / current.bucket_height as f32];
                let bg_h = self.create_compositor_bind_group(&make_blur_params(1, radius_px, step, cur_uv, tw, th), &current.view);
                self.draw_compositor_quad(
                    encoder,
                    &dst_h.view,
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    globals_bg,
                    &bg_h,
                    &self.resources().offscreen_pipelines.compositor_replace,
                    tw,
                    th,
                );
                self.target_pool.release(current);
                self.target_pool.stats.blur_passes_executed += 1;

                let dst_v = self.target_pool.acquire(&device, cur_w, cur_h, max_tex, fmt);
                let step_v = [1.0 / dst_h.bucket_width as f32, 1.0 / dst_h.bucket_height as f32];
                let h_uv = [cur_w as f32 / dst_h.bucket_width as f32, cur_h as f32 / dst_h.bucket_height as f32];
                let bg_v = self.create_compositor_bind_group(&make_blur_params(2, radius_px, step_v, h_uv, tw, th), &dst_h.view);
                self.draw_compositor_quad(
                    encoder,
                    &dst_v.view,
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    globals_bg,
                    &bg_v,
                    &self.resources().offscreen_pipelines.compositor_replace,
                    tw,
                    th,
                );
                self.target_pool.release(dst_h);
                self.target_pool.stats.blur_passes_executed += 1;
                dst_v
            }
            CompositorBlurAlgorithm::DualKawase => {
                let passes = if radius_px > 12.0 { 2 } else { 1 };
                for _ in 0..passes {
                    let next_w = (cur_w / 2).max(1);
                    let next_h = (cur_h / 2).max(1);
                    let dst = self.target_pool.acquire(&device, next_w, next_h, max_tex, fmt);
                    let step = [0.5 / current.bucket_width as f32, 0.5 / current.bucket_height as f32];
                    let cur_uv = [cur_w as f32 / current.bucket_width as f32, cur_h as f32 / current.bucket_height as f32];
                    let bg = self.create_compositor_bind_group(&make_blur_params(5, radius_px, step, cur_uv, next_w as f32, next_h as f32), &current.view);
                    self.draw_compositor_quad(
                        encoder,
                        &dst.view,
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        globals_bg,
                        &bg,
                        &self.resources().offscreen_pipelines.compositor_replace,
                        next_w as f32,
                        next_h as f32,
                    );
                    self.target_pool.release(current);
                    current = dst;
                    cur_w = next_w;
                    cur_h = next_h;
                    self.target_pool.stats.blur_passes_executed += 1;
                }
                for p in 0..passes {
                    let target_w = if p + 1 == passes { src_width } else { (cur_w * 2).min(src_width) };
                    let target_h = if p + 1 == passes { src_height } else { (cur_h * 2).min(src_height) };
                    let dst = self.target_pool.acquire(&device, target_w, target_h, max_tex, fmt);
                    let step = [0.5 / current.bucket_width as f32, 0.5 / current.bucket_height as f32];
                    let cur_uv = [cur_w as f32 / current.bucket_width as f32, cur_h as f32 / current.bucket_height as f32];
                    let bg = self.create_compositor_bind_group(&make_blur_params(6, radius_px, step, cur_uv, target_w as f32, target_h as f32), &current.view);
                    self.draw_compositor_quad(
                        encoder,
                        &dst.view,
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        globals_bg,
                        &bg,
                        &self.resources().offscreen_pipelines.compositor_replace,
                        target_w as f32,
                        target_h as f32,
                    );
                    self.target_pool.release(current);
                    current = dst;
                    cur_w = target_w;
                    cur_h = target_h;
                    self.target_pool.stats.blur_passes_executed += 1;
                }
                let _ = (uv_w, uv_h);
                current
            }
        }
    }

    fn record_scene_to_target(
        &mut self,
        scene: &Scene,
        encoder: &mut wgpu::CommandEncoder,
        target_texture: Option<&wgpu::Texture>,
        target_view: &wgpu::TextureView,
        size: Size<DevicePixels>,
        origin: [f32; 2],
        clear_color: wgpu::Color,
        offscreen_premul: bool,
        instance_offset: &mut u64,
    ) -> Result<()> {
        let instance_bindings = self
            .write_instances(scene, instance_offset)
            .with_context(|| {
                format!(
                    "scene too large: {} paths, {} shadows, {} quads, {} underlines, {} monochrome sprites, {} subpixel sprites, {} polychrome sprites",
                    scene.paths.len(),
                    scene.shadows.len(),
                    scene.quads.len(),
                    scene.underlines.len(),
                    scene.monochrome_sprites.len(),
                    scene.subpixel_sprites.len(),
                    scene.polychrome_sprites.len(),
                )
            })?;
        self.prepare_texture_bind_groups(scene);

        let depth_scale = quad_depth_scale(scene.quads.len());
        let effective_premul = if offscreen_premul {
            1u32
        } else {
            self.resources().pipelines.premultiplied_alpha as u32
        };
        let globals = GlobalParams {
            viewport_size: [size.width.0 as f32, size.height.0 as f32],
            path_paint_base: instance_bindings.path_tiles.paint_base,
            path_curve_base: instance_bindings.path_tiles.curve_base,
            depth_scale,
            quad_count: scene.quads.len() as u32,
            premultiplied_alpha: effective_premul,
            pad: 0,
            viewport_origin: origin,
            _pad2: [0, 0],
        };
        let globals_bg = self.create_pass_globals_bind_group(globals);

        // Pre-render all isolated content compositor layers before starting this target's pass.
        struct PreparedLayer {
            target: PooledRenderTarget,
            tex_w: u32,
            tex_h: u32,
            layer_origin: [f32; 2],
        }
        let mut prepared_layers: Vec<Option<PreparedLayer>> = Vec::with_capacity(scene.compositor_layers.len());
        for layer in &scene.compositor_layers {
            let lw = (layer.bounds.size.width.0 + layer.content_blur_radius.0 * 6.0).ceil().max(1.0) as u32;
            let lh = (layer.bounds.size.height.0 + layer.content_blur_radius.0 * 6.0).ceil().max(1.0) as u32;
            let tw = lw.min(self.max_texture_size.max(1));
            let th = lh.min(self.max_texture_size.max(1));
            let pad = layer.content_blur_radius.0 * 3.0;
            let l_origin = [layer.bounds.origin.x.0 - pad, layer.bounds.origin.y.0 - pad];
            let device = Arc::clone(&self.resources.device);
            let mut layer_target = self.target_pool.acquire(
                &device,
                tw,
                th,
                self.max_texture_size,
                self.target_format,
            );
            let child_view = layer_target.view.clone();
            let child_size = Size {
                width: DevicePixels(tw as i32),
                height: DevicePixels(th as i32),
            };
            self.record_scene_to_target(
                &layer.content,
                encoder,
                Some(&layer_target.texture),
                &child_view,
                child_size,
                l_origin,
                wgpu::Color::TRANSPARENT,
                true,
                instance_offset,
            )?;
            if layer.content_blur_radius.0 > 0.25 {
                let blur_globals_bg = self.create_pass_globals_bind_group(GlobalParams {
                    viewport_origin: [0.0, 0.0],
                    premultiplied_alpha: 1,
                    ..globals
                });
                layer_target = self.apply_blur_chain(
                    encoder,
                    layer_target,
                    tw,
                    th,
                    layer.content_blur_radius.0,
                    layer.content_blur_algorithm,
                    &blur_globals_bg,
                );
            }
            self.target_pool.stats.compositor_layers_drawn += 1;
            prepared_layers.push(Some(PreparedLayer {
                target: layer_target,
                tex_w: tw,
                tex_h: th,
                layer_origin: l_origin,
            }));
        }

        // Render main batches into `target_view`; split pass only if a CompositorLayer needs BackdropBlur.
        let mut use_clear = true;
        let mut batch_iter = scene.batches().peekable();
        let viewport_width = size.width.0 as f32;
        let viewport_height = size.height.0 as f32;
        let mut quad_cursor: u32 = 0;
        let mut path_tile_cursor = 0;

        loop {
            if use_clear {
                if offscreen_premul {
                    let (dw, dh) = target_texture
                        .map(|t| (t.width(), t.height()))
                        .unwrap_or((size.width.0 as u32, size.height.0 as u32));
                    self.ensure_offscreen_depth_texture(dw, dh);
                } else {
                    self.ensure_depth_texture(size);
                }
                let depth_view = if offscreen_premul {
                    &self.offscreen_depth_texture.as_ref().context("offscreen depth missing")?.view
                } else {
                    &self.depth_texture.as_ref().context("depth texture missing")?.view
                };
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("scene_pass_initial"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: target_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(clear_color),
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(0.0),
                            store: if offscreen_premul {
                                wgpu::StoreOp::Store
                            } else {
                                wgpu::StoreOp::Discard
                            },
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
                pass.set_bind_group(0, &globals_bg, &[]);
                pass.set_viewport(0.0, 0.0, viewport_width, viewport_height, 0.0, 1.0);
                pass.set_scissor_rect(0, 0, size.width.0 as u32, size.height.0 as u32);
                let pipe_set = if offscreen_premul {
                    &self.resources().offscreen_pipelines
                } else {
                    &self.resources().pipelines
                };
                self.draw_instances(
                    &instance_bindings.quads,
                    &pipe_set.opaque_quads,
                    instance_range(0..scene.quads.len()),
                    &mut pass,
                );
                use_clear = false;

                while let Some(batch) = batch_iter.peek() {
                    if let PrimitiveBatch::CompositorLayers(r) = batch {
                        if scene.compositor_layers[r.clone()]
                            .iter()
                            .any(|l| l.backdrop_blur_radius.0 > 0.25)
                        {
                            break;
                        }
                    }
                    let batch = batch_iter.next().unwrap();
                    let (minimum_depth, maximum_depth) = if matches!(&batch, PrimitiveBatch::Quads(_)) {
                        (0.0, 1.0)
                    } else {
                        let depth = quad_depth(quad_cursor, depth_scale);
                        (depth, depth)
                    };
                    pass.set_viewport(0.0, 0.0, viewport_width, viewport_height, minimum_depth, maximum_depth);
                    match batch {
                        PrimitiveBatch::Quads(range) => {
                            quad_cursor += range.len() as u32;
                            self.draw_instances(&instance_bindings.quads, &pipe_set.quads, instance_range(range), &mut pass);
                        }
                        PrimitiveBatch::Shadows(range) => {
                            self.draw_instances(&instance_bindings.shadows, &pipe_set.shadows, instance_range(range), &mut pass);
                        }
                        PrimitiveBatch::Paths(range) => {
                            let tiles_start = path_tile_cursor;
                            path_tile_cursor += scene.paths[range].iter().map(PaintedPath::tile_count).sum::<usize>();
                            self.draw_instances(&instance_bindings.path_tiles.tiles, &pipe_set.path_tiles, instance_range(tiles_start..path_tile_cursor), &mut pass);
                        }
                        PrimitiveBatch::Underlines(range) => {
                            self.draw_instances(&instance_bindings.underlines, &pipe_set.underlines, instance_range(range), &mut pass);
                        }
                        PrimitiveBatch::MonochromeSprites { texture_id, range } => {
                            self.draw_sprites(&instance_bindings.monochrome_sprites, texture_id, &pipe_set.mono_sprites, instance_range(range), &mut pass)?;
                        }
                        PrimitiveBatch::SubpixelSprites { texture_id, range } => {
                            self.draw_sprites(&instance_bindings.subpixel_sprites, texture_id, pipe_set.subpixel_sprites.as_ref().unwrap_or(&pipe_set.mono_sprites), instance_range(range), &mut pass)?;
                        }
                        PrimitiveBatch::PolychromeSprites { texture_id, range } => {
                            self.draw_sprites(&instance_bindings.polychrome_sprites, texture_id, &pipe_set.poly_sprites, instance_range(range), &mut pass)?;
                        }
                        PrimitiveBatch::Surfaces(_) => {}
                        PrimitiveBatch::CompositorLayers(range) => {
                            for idx in range {
                                let layer = &scene.compositor_layers[idx];
                                if let Some(ref prep) = prepared_layers[idx] {
                                    let comp_params = CompositorPassParams {
                                        bounds: PodBounds {
                                            origin: prep.layer_origin,
                                            size: [prep.tex_w as f32, prep.tex_h as f32],
                                        },
                                        content_mask: layer.content_mask.bounds.into(),
                                        corner_radii: [
                                            layer.corner_radii.top_left.0,
                                            layer.corner_radii.top_right.0,
                                            layer.corner_radii.bottom_right.0,
                                            layer.corner_radii.bottom_left.0,
                                        ],
                                        transform_row0: layer.transform.rotation_scale[0],
                                        transform_row1: layer.transform.rotation_scale[1],
                                        transform_translation: layer.transform.translation,
                                        uv_offset: [0.0, 0.0],
                                        uv_scale: [
                                            prep.tex_w as f32 / prep.target.bucket_width.max(1) as f32,
                                            prep.tex_h as f32 / prep.target.bucket_height.max(1) as f32,
                                        ],
                                        tint_color: [1.0; 4],
                                        target_size: [viewport_width, viewport_height],
                                        blur_step: [0.0, 0.0],
                                        opacity: layer.opacity,
                                        blend_mode: layer.blend_mode as u32,
                                        mode: 0,
                                        blur_sigma: 0.0,
                                        clip_bounds: layer.bounds.into(),
                                        backdrop_has_tint: 0,
                                        has_rounded_clip: u32::from(
                                            layer.corner_radii.top_left.0 > 0.0
                                                || layer.corner_radii.top_right.0 > 0.0
                                                || layer.corner_radii.bottom_right.0 > 0.0
                                                || layer.corner_radii.bottom_left.0 > 0.0,
                                        ),
                                    };
                                    let comp_bg = self.create_compositor_bind_group(&comp_params, &prep.target.view);
                                    pass.set_pipeline(&pipe_set.compositor_blend);
                                    pass.set_bind_group(1, &comp_bg, &[]);
                                    pass.draw(0..4, 0..1);
                                }
                            }
                        }
                    }
                }
            }

            let Some(next_batch) = batch_iter.next() else {
                break;
            };

            match next_batch {
                PrimitiveBatch::CompositorLayers(range) => {
                    for idx in range {
                        let layer = &scene.compositor_layers[idx];
                        if layer.backdrop_blur_radius.0 > 0.25 {
                            if let Some(parent_tex) = target_texture {
                                let bx = (layer.bounds.origin.x.0 - origin[0]).floor().max(0.0) as u32;
                                let by = (layer.bounds.origin.y.0 - origin[1]).floor().max(0.0) as u32;
                                let bw = layer.bounds.size.width.0.ceil().max(1.0) as u32;
                                let bh = layer.bounds.size.height.0.ceil().max(1.0) as u32;
                                let copy_w = bw.min((size.width.0 as u32).saturating_sub(bx)).max(1);
                                let copy_h = bh.min((size.height.0 as u32).saturating_sub(by)).max(1);
                                if bx < size.width.0 as u32 && by < size.height.0 as u32 {
                                    let device = Arc::clone(&self.resources.device);
                                    let bd_raw = self.target_pool.acquire(&device, copy_w, copy_h, self.max_texture_size, self.target_format);
                                    encoder.copy_texture_to_texture(
                                        wgpu::TexelCopyTextureInfo {
                                            texture: parent_tex,
                                            mip_level: 0,
                                            origin: wgpu::Origin3d { x: bx, y: by, z: 0 },
                                            aspect: wgpu::TextureAspect::All,
                                        },
                                        wgpu::TexelCopyTextureInfo {
                                            texture: &bd_raw.texture,
                                            mip_level: 0,
                                            origin: wgpu::Origin3d::ZERO,
                                            aspect: wgpu::TextureAspect::All,
                                        },
                                        wgpu::Extent3d {
                                            width: copy_w,
                                            height: copy_h,
                                            depth_or_array_layers: 1,
                                        },
                                    );
                                    self.target_pool.stats.backdrop_captures_executed += 1;
                                    let blur_globals_bg = self.create_pass_globals_bind_group(GlobalParams {
                                        viewport_origin: [0.0, 0.0],
                                        premultiplied_alpha: 1,
                                        ..globals
                                    });
                                    let bd_blurred = self.apply_blur_chain(
                                        encoder,
                                        bd_raw,
                                        copy_w,
                                        copy_h,
                                        layer.backdrop_blur_radius.0,
                                        layer.content_blur_algorithm,
                                        &blur_globals_bg,
                                    );
                                    let tint_rgba = gpui::Rgba::from(layer.backdrop_tint);
                                    let bd_params = CompositorPassParams {
                                        bounds: PodBounds {
                                            origin: [origin[0] + bx as f32, origin[1] + by as f32],
                                            size: [copy_w as f32, copy_h as f32],
                                        },
                                        content_mask: layer.content_mask.bounds.into(),
                                        corner_radii: [
                                            layer.corner_radii.top_left.0,
                                            layer.corner_radii.top_right.0,
                                            layer.corner_radii.bottom_right.0,
                                            layer.corner_radii.bottom_left.0,
                                        ],
                                        transform_row0: [1.0, 0.0],
                                        transform_row1: [0.0, 1.0],
                                        transform_translation: [0.0, 0.0],
                                        uv_offset: [0.0, 0.0],
                                        uv_scale: [
                                            copy_w as f32 / bd_blurred.bucket_width.max(1) as f32,
                                            copy_h as f32 / bd_blurred.bucket_height.max(1) as f32,
                                        ],
                                        tint_color: [tint_rgba.r, tint_rgba.g, tint_rgba.b, tint_rgba.a],
                                        target_size: [viewport_width, viewport_height],
                                        blur_step: [0.0, 0.0],
                                        opacity: 1.0,
                                        blend_mode: 0,
                                        mode: 3,
                                        blur_sigma: 0.0,
                                        clip_bounds: layer.bounds.into(),
                                        backdrop_has_tint: u32::from(tint_rgba.a > 0.001),
                                        has_rounded_clip: u32::from(
                                            layer.corner_radii.top_left.0 > 0.0
                                                || layer.corner_radii.top_right.0 > 0.0
                                                || layer.corner_radii.bottom_right.0 > 0.0
                                                || layer.corner_radii.bottom_left.0 > 0.0,
                                        ),
                                    };
                                    let bd_bg = self.create_compositor_bind_group(&bd_params, &bd_blurred.view);
                                    let comp_pipe = if offscreen_premul {
                                        &self.resources().offscreen_pipelines.compositor_blend_nodepth
                                    } else {
                                        &self.resources().pipelines.compositor_blend_nodepth
                                    };
                                    self.draw_compositor_quad(
                                        encoder,
                                        target_view,
                                        wgpu::LoadOp::Load,
                                        &globals_bg,
                                        &bd_bg,
                                        comp_pipe,
                                        viewport_width,
                                        viewport_height,
                                    );
                                    self.target_pool.release(bd_blurred);
                                }
                            }
                        }
                        if let Some(ref prep) = prepared_layers[idx] {
                            let comp_params = CompositorPassParams {
                                bounds: PodBounds {
                                    origin: prep.layer_origin,
                                    size: [prep.tex_w as f32, prep.tex_h as f32],
                                },
                                content_mask: layer.content_mask.bounds.into(),
                                corner_radii: [
                                    layer.corner_radii.top_left.0,
                                    layer.corner_radii.top_right.0,
                                    layer.corner_radii.bottom_right.0,
                                    layer.corner_radii.bottom_left.0,
                                ],
                                transform_row0: layer.transform.rotation_scale[0],
                                transform_row1: layer.transform.rotation_scale[1],
                                transform_translation: layer.transform.translation,
                                uv_offset: [0.0, 0.0],
                                uv_scale: [
                                    prep.tex_w as f32 / prep.target.bucket_width.max(1) as f32,
                                    prep.tex_h as f32 / prep.target.bucket_height.max(1) as f32,
                                ],
                                tint_color: [1.0; 4],
                                target_size: [viewport_width, viewport_height],
                                blur_step: [0.0, 0.0],
                                opacity: layer.opacity,
                                blend_mode: layer.blend_mode as u32,
                                mode: 0,
                                blur_sigma: 0.0,
                                clip_bounds: layer.bounds.into(),
                                backdrop_has_tint: 0,
                                has_rounded_clip: u32::from(
                                    layer.corner_radii.top_left.0 > 0.0
                                        || layer.corner_radii.top_right.0 > 0.0
                                        || layer.corner_radii.bottom_right.0 > 0.0
                                        || layer.corner_radii.bottom_left.0 > 0.0,
                                ),
                            };
                            let comp_bg = self.create_compositor_bind_group(&comp_params, &prep.target.view);
                            let comp_pipe = if offscreen_premul {
                                &self.resources().offscreen_pipelines.compositor_blend_nodepth
                            } else {
                                &self.resources().pipelines.compositor_blend_nodepth
                            };
                            self.draw_compositor_quad(
                                encoder,
                                target_view,
                                wgpu::LoadOp::Load,
                                &globals_bg,
                                &comp_bg,
                                comp_pipe,
                                viewport_width,
                                viewport_height,
                            );
                        }
                    }
                }
                other_batch => {
                    let depth_view = if offscreen_premul {
                        &self.offscreen_depth_texture.as_ref().context("offscreen depth missing")?.view
                    } else {
                        &self.depth_texture.as_ref().context("depth texture missing")?.view
                    };
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("scene_pass_continued"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: target_view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            },
                            depth_slice: None,
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: depth_view,
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            }),
                            stencil_ops: None,
                        }),
                        ..Default::default()
                    });
                    pass.set_bind_group(0, &globals_bg, &[]);
                    pass.set_viewport(0.0, 0.0, viewport_width, viewport_height, 0.0, 1.0);
                    pass.set_scissor_rect(0, 0, size.width.0 as u32, size.height.0 as u32);
                    let pipe_set = if offscreen_premul {
                        &self.resources().offscreen_pipelines
                    } else {
                        &self.resources().pipelines
                    };
                    match other_batch {
                        PrimitiveBatch::Quads(range) => {
                            quad_cursor += range.len() as u32;
                            self.draw_instances(&instance_bindings.quads, &pipe_set.quads, instance_range(range), &mut pass);
                        }
                        PrimitiveBatch::Shadows(range) => {
                            self.draw_instances(&instance_bindings.shadows, &pipe_set.shadows, instance_range(range), &mut pass);
                        }
                        PrimitiveBatch::Paths(range) => {
                            let tiles_start = path_tile_cursor;
                            path_tile_cursor += scene.paths[range].iter().map(PaintedPath::tile_count).sum::<usize>();
                            self.draw_instances(&instance_bindings.path_tiles.tiles, &pipe_set.path_tiles, instance_range(tiles_start..path_tile_cursor), &mut pass);
                        }
                        PrimitiveBatch::Underlines(range) => {
                            self.draw_instances(&instance_bindings.underlines, &pipe_set.underlines, instance_range(range), &mut pass);
                        }
                        PrimitiveBatch::MonochromeSprites { texture_id, range } => {
                            self.draw_sprites(&instance_bindings.monochrome_sprites, texture_id, &pipe_set.mono_sprites, instance_range(range), &mut pass)?;
                        }
                        PrimitiveBatch::SubpixelSprites { texture_id, range } => {
                            self.draw_sprites(&instance_bindings.subpixel_sprites, texture_id, pipe_set.subpixel_sprites.as_ref().unwrap_or(&pipe_set.mono_sprites), instance_range(range), &mut pass)?;
                        }
                        PrimitiveBatch::PolychromeSprites { texture_id, range } => {
                            self.draw_sprites(&instance_bindings.polychrome_sprites, texture_id, &pipe_set.poly_sprites, instance_range(range), &mut pass)?;
                        }
                        PrimitiveBatch::Surfaces(_) | PrimitiveBatch::CompositorLayers(_) => {}
                    }
                }
            }
        }

        for item in prepared_layers.into_iter().flatten() {
            self.target_pool.release(item.target);
        }
        Ok(())
    }

    fn record_frame(
        &mut self,
        scene: &Scene,
        frame_view: &wgpu::TextureView,
        size: Size<DevicePixels>,
        clear_color: wgpu::Color,
    ) -> Result<wgpu::SubmissionIndex> {
        self.target_pool.begin_frame();
        let mut instance_offset = 0;
        let mut encoder =
            self.resources()
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("main_encoder"),
                });

        if scene.has_backdrop_blur() {
            let device = Arc::clone(&self.resources.device);
            let root_target = self.target_pool.acquire(
                &device,
                size.width.0 as u32,
                size.height.0 as u32,
                self.max_texture_size,
                self.target_format,
            );
            let rt_view = root_target.view.clone();
            self.record_scene_to_target(
                scene,
                &mut encoder,
                Some(&root_target.texture),
                &rt_view,
                size,
                [0.0, 0.0],
                clear_color,
                true,
                &mut instance_offset,
            )?;
            let vw = size.width.0 as f32;
            let vh = size.height.0 as f32;
            let blit_globals = self.create_pass_globals_bind_group(GlobalParams {
                viewport_size: [vw, vh],
                path_paint_base: 0,
                path_curve_base: 0,
                depth_scale: 1.0,
                quad_count: 0,
                premultiplied_alpha: self.resources().pipelines.premultiplied_alpha as u32,
                pad: 0,
                viewport_origin: [0.0, 0.0],
                _pad2: [0, 0],
            });
            let blit_params = CompositorPassParams {
                bounds: PodBounds { origin: [0.0, 0.0], size: [vw, vh] },
                content_mask: PodBounds { origin: [0.0, 0.0], size: [vw, vh] },
                corner_radii: [0.0; 4],
                transform_row0: [1.0, 0.0],
                transform_row1: [0.0, 1.0],
                transform_translation: [0.0, 0.0],
                uv_offset: [0.0, 0.0],
                uv_scale: [
                    vw / root_target.bucket_width.max(1) as f32,
                    vh / root_target.bucket_height.max(1) as f32,
                ],
                tint_color: [1.0; 4],
                target_size: [vw, vh],
                blur_step: [0.0, 0.0],
                opacity: 1.0,
                blend_mode: 0,
                mode: 4,
                blur_sigma: 0.0,
                clip_bounds: PodBounds { origin: [0.0, 0.0], size: [vw, vh] },
                backdrop_has_tint: 0,
                has_rounded_clip: 0,
            };
            let blit_bg = self.create_compositor_bind_group(&blit_params, &root_target.view);
            self.draw_compositor_quad(
                &mut encoder,
                frame_view,
                wgpu::LoadOp::Clear(clear_color),
                &blit_globals,
                &blit_bg,
                &self.resources().pipelines.compositor_replace,
                vw,
                vh,
            );
            self.target_pool.release(root_target);
        } else {
            self.record_scene_to_target(
                scene,
                &mut encoder,
                None,
                frame_view,
                size,
                [0.0, 0.0],
                clear_color,
                false,
                &mut instance_offset,
            )?;
        }

        self.target_pool.trim_idle(8);
        let submission = self
            .resources()
            .queue
            .submit(std::iter::once(encoder.finish()));
        Ok(submission)
    }"""

    src = replace_once(src, old_record, new_record, "wgpu_renderer record_frame")

    # Add compositor_stats accessor on WgpuHeadlessRenderer too
    src = replace_once(
        src,
        "impl WgpuHeadlessRenderer {",
        "impl WgpuHeadlessRenderer {\n    pub fn compositor_stats(&self) -> WgpuCompositorStats {\n        self.core.target_pool.stats\n    }",
        "wgpu_renderer WgpuHeadlessRenderer::compositor_stats",
    )

    # Note: headless depth fallback in Continued passes uses non-transient depth when backdrop blur exists (handled by root_target).
    # Also ensure headless readback/target doesn't break when opaque clear happens:
    src = replace_once(
        src,
        "    pub fn draw(&mut self, scene: &Scene) -> bool {",
        "    // Ensures headless and windowed renderers share compositor & blur paths\n    pub fn draw(&mut self, scene: &Scene) -> bool {",
        "wgpu_renderer draw marker",
    )

    path.write_text(src, encoding="utf-8")
    return True


def patch_metal_renderer(path: Path) -> bool:
    if not path.is_file():
        return False
    src = path.read_text(encoding="utf-8")
    if MARKER in src:
        return False
    src = replace_once(
        src,
        "                PrimitiveBatch::SubpixelSprites { .. } => unreachable!(),",
        f"                PrimitiveBatch::SubpixelSprites {{ .. }} => unreachable!(),\n                PrimitiveBatch::CompositorLayers(_) => {{ /* {MARKER}: handled via gpui_wgpu / future Metal shader pass */ }}",
        "metal_renderer PrimitiveBatch::CompositorLayers",
    )
    path.write_text(src, encoding="utf-8")
    return True


def patch_directx_renderer(path: Path) -> bool:
    if not path.is_file():
        return False
    src = path.read_text(encoding="utf-8")
    if MARKER in src:
        return False
    src = replace_once(
        src,
        "                PrimitiveBatch::Surfaces(range) => self.draw_surfaces(&scene.surfaces[range]),",
        f"                PrimitiveBatch::Surfaces(range) => self.draw_surfaces(&scene.surfaces[range]),\n                PrimitiveBatch::CompositorLayers(_) => Ok(()), // {MARKER}: handled via gpui_wgpu / future DX11 shader pass",
        "directx_renderer PrimitiveBatch::CompositorLayers",
    )
    path.write_text(src, encoding="utf-8")
    return True


def patch_zed_compositor(zed_root: Path) -> bool:
    changed = False
    changed |= patch_gpui_scene(zed_root / "crates" / "gpui" / "src" / "scene.rs")
    changed |= patch_gpui_window(zed_root / "crates" / "gpui" / "src" / "window.rs")
    changed |= patch_wgsl_shaders(zed_root / "crates" / "gpui_wgpu" / "src" / "shaders.wgsl")
    changed |= patch_wgpu_renderer(zed_root / "crates" / "gpui_wgpu" / "src" / "wgpu_renderer.rs")
    changed |= patch_metal_renderer(zed_root / "crates" / "gpui_apple" / "src" / "metal_renderer.rs")
    changed |= patch_directx_renderer(zed_root / "crates" / "gpui_windows" / "src" / "directx_renderer.rs")
    return changed


def main() -> None:
    root = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(".zed-source")
    changed = patch_zed_compositor(root)
    print(f"GPUI_COMPOSITOR_PATCH_OK:changed={changed}:root={root}")


if __name__ == "__main__":
    main()
