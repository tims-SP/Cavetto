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
    if new and new in src:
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
        "        self.surfaces.clear();\n        self.compositor_layers.clear();\n        self.animations.clear();\n    }\n\n    /// Returns true if any compositor layer in this scene (or nested layers) requires parent backdrop capture (backdrop blur or Multiply/Screen blending).\n    pub fn needs_backdrop_capture(&self) -> bool {\n        self.compositor_layers.iter().any(|layer| {\n            layer.backdrop_blur_radius.0 > 0.25\n                || layer.blend_mode != CompositorBlendMode::Normal\n                || layer.content.needs_backdrop_capture()\n        })\n    }\n\n    /// Returns the union bounds of all primitives and nested compositor layers in this scene.\n    pub fn content_bounds(&self) -> Option<Bounds<ScaledPixels>> {\n        let mut out: Option<Bounds<ScaledPixels>> = None;\n        let mut join = |b: Bounds<ScaledPixels>| {\n            if !b.is_empty() {\n                out = Some(match out {\n                    Some(prev) => prev.join(&b),\n                    None => b,\n                });\n            }\n        };\n        for p in &self.shadows { join(p.bounds); }\n        for p in &self.quads { join(p.bounds); }\n        for p in &self.paths { join(p.bounds); }\n        for p in &self.underlines { join(p.bounds); }\n        for p in &self.monochrome_sprites { join(p.bounds); }\n        for p in &self.subpixel_sprites { join(p.bounds); }\n        for p in &self.polychrome_sprites { join(p.bounds); }\n        for p in &self.surfaces { join(p.bounds); }\n        for p in &self.compositor_layers { join(p.transformed_bounds); }\n        out",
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
    Auto = 0,
    GaussianSeparable = 1,
    DualKawase = 2,
}}

/// Cross-backend GPU compositor telemetry snapshot recorded per rendered frame.
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CompositorTelemetry {{
    pub backend: u8,
    pub frame_index: u64,
    pub targets_created: u64,
    pub targets_reused: u64,
    pub targets_evicted: u64,
    pub active_pool_bytes: u64,
    pub compositor_layers_drawn: u64,
    pub blur_passes_executed: u64,
    pub backdrop_captures_executed: u64,
    pub last_resolved_blur_algorithm: CompositorBlurAlgorithm,
    pub frame_encode_ms: f64,
}}

static CAVETTO_COMPOSITOR_TELEMETRY: std::sync::Mutex<CompositorTelemetry> =
    std::sync::Mutex::new(CompositorTelemetry {{
        backend: 0,
        frame_index: 0,
        targets_created: 0,
        targets_reused: 0,
        targets_evicted: 0,
        active_pool_bytes: 0,
        compositor_layers_drawn: 0,
        blur_passes_executed: 0,
        backdrop_captures_executed: 0,
        last_resolved_blur_algorithm: CompositorBlurAlgorithm::Auto,
        frame_encode_ms: 0.0,
    }});

static CAVETTO_BLUR_OVERRIDE: std::sync::atomic::AtomicU8 =
    std::sync::atomic::AtomicU8::new(0);

/// Records the latest GPU compositor telemetry frame snapshot.
pub fn record_compositor_telemetry(telemetry: CompositorTelemetry) {{
    if let Ok(mut guard) = CAVETTO_COMPOSITOR_TELEMETRY.lock() {{
        *guard = telemetry;
    }}
}}

/// Returns the latest recorded GPU compositor telemetry frame snapshot.
pub fn latest_compositor_telemetry() -> CompositorTelemetry {{
    CAVETTO_COMPOSITOR_TELEMETRY
        .lock()
        .map(|guard| *guard)
        .unwrap_or_default()
}}

/// Overrides compositor blur kernel selection (`None` restores `Auto`).
pub fn set_compositor_blur_algorithm_override(algo: Option<CompositorBlurAlgorithm>) {{
    let encoded = match algo {{
        None | Some(CompositorBlurAlgorithm::Auto) => 0,
        Some(CompositorBlurAlgorithm::GaussianSeparable) => 1,
        Some(CompositorBlurAlgorithm::DualKawase) => 2,
    }};
    CAVETTO_BLUR_OVERRIDE.store(encoded, std::sync::atomic::Ordering::Relaxed);
}}

/// Returns the active DevTools blur algorithm override, if set.
pub fn compositor_blur_algorithm_override() -> Option<CompositorBlurAlgorithm> {{
    match CAVETTO_BLUR_OVERRIDE.load(std::sync::atomic::Ordering::Relaxed) {{
        1 => Some(CompositorBlurAlgorithm::GaussianSeparable),
        2 => Some(CompositorBlurAlgorithm::DualKawase),
        _ => None,
    }}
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


def _patch_hitbox_clips(src: str) -> str:
    """Upgrade both fresh and cached compositor v1 checkouts."""
    src = replace_once(
        src,
        """    /// Cumulative 2D affine transform applied to this hitbox.
    pub transform: TransformationMatrix,
}""",
        """    /// Cumulative 2D affine transform applied to this hitbox.
    pub transform: TransformationMatrix,
    inherited_clip: Option<std::sync::Arc<HitboxClip>>,
}

/// Rectangular mask in the coordinate system of its owning compositor layer.
/// Siblings share all outer masks, including across nested affine transforms.
#[derive(Clone, Debug)]
pub struct HitboxClip {
    bounds: Bounds<Pixels>,
    transform: TransformationMatrix,
    parent: Option<std::sync::Arc<HitboxClip>>,
}

impl HitboxClip {
    /// Tests window coordinates against each mask in its own local space.
    pub fn contains(&self, position: Point<Pixels>) -> bool {
        let mut current = Some(self);
        while let Some(clip) = current {
            if !clip.transform.inverse_apply(position)
                .is_some_and(|point| clip.bounds.contains(&point))
            {
                return false;
            }
            current = clip.parent.as_deref();
        }
        true
    }
}""",
        "window.rs inherited hitbox clip",
    )
    src = replace_once(
        src,
        "            if bounds.contains(&local_position) {",
        """            if bounds.contains(&local_position)
                && hitbox.inherited_clip.as_ref().is_none_or(|clip| clip.contains(position))
            {""",
        "window.rs inherited hit test",
    )
    src = replace_once(
        src,
        "    pub(crate) element_transform_stack: Vec<TransformationMatrix>,",
        "    element_transform_stack: Vec<(TransformationMatrix, std::sync::Arc<HitboxClip>)>,",
        "window.rs transform stack",
    )
    src = replace_once(
        src,
        """        self.element_transform_stack
            .last()
            .copied()
            .unwrap_or_default()
    }""",
        """        self.element_transform_stack
            .last()
            .map(|(transform, _)| *transform)
            .unwrap_or_default()
    }

    /// The clip used by hitboxes inserted at this point during prepaint.
    pub fn hitbox_clip(&self) -> HitboxClip {
        HitboxClip {
            bounds: self.content_mask().bounds,
            transform: self.element_transform(),
            parent: self.element_transform_stack.last().map(|(_, clip)| clip.clone()),
        }
    }""",
        "window.rs hitbox_clip",
    )
    src = replace_once(
        src,
        """        self.element_transform_stack.push(composed);
        let result = f(self);
        self.element_transform_stack.pop();""",
        """        // Match paint_compositor_layer: the parent clip applies after
        // compositing. Intersecting it with untransformed child bounds can
        // both admit clipped clicks and reject children moved into view.
        let clip = std::sync::Arc::new(self.hitbox_clip());
        let masks = std::mem::take(&mut self.content_mask_stack);
        self.element_transform_stack.push((composed, clip));
        let result = f(self);
        self.element_transform_stack.pop();
        self.content_mask_stack = masks;""",
        "window.rs transform mask isolation",
    )
    return replace_once(
        src,
        """            behavior,
            transform,
        };""",
        """            behavior,
            transform,
            inherited_clip: self.element_transform_stack.last().map(|(_, clip)| clip.clone()),
        };""",
        "window.rs insert_hitbox clip",
    )


def patch_gpui_window(path: Path) -> bool:
    src = path.read_text(encoding="utf-8")
    if MARKER in src:
        if "pub struct HitboxClip" in src:
            return False
        path.write_text(_patch_hitbox_clips(src), encoding="utf-8")
        return True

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
            content_blur_algorithm: CompositorBlurAlgorithm::Auto,
            backdrop_blur_radius: px(0.0),
            backdrop_tint: Hsla::transparent_black(),
            blend_mode: CompositorBlendMode::Normal,
            clip_to_bounds: false,
        }
    }
}
"""
    path.write_text(_patch_hitbox_clips(src), encoding="utf-8")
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
    bd_origin: vec2<f32>,
    bd_inv_bucket: vec2<f32>,
    bd_max_uv: vec2<f32>,
    _pad_bd: vec2<u32>,
}

@group(1) @binding(0) var<uniform> comp_params: CompositorPassParams;
@group(1) @binding(1) var t_compositor: texture_2d<f32>;
@group(1) @binding(2) var s_compositor: sampler;
@group(1) @binding(3) var t_backdrop: texture_2d<f32>;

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
        discard;
    }

    var coverage = 1.0;
    if (comp_params.has_rounded_clip != 0u) {
        let sdf = quad_sdf(input.local_pos, comp_params.clip_bounds, comp_params.corner_radii);
        coverage = saturate(0.5 - sdf);
    }
    if (coverage <= 0.0) {
        discard;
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

    // mode 0: composite isolated layer with group opacity & optional dual-source blend_mode
    let src = texel * (comp_params.opacity * coverage);
    if (comp_params.blend_mode == 1u || comp_params.blend_mode == 2u) {
        let frag_pos = frag_position(input.position);
        let bd_uv = clamp(
            (frag_pos - comp_params.bd_origin) * comp_params.bd_inv_bucket,
            vec2<f32>(0.0),
            comp_params.bd_max_uv,
        );
        let dst = textureSampleLevel(t_backdrop, s_compositor, bd_uv, 0.0);
        let out_a = src.a + dst.a * (1.0 - src.a);
        var out_rgb: vec3<f32>;
        if (comp_params.blend_mode == 1u) {
            // CSS Compositing Level 1 premultiplied Multiply:
            // Co = Cs * (1 - ab) + Cb * (1 - as) + Cs * Cb
            out_rgb = src.rgb * (1.0 - dst.a) + dst.rgb * (1.0 - src.a) + src.rgb * dst.rgb;
        } else {
            // CSS Compositing Level 1 premultiplied Screen:
            // Co = Cs + Cb - Cs * Cb
            out_rgb = src.rgb + dst.rgb - src.rgb * dst.rgb;
        }
        return compositor_output_color(vec4<f32>(out_rgb, out_a));
    }
    return compositor_output_color(src);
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
        "use gpui::{\n    AtlasTextureId, Bounds, CompositorBlendMode, CompositorBlurAlgorithm, CompositorTelemetry,\n    DevicePixels, GpuSpecs, PaintedPath, PrimitiveBatch, ScaledPixels, Scene, Size,\n    get_gamma_correction_ratios, quad_depth, quad_depth_scale,\n};",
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
    bd_origin: [f32; 2],
    bd_inv_bucket: [f32; 2],
    bd_max_uv: [f32; 2],
    _pad_bd: [u32; 2],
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
    dummy_backdrop_view: wgpu::TextureView,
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
    last_resolved_blur_algorithm: CompositorBlurAlgorithm,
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
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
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
        );
        let dummy_backdrop_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("compositor_dummy_backdrop"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: target_format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            dummy_backdrop_tex.as_image_copy(),
            &[0u8, 0, 0, 0],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let dummy_backdrop_view =
            dummy_backdrop_tex.create_view(&wgpu::TextureViewDescriptor::default());""",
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
                dummy_backdrop_view,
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
            last_resolved_blur_algorithm: CompositorBlurAlgorithm::Auto,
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
        backdrop_view: Option<&wgpu::TextureView>,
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
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(
                        backdrop_view.unwrap_or(&resources.dummy_backdrop_view),
                    ),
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

    fn resolve_blur_algorithm(
        &mut self,
        requested: CompositorBlurAlgorithm,
        radius_px: f32,
        width: u32,
        height: u32,
    ) -> CompositorBlurAlgorithm {
        let effective = gpui::compositor_blur_algorithm_override().unwrap_or(requested);
        let resolved = match effective {
            CompositorBlurAlgorithm::Auto => {
                let area = u64::from(width) * u64::from(height);
                if radius_px > 8.0 || (radius_px > 4.0 && area >= 262_144) {
                    CompositorBlurAlgorithm::DualKawase
                } else {
                    CompositorBlurAlgorithm::GaussianSeparable
                }
            }
            explicit => explicit,
        };
        self.last_resolved_blur_algorithm = resolved;
        resolved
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
        let resolved_algorithm =
            self.resolve_blur_algorithm(algorithm, radius_px, src_width, src_height);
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
            bd_origin: [0.0, 0.0],
            bd_inv_bucket: [0.0, 0.0],
            bd_max_uv: [0.0, 0.0],
            _pad_bd: [0, 0],
        };

        let mut current = src_target;
        let mut cur_w = src_width;
        let mut cur_h = src_height;

        match resolved_algorithm {
            CompositorBlurAlgorithm::Auto | CompositorBlurAlgorithm::GaussianSeparable => {
                let tw = cur_w as f32;
                let th = cur_h as f32;
                let dst_h = self.target_pool.acquire(&device, cur_w, cur_h, max_tex, fmt);
                let step = [1.0 / current.bucket_width as f32, 1.0 / current.bucket_height as f32];
                let cur_uv = [cur_w as f32 / current.bucket_width as f32, cur_h as f32 / current.bucket_height as f32];
                let bg_h = self.create_compositor_bind_group(&make_blur_params(1, radius_px, step, cur_uv, tw, th), &current.view, None);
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
                let bg_v = self.create_compositor_bind_group(&make_blur_params(2, radius_px, step_v, h_uv, tw, th), &dst_h.view, None);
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
                    let bg = self.create_compositor_bind_group(&make_blur_params(5, radius_px, step, cur_uv, next_w as f32, next_h as f32), &current.view, None);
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
                    let bg = self.create_compositor_bind_group(&make_blur_params(6, radius_px, step, cur_uv, target_w as f32, target_h as f32), &current.view, None);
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
                        if scene.compositor_layers[r.clone()].iter().any(|l| {
                            l.backdrop_blur_radius.0 > 0.25
                                || l.blend_mode != CompositorBlendMode::Normal
                        }) {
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
                                        bd_origin: [0.0, 0.0],
                                        bd_inv_bucket: [0.0, 0.0],
                                        bd_max_uv: [0.0, 0.0],
                                        _pad_bd: [0, 0],
                                    };
                                    let comp_bg = self.create_compositor_bind_group(&comp_params, &prep.target.view, None);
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
                                        bd_origin: [0.0, 0.0],
                                        bd_inv_bucket: [0.0, 0.0],
                                        bd_max_uv: [0.0, 0.0],
                                        _pad_bd: [0, 0],
                                    };
                                    let bd_bg = self.create_compositor_bind_group(&bd_params, &bd_blurred.view, None);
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
                            let needs_blend_capture =
                                layer.blend_mode != CompositorBlendMode::Normal;
                            let mut bd_blend_target: Option<(PooledRenderTarget, [f32; 2], [f32; 2], [f32; 2])> = None;
                            if needs_blend_capture {
                                if let Some(parent_tex) = target_texture {
                                    let max_w = size.width.0.max(0) as u32;
                                    let max_h = size.height.0.max(0) as u32;
                                    let cb = layer.transformed_bounds;
                                    let b_left = (cb.origin.x.0 - origin[0]).floor().clamp(0.0, max_w as f32) as u32;
                                    let b_top = (cb.origin.y.0 - origin[1]).floor().clamp(0.0, max_h as f32) as u32;
                                    let b_right = (cb.bottom_right().x.0 - origin[0]).ceil().clamp(0.0, max_w as f32) as u32;
                                    let b_bottom = (cb.bottom_right().y.0 - origin[1]).ceil().clamp(0.0, max_h as f32) as u32;
                                    let copy_w = b_right.saturating_sub(b_left);
                                    let copy_h = b_bottom.saturating_sub(b_top);
                                    if copy_w > 0 && copy_h > 0 {
                                        let device = Arc::clone(&self.resources.device);
                                        let bd_tex = self.target_pool.acquire(&device, copy_w, copy_h, self.max_texture_size, self.target_format);
                                        encoder.copy_texture_to_texture(
                                            wgpu::TexelCopyTextureInfo {
                                                texture: parent_tex,
                                                mip_level: 0,
                                                origin: wgpu::Origin3d { x: b_left, y: b_top, z: 0 },
                                                aspect: wgpu::TextureAspect::All,
                                            },
                                            wgpu::TexelCopyTextureInfo {
                                                texture: &bd_tex.texture,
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
                                        let bw_f = bd_tex.bucket_width.max(1) as f32;
                                        let bh_f = bd_tex.bucket_height.max(1) as f32;
                                        let bd_orig = [origin[0] + b_left as f32, origin[1] + b_top as f32];
                                        let bd_inv = [1.0 / bw_f, 1.0 / bh_f];
                                        let bd_max = [(copy_w as f32 - 0.5).max(0.0) / bw_f, (copy_h as f32 - 0.5).max(0.0) / bh_f];
                                        bd_blend_target = Some((bd_tex, bd_orig, bd_inv, bd_max));
                                    }
                                }
                            }
                            let (bd_origin, bd_inv_bucket, bd_max_uv, use_replace) = match bd_blend_target {
                                Some((_, orig, inv, mx)) => (orig, inv, mx, true),
                                None => ([0.0, 0.0], [0.0, 0.0], [0.0, 0.0], false),
                            };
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
                                blend_mode: if use_replace { layer.blend_mode as u32 } else { 0 },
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
                                bd_origin,
                                bd_inv_bucket,
                                bd_max_uv,
                                _pad_bd: [0, 0],
                            };
                            let comp_bg = self.create_compositor_bind_group(
                                &comp_params,
                                &prep.target.view,
                                bd_blend_target.as_ref().map(|(t, _, _, _)| &t.view),
                            );
                            let comp_pipe = if use_replace {
                                if offscreen_premul {
                                    &self.resources().offscreen_pipelines.compositor_replace
                                } else {
                                    &self.resources().pipelines.compositor_replace
                                }
                            } else if offscreen_premul {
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
                            if let Some((bd_tex, _, _, _)) = bd_blend_target {
                                self.target_pool.release(bd_tex);
                            }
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
        #[cfg(not(target_family = "wasm"))]
        let encode_start = std::time::Instant::now();
        self.target_pool.begin_frame();
        let mut instance_offset = 0;
        let mut encoder =
            self.resources()
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("main_encoder"),
                });

        if scene.needs_backdrop_capture() {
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
                bd_origin: [0.0, 0.0],
                bd_inv_bucket: [0.0, 0.0],
                bd_max_uv: [0.0, 0.0],
                _pad_bd: [0, 0],
            };
            let blit_bg = self.create_compositor_bind_group(&blit_params, &root_target.view, None);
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
        #[cfg(not(target_family = "wasm"))]
        let frame_encode_ms = encode_start.elapsed().as_secs_f64() * 1000.0;
        #[cfg(target_family = "wasm")]
        let frame_encode_ms = 0.0;
        let stats = self.target_pool.stats;
        gpui::record_compositor_telemetry(CompositorTelemetry {
            backend: 1,
            frame_index: self.target_pool.frame_epoch,
            targets_created: stats.targets_created,
            targets_reused: stats.targets_reused,
            targets_evicted: stats.targets_evicted,
            active_pool_bytes: stats.active_pool_bytes,
            compositor_layers_drawn: stats.compositor_layers_drawn,
            blur_passes_executed: stats.blur_passes_executed,
            backdrop_captures_executed: stats.backdrop_captures_executed,
            last_resolved_blur_algorithm: self.last_resolved_blur_algorithm,
            frame_encode_ms,
        });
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


def patch_windows_build_rs(path: Path) -> bool:
    if not path.is_file():
        return False
    src = path.read_text(encoding="utf-8")
    if MARKER in src:
        return False
    src = replace_once(
        src,
        """        let modules = [
            "quad",
            "opaque_quad",
            "shadow",
            "path_tile",
            "underline",
            "monochrome_sprite",
            "subpixel_sprite",
            "polychrome_sprite",
        ];""",
        f"""        // {MARKER}
        let modules = [
            "quad",
            "opaque_quad",
            "shadow",
            "path_tile",
            "underline",
            "monochrome_sprite",
            "subpixel_sprite",
            "polychrome_sprite",
            "compositor",
        ];""",
        "gpui_windows/build.rs modules",
    )
    path.write_text(src, encoding="utf-8")
    return True


def patch_hlsl_shaders(path: Path) -> bool:
    if not path.is_file():
        return False
    src = path.read_text(encoding="utf-8")
    if MARKER in src:
        return False

    replacements = [
        (
            "    uint is_bgr;\n    float depth_scale;\n    uint2 global_pad;\n};",
            f"    uint is_bgr;\n    float depth_scale;\n    float2 global_viewport_origin; // {MARKER}\n}};",
            "shaders.hlsl GlobalParams",
        ),
        (
            "float4 to_device_position_impl(float2 position) {\n    float2 device_position = position / global_viewport_size * float2(2.0, -2.0) + float2(-1.0, 1.0);\n    return float4(device_position, 0., 1.);\n}",
            """float2 frag_position(float4 pos) {
    return pos.xy + global_viewport_origin;
}

float4 to_device_position_impl(float2 position) {
    float2 device_position = (position - global_viewport_origin) / global_viewport_size * float2(2.0, -2.0) + float2(-1.0, 1.0);
    return float4(device_position, 0., 1.);
}""",
            "shaders.hlsl to_device_position_impl",
        ),
        (
            "float4 to_device_position_transformed(float2 unit_vertex, Bounds bounds,\n                                      TransformationMatrix transformation) {\n    float2 position = unit_vertex * bounds.size + bounds.origin;\n    float2 transformed = mul(position, transformation.rotation_scale) + transformation.translation;\n    float2 device_position = transformed / global_viewport_size * float2(2.0, -2.0) + float2(-1.0, 1.0);\n    return float4(device_position, 0.0, 1.0);\n}",
            "float4 to_device_position_transformed(float2 unit_vertex, Bounds bounds,\n                                      TransformationMatrix transformation) {\n    float2 position = unit_vertex * bounds.size + bounds.origin;\n    float2 transformed = mul(position, transformation.rotation_scale) + transformation.translation;\n    float2 device_position = (transformed - global_viewport_origin) / global_viewport_size * float2(2.0, -2.0) + float2(-1.0, 1.0);\n    return float4(device_position, 0.0, 1.0);\n}",
            "shaders.hlsl to_device_position_transformed",
        ),
        (
            "    Quad quad = quads[input.quad_id];\n    float4 background =\n        background_color(input.background, quad.background, quad.bounds, input.position.xy);\n    bool unrounded = !has_rounded_corners(quad.corner_radii);\n\n    float2 size = quad.bounds.size;\n    float2 half_size = size / 2.;\n    float2 the_point = input.position.xy - quad.bounds.origin;",
            "    float2 frag_pos = frag_position(input.position);\n    Quad quad = quads[input.quad_id];\n    float4 background =\n        background_color(input.background, quad.background, quad.bounds, frag_pos);\n    bool unrounded = !has_rounded_corners(quad.corner_radii);\n\n    float2 size = quad.bounds.size;\n    float2 half_size = size / 2.;\n    float2 the_point = frag_pos - quad.bounds.origin;",
            "shaders.hlsl quad_fragment",
        ),
        (
            "    if (shadow.blur_radius == 0.) {\n        float distance = quad_sdf(input.position.xy, shadow.shape_bounds, shadow.shape_corner_radii);\n        alpha = saturate(0.5 - distance);\n    } else {\n        float2 center = shadow.shape_bounds.origin + shadow.shape_bounds.size / 2.;\n        alpha = blurred_rounded_rect(input.position.xy - center, input.blur);\n    }\n\n    if (shadow.inset != 0u) {\n        // The inset shadow is the complement of the (blurred) hole rect, clipped to the element.\n        // `saturate(0.5 - d)` gives a 1-pixel antialiased edge: d <= -0.5 -> 1, d >= 0.5 -> 0.\n        alpha = 1.0 - alpha;\n        float element_distance = quad_sdf(input.position.xy, shadow.bounds, shadow.corner_radii);",
            "    float2 frag_pos = frag_position(input.position);\n    if (shadow.blur_radius == 0.) {\n        float distance = quad_sdf(frag_pos, shadow.shape_bounds, shadow.shape_corner_radii);\n        alpha = saturate(0.5 - distance);\n    } else {\n        float2 center = shadow.shape_bounds.origin + shadow.shape_bounds.size / 2.;\n        alpha = blurred_rounded_rect(frag_pos - center, input.blur);\n    }\n\n    if (shadow.inset != 0u) {\n        // The inset shadow is the complement of the (blurred) hole rect, clipped to the element.\n        // `saturate(0.5 - d)` gives a 1-pixel antialiased edge: d <= -0.5 -> 1, d >= 0.5 -> 0.\n        alpha = 1.0 - alpha;\n        float element_distance = quad_sdf(frag_pos, shadow.bounds, shadow.corner_radii);",
            "shaders.hlsl shadow_fragment",
        ),
        (
            "float4 path_tile_fragment(PathTileFragmentInput input): SV_Target {\n    float2 center = floor(input.position.xy) + 0.5;",
            "float4 path_tile_fragment(PathTileFragmentInput input): SV_Target {\n    float2 frag_pos = frag_position(input.position);\n    float2 center = floor(frag_pos) + 0.5;",
            "shaders.hlsl path_tile_fragment center",
        ),
        (
            "    float4 color =\n        background_color(input.background, paint.color, paint.bounds, input.position.xy);",
            "    float4 color =\n        background_color(input.background, paint.color, paint.bounds, frag_pos);",
            "shaders.hlsl path_tile_fragment bg",
        ),
        (
            "    float2 st = ((input.position.xy - origin) / underline.bounds.size.y) - float2(0., 0.5);",
            "    float2 st = ((frag_position(input.position) - origin) / underline.bounds.size.y) - float2(0., 0.5);",
            "shaders.hlsl underline_fragment",
        ),
        (
            "    float distance = quad_sdf(input.position.xy, sprite.bounds, sprite.corner_radii);",
            "    float distance = quad_sdf(frag_position(input.position), sprite.bounds, sprite.corner_radii);",
            "shaders.hlsl polychrome_sprite_fragment",
        ),
    ]
    for old, new, lbl in replacements:
        src = replace_once(src, old, new, lbl)

    compositor_hlsl = """
// --- cavetto compositor & blur passes (DirectX 11) --- //

cbuffer CompositorPassParams: register(b2) {
    float4 comp_bounds;          // xy = origin, zw = size
    float4 comp_content_mask;    // xy = origin, zw = size
    float4 comp_corner_radii;    // tl, tr, br, bl
    float4 comp_transform_rows;  // xy = row0, zw = row1
    float4 comp_trans_uv_off;    // xy = translation, zw = uv_offset
    float4 comp_uv_opacity_blur; // xy = uv_scale, z = opacity, w = blur_sigma
    float4 comp_tint_color;
    float4 comp_target_blur_step;// xy = target_size, zw = blur_step
    float4 comp_clip_bounds;     // xy = origin, zw = size
    uint4  comp_flags;           // x = blend_mode, y = mode, z = backdrop_has_tint, w = has_rounded_clip
    float4 comp_bd_geom;         // xy = bd_origin, zw = bd_inv_bucket
    float4 comp_bd_max_uv_pad;   // xy = bd_max_uv
};

Texture2D<float4> t_backdrop: register(t2);

struct CompositorVarying {
    float4 position: SV_Position;
    float2 local_pos: TEXCOORD0;
    float2 world_pos: TEXCOORD1;
    float2 uv: TEXCOORD2;
};

CompositorVarying compositor_vertex(uint vertex_id: SV_VertexID) {
    float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
    float2 local_pos = comp_bounds.xy + unit_vertex * comp_bounds.zw;

    float2 world_pos = local_pos;
    if (comp_flags.y == 0u) {
        world_pos = float2(
            dot(comp_transform_rows.xy, local_pos),
            dot(comp_transform_rows.zw, local_pos)
        ) + comp_trans_uv_off.xy;
    }

    float2 device_pos = (world_pos - global_viewport_origin) / comp_target_blur_step.xy * float2(2.0, -2.0) + float2(-1.0, 1.0);

    CompositorVarying output;
    output.position = float4(device_pos, 0.0, 1.0);
    output.local_pos = local_pos;
    output.world_pos = world_pos;
    output.uv = comp_trans_uv_off.zw + unit_vertex * comp_uv_opacity_blur.xy;
    return output;
}

float4 compositor_gaussian_blur(float2 uv, float2 step_vec, float sigma, float2 max_uv) {
    float s = max(sigma, 0.5);
    float4 acc = float4(0.0, 0.0, 0.0, 0.0);
    float w_sum = 0.0;
    [unroll]
    for (int i = -4; i <= 4; i++) {
        float fi = float(i);
        float w = exp(-0.5 * (fi * fi) / (s * s * 0.25 + 1.0));
        float2 sample_uv = clamp(uv + step_vec * fi * max(s / 2.5, 1.0), float2(0.0, 0.0), max_uv);
        acc += t_sprite.SampleLevel(s_sprite, sample_uv, 0.0) * w;
        w_sum += w;
    }
    return acc / max(w_sum, 1e-5);
}

float4 compositor_kawase_sample(float2 uv, float2 halfpixel, bool is_upsample, float2 max_uv) {
    if (!is_upsample) {
        float4 sum = t_sprite.SampleLevel(s_sprite, clamp(uv, float2(0.0, 0.0), max_uv), 0.0) * 4.0;
        sum += t_sprite.SampleLevel(s_sprite, clamp(uv - halfpixel, float2(0.0, 0.0), max_uv), 0.0);
        sum += t_sprite.SampleLevel(s_sprite, clamp(uv + halfpixel, float2(0.0, 0.0), max_uv), 0.0);
        sum += t_sprite.SampleLevel(s_sprite, clamp(uv + float2(halfpixel.x, -halfpixel.y), float2(0.0, 0.0), max_uv), 0.0);
        sum += t_sprite.SampleLevel(s_sprite, clamp(uv - float2(halfpixel.x, -halfpixel.y), float2(0.0, 0.0), max_uv), 0.0);
        return sum / 8.0;
    } else {
        float4 sum = t_sprite.SampleLevel(s_sprite, clamp(uv + float2(-halfpixel.x * 2.0, 0.0), float2(0.0, 0.0), max_uv), 0.0);
        sum += t_sprite.SampleLevel(s_sprite, clamp(uv + float2(-halfpixel.x, halfpixel.y), float2(0.0, 0.0), max_uv), 0.0) * 2.0;
        sum += t_sprite.SampleLevel(s_sprite, clamp(uv + float2(0.0, halfpixel.y * 2.0), float2(0.0, 0.0), max_uv), 0.0);
        sum += t_sprite.SampleLevel(s_sprite, clamp(uv + halfpixel, float2(0.0, 0.0), max_uv), 0.0) * 2.0;
        sum += t_sprite.SampleLevel(s_sprite, clamp(uv + float2(halfpixel.x * 2.0, 0.0), float2(0.0, 0.0), max_uv), 0.0);
        sum += t_sprite.SampleLevel(s_sprite, clamp(uv + float2(halfpixel.x, -halfpixel.y), float2(0.0, 0.0), max_uv), 0.0) * 2.0;
        sum += t_sprite.SampleLevel(s_sprite, clamp(uv + float2(0.0, -halfpixel.y * 2.0), float2(0.0, 0.0), max_uv), 0.0);
        sum += t_sprite.SampleLevel(s_sprite, clamp(uv - halfpixel, float2(0.0, 0.0), max_uv), 0.0) * 2.0;
        return sum / 12.0;
    }
}

float4 compositor_fragment(CompositorVarying input): SV_Target {
    float2 max_uv = max(comp_trans_uv_off.zw + comp_uv_opacity_blur.xy - comp_target_blur_step.zw * 0.5, float2(0.0, 0.0));
    uint mode = comp_flags.y;
    if (mode == 1u) {
        return compositor_gaussian_blur(input.uv, float2(comp_target_blur_step.z, 0.0), comp_uv_opacity_blur.w, max_uv);
    }
    if (mode == 2u) {
        return compositor_gaussian_blur(input.uv, float2(0.0, comp_target_blur_step.w), comp_uv_opacity_blur.w, max_uv);
    }
    if (mode == 5u) {
        return compositor_kawase_sample(input.uv, comp_target_blur_step.zw, false, max_uv);
    }
    if (mode == 6u) {
        return compositor_kawase_sample(input.uv, comp_target_blur_step.zw, true, max_uv);
    }
    if (mode == 4u) {
        return t_sprite.SampleLevel(s_sprite, clamp(input.uv, float2(0.0, 0.0), max_uv), 0.0);
    }

    float2 wp = input.world_pos;
    if (wp.x < comp_content_mask.x
        || wp.y < comp_content_mask.y
        || wp.x > comp_content_mask.x + comp_content_mask.z
        || wp.y > comp_content_mask.y + comp_content_mask.w) {
        discard;
    }

    float coverage = 1.0;
    if (comp_flags.w != 0u) {
        Bounds clip_b;
        clip_b.origin = comp_clip_bounds.xy;
        clip_b.size = comp_clip_bounds.zw;
        Corners cr;
        cr.top_left = comp_corner_radii.x;
        cr.top_right = comp_corner_radii.y;
        cr.bottom_right = comp_corner_radii.z;
        cr.bottom_left = comp_corner_radii.w;
        float sdf = quad_sdf(input.local_pos, clip_b, cr);
        coverage = saturate(0.5 - sdf);
    }
    if (coverage <= 0.0) {
        discard;
    }

    float4 texel = t_sprite.SampleLevel(s_sprite, clamp(input.uv, float2(0.0, 0.0), float2(1.0, 1.0)), 0.0);

    if (mode == 3u) {
        if (comp_flags.z != 0u) {
            float ta = comp_tint_color.a;
            float4 tint_premul = float4(comp_tint_color.rgb * ta, ta);
            texel = float4(tint_premul.rgb + texel.rgb * (1.0 - ta), ta + texel.a * (1.0 - ta));
        }
        return texel * coverage;
    }

    float4 src = texel * (comp_uv_opacity_blur.z * coverage);
    uint blend_mode = comp_flags.x;
    if (blend_mode == 1u || blend_mode == 2u) {
        float2 frag_pos = frag_position(input.position);
        float2 bd_uv = clamp(
            (frag_pos - comp_bd_geom.xy) * comp_bd_geom.zw,
            float2(0.0, 0.0),
            comp_bd_max_uv_pad.xy
        );
        float4 dst = t_backdrop.SampleLevel(s_sprite, bd_uv, 0.0);
        float out_a = src.a + dst.a * (1.0 - src.a);
        float3 out_rgb;
        if (blend_mode == 1u) {
            out_rgb = src.rgb * (1.0 - dst.a) + dst.rgb * (1.0 - src.a) + src.rgb * dst.rgb;
        } else {
            out_rgb = src.rgb + dst.rgb - src.rgb * dst.rgb;
        }
        return float4(out_rgb, out_a);
    }
    return src;
}
"""
    src = src + compositor_hlsl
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
        "use gpui::*;",
        f"// {MARKER}\nuse gpui::*;\nuse std::time::Instant;",
        "directx_renderer imports",
    )

    src = replace_once(
        src,
        """pub(crate) struct DirectXRenderer {
    hwnd: HWND,
    atlas: Arc<DirectXAtlas>,
    devices: Option<DirectXRendererDevices>,
    resources: Option<DirectXResources>,
    globals: DirectXGlobalElements,
    pipelines: DirectXRenderPipelines,
    direct_composition: Option<DirectComposition>,
    font_info: &'static FontInfo,

    width: u32,
    height: u32,""",
        """#[derive(Clone, Copy, Debug, Default)]
pub struct Dx11CompositorStats {
    pub targets_created: u64,
    pub targets_reused: u64,
    pub targets_evicted: u64,
    pub active_pool_bytes: u64,
    pub compositor_layers_drawn: u64,
    pub blur_passes_executed: u64,
    pub backdrop_captures_executed: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CompositorPassParams {
    bounds_origin: [f32; 2],
    bounds_size: [f32; 2],
    content_mask_origin: [f32; 2],
    content_mask_size: [f32; 2],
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
    clip_origin: [f32; 2],
    clip_size: [f32; 2],
    blend_mode: u32,
    mode: u32,
    backdrop_has_tint: u32,
    has_rounded_clip: u32,
    bd_origin: [f32; 2],
    bd_inv_bucket: [f32; 2],
    bd_max_uv: [f32; 2],
    _pad_bd: [u32; 2],
}

const _: () = assert!(std::mem::size_of::<CompositorPassParams>() == 192);

struct Dx11PooledTarget {
    texture: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    srv: ID3D11ShaderResourceView,
    bucket_width: u32,
    bucket_height: u32,
    byte_size: u64,
    last_used_frame: u64,
}

struct Dx11TargetPool {
    entries: Vec<Dx11PooledTarget>,
    total_bytes: u64,
    max_bytes: u64,
    frame_epoch: u64,
    stats: Dx11CompositorStats,
}

impl Dx11TargetPool {
    fn new(max_bytes: u64) -> Self {
        Self {
            entries: Vec::new(),
            total_bytes: 0,
            max_bytes,
            frame_epoch: 0,
            stats: Dx11CompositorStats::default(),
        }
    }

    fn begin_frame(&mut self) {
        self.frame_epoch += 1;
        let current = self.frame_epoch;
        let mut evicted = 0u64;
        let mut i = 0;
        while i < self.entries.len() {
            if current.saturating_sub(self.entries[i].last_used_frame) > 4 {
                let removed = self.entries.swap_remove(i);
                self.total_bytes = self.total_bytes.saturating_sub(removed.byte_size);
                evicted += 1;
            } else {
                i += 1;
            }
        }
        self.stats.targets_evicted += evicted;
        self.stats.active_pool_bytes = self.total_bytes;
    }

    fn acquire(&mut self, device: &ID3D11Device, req_w: u32, req_h: u32) -> Result<Dx11PooledTarget> {
        let bw = req_w.max(1).next_power_of_two().min(4096);
        let bh = req_h.max(1).next_power_of_two().min(4096);
        if let Some(idx) = self
            .entries
            .iter()
            .position(|e| e.bucket_width == bw && e.bucket_height == bh)
        {
            let mut target = self.entries.swap_remove(idx);
            target.last_used_frame = self.frame_epoch;
            self.stats.targets_reused += 1;
            self.stats.active_pool_bytes = self.total_bytes;
            return Ok(target);
        }

        let byte_size = u64::from(bw) * u64::from(bh) * 4;
        while self.total_bytes + byte_size > self.max_bytes && !self.entries.is_empty() {
            let mut oldest_idx = 0;
            for idx in 1..self.entries.len() {
                if self.entries[idx].last_used_frame < self.entries[oldest_idx].last_used_frame {
                    oldest_idx = idx;
                }
            }
            let removed = self.entries.swap_remove(oldest_idx);
            self.total_bytes = self.total_bytes.saturating_sub(removed.byte_size);
            self.stats.targets_evicted += 1;
        }

        let desc = D3D11_TEXTURE2D_DESC {
            Width: bw,
            Height: bh,
            MipLevels: 1,
            ArraySize: 1,
            Format: RENDER_TARGET_FORMAT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut tex: Option<ID3D11Texture2D> = None;
        unsafe { device.CreateTexture2D(&desc, None, Some(&mut tex))? };
        let texture = tex.context("creating DX11 pooled compositor texture")?;
        let mut rtv_opt: Option<ID3D11RenderTargetView> = None;
        unsafe { device.CreateRenderTargetView(&texture, None, Some(&mut rtv_opt))? };
        let rtv = rtv_opt.context("creating DX11 pooled RTV")?;
        let mut srv_opt: Option<ID3D11ShaderResourceView> = None;
        unsafe { device.CreateShaderResourceView(&texture, None, Some(&mut srv_opt))? };
        let srv = srv_opt.context("creating DX11 pooled SRV")?;

        self.total_bytes += byte_size;
        self.stats.targets_created += 1;
        self.stats.active_pool_bytes = self.total_bytes;

        Ok(Dx11PooledTarget {
            texture,
            rtv,
            srv,
            bucket_width: bw,
            bucket_height: bh,
            byte_size,
            last_used_frame: self.frame_epoch,
        })
    }

    fn release(&mut self, mut target: Dx11PooledTarget) {
        target.last_used_frame = self.frame_epoch;
        self.entries.push(target);
        self.stats.active_pool_bytes = self.total_bytes;
    }
}

struct CompositorPipeline {
    vertex: ID3D11VertexShader,
    fragment: ID3D11PixelShader,
    blend_premul: ID3D11BlendState,
    blend_replace: ID3D11BlendState,
    depth_disabled: ID3D11DepthStencilState,
    params_buffer: ID3D11Buffer,
    clamp_sampler: ID3D11SamplerState,
    dummy_backdrop_srv: ID3D11ShaderResourceView,
}

impl CompositorPipeline {
    fn new(device: &ID3D11Device) -> Result<Self> {
        let vertex = {
            let raw = RawShaderBytes::new(ShaderModule::Compositor, ShaderTarget::Vertex)?;
            create_vertex_shader(device, raw.as_bytes())?
        };
        let fragment = {
            let raw = RawShaderBytes::new(ShaderModule::Compositor, ShaderTarget::Fragment)?;
            create_fragment_shader(device, raw.as_bytes())?
        };

        let mut premul_desc = D3D11_BLEND_DESC::default();
        premul_desc.RenderTarget[0].BlendEnable = true.into();
        premul_desc.RenderTarget[0].BlendOp = D3D11_BLEND_OP_ADD;
        premul_desc.RenderTarget[0].BlendOpAlpha = D3D11_BLEND_OP_ADD;
        premul_desc.RenderTarget[0].SrcBlend = D3D11_BLEND_ONE;
        premul_desc.RenderTarget[0].SrcBlendAlpha = D3D11_BLEND_ONE;
        premul_desc.RenderTarget[0].DestBlend = D3D11_BLEND_INV_SRC_ALPHA;
        premul_desc.RenderTarget[0].DestBlendAlpha = D3D11_BLEND_INV_SRC_ALPHA;
        premul_desc.RenderTarget[0].RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8;
        let blend_premul = unsafe {
            let mut st = None;
            device.CreateBlendState(&premul_desc, Some(&mut st))?;
            st.unwrap()
        };
        let blend_replace = create_opaque_blend_state(device)?;

        let stencil_op = D3D11_DEPTH_STENCILOP_DESC {
            StencilFailOp: D3D11_STENCIL_OP_KEEP,
            StencilDepthFailOp: D3D11_STENCIL_OP_KEEP,
            StencilPassOp: D3D11_STENCIL_OP_KEEP,
            StencilFunc: D3D11_COMPARISON_ALWAYS,
        };
        let ds_desc = D3D11_DEPTH_STENCIL_DESC {
            DepthEnable: false.into(),
            DepthWriteMask: D3D11_DEPTH_WRITE_MASK_ZERO,
            DepthFunc: D3D11_COMPARISON_ALWAYS,
            StencilEnable: false.into(),
            StencilReadMask: 0,
            StencilWriteMask: 0,
            FrontFace: stencil_op,
            BackFace: stencil_op,
        };
        let depth_disabled = unsafe {
            let mut st = None;
            device.CreateDepthStencilState(&ds_desc, Some(&mut st))?;
            st.unwrap()
        };

        let params_buffer = create_constant_buffer::<CompositorPassParams>(device)?
            .context("creating compositor params constant buffer")?;

        let samp_desc = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            MipLODBias: 0.0,
            MaxAnisotropy: 1,
            ComparisonFunc: D3D11_COMPARISON_ALWAYS,
            BorderColor: [0.0; 4],
            MinLOD: 0.0,
            MaxLOD: D3D11_FLOAT32_MAX,
        };
        let clamp_sampler = unsafe {
            let mut s = None;
            device.CreateSamplerState(&samp_desc, Some(&mut s))?;
            s.unwrap()
        };

        let zero_pixel = [0u8; 4];
        let sub = D3D11_SUBRESOURCE_DATA {
            pSysMem: zero_pixel.as_ptr().cast(),
            SysMemPitch: 4,
            SysMemSlicePitch: 4,
        };
        let tex_desc = D3D11_TEXTURE2D_DESC {
            Width: 1,
            Height: 1,
            MipLevels: 1,
            ArraySize: 1,
            Format: RENDER_TARGET_FORMAT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let dummy_tex = unsafe {
            let mut t = None;
            device.CreateTexture2D(&tex_desc, Some(&sub), Some(&mut t))?;
            t.unwrap()
        };
        let dummy_backdrop_srv = unsafe {
            let mut v = None;
            device.CreateShaderResourceView(&dummy_tex, None, Some(&mut v))?;
            v.unwrap()
        };

        Ok(Self {
            vertex,
            fragment,
            blend_premul,
            blend_replace,
            depth_disabled,
            params_buffer,
            clamp_sampler,
            dummy_backdrop_srv,
        })
    }
}

pub(crate) struct DirectXRenderer {
    hwnd: HWND,
    atlas: Arc<DirectXAtlas>,
    devices: Option<DirectXRendererDevices>,
    resources: Option<DirectXResources>,
    globals: DirectXGlobalElements,
    pipelines: DirectXRenderPipelines,
    direct_composition: Option<DirectComposition>,
    font_info: &'static FontInfo,
    target_pool: Dx11TargetPool,
    offscreen_depth: Option<(u32, u32, ID3D11Texture2D, Option<ID3D11DepthStencilView>)>,
    last_resolved_blur_algorithm: CompositorBlurAlgorithm,

    width: u32,
    height: u32,""",
        "directx_renderer struct and target pool",
    )

    src = replace_once(
        src,
        """struct DirectXResources {
    // Direct3D rendering objects
    swap_chain: IDXGISwapChain1,""",
        """struct DirectXResources {
    // Direct3D rendering objects
    swap_chain: Option<IDXGISwapChain1>,""",
        "directx_renderer DirectXResources swap_chain option",
    )

    src = replace_once(
        src,
        """    mono_sprites: PipelineState<MonochromeSprite>,
    subpixel_sprites: PipelineState<SubpixelSprite>,
    poly_sprites: PipelineState<PolychromeSprite>,
}""",
        """    mono_sprites: PipelineState<MonochromeSprite>,
    subpixel_sprites: PipelineState<SubpixelSprite>,
    poly_sprites: PipelineState<PolychromeSprite>,
    compositor_pipeline: CompositorPipeline,
}""",
        "directx_renderer DirectXRenderPipelines field",
    )

    src = replace_once(
        src,
        """        let direct_composition = if disable_direct_composition {
            None
        } else {
            let composition = DirectComposition::new(devices.dxgi_device.as_ref().unwrap(), hwnd)
                .context("Creating DirectComposition")?;
            composition
                .set_swap_chain(&resources.swap_chain)
                .context("Setting swap chain for DirectComposition")?;
            Some(composition)
        };

        Ok(DirectXRenderer {
            hwnd,
            atlas,
            devices: Some(devices),
            resources: Some(resources),
            globals,
            pipelines,
            direct_composition,
            font_info: Self::get_font_info(),
            width: 1,
            height: 1,
            skip_draws: false,
        })""",
        """        let direct_composition = if disable_direct_composition {
            None
        } else {
            let composition = DirectComposition::new(devices.dxgi_device.as_ref().unwrap(), hwnd)
                .context("Creating DirectComposition")?;
            composition
                .set_swap_chain(resources.swap_chain.as_ref().unwrap())
                .context("Setting swap chain for DirectComposition")?;
            Some(composition)
        };

        Ok(DirectXRenderer {
            hwnd,
            atlas,
            devices: Some(devices),
            resources: Some(resources),
            globals,
            pipelines,
            direct_composition,
            font_info: Self::get_font_info(),
            target_pool: Dx11TargetPool::new(128 * 1024 * 1024),
            offscreen_depth: None,
            last_resolved_blur_algorithm: CompositorBlurAlgorithm::GaussianSeparable,
            width: 1,
            height: 1,
            skip_draws: false,
        })""",
        "directx_renderer::new init",
    )

    src = replace_once(
        src,
        """            composition.set_swap_chain(&resources.swap_chain)?;""",
        """            composition.set_swap_chain(resources.swap_chain.as_ref().unwrap())?;""",
        "directx_renderer handle_device_lost set_swap_chain",
    )

    src = replace_once(
        src,
        """    fn pre_draw(&self, clear_color: &[f32; 4], depth_scale: f32) -> Result<()> {
        let resources = self.resources.as_ref().expect("resources missing");
        let device_context = &self
            .devices
            .as_ref()
            .expect("devices missing")
            .device_context;
        update_buffer(
            device_context,
            self.globals.global_params_buffer.as_ref().unwrap(),
            &[GlobalParams {
                gamma_ratios: self.font_info.gamma_ratios,
                viewport_size: [resources.viewport.Width, resources.viewport.Height],
                grayscale_enhanced_contrast: self.font_info.grayscale_enhanced_contrast,
                subpixel_enhanced_contrast: self.font_info.subpixel_enhanced_contrast,
                is_bgr: self.font_info.is_bgr as u32,
                depth_scale,
                _pad: [0; 2],
            }],
        )?;
        unsafe {
            device_context.ClearRenderTargetView(
                resources
                    .render_target_view
                    .as_ref()
                    .context("missing render target view")?,
                clear_color,
            );
            device_context.ClearDepthStencilView(
                resources
                    .depth_stencil_view
                    .as_ref()
                    .context("missing depth stencil view")?,
                D3D11_CLEAR_DEPTH.0,
                0.0,
                0,
            );
            device_context.OMSetRenderTargets(
                Some(slice::from_ref(&resources.render_target_view)),
                resources.depth_stencil_view.as_ref(),
            );
            device_context.RSSetViewports(Some(slice::from_ref(&resources.viewport)));
            device_context
                .VSSetConstantBuffers(0, Some(slice::from_ref(&self.globals.global_params_buffer)));
            device_context
                .VSSetConstantBuffers(1, Some(slice::from_ref(&self.globals.batch_params_buffer)));
            device_context
                .PSSetConstantBuffers(0, Some(slice::from_ref(&self.globals.global_params_buffer)));
        }
        Ok(())
    }""",
        "",
        "directx_renderer remove dead pre_draw",
    )

    src = replace_once(
        src,
        """    fn set_viewport_depth_range(&self, minimum_depth: f32, maximum_depth: f32) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let resources = self.resources.as_ref().context("resources missing")?;
        // Equal endpoints collapse every shader depth to the same value.
        let viewport = D3D11_VIEWPORT {
            MinDepth: minimum_depth,
            MaxDepth: maximum_depth,
            ..resources.viewport
        };
        unsafe {
            devices
                .device_context
                .RSSetViewports(Some(slice::from_ref(&viewport)))
        };
        Ok(())
    }""",
        "",
        "directx_renderer remove dead set_viewport_depth_range",
    )

    src = replace_once(
        src,
        """    #[inline]
    fn present(&mut self) -> Result<()> {
        let result = unsafe {
            self.resources
                .as_ref()
                .expect("resources missing")
                .swap_chain
                .Present(0, DXGI_PRESENT(0))
        };
        result.ok().context("Presenting swap chain failed")
    }""",
        """    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    pub(crate) fn new_headless(width: u32, height: u32) -> Result<Self> {
        let dx_devices = DirectXDevices::new().context("Creating headless DirectX devices")?;
        let devices = DirectXRendererDevices::new(&dx_devices, true)?;
        let atlas = Arc::new(DirectXAtlas::new(&devices.device, &devices.device_context));
        let w = width.max(1);
        let h = height.max(1);
        let resources = DirectXResources::new_headless(&devices, w, h)?;
        let globals = DirectXGlobalElements::new(&devices.device)?;
        let pipelines = DirectXRenderPipelines::new(&devices.device)?;
        Ok(DirectXRenderer {
            hwnd: HWND::default(),
            atlas,
            devices: Some(devices),
            resources: Some(resources),
            globals,
            pipelines,
            direct_composition: None,
            font_info: Self::get_font_info(),
            target_pool: Dx11TargetPool::new(128 * 1024 * 1024),
            offscreen_depth: None,
            last_resolved_blur_algorithm: CompositorBlurAlgorithm::GaussianSeparable,
            width: w,
            height: h,
            skip_draws: false,
        })
    }

    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    pub(crate) fn render_scene_to_image(
        &mut self,
        scene: &Scene,
        size: Size<DevicePixels>,
    ) -> Result<image::RgbaImage> {
        let new_w = size.width.0.max(1) as u32;
        let new_h = size.height.0.max(1) as u32;
        if self.width != new_w || self.height != new_h {
            let devices = self.devices.as_ref().context("devices missing")?;
            let resources = self.resources.as_mut().context("resources missing")?;
            if resources.swap_chain.is_none() {
                resources.recreate_headless_resources(devices, new_w, new_h)?;
                self.width = new_w;
                self.height = new_h;
            } else {
                self.resize(size)?;
            }
        }
        self.render_to_image(scene, WindowBackgroundAppearance::Transparent)
    }

    #[inline]
    fn present(&mut self) -> Result<()> {
        let Some(swap_chain) = self
            .resources
            .as_ref()
            .and_then(|r| r.swap_chain.as_ref())
        else {
            return Ok(());
        };
        let result = unsafe { swap_chain.Present(0, DXGI_PRESENT(0)) };
        result.ok().context("Presenting swap chain failed")
    }""",
        "directx_renderer new_headless & present",
    )

    src = replace_once(
        src,
        """    fn render(
        &mut self,
        scene: &Scene,
        background_appearance: WindowBackgroundAppearance,
    ) -> Result<()> {
        let depth_scale = quad_depth_scale(scene.quads.len());
        self.pre_draw(
            &match background_appearance {
                WindowBackgroundAppearance::Opaque => [1.0f32; 4],
                _ => [0.0f32; 4],
            },
            depth_scale,
        )?;
        self.upload_scene_buffers(scene)?;

        let annotation = self
            .devices
            .as_ref()
            .and_then(|devices| devices.annotation.clone())
            .filter(|annotation| unsafe { annotation.GetStatus().as_bool() });

        if !scene.quads.is_empty() {
            let _annotation = annotation.as_ref().map(|annotation| {
                Annotation::new(
                    annotation,
                    HSTRING::from(format!("opaque quads ({})", scene.quads.len())),
                )
            });
            self.draw_opaque_quads(scene.quads.len())?;
        }

        let mut quad_cursor: u32 = 0;
        let mut path_tile_cursor = 0;
        for batch in scene.batches() {
            let _annotation = annotation
                .as_ref()
                .map(|annotation| Annotation::new(annotation, HSTRING::from(batch.label())));

            // Quad shaders assign each quad its own depth.
            // In every other batch type, the depth is fixed to the position of the quad cursor.
            if matches!(&batch, PrimitiveBatch::Quads(_)) {
                self.set_viewport_depth_range(0.0, 1.0)?;
            } else {
                let depth = quad_depth(quad_cursor, depth_scale);
                self.set_viewport_depth_range(depth, depth)?;
            }

            match batch {
                PrimitiveBatch::Shadows(range) => self.draw_shadows(range.start, range.len()),
                PrimitiveBatch::Quads(range) => {
                    quad_cursor += range.len() as u32;
                    self.draw_quads(range.start, range.len())
                }
                PrimitiveBatch::Paths(range) => {
                    let tiles_start = path_tile_cursor;
                    path_tile_cursor += scene.paths[range]
                        .iter()
                        .map(PaintedPath::tile_count)
                        .sum::<usize>();
                    self.draw_paths(tiles_start..path_tile_cursor)
                }
                PrimitiveBatch::Underlines(range) => self.draw_underlines(range.start, range.len()),
                PrimitiveBatch::MonochromeSprites { texture_id, range } => {
                    self.draw_monochrome_sprites(texture_id, range.start, range.len())
                }
                PrimitiveBatch::SubpixelSprites { texture_id, range } => {
                    self.draw_subpixel_sprites(texture_id, range.start, range.len())
                }
                PrimitiveBatch::PolychromeSprites { texture_id, range } => {
                    self.draw_polychrome_sprites(texture_id, range.start, range.len())
                }
                PrimitiveBatch::Surfaces(range) => self.draw_surfaces(&scene.surfaces[range]),
            }
            .with_context(|| {
                format!(
                    "scene too large:\\
                    {} paths, {} shadows, {} quads, {} underlines, {} mono, {} subpixel, {} poly, {} surfaces",
                    scene.paths.len(),
                    scene.shadows.len(),
                    scene.quads.len(),
                    scene.underlines.len(),
                    scene.monochrome_sprites.len(),
                    scene.subpixel_sprites.len(),
                    scene.polychrome_sprites.len(),
                    scene.surfaces.len(),
                )
            })?;
        }
        self.discard_depth_buffer();
        Ok(())
    }""",
        """    fn ensure_offscreen_depth(
        &mut self,
        device: &ID3D11Device,
        bw: u32,
        bh: u32,
    ) -> Result<ID3D11DepthStencilView> {
        let matches = self
            .offscreen_depth
            .as_ref()
            .is_some_and(|(w, h, _, _)| *w == bw && *h == bh);
        if !matches {
            let (tex, view) = create_depth_stencil_texture_and_view(device, bw, bh)?;
            self.offscreen_depth = Some((bw, bh, tex, view));
        }
        Ok(self
            .offscreen_depth
            .as_ref()
            .and_then(|(_, _, _, v)| v.clone())
            .context("offscreen depth stencil view missing")?)
    }

    fn resolve_blur_algorithm(
        &mut self,
        requested: CompositorBlurAlgorithm,
        radius_px: f32,
        width: u32,
        height: u32,
    ) -> CompositorBlurAlgorithm {
        let effective = gpui::compositor_blur_algorithm_override().unwrap_or(requested);
        let resolved = match effective {
            CompositorBlurAlgorithm::Auto => {
                let area = u64::from(width) * u64::from(height);
                if radius_px > 8.0 || (radius_px > 4.0 && area >= 262_144) {
                    CompositorBlurAlgorithm::DualKawase
                } else {
                    CompositorBlurAlgorithm::GaussianSeparable
                }
            }
            explicit => explicit,
        };
        self.last_resolved_blur_algorithm = resolved;
        resolved
    }

    fn draw_compositor_quad(
        &self,
        target_rtv: &ID3D11RenderTargetView,
        clear_color: Option<[f32; 4]>,
        src_srv: &ID3D11ShaderResourceView,
        backdrop_srv: Option<&ID3D11ShaderResourceView>,
        params: &CompositorPassParams,
        replace: bool,
        viewport_w: f32,
        viewport_h: f32,
        viewport_origin: [f32; 2],
    ) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let ctx = &devices.device_context;
        let cp = &self.pipelines.compositor_pipeline;

        update_buffer(
            ctx,
            self.globals.global_params_buffer.as_ref().unwrap(),
            &[GlobalParams {
                gamma_ratios: self.font_info.gamma_ratios,
                viewport_size: [viewport_w, viewport_h],
                grayscale_enhanced_contrast: self.font_info.grayscale_enhanced_contrast,
                subpixel_enhanced_contrast: self.font_info.subpixel_enhanced_contrast,
                is_bgr: self.font_info.is_bgr as u32,
                depth_scale: 1.0,
                viewport_origin,
            }],
        )?;
        update_buffer(ctx, &cp.params_buffer, slice::from_ref(params))?;

        let viewport = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: viewport_w.max(1.0),
            Height: viewport_h.max(1.0),
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        let empty_srvs: [Option<ID3D11ShaderResourceView>; 3] = [None, None, None];
        let blend_state = if replace { &cp.blend_replace } else { &cp.blend_premul };
        let rtv_slice = [Some(target_rtv.clone())];
        let srvs_t0 = [Some(src_srv.clone())];
        let srvs_t2 = [Some(backdrop_srv.unwrap_or(&cp.dummy_backdrop_srv).clone())];
        let samplers = [Some(cp.clamp_sampler.clone())];
        let cb_b0 = [self.globals.global_params_buffer.clone()];
        let cb_b2 = [Some(cp.params_buffer.clone())];

        unsafe {
            ctx.PSSetShaderResources(0, Some(&empty_srvs));
            ctx.OMSetRenderTargets(Some(&rtv_slice), None);
            if let Some(c) = clear_color {
                ctx.ClearRenderTargetView(target_rtv, &c);
            }
            ctx.RSSetViewports(Some(slice::from_ref(&viewport)));
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            ctx.VSSetShader(&cp.vertex, None);
            ctx.PSSetShader(&cp.fragment, None);
            ctx.VSSetConstantBuffers(0, Some(&cb_b0));
            ctx.PSSetConstantBuffers(0, Some(&cb_b0));
            ctx.VSSetConstantBuffers(2, Some(&cb_b2));
            ctx.PSSetConstantBuffers(2, Some(&cb_b2));
            ctx.PSSetSamplers(0, Some(&samplers));
            ctx.PSSetShaderResources(0, Some(&srvs_t0));
            ctx.PSSetShaderResources(2, Some(&srvs_t2));
            ctx.OMSetBlendState(blend_state, None, 0xFFFFFFFF);
            ctx.OMSetDepthStencilState(&cp.depth_disabled, 0);
            ctx.Draw(4, 0);
            ctx.PSSetShaderResources(0, Some(&empty_srvs));
        }
        Ok(())
    }

    fn apply_blur_chain(
        &mut self,
        mut current: Dx11PooledTarget,
        src_width: u32,
        src_height: u32,
        radius_px: f32,
        algorithm: CompositorBlurAlgorithm,
    ) -> Result<Dx11PooledTarget> {
        if radius_px <= 0.25 {
            return Ok(current);
        }
        let resolved = self.resolve_blur_algorithm(algorithm, radius_px, src_width, src_height);
        let device = self.devices.as_ref().context("devices missing")?.device.clone();

        let make_blur_params = |mode: u32, sigma: f32, step: [f32; 2], uvs: [f32; 2], tw: f32, th: f32| CompositorPassParams {
            bounds_origin: [0.0, 0.0],
            bounds_size: [tw, th],
            content_mask_origin: [0.0, 0.0],
            content_mask_size: [tw, th],
            corner_radii: [0.0; 4],
            transform_row0: [1.0, 0.0],
            transform_row1: [0.0, 1.0],
            transform_translation: [0.0, 0.0],
            uv_offset: [0.0, 0.0],
            uv_scale: uvs,
            opacity: 1.0,
            blur_sigma: sigma,
            tint_color: [0.0; 4],
            target_size: [tw, th],
            blur_step: step,
            clip_origin: [0.0, 0.0],
            clip_size: [tw, th],
            blend_mode: 0,
            mode,
            backdrop_has_tint: 0,
            has_rounded_clip: 0,
            bd_origin: [0.0, 0.0],
            bd_inv_bucket: [0.0, 0.0],
            bd_max_uv: [0.0, 0.0],
            _pad_bd: [0, 0],
        };

        let mut cur_w = src_width.max(1);
        let mut cur_h = src_height.max(1);
        match resolved {
            CompositorBlurAlgorithm::Auto | CompositorBlurAlgorithm::GaussianSeparable => {
                let tw = cur_w as f32;
                let th = cur_h as f32;
                let dst_h = self.target_pool.acquire(&device, cur_w, cur_h)?;
                let step_h = [1.0 / current.bucket_width.max(1) as f32, 1.0 / current.bucket_height.max(1) as f32];
                let uv_h = [tw / current.bucket_width.max(1) as f32, th / current.bucket_height.max(1) as f32];
                self.draw_compositor_quad(
                    &dst_h.rtv,
                    Some([0.0; 4]),
                    &current.srv,
                    None,
                    &make_blur_params(1, radius_px, step_h, uv_h, tw, th),
                    true,
                    tw,
                    th,
                    [0.0, 0.0],
                )?;
                self.target_pool.release(current);
                self.target_pool.stats.blur_passes_executed += 1;

                let dst_v = self.target_pool.acquire(&device, cur_w, cur_h)?;
                let step_v = [1.0 / dst_h.bucket_width.max(1) as f32, 1.0 / dst_h.bucket_height.max(1) as f32];
                let uv_v = [tw / dst_h.bucket_width.max(1) as f32, th / dst_h.bucket_height.max(1) as f32];
                self.draw_compositor_quad(
                    &dst_v.rtv,
                    Some([0.0; 4]),
                    &dst_h.srv,
                    None,
                    &make_blur_params(2, radius_px, step_v, uv_v, tw, th),
                    true,
                    tw,
                    th,
                    [0.0, 0.0],
                )?;
                self.target_pool.release(dst_h);
                self.target_pool.stats.blur_passes_executed += 1;
                Ok(dst_v)
            }
            CompositorBlurAlgorithm::DualKawase => {
                let passes = if radius_px > 12.0 { 2 } else { 1 };
                for _ in 0..passes {
                    let next_w = (cur_w / 2).max(1);
                    let next_h = (cur_h / 2).max(1);
                    let dst = self.target_pool.acquire(&device, next_w, next_h)?;
                    let step = [0.5 / current.bucket_width.max(1) as f32, 0.5 / current.bucket_height.max(1) as f32];
                    let cur_uv = [cur_w as f32 / current.bucket_width.max(1) as f32, cur_h as f32 / current.bucket_height.max(1) as f32];
                    self.draw_compositor_quad(
                        &dst.rtv,
                        Some([0.0; 4]),
                        &current.srv,
                        None,
                        &make_blur_params(5, radius_px, step, cur_uv, next_w as f32, next_h as f32),
                        true,
                        next_w as f32,
                        next_h as f32,
                        [0.0, 0.0],
                    )?;
                    self.target_pool.release(current);
                    current = dst;
                    cur_w = next_w;
                    cur_h = next_h;
                    self.target_pool.stats.blur_passes_executed += 1;
                }
                for _ in 0..passes {
                    let next_w = (cur_w * 2).min(src_width.max(1));
                    let next_h = (cur_h * 2).min(src_height.max(1));
                    let dst = self.target_pool.acquire(&device, next_w, next_h)?;
                    let step = [0.5 / current.bucket_width.max(1) as f32, 0.5 / current.bucket_height.max(1) as f32];
                    let cur_uv = [cur_w as f32 / current.bucket_width.max(1) as f32, cur_h as f32 / current.bucket_height.max(1) as f32];
                    self.draw_compositor_quad(
                        &dst.rtv,
                        Some([0.0; 4]),
                        &current.srv,
                        None,
                        &make_blur_params(6, radius_px, step, cur_uv, next_w as f32, next_h as f32),
                        true,
                        next_w as f32,
                        next_h as f32,
                        [0.0, 0.0],
                    )?;
                    self.target_pool.release(current);
                    current = dst;
                    cur_w = next_w;
                    cur_h = next_h;
                    self.target_pool.stats.blur_passes_executed += 1;
                }
                Ok(current)
            }
        }
    }

    fn prepare_compositor_layer(
        &mut self,
        layer: &CompositorLayer,
    ) -> Result<Option<(Dx11PooledTarget, [f32; 2], u32, u32)>> {
        let mut min_x = layer.bounds.origin.x.0;
        let mut min_y = layer.bounds.origin.y.0;
        let mut max_x = layer.bounds.bottom_right().x.0;
        let mut max_y = layer.bounds.bottom_right().y.0;
        for q in &layer.content.quads {
            min_x = min_x.min(q.bounds.origin.x.0);
            min_y = min_y.min(q.bounds.origin.y.0);
            max_x = max_x.max(q.bounds.bottom_right().x.0);
            max_y = max_y.max(q.bounds.bottom_right().y.0);
        }
        for s in &layer.content.shadows {
            min_x = min_x.min(s.bounds.origin.x.0);
            min_y = min_y.min(s.bounds.origin.y.0);
            max_x = max_x.max(s.bounds.bottom_right().x.0);
            max_y = max_y.max(s.bounds.bottom_right().y.0);
        }
        for cl in &layer.content.compositor_layers {
            min_x = min_x.min(cl.bounds.origin.x.0);
            min_y = min_y.min(cl.bounds.origin.y.0);
            max_x = max_x.max(cl.bounds.bottom_right().x.0);
            max_y = max_y.max(cl.bounds.bottom_right().y.0);
        }
        let x0 = min_x.floor();
        let y0 = min_y.floor();
        let tex_w = (max_x.ceil() - x0).max(1.0).min(4096.0) as u32;
        let tex_h = (max_y.ceil() - y0).max(1.0).min(4096.0) as u32;
        if tex_w == 0 || tex_h == 0 {
            return Ok(None);
        }

        let device = self.devices.as_ref().context("devices missing")?.device.clone();
        let layer_target = self.target_pool.acquire(&device, tex_w, tex_h)?;
        let depth_dsv = self.ensure_offscreen_depth(&device, layer_target.bucket_width, layer_target.bucket_height)?;
        self.render_scene_into_target(
            &layer.content,
            &layer_target.rtv,
            Some(&layer_target.texture),
            &depth_dsv,
            [0.0; 4],
            tex_w as f32,
            tex_h as f32,
            [x0, y0],
        )?;
        let final_target = self.apply_blur_chain(
            layer_target,
            tex_w,
            tex_h,
            layer.content_blur_radius.0,
            layer.content_blur_algorithm,
        )?;
        self.target_pool.stats.compositor_layers_drawn += 1;
        Ok(Some((final_target, [x0, y0], tex_w, tex_h)))
    }

    fn bind_scene_draw_state(
        &self,
        rtv: &ID3D11RenderTargetView,
        dsv: &ID3D11DepthStencilView,
        viewport_w: f32,
        viewport_h: f32,
        viewport_origin: [f32; 2],
        depth_scale: f32,
    ) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let ctx = &devices.device_context;
        update_buffer(
            ctx,
            self.globals.global_params_buffer.as_ref().unwrap(),
            &[GlobalParams {
                gamma_ratios: self.font_info.gamma_ratios,
                viewport_size: [viewport_w, viewport_h],
                grayscale_enhanced_contrast: self.font_info.grayscale_enhanced_contrast,
                subpixel_enhanced_contrast: self.font_info.subpixel_enhanced_contrast,
                is_bgr: self.font_info.is_bgr as u32,
                depth_scale,
                viewport_origin,
            }],
        )?;
        let viewport = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: viewport_w.max(1.0),
            Height: viewport_h.max(1.0),
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        let rtv_slice = [Some(rtv.clone())];
        let cb0 = [self.globals.global_params_buffer.clone()];
        let cb1 = [self.globals.batch_params_buffer.clone()];
        unsafe {
            ctx.OMSetRenderTargets(Some(&rtv_slice), dsv);
            ctx.RSSetViewports(Some(slice::from_ref(&viewport)));
            ctx.VSSetConstantBuffers(0, Some(&cb0));
            ctx.VSSetConstantBuffers(1, Some(&cb1));
            ctx.PSSetConstantBuffers(0, Some(&cb0));
        }
        Ok(())
    }

    fn render_scene_into_target(
        &mut self,
        scene: &Scene,
        target_rtv: &ID3D11RenderTargetView,
        target_texture: Option<&ID3D11Texture2D>,
        depth_dsv: &ID3D11DepthStencilView,
        clear_color: [f32; 4],
        viewport_w: f32,
        viewport_h: f32,
        viewport_origin: [f32; 2],
    ) -> Result<()> {
        let depth_scale = quad_depth_scale(scene.quads.len());
        {
            let ctx = &self.devices.as_ref().context("devices missing")?.device_context;
            unsafe {
                ctx.ClearRenderTargetView(target_rtv, &clear_color);
                ctx.ClearDepthStencilView(depth_dsv, D3D11_CLEAR_DEPTH.0, 0.0, 0);
            }
        }
        self.bind_scene_draw_state(target_rtv, depth_dsv, viewport_w, viewport_h, viewport_origin, depth_scale)?;
        self.upload_scene_buffers(scene)?;

        let annotation = self
            .devices
            .as_ref()
            .and_then(|devices| devices.annotation.clone())
            .filter(|annotation| unsafe { annotation.GetStatus().as_bool() });

        if !scene.quads.is_empty() {
            let _annotation = annotation.as_ref().map(|annotation| {
                Annotation::new(
                    annotation,
                    HSTRING::from(format!("opaque quads ({})", scene.quads.len())),
                )
            });
            self.set_viewport_depth_range_for(viewport_w, viewport_h, 0.0, 1.0)?;
            self.draw_opaque_quads(scene.quads.len())?;
        }

        let mut quad_cursor: u32 = 0;
        let mut path_tile_cursor = 0;
        for batch in scene.batches() {
            let _annotation = annotation
                .as_ref()
                .map(|annotation| Annotation::new(annotation, HSTRING::from(batch.label())));

            if matches!(&batch, PrimitiveBatch::Quads(_)) {
                self.set_viewport_depth_range_for(viewport_w, viewport_h, 0.0, 1.0)?;
            } else {
                let depth = quad_depth(quad_cursor, depth_scale);
                self.set_viewport_depth_range_for(viewport_w, viewport_h, depth, depth)?;
            }

            match batch {
                PrimitiveBatch::Shadows(range) => self.draw_shadows(range.start, range.len())?,
                PrimitiveBatch::Quads(range) => {
                    quad_cursor += range.len() as u32;
                    self.draw_quads(range.start, range.len())?;
                }
                PrimitiveBatch::Paths(range) => {
                    let tiles_start = path_tile_cursor;
                    path_tile_cursor += scene.paths[range]
                        .iter()
                        .map(PaintedPath::tile_count)
                        .sum::<usize>();
                    self.draw_paths(tiles_start..path_tile_cursor)?;
                }
                PrimitiveBatch::Underlines(range) => self.draw_underlines(range.start, range.len())?,
                PrimitiveBatch::MonochromeSprites { texture_id, range } => {
                    self.draw_monochrome_sprites(texture_id, range.start, range.len())?;
                }
                PrimitiveBatch::SubpixelSprites { texture_id, range } => {
                    self.draw_subpixel_sprites(texture_id, range.start, range.len())?;
                }
                PrimitiveBatch::PolychromeSprites { texture_id, range } => {
                    self.draw_polychrome_sprites(texture_id, range.start, range.len())?;
                }
                PrimitiveBatch::Surfaces(range) => self.draw_surfaces(&scene.surfaces[range])?,
                PrimitiveBatch::CompositorLayers(range) => {
                    let layers: Vec<CompositorLayer> = scene.compositor_layers[range].to_vec();
                    for layer in &layers {
                        let prepared = self.prepare_compositor_layer(layer)?;

                        if layer.backdrop_blur_radius.0 > 0.25 {
                            if let Some(parent_tex) = target_texture {
                                let max_w = viewport_w.max(0.0) as u32;
                                let max_h = viewport_h.max(0.0) as u32;
                                let bx = (layer.bounds.origin.x.0 - viewport_origin[0]).floor().clamp(0.0, max_w as f32) as u32;
                                let by = (layer.bounds.origin.y.0 - viewport_origin[1]).floor().clamp(0.0, max_h as f32) as u32;
                                let br = (layer.bounds.bottom_right().x.0 - viewport_origin[0]).ceil().clamp(0.0, max_w as f32) as u32;
                                let bb = (layer.bounds.bottom_right().y.0 - viewport_origin[1]).ceil().clamp(0.0, max_h as f32) as u32;
                                let copy_w = br.saturating_sub(bx);
                                let copy_h = bb.saturating_sub(by);
                                if copy_w > 0 && copy_h > 0 {
                                    let device = self.devices.as_ref().context("devices missing")?.device.clone();
                                    let bd_src = self.target_pool.acquire(&device, copy_w, copy_h)?;
                                    {
                                        let ctx = &self.devices.as_ref().context("devices missing")?.device_context;
                                        let src_box = D3D11_BOX {
                                            left: bx,
                                            top: by,
                                            front: 0,
                                            right: bx + copy_w,
                                            bottom: by + copy_h,
                                            back: 1,
                                        };
                                        unsafe {
                                            ctx.CopySubresourceRegion(&bd_src.texture, 0, 0, 0, 0, parent_tex, 0, Some(&src_box));
                                        }
                                    }
                                    self.target_pool.stats.backdrop_captures_executed += 1;
                                    let bd_blurred = self.apply_blur_chain(
                                        bd_src,
                                        copy_w,
                                        copy_h,
                                        layer.backdrop_blur_radius.0,
                                        layer.content_blur_algorithm,
                                    )?;
                                    let tint_rgba = layer.backdrop_tint.to_rgb();
                                    let bd_params = CompositorPassParams {
                                        bounds_origin: [viewport_origin[0] + bx as f32, viewport_origin[1] + by as f32],
                                        bounds_size: [copy_w as f32, copy_h as f32],
                                        content_mask_origin: [layer.content_mask.bounds.origin.x.0, layer.content_mask.bounds.origin.y.0],
                                        content_mask_size: [layer.content_mask.bounds.size.width.0, layer.content_mask.bounds.size.height.0],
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
                                        opacity: 1.0,
                                        blur_sigma: 0.0,
                                        tint_color: [tint_rgba.r, tint_rgba.g, tint_rgba.b, tint_rgba.a],
                                        target_size: [viewport_w, viewport_h],
                                        blur_step: [0.0, 0.0],
                                        clip_origin: [layer.bounds.origin.x.0, layer.bounds.origin.y.0],
                                        clip_size: [layer.bounds.size.width.0, layer.bounds.size.height.0],
                                        blend_mode: 0,
                                        mode: 3,
                                        backdrop_has_tint: u32::from(tint_rgba.a > 0.001),
                                        has_rounded_clip: u32::from(
                                            layer.corner_radii.top_left.0 > 0.0
                                                || layer.corner_radii.top_right.0 > 0.0
                                                || layer.corner_radii.bottom_right.0 > 0.0
                                                || layer.corner_radii.bottom_left.0 > 0.0,
                                        ),
                                        bd_origin: [0.0, 0.0],
                                        bd_inv_bucket: [0.0, 0.0],
                                        bd_max_uv: [0.0, 0.0],
                                        _pad_bd: [0, 0],
                                    };
                                    self.draw_compositor_quad(
                                        target_rtv,
                                        None,
                                        &bd_blurred.srv,
                                        None,
                                        &bd_params,
                                        false,
                                        viewport_w,
                                        viewport_h,
                                        viewport_origin,
                                    )?;
                                    self.target_pool.release(bd_blurred);
                                }
                            }
                        }

                        if let Some((prep_target, layer_origin, tex_w, tex_h)) = prepared {
                            let mut bd_blend: Option<(Dx11PooledTarget, [f32; 2], [f32; 2], [f32; 2])> = None;
                            if layer.blend_mode != CompositorBlendMode::Normal {
                                if let Some(parent_tex) = target_texture {
                                    let max_w = viewport_w.max(0.0) as u32;
                                    let max_h = viewport_h.max(0.0) as u32;
                                    let cb = layer.transformed_bounds;
                                    let b_left = (cb.origin.x.0 - viewport_origin[0]).floor().clamp(0.0, max_w as f32) as u32;
                                    let b_top = (cb.origin.y.0 - viewport_origin[1]).floor().clamp(0.0, max_h as f32) as u32;
                                    let b_right = (cb.bottom_right().x.0 - viewport_origin[0]).ceil().clamp(0.0, max_w as f32) as u32;
                                    let b_bottom = (cb.bottom_right().y.0 - viewport_origin[1]).ceil().clamp(0.0, max_h as f32) as u32;
                                    let copy_w = b_right.saturating_sub(b_left);
                                    let copy_h = b_bottom.saturating_sub(b_top);
                                    if copy_w > 0 && copy_h > 0 {
                                        let device = self.devices.as_ref().context("devices missing")?.device.clone();
                                        let bd_tex = self.target_pool.acquire(&device, copy_w, copy_h)?;
                                        {
                                            let ctx = &self.devices.as_ref().context("devices missing")?.device_context;
                                            let src_box = D3D11_BOX {
                                                left: b_left,
                                                top: b_top,
                                                front: 0,
                                                right: b_left + copy_w,
                                                bottom: b_top + copy_h,
                                                back: 1,
                                            };
                                            unsafe {
                                                ctx.CopySubresourceRegion(&bd_tex.texture, 0, 0, 0, 0, parent_tex, 0, Some(&src_box));
                                            }
                                        }
                                        self.target_pool.stats.backdrop_captures_executed += 1;
                                        let bw_f = bd_tex.bucket_width.max(1) as f32;
                                        let bh_f = bd_tex.bucket_height.max(1) as f32;
                                        bd_blend = Some((
                                            bd_tex,
                                            [viewport_origin[0] + b_left as f32, viewport_origin[1] + b_top as f32],
                                            [1.0 / bw_f, 1.0 / bh_f],
                                            [(copy_w as f32 - 0.5).max(0.0) / bw_f, (copy_h as f32 - 0.5).max(0.0) / bh_f],
                                        ));
                                    }
                                }
                            }
                            let (bd_origin, bd_inv_bucket, bd_max_uv, use_replace) = match bd_blend {
                                Some((_, o, inv, mx)) => (o, inv, mx, true),
                                None => ([0.0, 0.0], [0.0, 0.0], [0.0, 0.0], false),
                            };
                            let comp_params = CompositorPassParams {
                                bounds_origin: layer_origin,
                                bounds_size: [tex_w as f32, tex_h as f32],
                                content_mask_origin: [layer.content_mask.bounds.origin.x.0, layer.content_mask.bounds.origin.y.0],
                                content_mask_size: [layer.content_mask.bounds.size.width.0, layer.content_mask.bounds.size.height.0],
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
                                    tex_w as f32 / prep_target.bucket_width.max(1) as f32,
                                    tex_h as f32 / prep_target.bucket_height.max(1) as f32,
                                ],
                                opacity: layer.opacity,
                                blur_sigma: 0.0,
                                tint_color: [1.0; 4],
                                target_size: [viewport_w, viewport_h],
                                blur_step: [0.0, 0.0],
                                clip_origin: [layer.bounds.origin.x.0, layer.bounds.origin.y.0],
                                clip_size: [layer.bounds.size.width.0, layer.bounds.size.height.0],
                                blend_mode: if use_replace { layer.blend_mode as u32 } else { 0 },
                                mode: 0,
                                backdrop_has_tint: 0,
                                has_rounded_clip: u32::from(
                                    layer.corner_radii.top_left.0 > 0.0
                                        || layer.corner_radii.top_right.0 > 0.0
                                        || layer.corner_radii.bottom_right.0 > 0.0
                                        || layer.corner_radii.bottom_left.0 > 0.0,
                                ),
                                bd_origin,
                                bd_inv_bucket,
                                bd_max_uv,
                                _pad_bd: [0, 0],
                            };
                            self.draw_compositor_quad(
                                target_rtv,
                                None,
                                &prep_target.srv,
                                bd_blend.as_ref().map(|(t, _, _, _)| &t.srv),
                                &comp_params,
                                use_replace,
                                viewport_w,
                                viewport_h,
                                viewport_origin,
                            )?;
                            self.target_pool.release(prep_target);
                            if let Some((bd_tex, _, _, _)) = bd_blend {
                                self.target_pool.release(bd_tex);
                            }
                        }
                    }

                    // Restore parent target state & scene buffers before continuing batches
                    self.bind_scene_draw_state(target_rtv, depth_dsv, viewport_w, viewport_h, viewport_origin, depth_scale)?;
                    self.upload_scene_buffers(scene)?;
                }
            }
        }
        Ok(())
    }

    fn set_viewport_depth_range_for(
        &self,
        viewport_w: f32,
        viewport_h: f32,
        minimum_depth: f32,
        maximum_depth: f32,
    ) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let viewport = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: viewport_w.max(1.0),
            Height: viewport_h.max(1.0),
            MinDepth: minimum_depth,
            MaxDepth: maximum_depth,
        };
        unsafe {
            devices
                .device_context
                .RSSetViewports(Some(slice::from_ref(&viewport)))
        };
        Ok(())
    }

    fn render(
        &mut self,
        scene: &Scene,
        background_appearance: WindowBackgroundAppearance,
    ) -> Result<()> {
        let encode_start = Instant::now();
        self.target_pool.begin_frame();
        self.target_pool.stats.compositor_layers_drawn = 0;
        self.target_pool.stats.blur_passes_executed = 0;
        self.target_pool.stats.backdrop_captures_executed = 0;

        let clear_color = match background_appearance {
            WindowBackgroundAppearance::Opaque => [1.0f32; 4],
            _ => [0.0f32; 4],
        };
        let res = self.resources.as_ref().context("resources missing")?;
        let vw = res.viewport.Width.max(1.0);
        let vh = res.viewport.Height.max(1.0);
        let final_rtv = res.render_target_view.clone().context("missing render target view")?;
        let final_tex = res.render_target.clone();
        let final_dsv = res.depth_stencil_view.clone().context("missing depth stencil view")?;
        let has_swap_chain = res.swap_chain.is_some();

        if scene.needs_backdrop_capture() && has_swap_chain {
            let device = self.devices.as_ref().context("devices missing")?.device.clone();
            let rw = vw as u32;
            let rh = vh as u32;
            let main_offscreen = self.target_pool.acquire(&device, rw, rh)?;
            let off_dsv = self.ensure_offscreen_depth(&device, main_offscreen.bucket_width, main_offscreen.bucket_height)?;
            self.render_scene_into_target(
                scene,
                &main_offscreen.rtv,
                Some(&main_offscreen.texture),
                &off_dsv,
                clear_color,
                vw,
                vh,
                [0.0, 0.0],
            )?;
            let blit_params = CompositorPassParams {
                bounds_origin: [0.0, 0.0],
                bounds_size: [vw, vh],
                content_mask_origin: [0.0, 0.0],
                content_mask_size: [vw, vh],
                corner_radii: [0.0; 4],
                transform_row0: [1.0, 0.0],
                transform_row1: [0.0, 1.0],
                transform_translation: [0.0, 0.0],
                uv_offset: [0.0, 0.0],
                uv_scale: [
                    vw / main_offscreen.bucket_width.max(1) as f32,
                    vh / main_offscreen.bucket_height.max(1) as f32,
                ],
                opacity: 1.0,
                blur_sigma: 0.0,
                tint_color: [0.0; 4],
                target_size: [vw, vh],
                blur_step: [0.0, 0.0],
                clip_origin: [0.0, 0.0],
                clip_size: [vw, vh],
                blend_mode: 0,
                mode: 4,
                backdrop_has_tint: 0,
                has_rounded_clip: 0,
                bd_origin: [0.0, 0.0],
                bd_inv_bucket: [0.0, 0.0],
                bd_max_uv: [0.0, 0.0],
                _pad_bd: [0, 0],
            };
            self.draw_compositor_quad(
                &final_rtv,
                Some(clear_color),
                &main_offscreen.srv,
                None,
                &blit_params,
                true,
                vw,
                vh,
                [0.0, 0.0],
            )?;
            self.target_pool.release(main_offscreen);
        } else {
            self.render_scene_into_target(
                scene,
                &final_rtv,
                final_tex.as_ref(),
                &final_dsv,
                clear_color,
                vw,
                vh,
                [0.0, 0.0],
            )?;
        }

        if let Some(device_context1) = self
            .devices
            .as_ref()
            .and_then(|devices| devices.device_context1.as_ref())
            && self.discard_depth_buffer().is_some()
        {
            let _ = device_context1;
        }
        let stats = self.target_pool.stats;
        gpui::record_compositor_telemetry(CompositorTelemetry {
            backend: 3,
            frame_index: self.target_pool.frame_epoch,
            targets_created: stats.targets_created,
            targets_reused: stats.targets_reused,
            targets_evicted: stats.targets_evicted,
            active_pool_bytes: stats.active_pool_bytes,
            compositor_layers_drawn: stats.compositor_layers_drawn,
            blur_passes_executed: stats.blur_passes_executed,
            backdrop_captures_executed: stats.backdrop_captures_executed,
            last_resolved_blur_algorithm: self.last_resolved_blur_algorithm,
            frame_encode_ms: encode_start.elapsed().as_secs_f64() * 1000.0,
        });
        Ok(())
    }""",
        "directx_renderer render compositor",
    )

    src = replace_once(
        src,
        """        let swap_chain = if disable_direct_composition {
            create_swap_chain(&devices.dxgi_factory, &devices.device, hwnd, width, height)?
        } else {
            create_swap_chain_for_composition(
                &devices.dxgi_factory,
                &devices.device,
                width,
                height,
            )?
        };

        let (
            render_target,
            render_target_view,
            depth_stencil_texture,
            depth_stencil_view,
            viewport,
        ) = create_resources(devices, &swap_chain, width, height)?;
        set_rasterizer_state(&devices.device, &devices.device_context)?;

        Ok(Self {
            swap_chain,
            render_target: Some(render_target),
            render_target_view,
            depth_stencil_texture,
            depth_stencil_view,
            viewport,
        })""",
        """        let swap_chain = if disable_direct_composition {
            create_swap_chain(&devices.dxgi_factory, &devices.device, hwnd, width, height)?
        } else {
            create_swap_chain_for_composition(
                &devices.dxgi_factory,
                &devices.device,
                width,
                height,
            )?
        };

        let (
            render_target,
            render_target_view,
            depth_stencil_texture,
            depth_stencil_view,
            viewport,
        ) = create_resources(devices, &swap_chain, width, height)?;
        set_rasterizer_state(&devices.device, &devices.device_context)?;

        Ok(Self {
            swap_chain: Some(swap_chain),
            render_target: Some(render_target),
            render_target_view,
            depth_stencil_texture,
            depth_stencil_view,
            viewport,
        })
    }

    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    fn new_headless(devices: &DirectXRendererDevices, width: u32, height: u32) -> Result<Self> {
        let (render_target, render_target_view, depth_stencil_texture, depth_stencil_view, viewport) =
            create_headless_resources(devices, width, height)?;
        set_rasterizer_state(&devices.device, &devices.device_context)?;
        Ok(Self {
            swap_chain: None,
            render_target: Some(render_target),
            render_target_view,
            depth_stencil_texture,
            depth_stencil_view,
            viewport,
        })
    }

    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    fn recreate_headless_resources(
        &mut self,
        devices: &DirectXRendererDevices,
        width: u32,
        height: u32,
    ) -> Result<()> {
        let (render_target, render_target_view, depth_stencil_texture, depth_stencil_view, viewport) =
            create_headless_resources(devices, width, height)?;
        self.render_target = Some(render_target);
        self.render_target_view = render_target_view;
        self.depth_stencil_texture = depth_stencil_texture;
        self.depth_stencil_view = depth_stencil_view;
        self.viewport = viewport;
        Ok(())""",
        "directx_renderer DirectXResources::new_headless",
    )

    src = replace_once(
        src,
        """        let (
            render_target,
            render_target_view,
            depth_stencil_texture,
            depth_stencil_view,
            viewport,
        ) = create_resources(devices, &self.swap_chain, width, height)?;""",
        """        let (
            render_target,
            render_target_view,
            depth_stencil_texture,
            depth_stencil_view,
            viewport,
        ) = create_resources(
            devices,
            self.swap_chain.as_ref().context("swap_chain missing")?,
            width,
            height,
        )?;""",
        "directx_renderer recreate_resources swap_chain ref",
    )

    src = replace_once(
        src,
        """        unsafe {
            resources
                .swap_chain
                .ResizeBuffers(""",
        """        let Some(swap_chain) = resources.swap_chain.as_ref() else {
            return Ok(());
        };
        unsafe {
            swap_chain
                .ResizeBuffers(""",
        "directx_renderer resize swap_chain option",
    )

    src = replace_once(
        src,
        """        let opaque_quad_pipeline = OpaqueQuadPipeline::new(device)?;

        Ok(Self {
            shadow_pipeline,
            quad_pipeline,
            opaque_quad_pipeline,
            path_tile_pipeline,
            path_curves,
            path_paints,
            underline_pipeline,
            mono_sprites,
            subpixel_sprites,
            poly_sprites,
        })""",
        """        let opaque_quad_pipeline = OpaqueQuadPipeline::new(device)?;
        let compositor_pipeline = CompositorPipeline::new(device)?;

        Ok(Self {
            shadow_pipeline,
            quad_pipeline,
            opaque_quad_pipeline,
            path_tile_pipeline,
            path_curves,
            path_paints,
            underline_pipeline,
            mono_sprites,
            subpixel_sprites,
            poly_sprites,
            compositor_pipeline,
        })""",
        "directx_renderer DirectXRenderPipelines::new compositor",
    )

    src = replace_once(
        src,
        """struct GlobalParams {
    gamma_ratios: [f32; 4],
    viewport_size: [f32; 2],
    grayscale_enhanced_contrast: f32,
    subpixel_enhanced_contrast: f32,
    is_bgr: u32,
    depth_scale: f32,
    _pad: [u32; 2],
}""",
        """struct GlobalParams {
    gamma_ratios: [f32; 4],
    viewport_size: [f32; 2],
    grayscale_enhanced_contrast: f32,
    subpixel_enhanced_contrast: f32,
    is_bgr: u32,
    depth_scale: f32,
    viewport_origin: [f32; 2],
}""",
        "directx_renderer GlobalParams struct",
    )

    src = replace_once(
        src,
        """#[inline]
fn create_render_target_and_its_view(""",
        """#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
fn create_headless_resources(
    devices: &DirectXRendererDevices,
    width: u32,
    height: u32,
) -> Result<(
    ID3D11Texture2D,
    Option<ID3D11RenderTargetView>,
    ID3D11Texture2D,
    Option<ID3D11DepthStencilView>,
    D3D11_VIEWPORT,
)> {
    let tex_desc = D3D11_TEXTURE2D_DESC {
        Width: width.max(1),
        Height: height.max(1),
        MipLevels: 1,
        ArraySize: 1,
        Format: RENDER_TARGET_FORMAT,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let render_target: ID3D11Texture2D = unsafe {
        let mut t = None;
        devices.device.CreateTexture2D(&tex_desc, None, Some(&mut t))?;
        t.unwrap()
    };
    let mut render_target_view = None;
    unsafe {
        devices
            .device
            .CreateRenderTargetView(&render_target, None, Some(&mut render_target_view))?;
    }
    let (depth_stencil_texture, depth_stencil_view) =
        create_depth_stencil_texture_and_view(&devices.device, width.max(1), height.max(1))?;
    let viewport = set_viewport(&devices.device_context, width.max(1) as f32, height.max(1) as f32);
    Ok((
        render_target,
        render_target_view,
        depth_stencil_texture,
        depth_stencil_view,
        viewport,
    ))
}

#[inline]
fn create_render_target_and_its_view(""",
        "directx_renderer create_headless_resources",
    )

    src = replace_once(
        src,
        """    pub(crate) enum ShaderModule {
        Quad,
        OpaqueQuad,
        Shadow,
        Underline,
        PathTile,
        MonochromeSprite,
        SubpixelSprite,
        PolychromeSprite,
    }""",
        """    pub(crate) enum ShaderModule {
        Quad,
        OpaqueQuad,
        Shadow,
        Underline,
        PathTile,
        MonochromeSprite,
        SubpixelSprite,
        PolychromeSprite,
        Compositor,
    }""",
        "directx_renderer ShaderModule enum",
    )

    src = replace_once(
        src,
        """                ShaderModule::PolychromeSprite => match target {
                    ShaderTarget::Vertex => POLYCHROME_SPRITE_VERTEX_BYTES,
                    ShaderTarget::Fragment => POLYCHROME_SPRITE_FRAGMENT_BYTES,
                },
            };""",
        """                ShaderModule::PolychromeSprite => match target {
                    ShaderTarget::Vertex => POLYCHROME_SPRITE_VERTEX_BYTES,
                    ShaderTarget::Fragment => POLYCHROME_SPRITE_FRAGMENT_BYTES,
                },
                ShaderModule::Compositor => match target {
                    ShaderTarget::Vertex => COMPOSITOR_VERTEX_BYTES,
                    ShaderTarget::Fragment => COMPOSITOR_FRAGMENT_BYTES,
                },
            };""",
        "directx_renderer ShaderModule from_bytes",
    )

    src = replace_once(
        src,
        """                ShaderModule::PolychromeSprite => "polychrome_sprite",
            }""",
        """                ShaderModule::PolychromeSprite => "polychrome_sprite",
                ShaderModule::Compositor => "compositor",
            }""",
        "directx_renderer ShaderModule as_str",
    )

    dx11_tests = """
#[cfg(any(test, feature = "test-support"))]
pub mod compositor_tests {
    use super::*;
    use std::sync::Arc;

    fn solid_quad(order: u32, x: f32, y: f32, w: f32, h: f32, color: Hsla) -> Quad {
        Quad {
            order,
            border_style: BorderStyle::Solid,
            bounds: Bounds {
                origin: Point { x: ScaledPixels(x), y: ScaledPixels(y) },
                size: Size { width: ScaledPixels(w), height: ScaledPixels(h) },
            },
            content_mask: ContentMask {
                bounds: Bounds {
                    origin: Point { x: ScaledPixels(0.0), y: ScaledPixels(0.0) },
                    size: Size { width: ScaledPixels(512.0), height: ScaledPixels(512.0) },
                },
            },
            corner_radii: Corners::default(),
            border_widths: Edges::default(),
            background: color.into(),
            border_color: Hsla::transparent_black(),
        }
    }

    fn px(img: &image::RgbaImage, x: u32, y: u32) -> [u8; 4] {
        img.get_pixel(x, y).0
    }

    fn near(actual: [u8; 4], expected: [u8; 4], tol: u8, label: &str) {
        for i in 0..4 {
            let d = actual[i].abs_diff(expected[i]);
            assert!(d <= tol, "{label}: pixel={actual:?} expected={expected:?} ch={i} diff={d}");
        }
    }

    pub fn dx11_g2_g5_compositor_and_blur_parity_check() -> Result<()> {
        gpui::set_compositor_blur_algorithm_override(None);
        let mut renderer = DirectXRenderer::new_headless(128, 128)?;

        // 1. GroupOpacity + Dual-source Multiply & Screen
        let mut mul_child = Scene::default();
        mul_child.insert_primitive(solid_quad(0, 10.0, 10.0, 44.0, 80.0, Rgba { r: 0.5, g: 0.5, b: 0.5, a: 1.0 }.into()));
        mul_child.finish();

        let mut scr_child = Scene::default();
        scr_child.insert_primitive(solid_quad(0, 70.0, 10.0, 44.0, 80.0, Rgba { r: 0.5, g: 0.5, b: 0.0, a: 1.0 }.into()));
        scr_child.finish();

        let mul_b = Bounds { origin: Point { x: ScaledPixels(10.0), y: ScaledPixels(10.0) }, size: Size { width: ScaledPixels(44.0), height: ScaledPixels(80.0) } };
        let scr_b = Bounds { origin: Point { x: ScaledPixels(70.0), y: ScaledPixels(10.0) }, size: Size { width: ScaledPixels(44.0), height: ScaledPixels(80.0) } };

        let mut scene = Scene::default();
        scene.insert_primitive(solid_quad(0, 0.0, 0.0, 64.0, 128.0, Rgba { r: 0.5, g: 1.0, b: 0.0, a: 1.0 }.into()));
        scene.insert_primitive(solid_quad(1, 64.0, 0.0, 64.0, 128.0, Rgba { r: 0.5, g: 0.0, b: 0.5, a: 1.0 }.into()));
        scene.insert_primitive(CompositorLayer {
            order: 2,
            bounds: mul_b,
            transformed_bounds: mul_b,
            content_mask: ContentMask { bounds: Bounds { origin: Point::default(), size: Size { width: ScaledPixels(128.0), height: ScaledPixels(128.0) } } },
            corner_radii: Corners::default(),
            opacity: 1.0,
            transform: TransformationMatrix::unit(),
            content_blur_radius: ScaledPixels(0.0),
            content_blur_algorithm: CompositorBlurAlgorithm::Auto,
            backdrop_blur_radius: ScaledPixels(0.0),
            backdrop_tint: Hsla::transparent_black(),
            blend_mode: CompositorBlendMode::Multiply,
            content: Arc::new(mul_child),
        });
        scene.insert_primitive(CompositorLayer {
            order: 3,
            bounds: scr_b,
            transformed_bounds: scr_b,
            content_mask: ContentMask { bounds: Bounds { origin: Point::default(), size: Size { width: ScaledPixels(128.0), height: ScaledPixels(128.0) } } },
            corner_radii: Corners::default(),
            opacity: 1.0,
            transform: TransformationMatrix::unit(),
            content_blur_radius: ScaledPixels(0.0),
            content_blur_algorithm: CompositorBlurAlgorithm::Auto,
            backdrop_blur_radius: ScaledPixels(0.0),
            backdrop_tint: Hsla::transparent_black(),
            blend_mode: CompositorBlendMode::Screen,
            content: Arc::new(scr_child),
        });
        scene.finish();
        assert!(scene.needs_backdrop_capture());

        let img = renderer.render_scene_to_image(&scene, Size { width: DevicePixels(128), height: DevicePixels(128) })?;
        near(px(&img, 30, 50), [64, 128, 0, 255], 8, "DX11 G2 Multiply");
        near(px(&img, 90, 50), [191, 128, 128, 255], 8, "DX11 G2 Screen");
        let t = gpui::latest_compositor_telemetry();
        assert_eq!(t.backend, 3);
        assert!(t.compositor_layers_drawn >= 2);
        assert!(t.backdrop_captures_executed >= 2);

        // 2. G4 Auto blur selection + DevTools override
        let mut blur_child = Scene::default();
        blur_child.insert_primitive(solid_quad(0, 16.0, 16.0, 64.0, 64.0, gpui::white()));
        blur_child.finish();
        let b_blur = Bounds { origin: Point { x: ScaledPixels(16.0), y: ScaledPixels(16.0) }, size: Size { width: ScaledPixels(64.0), height: ScaledPixels(64.0) } };
        let mut s_blur = Scene::default();
        s_blur.insert_primitive(CompositorLayer {
            order: 0,
            bounds: b_blur,
            transformed_bounds: b_blur,
            content_mask: ContentMask { bounds: Bounds { origin: Point::default(), size: Size { width: ScaledPixels(128.0), height: ScaledPixels(128.0) } } },
            corner_radii: Corners::default(),
            opacity: 1.0,
            transform: TransformationMatrix::unit(),
            content_blur_radius: ScaledPixels(14.0),
            content_blur_algorithm: CompositorBlurAlgorithm::Auto,
            backdrop_blur_radius: ScaledPixels(0.0),
            backdrop_tint: Hsla::transparent_black(),
            blend_mode: CompositorBlendMode::Normal,
            content: Arc::new(blur_child),
        });
        s_blur.finish();
        let _ = renderer.render_scene_to_image(&s_blur, Size { width: DevicePixels(128), height: DevicePixels(128) })?;
        assert_eq!(gpui::latest_compositor_telemetry().last_resolved_blur_algorithm, CompositorBlurAlgorithm::DualKawase);

        gpui::set_compositor_blur_algorithm_override(Some(CompositorBlurAlgorithm::GaussianSeparable));
        let _ = renderer.render_scene_to_image(&s_blur, Size { width: DevicePixels(128), height: DevicePixels(128) })?;
        assert_eq!(gpui::latest_compositor_telemetry().last_resolved_blur_algorithm, CompositorBlurAlgorithm::GaussianSeparable);
        gpui::set_compositor_blur_algorithm_override(None);

        Ok(())
    }
}
"""
    src = src + dx11_tests
    path.write_text(src, encoding="utf-8")
    return True


def patch_windows_lib_rs(path: Path) -> bool:
    if not path.is_file():
        return False
    src = path.read_text(encoding="utf-8")
    if MARKER in src:
        return False
    src = replace_once(
        src,
        "pub use platform::WindowsPlatform;",
        f"// {MARKER}\npub use platform::WindowsPlatform;\n#[cfg(any(test, feature = \"test-support\"))]\npub use directx_renderer::compositor_tests::dx11_g2_g5_compositor_and_blur_parity_check;",
        "gpui_windows export dx11_g2_g5_compositor_and_blur_parity_check",
    )
    path.write_text(src, encoding="utf-8")
    return True


def patch_metal_shaders(path: Path) -> bool:
    if not path.is_file():
        return False
    src = path.read_text(encoding="utf-8")
    if MARKER in src:
        return False

    replacements = [
        (
            """float4 to_device_position_impl(float2 position,
                               constant Size_DevicePixels *viewport_size);
float4 to_device_position(float2 unit_vertex, Bounds_ScaledPixels bounds,
                          constant Size_DevicePixels *viewport_size);
float4 to_device_position_transformed(float2 unit_vertex, Bounds_ScaledPixels bounds,
                          TransformationMatrix transformation,
                          constant Size_DevicePixels *input_viewport_size);""",
            f"""// {MARKER} forward decls
float4 to_device_position_impl(float2 position,
                               constant Size_DevicePixels *viewport_size,
                               constant float2 *viewport_origin);
float4 to_device_position(float2 unit_vertex, Bounds_ScaledPixels bounds,
                          constant Size_DevicePixels *viewport_size,
                          constant float2 *viewport_origin);
float4 to_device_position_transformed(float2 unit_vertex, Bounds_ScaledPixels bounds,
                          TransformationMatrix transformation,
                          constant Size_DevicePixels *input_viewport_size,
                          constant float2 *viewport_origin);""",
            "shaders.metal forward decls",
        ),
        (
            """float4 to_device_position_impl(float2 position,
                               constant Size_DevicePixels *input_viewport_size) {
  float2 viewport_size = float2((float)input_viewport_size->width,
                                (float)input_viewport_size->height);
  float2 device_position =
      position / viewport_size * float2(2., -2.) + float2(-1., 1.);
  return float4(device_position, 0., 1.);
}

float4 to_device_position(float2 unit_vertex, Bounds_ScaledPixels bounds,
                          constant Size_DevicePixels *input_viewport_size) {
  float2 position =
      unit_vertex * float2(bounds.size.width, bounds.size.height) +
      float2(bounds.origin.x, bounds.origin.y);
  return to_device_position_impl(position, input_viewport_size);
}""",
            """float4 to_device_position_impl(float2 position,
                               constant Size_DevicePixels *input_viewport_size,
                               constant float2 *viewport_origin) {
  float2 viewport_size = float2((float)input_viewport_size->width,
                                (float)input_viewport_size->height);
  float2 device_position =
      (position - *viewport_origin) / viewport_size * float2(2., -2.) + float2(-1., 1.);
  return float4(device_position, 0., 1.);
}

float4 to_device_position(float2 unit_vertex, Bounds_ScaledPixels bounds,
                          constant Size_DevicePixels *input_viewport_size,
                          constant float2 *viewport_origin) {
  float2 position =
      unit_vertex * float2(bounds.size.width, bounds.size.height) +
      float2(bounds.origin.x, bounds.origin.y);
  return to_device_position_impl(position, input_viewport_size, viewport_origin);
}""",
            "shaders.metal to_device_position_impl",
        ),
        (
            """float4 to_device_position_transformed(float2 unit_vertex, Bounds_ScaledPixels bounds,
                          TransformationMatrix transformation,
                          constant Size_DevicePixels *input_viewport_size) {
  float2 position =
      unit_vertex * float2(bounds.size.width, bounds.size.height) +
      float2(bounds.origin.x, bounds.origin.y);

  // Apply the transformation matrix to the position via matrix multiplication.
  float2 transformed_position = float2(0, 0);
  transformed_position[0] = position[0] * transformation.rotation_scale[0][0] + position[1] * transformation.rotation_scale[0][1];
  transformed_position[1] = position[0] * transformation.rotation_scale[1][0] + position[1] * transformation.rotation_scale[1][1];

  // Add in the translation component of the transformation matrix.
  transformed_position[0] += transformation.translation[0];
  transformed_position[1] += transformation.translation[1];

  float2 viewport_size = float2((float)input_viewport_size->width,
                                (float)input_viewport_size->height);
  float2 device_position =
      transformed_position / viewport_size * float2(2., -2.) + float2(-1., 1.);
  return float4(device_position, 0., 1.);
}""",
            """float4 to_device_position_transformed(float2 unit_vertex, Bounds_ScaledPixels bounds,
                          TransformationMatrix transformation,
                          constant Size_DevicePixels *input_viewport_size,
                          constant float2 *viewport_origin) {
  float2 position =
      unit_vertex * float2(bounds.size.width, bounds.size.height) +
      float2(bounds.origin.x, bounds.origin.y);

  // Apply the transformation matrix to the position via matrix multiplication.
  float2 transformed_position = float2(0, 0);
  transformed_position[0] = position[0] * transformation.rotation_scale[0][0] + position[1] * transformation.rotation_scale[0][1];
  transformed_position[1] = position[0] * transformation.rotation_scale[1][0] + position[1] * transformation.rotation_scale[1][1];

  // Add in the translation component of the transformation matrix.
  transformed_position[0] += transformation.translation[0];
  transformed_position[1] += transformation.translation[1];

  return to_device_position_impl(transformed_position, input_viewport_size, viewport_origin);
}""",
            "shaders.metal to_device_position_transformed",
        ),
        (
            """    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]],
    constant float *depth_scale [[buffer(GlobalInputIndex_DepthScale)]]) {""",
            """    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]],
    constant float *depth_scale [[buffer(GlobalInputIndex_DepthScale)]],
    constant float2 *viewport_origin [[buffer(GlobalInputIndex_ViewportOrigin)]]) {""",
            "shaders.metal quad_vertex args",
        ),
        (
            """      to_device_position_impl(clipped.position, viewport_size);""",
            """      to_device_position_impl(clipped.position, viewport_size, viewport_origin);""",
            "shaders.metal quad/shadow/poly/surface to_device_position_impl",
        ),
        (
            """fragment float4 quad_fragment(QuadFragmentInput input [[stage_in]],
                              constant Quad *quads
                              [[buffer(QuadInputIndex_Quads)]]) {
  if ((input.quad_id & SIMPLE_PRIMITIVE_FLAG) != 0u) {
    return input.background.color0;
  }

  Quad quad = quads[input.quad_id];
  float4 background = background_color(input.background, quad.background,
                                       quad.bounds, input.position.xy);
  bool unrounded = !has_rounded_corners(quad.corner_radii);

  float2 size = float2(quad.bounds.size.width, quad.bounds.size.height);
  float2 half_size = size / 2.0;
  float2 point = input.position.xy - float2(quad.bounds.origin.x, quad.bounds.origin.y);""",
            """fragment float4 quad_fragment(QuadFragmentInput input [[stage_in]],
                              constant Quad *quads
                              [[buffer(QuadInputIndex_Quads)]],
                              constant float2 *viewport_origin
                              [[buffer(GlobalInputIndex_ViewportOrigin)]]) {
  if ((input.quad_id & SIMPLE_PRIMITIVE_FLAG) != 0u) {
    return input.background.color0;
  }

  float2 frag_pos = input.position.xy + *viewport_origin;
  Quad quad = quads[input.quad_id];
  float4 background = background_color(input.background, quad.background,
                                       quad.bounds, frag_pos);
  bool unrounded = !has_rounded_corners(quad.corner_radii);

  float2 size = float2(quad.bounds.size.width, quad.bounds.size.height);
  float2 half_size = size / 2.0;
  float2 point = frag_pos - float2(quad.bounds.origin.x, quad.bounds.origin.y);""",
            "shaders.metal quad_fragment",
        ),
        (
            """    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]],
    constant float *depth_scale [[buffer(GlobalInputIndex_DepthScale)]]) {
  uint quad_id = *quad_count - 1u - instance_id;""",
            """    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]],
    constant float *depth_scale [[buffer(GlobalInputIndex_DepthScale)]],
    constant float2 *viewport_origin [[buffer(GlobalInputIndex_ViewportOrigin)]]) {
  uint quad_id = *quad_count - 1u - instance_id;""",
            "shaders.metal opaque_quad_vertex args",
        ),
        (
            """    constant Shadow *shadows [[buffer(ShadowInputIndex_Shadows)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]]) {""",
            """    constant Shadow *shadows [[buffer(ShadowInputIndex_Shadows)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]],
    constant float2 *viewport_origin [[buffer(GlobalInputIndex_ViewportOrigin)]]) {""",
            "shaders.metal shadow_vertex args",
        ),
        (
            """fragment float4 shadow_fragment(ShadowFragmentInput input [[stage_in]],
                                constant Shadow *shadows
                                [[buffer(ShadowInputIndex_Shadows)]]) {
  Shadow shadow = shadows[input.shadow_id];

  float alpha;
  if (shadow.blur_radius == 0.) {
    float distance = quad_sdf(input.position.xy, shadow.shape_bounds,
                              shadow.shape_corner_radii);
    alpha = saturate(0.5 - distance);
  } else {
    float2 origin = float2(shadow.shape_bounds.origin.x, shadow.shape_bounds.origin.y);
    float2 size = float2(shadow.shape_bounds.size.width, shadow.shape_bounds.size.height);
    float2 center = origin + size / 2.;
    PreparedBlurredRoundedRect blur = {input.blur_shape, input.blur_r1,
                                       input.blur_exponent, input.blur_scale};
    alpha = blurred_rounded_rect(input.position.xy - center, blur);
  }

  if (shadow.inset != 0u) {
    // The inset shadow is the complement of the (blurred) hole rect, clipped to the element.
    // `saturate(0.5 - d)` gives a 1-pixel antialiased edge: d <= -0.5 -> 1, d >= 0.5 -> 0.
    alpha = 1. - alpha;
    float element_distance =
        quad_sdf(input.position.xy, shadow.bounds, shadow.corner_radii);""",
            """fragment float4 shadow_fragment(ShadowFragmentInput input [[stage_in]],
                                constant Shadow *shadows
                                [[buffer(ShadowInputIndex_Shadows)]],
                                constant float2 *viewport_origin
                                [[buffer(GlobalInputIndex_ViewportOrigin)]]) {
  float2 frag_pos = input.position.xy + *viewport_origin;
  Shadow shadow = shadows[input.shadow_id];

  float alpha;
  if (shadow.blur_radius == 0.) {
    float distance = quad_sdf(frag_pos, shadow.shape_bounds,
                              shadow.shape_corner_radii);
    alpha = saturate(0.5 - distance);
  } else {
    float2 origin = float2(shadow.shape_bounds.origin.x, shadow.shape_bounds.origin.y);
    float2 size = float2(shadow.shape_bounds.size.width, shadow.shape_bounds.size.height);
    float2 center = origin + size / 2.;
    PreparedBlurredRoundedRect blur = {input.blur_shape, input.blur_r1,
                                       input.blur_exponent, input.blur_scale};
    alpha = blurred_rounded_rect(frag_pos - center, blur);
  }

  if (shadow.inset != 0u) {
    // The inset shadow is the complement of the (blurred) hole rect, clipped to the element.
    // `saturate(0.5 - d)` gives a 1-pixel antialiased edge: d <= -0.5 -> 1, d >= 0.5 -> 0.
    alpha = 1. - alpha;
    float element_distance =
        quad_sdf(frag_pos, shadow.bounds, shadow.corner_radii);""",
            "shaders.metal shadow_fragment",
        ),
        (
            """    constant Underline *underlines [[buffer(UnderlineInputIndex_Underlines)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]]) {""",
            """    constant Underline *underlines [[buffer(UnderlineInputIndex_Underlines)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]],
    constant float2 *viewport_origin [[buffer(GlobalInputIndex_ViewportOrigin)]]) {""",
            "shaders.metal underline_vertex args",
        ),
        (
            """fragment float4 underline_fragment(UnderlineFragmentInput input [[stage_in]],
                                   constant Underline *underlines
                                   [[buffer(UnderlineInputIndex_Underlines)]]) {""",
            """fragment float4 underline_fragment(UnderlineFragmentInput input [[stage_in]],
                                   constant Underline *underlines
                                   [[buffer(UnderlineInputIndex_Underlines)]],
                                   constant float2 *viewport_origin
                                   [[buffer(GlobalInputIndex_ViewportOrigin)]]) {""",
            "shaders.metal underline_fragment args",
        ),
        (
            "  float2 st = ((input.position.xy - origin) / underline.bounds.size.height) -",
            "  float2 st = (((input.position.xy + *viewport_origin) - origin) / underline.bounds.size.height) -",
            "shaders.metal underline_fragment st",
        ),
        (
            """    constant MonochromeSprite *sprites [[buffer(SpriteInputIndex_Sprites)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]],
    constant Size_DevicePixels *atlas_size
    [[buffer(SpriteInputIndex_AtlasTextureSize)]]) {
  float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
  MonochromeSprite sprite = sprites[sprite_id];
  float4 device_position =
      to_device_position_transformed(unit_vertex, sprite.bounds, sprite.transformation, viewport_size);""",
            """    constant MonochromeSprite *sprites [[buffer(SpriteInputIndex_Sprites)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]],
    constant Size_DevicePixels *atlas_size
    [[buffer(SpriteInputIndex_AtlasTextureSize)]],
    constant float2 *viewport_origin [[buffer(GlobalInputIndex_ViewportOrigin)]]) {
  float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
  MonochromeSprite sprite = sprites[sprite_id];
  float4 device_position =
      to_device_position_transformed(unit_vertex, sprite.bounds, sprite.transformation, viewport_size, viewport_origin);""",
            "shaders.metal monochrome_sprite_vertex",
        ),
        (
            """    constant PolychromeSprite *sprites [[buffer(SpriteInputIndex_Sprites)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]],
    constant Size_DevicePixels *atlas_size
    [[buffer(SpriteInputIndex_AtlasTextureSize)]]) {""",
            """    constant PolychromeSprite *sprites [[buffer(SpriteInputIndex_Sprites)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]],
    constant Size_DevicePixels *atlas_size
    [[buffer(SpriteInputIndex_AtlasTextureSize)]],
    constant float2 *viewport_origin [[buffer(GlobalInputIndex_ViewportOrigin)]]) {""",
            "shaders.metal polychrome_sprite_vertex args",
        ),
        (
            """fragment float4 polychrome_sprite_fragment(
    PolychromeSpriteFragmentInput input [[stage_in]],
    constant PolychromeSprite *sprites [[buffer(SpriteInputIndex_Sprites)]],
    texture2d<float> atlas_texture [[texture(SpriteInputIndex_AtlasTexture)]]) {""",
            """fragment float4 polychrome_sprite_fragment(
    PolychromeSpriteFragmentInput input [[stage_in]],
    constant PolychromeSprite *sprites [[buffer(SpriteInputIndex_Sprites)]],
    texture2d<float> atlas_texture [[texture(SpriteInputIndex_AtlasTexture)]],
    constant float2 *viewport_origin [[buffer(GlobalInputIndex_ViewportOrigin)]]) {""",
            "shaders.metal polychrome_sprite_fragment args",
        ),
        (
            "      quad_sdf(input.position.xy, sprite.bounds, sprite.corner_radii);",
            "      quad_sdf(input.position.xy + *viewport_origin, sprite.bounds, sprite.corner_radii);",
            "shaders.metal polychrome_sprite_fragment sdf",
        ),
        (
            """    constant PathTile *tiles [[buffer(PathTileInputIndex_Tiles)]],
    constant PathPaint *paints [[buffer(PathTileInputIndex_Paints)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]]) {""",
            """    constant PathTile *tiles [[buffer(PathTileInputIndex_Tiles)]],
    constant PathPaint *paints [[buffer(PathTileInputIndex_Paints)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]],
    constant float2 *viewport_origin [[buffer(GlobalInputIndex_ViewportOrigin)]]) {""",
            "shaders.metal path_tile_vertex args",
        ),
        (
            """      to_device_position_impl(position, viewport_size),""",
            """      to_device_position_impl(position, viewport_size, viewport_origin),""",
            "shaders.metal path_tile_vertex device_position",
        ),
        (
            """fragment float4 path_tile_fragment(
    PathTileFragmentInput input [[stage_in]],
    constant PathTile *tiles [[buffer(PathTileInputIndex_Tiles)]],
    constant PathCurve *curves [[buffer(PathTileInputIndex_Curves)]],
    constant PathPaint *paints [[buffer(PathTileInputIndex_Paints)]]) {
  float2 center = floor(input.position.xy) + 0.5;""",
            """fragment float4 path_tile_fragment(
    PathTileFragmentInput input [[stage_in]],
    constant PathTile *tiles [[buffer(PathTileInputIndex_Tiles)]],
    constant PathCurve *curves [[buffer(PathTileInputIndex_Curves)]],
    constant PathPaint *paints [[buffer(PathTileInputIndex_Paints)]],
    constant float2 *viewport_origin [[buffer(GlobalInputIndex_ViewportOrigin)]]) {
  float2 frag_pos = input.position.xy + *viewport_origin;
  float2 center = floor(frag_pos) + 0.5;""",
            "shaders.metal path_tile_fragment center",
        ),
        (
            """  float4 color = background_color(input.background, paint.color,
                                  paint.bounds, input.position.xy);""",
            """  float4 color = background_color(input.background, paint.color,
                                  paint.bounds, frag_pos);""",
            "shaders.metal path_tile_fragment bg",
        ),
        (
            """    constant SurfaceBounds *surfaces [[buffer(SurfaceInputIndex_Surfaces)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]],
    constant Size_DevicePixels *texture_size
    [[buffer(SurfaceInputIndex_TextureSize)]]) {""",
            """    constant SurfaceBounds *surfaces [[buffer(SurfaceInputIndex_Surfaces)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(GlobalInputIndex_ViewportSize)]],
    constant Size_DevicePixels *texture_size
    [[buffer(SurfaceInputIndex_TextureSize)]],
    constant float2 *viewport_origin [[buffer(GlobalInputIndex_ViewportOrigin)]]) {""",
            "shaders.metal surface_vertex args",
        ),
    ]
    # Note: to_device_position_impl(clipped.position, viewport_size) appears in 5 places:
    # quad_vertex, opaque_quad_vertex, shadow_vertex, underline_vertex, polychrome_sprite_vertex, surface_vertex (total 6)
    src = src.replace(
        "to_device_position_impl(clipped.position, viewport_size)",
        "to_device_position_impl(clipped.position, viewport_size, viewport_origin)",
    )
    for old, new, lbl in replacements:
        if lbl == "shaders.metal quad/shadow/poly/surface to_device_position_impl":
            continue
        src = replace_once(src, old, new, lbl)

    compositor_metal = """
// --- cavetto compositor & blur passes (Metal) --- //

struct CompositorPassParams {
  float4 bounds;            // xy = origin, zw = size
  float4 content_mask;      // xy = origin, zw = size
  float4 corner_radii;      // tl, tr, br, bl
  float4 transform_rows;    // xy = row0, zw = row1
  float4 trans_uv_off;      // xy = translation, zw = uv_offset
  float4 uv_opacity_blur;   // xy = uv_scale, z = opacity, w = blur_sigma
  float4 tint_color;
  float4 target_blur_step;  // xy = target_size, zw = blur_step
  float4 clip_bounds;       // xy = origin, zw = size
  uint4 flags;              // x = blend_mode, y = mode, z = backdrop_has_tint, w = has_rounded_clip
  float4 bd_geom;           // xy = bd_origin, zw = bd_inv_bucket
  float4 bd_max_uv_pad;     // xy = bd_max_uv
};

struct CompositorVarying {
  float4 position [[position]];
  float2 local_pos;
  float2 world_pos;
  float2 uv;
};

vertex CompositorVarying compositor_vertex(
    uint vertex_id [[vertex_id]],
    constant CompositorPassParams &params [[buffer(0)]],
    constant float2 *viewport_origin [[buffer(GlobalInputIndex_ViewportOrigin)]]) {
  float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
  float2 local_pos = params.bounds.xy + unit_vertex * params.bounds.zw;

  float2 world_pos = local_pos;
  if (params.flags.y == 0u) {
    world_pos = float2(
        dot(params.transform_rows.xy, local_pos),
        dot(params.transform_rows.zw, local_pos)
    ) + params.trans_uv_off.xy;
  }

  float2 device_pos = (world_pos - *viewport_origin) / params.target_blur_step.xy * float2(2.0, -2.0) + float2(-1.0, 1.0);

  CompositorVarying out;
  out.position = float4(device_pos, 0.0, 1.0);
  out.local_pos = local_pos;
  out.world_pos = world_pos;
  out.uv = params.trans_uv_off.zw + unit_vertex * params.uv_opacity_blur.xy;
  return out;
}

float4 compositor_gaussian_blur(
    texture2d<float> tex,
    sampler samp,
    float2 uv,
    float2 step_vec,
    float sigma,
    float2 max_uv) {
  float s = max(sigma, 0.5);
  float4 acc = float4(0.0);
  float w_sum = 0.0;
  for (int i = -4; i <= 4; i++) {
    float fi = float(i);
    float w = exp(-0.5 * (fi * fi) / (s * s * 0.25 + 1.0));
    float2 sample_uv = clamp(uv + step_vec * fi * max(s / 2.5, 1.0), float2(0.0), max_uv);
    acc += tex.sample(samp, sample_uv, level(0.0)) * w;
    w_sum += w;
  }
  return acc / max(w_sum, 1e-5);
}

float4 compositor_kawase_sample(
    texture2d<float> tex,
    sampler samp,
    float2 uv,
    float2 halfpixel,
    bool is_upsample,
    float2 max_uv) {
  if (!is_upsample) {
    float4 sum = tex.sample(samp, clamp(uv, float2(0.0), max_uv), level(0.0)) * 4.0;
    sum += tex.sample(samp, clamp(uv - halfpixel, float2(0.0), max_uv), level(0.0));
    sum += tex.sample(samp, clamp(uv + halfpixel, float2(0.0), max_uv), level(0.0));
    sum += tex.sample(samp, clamp(uv + float2(halfpixel.x, -halfpixel.y), float2(0.0), max_uv), level(0.0));
    sum += tex.sample(samp, clamp(uv - float2(halfpixel.x, -halfpixel.y), float2(0.0), max_uv), level(0.0));
    return sum / 8.0;
  } else {
    float4 sum = tex.sample(samp, clamp(uv + float2(-halfpixel.x * 2.0, 0.0), float2(0.0), max_uv), level(0.0));
    sum += tex.sample(samp, clamp(uv + float2(-halfpixel.x, halfpixel.y), float2(0.0), max_uv), level(0.0)) * 2.0;
    sum += tex.sample(samp, clamp(uv + float2(0.0, halfpixel.y * 2.0), float2(0.0), max_uv), level(0.0));
    sum += tex.sample(samp, clamp(uv + halfpixel, float2(0.0), max_uv), level(0.0)) * 2.0;
    sum += tex.sample(samp, clamp(uv + float2(halfpixel.x * 2.0, 0.0), float2(0.0), max_uv), level(0.0));
    sum += tex.sample(samp, clamp(uv + float2(halfpixel.x, -halfpixel.y), float2(0.0), max_uv), level(0.0)) * 2.0;
    sum += tex.sample(samp, clamp(uv + float2(0.0, -halfpixel.y * 2.0), float2(0.0), max_uv), level(0.0));
    sum += tex.sample(samp, clamp(uv - halfpixel, float2(0.0), max_uv), level(0.0)) * 2.0;
    return sum / 12.0;
  }
}

fragment float4 compositor_fragment(
    CompositorVarying input [[stage_in]],
    constant CompositorPassParams &params [[buffer(0)]],
    constant float2 *viewport_origin [[buffer(GlobalInputIndex_ViewportOrigin)]],
    texture2d<float> t_compositor [[texture(0)]],
    texture2d<float> t_backdrop [[texture(1)]]) {
  constexpr sampler s_compositor(coord::normalized, address::clamp_to_edge, filter::linear);
  float2 max_uv = max(params.trans_uv_off.zw + params.uv_opacity_blur.xy - params.target_blur_step.zw * 0.5, float2(0.0));
  uint mode = params.flags.y;
  if (mode == 1u) {
    return compositor_gaussian_blur(t_compositor, s_compositor, input.uv, float2(params.target_blur_step.z, 0.0), params.uv_opacity_blur.w, max_uv);
  }
  if (mode == 2u) {
    return compositor_gaussian_blur(t_compositor, s_compositor, input.uv, float2(0.0, params.target_blur_step.w), params.uv_opacity_blur.w, max_uv);
  }
  if (mode == 5u) {
    return compositor_kawase_sample(t_compositor, s_compositor, input.uv, params.target_blur_step.zw, false, max_uv);
  }
  if (mode == 6u) {
    return compositor_kawase_sample(t_compositor, s_compositor, input.uv, params.target_blur_step.zw, true, max_uv);
  }
  if (mode == 4u) {
    return t_compositor.sample(s_compositor, clamp(input.uv, float2(0.0), max_uv), level(0.0));
  }

  float2 wp = input.world_pos;
  if (wp.x < params.content_mask.x
      || wp.y < params.content_mask.y
      || wp.x > params.content_mask.x + params.content_mask.z
      || wp.y > params.content_mask.y + params.content_mask.w) {
    discard_fragment();
  }

  float coverage = 1.0;
  if (params.flags.w != 0u) {
    Bounds_ScaledPixels clip_b = {
      {ScaledPixels(params.clip_bounds.x), ScaledPixels(params.clip_bounds.y)},
      {ScaledPixels(params.clip_bounds.z), ScaledPixels(params.clip_bounds.w)}
    };
    Corners_ScaledPixels cr = {
      ScaledPixels(params.corner_radii.x),
      ScaledPixels(params.corner_radii.y),
      ScaledPixels(params.corner_radii.z),
      ScaledPixels(params.corner_radii.w)
    };
    float sdf = quad_sdf(input.local_pos, clip_b, cr);
    coverage = saturate(0.5 - sdf);
  }
  if (coverage <= 0.0) {
    discard_fragment();
  }

  float4 texel = t_compositor.sample(s_compositor, clamp(input.uv, float2(0.0), float2(1.0)), level(0.0));

  if (mode == 3u) {
    if (params.flags.z != 0u) {
      float ta = params.tint_color.a;
      float4 tint_premul = float4(params.tint_color.rgb * ta, ta);
      texel = float4(tint_premul.rgb + texel.rgb * (1.0 - ta), ta + texel.a * (1.0 - ta));
    }
    return texel * coverage;
  }

  float4 src = texel * (params.uv_opacity_blur.z * coverage);
  uint blend_mode = params.flags.x;
  if (blend_mode == 1u || blend_mode == 2u) {
    float2 frag_pos = input.position.xy + *viewport_origin;
    float2 bd_uv = clamp((frag_pos - params.bd_geom.xy) * params.bd_geom.zw, float2(0.0), params.bd_max_uv_pad.xy);
    float4 dst = t_backdrop.sample(s_compositor, bd_uv, level(0.0));
    float out_a = src.a + dst.a * (1.0 - src.a);
    float3 out_rgb;
    if (blend_mode == 1u) {
      out_rgb = src.rgb * (1.0 - dst.a) + dst.rgb * (1.0 - src.a) + src.rgb * dst.rgb;
    } else {
      out_rgb = src.rgb + dst.rgb - src.rgb * dst.rgb;
    }
    return float4(out_rgb, out_a);
  }
  return src;
}
"""
    src = src + compositor_metal
    path.write_text(src, encoding="utf-8")
    return True


def _metal_batch_depth(src: str) -> str:
    # Only patch the active encoder. The old, unreachable GPUI renderer
    # retained below it already sets the viewport for each batch.
    start = src.index("    fn encode_scene_into_target(")
    end = src.index("    fn draw_primitives_to_texture(", start)
    scene = replace_once(
        src[start:end],
        """        let mut path_tile_cursor = 0;
        for batch in scene.batches() {
            match batch {""",
        """        let mut scene_quad_cursor: u32 = 0;
        let mut path_tile_cursor = 0;
        for batch in scene.batches() {
            // Preserve GPUI's opaque-quad depth prepass. Sprites and paths
            // output z=0, which fails Greater even against the clear depth.
            let (znear, zfar) = if matches!(&batch, PrimitiveBatch::Quads(_)) {
                (0.0, 1.0)
            } else {
                let depth = quad_depth(scene_quad_cursor, depth_scale) as f64;
                (depth, depth)
            };
            command_encoder.setViewport(MTLViewport {
                originX: 0.0,
                originY: 0.0,
                width: i32::from(viewport_size.width) as f64,
                height: i32::from(viewport_size.height) as f64,
                znear,
                zfar,
            });

            match batch {""",
        "Metal scene batch depth",
    )
    scene = replace_once(
        scene,
        """                PrimitiveBatch::Quads(range) => {
                    self.draw_quads(range, instance_bindings, &command_encoder);""",
        """                PrimitiveBatch::Quads(range) => {
                    scene_quad_cursor += range.len() as u32;
                    self.draw_quads(range, instance_bindings, &command_encoder);""",
        "Metal scene quad cursor",
    )
    return src[:start] + scene + src[end:]


def patch_metal_renderer(path: Path) -> bool:
    if not path.is_file():
        return False
    src = path.read_text(encoding="utf-8")
    if MARKER in src:
        # Repair existing v1 checkouts without reapplying the full compositor.
        updated = _metal_batch_depth(src)
        if updated == src:
            return False
        path.write_text(updated, encoding="utf-8")
        return True

    src = replace_once(
        src,
        "use gpui::{",
        f"// {MARKER}\nuse gpui::{{CompositorBlendMode, CompositorBlurAlgorithm, CompositorLayer, CompositorTelemetry,",
        "metal_renderer gpui imports",
    )

    src = replace_once(
        src,
        """    MTLTextureUsage, MTLViewport,
};
#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
use objc2_metal::{MTLBlitCommandEncoder, MTLOrigin, MTLRegion, MTLSize};""",
        """    MTLBlitCommandEncoder, MTLOrigin, MTLSize, MTLTextureUsage, MTLViewport,
};
#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
use objc2_metal::MTLRegion;""",
        "metal_renderer objc2_metal imports",
    )

    src = replace_once(
        src,
        "pub struct MetalRenderer {",
        """#[derive(Clone, Copy, Debug, Default)]
pub struct MetalCompositorStats {
    pub targets_created: u64,
    pub targets_reused: u64,
    pub targets_evicted: u64,
    pub active_pool_bytes: u64,
    pub compositor_layers_drawn: u64,
    pub blur_passes_executed: u64,
    pub backdrop_captures_executed: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CompositorPassParams {
    bounds_origin: [f32; 2],
    bounds_size: [f32; 2],
    content_mask_origin: [f32; 2],
    content_mask_size: [f32; 2],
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
    clip_origin: [f32; 2],
    clip_size: [f32; 2],
    blend_mode: u32,
    mode: u32,
    backdrop_has_tint: u32,
    has_rounded_clip: u32,
    bd_origin: [f32; 2],
    bd_inv_bucket: [f32; 2],
    bd_max_uv: [f32; 2],
    _pad_bd: [u32; 2],
}

const _: () = assert!(std::mem::size_of::<CompositorPassParams>() == 192);

struct MetalPooledTarget {
    texture: Retained<ProtocolObject<dyn MTLTexture>>,
    bucket_width: u32,
    bucket_height: u32,
    byte_size: u64,
    last_used_frame: u64,
}

struct MetalTargetPool {
    entries: Vec<MetalPooledTarget>,
    total_bytes: u64,
    max_bytes: u64,
    frame_epoch: u64,
    stats: MetalCompositorStats,
}

impl MetalTargetPool {
    fn new(max_bytes: u64) -> Self {
        Self {
            entries: Vec::new(),
            total_bytes: 0,
            max_bytes,
            frame_epoch: 0,
            stats: MetalCompositorStats::default(),
        }
    }

    fn begin_frame(&mut self) {
        self.frame_epoch += 1;
        let current = self.frame_epoch;
        let mut evicted = 0u64;
        let mut i = 0;
        while i < self.entries.len() {
            if current.saturating_sub(self.entries[i].last_used_frame) > 4 {
                let removed = self.entries.swap_remove(i);
                self.total_bytes = self.total_bytes.saturating_sub(removed.byte_size);
                evicted += 1;
            } else {
                i += 1;
            }
        }
        self.stats.targets_evicted += evicted;
        self.stats.active_pool_bytes = self.total_bytes;
    }

    fn acquire(
        &mut self,
        device: &ProtocolObject<dyn MTLDevice>,
        req_w: u32,
        req_h: u32,
    ) -> Result<MetalPooledTarget> {
        let bw = req_w.max(1).next_power_of_two().min(4096);
        let bh = req_h.max(1).next_power_of_two().min(4096);
        if let Some(idx) = self
            .entries
            .iter()
            .position(|e| e.bucket_width == bw && e.bucket_height == bh)
        {
            let mut t = self.entries.swap_remove(idx);
            t.last_used_frame = self.frame_epoch;
            self.stats.targets_reused += 1;
            self.stats.active_pool_bytes = self.total_bytes;
            return Ok(t);
        }

        let byte_size = u64::from(bw) * u64::from(bh) * 4;
        while self.total_bytes + byte_size > self.max_bytes && !self.entries.is_empty() {
            let mut oldest_idx = 0;
            for idx in 1..self.entries.len() {
                if self.entries[idx].last_used_frame < self.entries[oldest_idx].last_used_frame {
                    oldest_idx = idx;
                }
            }
            let removed = self.entries.swap_remove(oldest_idx);
            self.total_bytes = self.total_bytes.saturating_sub(removed.byte_size);
            self.stats.targets_evicted += 1;
        }

        let desc = MTLTextureDescriptor::new();
        unsafe {
            desc.setWidth(bw as usize);
            desc.setHeight(bh as usize);
        }
        desc.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
        desc.setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
        desc.setStorageMode(MTLStorageMode::Private);
        let texture = device
            .newTextureWithDescriptor(&desc)
            .context("allocating Metal pooled compositor texture")?;

        self.total_bytes += byte_size;
        self.stats.targets_created += 1;
        self.stats.active_pool_bytes = self.total_bytes;

        Ok(MetalPooledTarget {
            texture,
            bucket_width: bw,
            bucket_height: bh,
            byte_size,
            last_used_frame: self.frame_epoch,
        })
    }

    fn release(&mut self, target: MetalPooledTarget) {
        let mut t = target;
        t.last_used_frame = self.frame_epoch;
        self.entries.push(t);
        self.stats.active_pool_bytes = self.total_bytes;
    }
}

struct PreparedMetalSceneInstances {
    bindings: InstanceBindings,
    compositor_layers: Vec<Option<PreparedMetalSceneInstances>>,
}

fn write_scene_instances_recursive(
    scene: &Scene,
    writer: &mut InstanceBufferWriter,
) -> Result<PreparedMetalSceneInstances> {
    let bindings = write_instances(scene, writer)?;
    let mut compositor_layers = Vec::with_capacity(scene.compositor_layers.len());
    for layer in &scene.compositor_layers {
        compositor_layers.push(Some(write_scene_instances_recursive(&layer.content, writer)?));
    }
    Ok(PreparedMetalSceneInstances {
        bindings,
        compositor_layers,
    })
}

pub struct MetalRenderer {""",
        "metal_renderer struct definitions",
    )

    src = replace_once(
        src,
        "    surfaces_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,",
        """    surfaces_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    compositor_blend_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    compositor_replace_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    dummy_backdrop_texture: Retained<ProtocolObject<dyn MTLTexture>>,
    target_pool: MetalTargetPool,
    offscreen_depth_texture: Option<Retained<ProtocolObject<dyn MTLTexture>>>,
    last_resolved_blur_algorithm: CompositorBlurAlgorithm,""",
        "metal_renderer struct fields",
    )

    src = replace_once(
        src,
        """        let surfaces_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "surfaces",
            "surface_vertex",
            "surface_fragment",
            MTLPixelFormat::BGRA8Unorm,
            true,
        )?;""",
        """        let surfaces_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "surfaces",
            "surface_vertex",
            "surface_fragment",
            MTLPixelFormat::BGRA8Unorm,
            true,
        )?;
        let compositor_blend_pipeline_state = build_compositor_pipeline_state(
            &device,
            &library,
            "compositor_blend",
            true,
        )?;
        let compositor_replace_pipeline_state = build_compositor_pipeline_state(
            &device,
            &library,
            "compositor_replace",
            false,
        )?;
        let dummy_desc = MTLTextureDescriptor::new();
        unsafe {
            dummy_desc.setWidth(1);
            dummy_desc.setHeight(1);
        }
        dummy_desc.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
        dummy_desc.setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
        dummy_desc.setStorageMode(MTLStorageMode::Private);
        let dummy_backdrop_texture = device
            .newTextureWithDescriptor(&dummy_desc)
            .context("creating Metal dummy backdrop texture")?;""",
        "metal_renderer build compositor pipelines",
    )

    src = replace_once(
        src,
        """            surfaces_pipeline_state,
            depth_write_state,
            depth_test_state,
            depth_texture: None,""",
        """            surfaces_pipeline_state,
            compositor_blend_pipeline_state,
            compositor_replace_pipeline_state,
            dummy_backdrop_texture,
            target_pool: MetalTargetPool::new(128 * 1024 * 1024),
            offscreen_depth_texture: None,
            last_resolved_blur_algorithm: CompositorBlurAlgorithm::GaussianSeparable,
            depth_write_state,
            depth_test_state,
            depth_texture: None,""",
        "metal_renderer new_internal Self init",
    )

    src = replace_once(
        src,
        """        let instance_bindings = write_instances(scene, &mut writer).with_context(|| {
            format!(
                "writing instance data: {} paths, {} shadows, {} quads, {} underlines, {} mono, {} poly, {} surfaces",
                scene.paths.len(),
                scene.shadows.len(),
                scene.quads.len(),
                scene.underlines.len(),
                scene.monochrome_sprites.len(),
                scene.polychrome_sprites.len(),
                scene.surfaces.len(),
            )
        })?;
        let mut surface_textures = Vec::new();
        let command_buffer = self.draw_primitives_to_texture(
            scene,
            &instance_bindings,
            texture,
            viewport_size,
            &mut surface_textures,
        )?;""",
        """        let prepared_instances =
            write_scene_instances_recursive(scene, &mut writer).with_context(|| {
                format!(
                    "writing instance data: {} paths, {} shadows, {} quads, {} underlines, {} mono, {} poly, {} surfaces",
                    scene.paths.len(),
                    scene.shadows.len(),
                    scene.quads.len(),
                    scene.underlines.len(),
                    scene.monochrome_sprites.len(),
                    scene.polychrome_sprites.len(),
                    scene.surfaces.len(),
                )
            })?;
        let mut surface_textures = Vec::new();
        let command_buffer = self.draw_primitives_to_texture(
            scene,
            &prepared_instances,
            texture,
            viewport_size,
            &mut surface_textures,
        )?;""",
        "metal_renderer render_frame recursive upload",
    )

    src = replace_once(
        src,
        """    fn draw_primitives_to_texture(
        &mut self,
        scene: &Scene,
        instance_bindings: &InstanceBindings,
        texture: &ProtocolObject<dyn MTLTexture>,
        viewport_size: Size<DevicePixels>,
        surface_textures: &mut Vec<CFRetained<CVMetalTexture>>,
    ) -> Result<Retained<ProtocolObject<dyn MTLCommandBuffer>>> {
        let command_queue = self.command_queue.clone();
        let command_buffer = command_queue
            .commandBuffer()
            .context("creating command buffer")?;
        let alpha = if self.opaque { 1. } else { 0. };
        let depth_texture = self.depth_texture_matching(texture)?;""",
        """    fn offscreen_depth_matching(
        &mut self,
        texture: &ProtocolObject<dyn MTLTexture>,
    ) -> Result<Retained<ProtocolObject<dyn MTLTexture>>> {
        let width = texture.width();
        let height = texture.height();
        let needs_new = self
            .offscreen_depth_texture
            .as_ref()
            .is_none_or(|d| d.width() != width || d.height() != height);
        if needs_new {
            let desc = MTLTextureDescriptor::new();
            unsafe {
                desc.setWidth(width);
                desc.setHeight(height);
            }
            desc.setPixelFormat(MTLPixelFormat::Depth32Float);
            desc.setUsage(MTLTextureUsage::RenderTarget);
            desc.setStorageMode(MTLStorageMode::Private);
            self.offscreen_depth_texture = Some(
                self.device
                    .newTextureWithDescriptor(&desc)
                    .context("creating Metal offscreen depth texture")?,
            );
        }
        self.offscreen_depth_texture
            .clone()
            .context("retrieving Metal offscreen depth texture")
    }

    fn resolve_blur_algorithm(
        &mut self,
        requested: CompositorBlurAlgorithm,
        radius_px: f32,
        width: u32,
        height: u32,
    ) -> CompositorBlurAlgorithm {
        let effective = gpui::compositor_blur_algorithm_override().unwrap_or(requested);
        let resolved = match effective {
            CompositorBlurAlgorithm::Auto => {
                let area = u64::from(width) * u64::from(height);
                if radius_px > 8.0 || (radius_px > 4.0 && area >= 262_144) {
                    CompositorBlurAlgorithm::DualKawase
                } else {
                    CompositorBlurAlgorithm::GaussianSeparable
                }
            }
            explicit => explicit,
        };
        self.last_resolved_blur_algorithm = resolved;
        resolved
    }

    fn encode_compositor_quad(
        &self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        target_texture: &ProtocolObject<dyn MTLTexture>,
        clear_color: Option<MTLClearColor>,
        src_texture: &ProtocolObject<dyn MTLTexture>,
        backdrop_texture: Option<&ProtocolObject<dyn MTLTexture>>,
        params: &CompositorPassParams,
        replace: bool,
        viewport_w: f32,
        viewport_h: f32,
        viewport_origin: [f32; 2],
    ) -> Result<()> {
        let rp_desc = MTLRenderPassDescriptor::new();
        let color_att = unsafe { rp_desc.colorAttachments().objectAtIndexedSubscript(0) };
        color_att.setTexture(Some(target_texture));
        color_att.setStoreAction(MTLStoreAction::Store);
        if let Some(c) = clear_color {
            color_att.setLoadAction(MTLLoadAction::Clear);
            color_att.setClearColor(c);
        } else {
            color_att.setLoadAction(MTLLoadAction::Load);
        }
        let enc = command_buffer
            .renderCommandEncoderWithDescriptor(&rp_desc)
            .context("creating compositor render encoder")?;
        enc.setViewport(MTLViewport {
            originX: 0.0,
            originY: 0.0,
            width: f64::from(viewport_w.max(1.0)),
            height: f64::from(viewport_h.max(1.0)),
            znear: 0.0,
            zfar: 1.0,
        });
        let pso = if replace {
            &self.compositor_replace_pipeline_state
        } else {
            &self.compositor_blend_pipeline_state
        };
        enc.setRenderPipelineState(pso);
        let bd_tex = backdrop_texture.unwrap_or(&self.dummy_backdrop_texture);
        unsafe {
            enc.setVertexBytes_length_atIndex(
                ptr::NonNull::from(params).cast(),
                mem::size_of::<CompositorPassParams>(),
                0,
            );
            enc.setFragmentBytes_length_atIndex(
                ptr::NonNull::from(params).cast(),
                mem::size_of::<CompositorPassParams>(),
                0,
            );
            enc.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&viewport_origin).cast(),
                mem::size_of::<[f32; 2]>(),
                GlobalInputIndex::ViewportOrigin as usize,
            );
            enc.setFragmentBytes_length_atIndex(
                ptr::NonNull::from(&viewport_origin).cast(),
                mem::size_of::<[f32; 2]>(),
                GlobalInputIndex::ViewportOrigin as usize,
            );
            enc.setFragmentTexture_atIndex(Some(src_texture), 0);
            enc.setFragmentTexture_atIndex(Some(bd_tex), 1);
            enc.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::TriangleStrip, 0, 4);
        }
        enc.endEncoding();
        Ok(())
    }

    fn apply_blur_chain(
        &mut self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        mut current: MetalPooledTarget,
        src_width: u32,
        src_height: u32,
        radius_px: f32,
        algorithm: CompositorBlurAlgorithm,
    ) -> Result<MetalPooledTarget> {
        if radius_px <= 0.25 {
            return Ok(current);
        }
        let resolved = self.resolve_blur_algorithm(algorithm, radius_px, src_width, src_height);
        let device = self.device.clone();

        let make_blur_params = |mode: u32, sigma: f32, step: [f32; 2], uvs: [f32; 2], tw: f32, th: f32| CompositorPassParams {
            bounds_origin: [0.0, 0.0],
            bounds_size: [tw, th],
            content_mask_origin: [0.0, 0.0],
            content_mask_size: [tw, th],
            corner_radii: [0.0; 4],
            transform_row0: [1.0, 0.0],
            transform_row1: [0.0, 1.0],
            transform_translation: [0.0, 0.0],
            uv_offset: [0.0, 0.0],
            uv_scale: uvs,
            opacity: 1.0,
            blur_sigma: sigma,
            tint_color: [0.0; 4],
            target_size: [tw, th],
            blur_step: step,
            clip_origin: [0.0, 0.0],
            clip_size: [tw, th],
            blend_mode: 0,
            mode,
            backdrop_has_tint: 0,
            has_rounded_clip: 0,
            bd_origin: [0.0, 0.0],
            bd_inv_bucket: [0.0, 0.0],
            bd_max_uv: [0.0, 0.0],
            _pad_bd: [0, 0],
        };

        let clear0 = MTLClearColor { red: 0.0, green: 0.0, blue: 0.0, alpha: 0.0 };
        let mut cur_w = src_width.max(1);
        let mut cur_h = src_height.max(1);
        match resolved {
            CompositorBlurAlgorithm::Auto | CompositorBlurAlgorithm::GaussianSeparable => {
                let tw = cur_w as f32;
                let th = cur_h as f32;
                let dst_h = self.target_pool.acquire(&device, cur_w, cur_h)?;
                let step_h = [1.0 / current.bucket_width.max(1) as f32, 1.0 / current.bucket_height.max(1) as f32];
                let uv_h = [tw / current.bucket_width.max(1) as f32, th / current.bucket_height.max(1) as f32];
                self.encode_compositor_quad(
                    command_buffer,
                    &dst_h.texture,
                    Some(clear0),
                    &current.texture,
                    None,
                    &make_blur_params(1, radius_px, step_h, uv_h, tw, th),
                    true,
                    tw,
                    th,
                    [0.0, 0.0],
                )?;
                self.target_pool.release(current);
                self.target_pool.stats.blur_passes_executed += 1;

                let dst_v = self.target_pool.acquire(&device, cur_w, cur_h)?;
                let step_v = [1.0 / dst_h.bucket_width.max(1) as f32, 1.0 / dst_h.bucket_height.max(1) as f32];
                let uv_v = [tw / dst_h.bucket_width.max(1) as f32, th / dst_h.bucket_height.max(1) as f32];
                self.encode_compositor_quad(
                    command_buffer,
                    &dst_v.texture,
                    Some(clear0),
                    &dst_h.texture,
                    None,
                    &make_blur_params(2, radius_px, step_v, uv_v, tw, th),
                    true,
                    tw,
                    th,
                    [0.0, 0.0],
                )?;
                self.target_pool.release(dst_h);
                self.target_pool.stats.blur_passes_executed += 1;
                Ok(dst_v)
            }
            CompositorBlurAlgorithm::DualKawase => {
                let passes = if radius_px > 12.0 { 2 } else { 1 };
                for _ in 0..passes {
                    let next_w = (cur_w / 2).max(1);
                    let next_h = (cur_h / 2).max(1);
                    let dst = self.target_pool.acquire(&device, next_w, next_h)?;
                    let step = [0.5 / current.bucket_width.max(1) as f32, 0.5 / current.bucket_height.max(1) as f32];
                    let cur_uv = [cur_w as f32 / current.bucket_width.max(1) as f32, cur_h as f32 / current.bucket_height.max(1) as f32];
                    self.encode_compositor_quad(
                        command_buffer,
                        &dst.texture,
                        Some(clear0),
                        &current.texture,
                        None,
                        &make_blur_params(5, radius_px, step, cur_uv, next_w as f32, next_h as f32),
                        true,
                        next_w as f32,
                        next_h as f32,
                        [0.0, 0.0],
                    )?;
                    self.target_pool.release(current);
                    current = dst;
                    cur_w = next_w;
                    cur_h = next_h;
                    self.target_pool.stats.blur_passes_executed += 1;
                }
                for _ in 0..passes {
                    let next_w = (cur_w * 2).min(src_width.max(1));
                    let next_h = (cur_h * 2).min(src_height.max(1));
                    let dst = self.target_pool.acquire(&device, next_w, next_h)?;
                    let step = [0.5 / current.bucket_width.max(1) as f32, 0.5 / current.bucket_height.max(1) as f32];
                    let cur_uv = [cur_w as f32 / current.bucket_width.max(1) as f32, cur_h as f32 / current.bucket_height.max(1) as f32];
                    self.encode_compositor_quad(
                        command_buffer,
                        &dst.texture,
                        Some(clear0),
                        &current.texture,
                        None,
                        &make_blur_params(6, radius_px, step, cur_uv, next_w as f32, next_h as f32),
                        true,
                        next_w as f32,
                        next_h as f32,
                        [0.0, 0.0],
                    )?;
                    self.target_pool.release(current);
                    current = dst;
                    cur_w = next_w;
                    cur_h = next_h;
                    self.target_pool.stats.blur_passes_executed += 1;
                }
                Ok(current)
            }
        }
    }

    fn copy_texture_rect(
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        src: &ProtocolObject<dyn MTLTexture>,
        src_x: u32,
        src_y: u32,
        width: u32,
        height: u32,
        dst: &ProtocolObject<dyn MTLTexture>,
    ) -> Result<()> {
        let blit = command_buffer
            .blitCommandEncoder()
            .context("creating Metal blit encoder for backdrop capture")?;
        unsafe {
            blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                src,
                0,
                0,
                MTLOrigin { x: src_x as usize, y: src_y as usize, z: 0 },
                MTLSize { width: width as usize, height: height as usize, depth: 1 },
                dst,
                0,
                0,
                MTLOrigin { x: 0, y: 0, z: 0 },
            );
        }
        blit.endEncoding();
        Ok(())
    }

    fn prepare_compositor_layer(
        &mut self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        layer: &CompositorLayer,
        prepared_child: &PreparedMetalSceneInstances,
        surface_textures: &mut Vec<CFRetained<CVMetalTexture>>,
    ) -> Result<Option<(MetalPooledTarget, [f32; 2], u32, u32)>> {
        let mut min_x = layer.bounds.origin.x.0;
        let mut min_y = layer.bounds.origin.y.0;
        let mut max_x = layer.bounds.bottom_right().x.0;
        let mut max_y = layer.bounds.bottom_right().y.0;
        for q in &layer.content.quads {
            min_x = min_x.min(q.bounds.origin.x.0);
            min_y = min_y.min(q.bounds.origin.y.0);
            max_x = max_x.max(q.bounds.bottom_right().x.0);
            max_y = max_y.max(q.bounds.bottom_right().y.0);
        }
        for s in &layer.content.shadows {
            min_x = min_x.min(s.bounds.origin.x.0);
            min_y = min_y.min(s.bounds.origin.y.0);
            max_x = max_x.max(s.bounds.bottom_right().x.0);
            max_y = max_y.max(s.bounds.bottom_right().y.0);
        }
        for cl in &layer.content.compositor_layers {
            min_x = min_x.min(cl.bounds.origin.x.0);
            min_y = min_y.min(cl.bounds.origin.y.0);
            max_x = max_x.max(cl.bounds.bottom_right().x.0);
            max_y = max_y.max(cl.bounds.bottom_right().y.0);
        }
        let x0 = min_x.floor();
        let y0 = min_y.floor();
        let tex_w = (max_x.ceil() - x0).max(1.0).min(4096.0) as u32;
        let tex_h = (max_y.ceil() - y0).max(1.0).min(4096.0) as u32;
        if tex_w == 0 || tex_h == 0 {
            return Ok(None);
        }

        let device = self.device.clone();
        let layer_target = self.target_pool.acquire(&device, tex_w, tex_h)?;
        let depth_tex = self.offscreen_depth_matching(&layer_target.texture)?;
        self.encode_scene_into_target(
            command_buffer,
            &layer.content,
            prepared_child,
            &layer_target.texture,
            &depth_tex,
            Size { width: DevicePixels(tex_w as i32), height: DevicePixels(tex_h as i32) },
            [x0, y0],
            MTLClearColor { red: 0.0, green: 0.0, blue: 0.0, alpha: 0.0 },
            surface_textures,
        )?;
        let final_target = self.apply_blur_chain(
            command_buffer,
            layer_target,
            tex_w,
            tex_h,
            layer.content_blur_radius.0,
            layer.content_blur_algorithm,
        )?;
        self.target_pool.stats.compositor_layers_drawn += 1;
        Ok(Some((final_target, [x0, y0], tex_w, tex_h)))
    }

    fn open_scene_encoder(
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        texture: &ProtocolObject<dyn MTLTexture>,
        depth_texture: &ProtocolObject<dyn MTLTexture>,
        viewport_size: Size<DevicePixels>,
        viewport_origin: [f32; 2],
        depth_scale: f32,
        clear_color: Option<MTLClearColor>,
    ) -> Result<Retained<ProtocolObject<dyn MTLRenderCommandEncoder>>> {
        let rp_desc = MTLRenderPassDescriptor::new();
        let color_att = unsafe { rp_desc.colorAttachments().objectAtIndexedSubscript(0) };
        color_att.setTexture(Some(texture));
        color_att.setStoreAction(MTLStoreAction::Store);
        if let Some(c) = clear_color {
            color_att.setLoadAction(MTLLoadAction::Clear);
            color_att.setClearColor(c);
        } else {
            color_att.setLoadAction(MTLLoadAction::Load);
        }
        let depth_att = rp_desc.depthAttachment();
        depth_att.setTexture(Some(depth_texture));
        depth_att.setStoreAction(MTLStoreAction::Store);
        if clear_color.is_some() {
            depth_att.setLoadAction(MTLLoadAction::Clear);
            depth_att.setClearDepth(0.0);
        } else {
            depth_att.setLoadAction(MTLLoadAction::Load);
        }
        let enc = command_buffer
            .renderCommandEncoderWithDescriptor(&rp_desc)
            .context("creating Metal scene render encoder")?;
        enc.setViewport(MTLViewport {
            originX: 0.0,
            originY: 0.0,
            width: i32::from(viewport_size.width) as f64,
            height: i32::from(viewport_size.height) as f64,
            znear: 0.0,
            zfar: 1.0,
        });
        unsafe {
            enc.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&viewport_size).cast(),
                mem::size_of_val(&viewport_size),
                GlobalInputIndex::ViewportSize as usize,
            );
            enc.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&depth_scale).cast(),
                mem::size_of_val(&depth_scale),
                GlobalInputIndex::DepthScale as usize,
            );
            enc.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&viewport_origin).cast(),
                mem::size_of::<[f32; 2]>(),
                GlobalInputIndex::ViewportOrigin as usize,
            );
            enc.setFragmentBytes_length_atIndex(
                ptr::NonNull::from(&viewport_origin).cast(),
                mem::size_of::<[f32; 2]>(),
                GlobalInputIndex::ViewportOrigin as usize,
            );
        }
        Ok(enc)
    }

    fn encode_scene_into_target(
        &mut self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        scene: &Scene,
        prepared: &PreparedMetalSceneInstances,
        texture: &ProtocolObject<dyn MTLTexture>,
        depth_texture: &ProtocolObject<dyn MTLTexture>,
        viewport_size: Size<DevicePixels>,
        viewport_origin: [f32; 2],
        clear_color: MTLClearColor,
        surface_textures: &mut Vec<CFRetained<CVMetalTexture>>,
    ) -> Result<()> {
        let depth_scale = quad_depth_scale(scene.quads.len());
        let instance_bindings = &prepared.bindings;
        let mut command_encoder = Self::open_scene_encoder(
            command_buffer,
            texture,
            depth_texture,
            viewport_size,
            viewport_origin,
            depth_scale,
            Some(clear_color),
        )?;
        command_encoder.setDepthStencilState(Some(&self.depth_write_state));
        self.draw_opaque_quads(scene.quads.len(), instance_bindings, &command_encoder);
        command_encoder.setDepthStencilState(Some(&self.depth_test_state));

        let mut path_tile_cursor = 0;
        for batch in scene.batches() {
            match batch {
                PrimitiveBatch::Shadows(range) => {
                    self.draw_shadows(range, instance_bindings, &command_encoder);
                }
                PrimitiveBatch::Quads(range) => {
                    self.draw_quads(range, instance_bindings, &command_encoder);
                }
                PrimitiveBatch::Paths(range) => {
                    let tiles_start = path_tile_cursor;
                    path_tile_cursor += scene.paths[range]
                        .iter()
                        .map(PaintedPath::tile_count)
                        .sum::<usize>();
                    self.draw_path_tiles(
                        tiles_start..path_tile_cursor,
                        instance_bindings,
                        &command_encoder,
                    );
                }
                PrimitiveBatch::Underlines(range) => {
                    self.draw_underlines(range, instance_bindings, &command_encoder);
                }
                PrimitiveBatch::MonochromeSprites { texture_id, range } => {
                    self.draw_monochrome_sprites(texture_id, range, instance_bindings, &command_encoder);
                }
                PrimitiveBatch::PolychromeSprites { texture_id, range } => {
                    self.draw_polychrome_sprites(texture_id, range, instance_bindings, &command_encoder);
                }
                PrimitiveBatch::SubpixelSprites { .. } => unreachable!(),
                PrimitiveBatch::Surfaces(range) => {
                    if let Err(error) = self.draw_surfaces(
                        &scene.surfaces[range.clone()],
                        range.start,
                        instance_bindings,
                        &command_encoder,
                        surface_textures,
                    ) {
                        command_encoder.endEncoding();
                        return Err(error);
                    }
                }
                PrimitiveBatch::CompositorLayers(range) => {
                    command_encoder.endEncoding();
                    let vw = i32::from(viewport_size.width).max(1) as f32;
                    let vh = i32::from(viewport_size.height).max(1) as f32;
                    let max_w = vw as u32;
                    let max_h = vh as u32;
                    for idx in range {
                        let layer = &scene.compositor_layers[idx];
                        let child_prep = prepared.compositor_layers[idx]
                            .as_ref()
                            .context("missing prepared child scene instances")?;
                        let prep = self.prepare_compositor_layer(
                            command_buffer,
                            layer,
                            child_prep,
                            surface_textures,
                        )?;

                        if layer.backdrop_blur_radius.0 > 0.25 {
                            let bx = (layer.bounds.origin.x.0 - viewport_origin[0]).floor().clamp(0.0, max_w as f32) as u32;
                            let by = (layer.bounds.origin.y.0 - viewport_origin[1]).floor().clamp(0.0, max_h as f32) as u32;
                            let br = (layer.bounds.bottom_right().x.0 - viewport_origin[0]).ceil().clamp(0.0, max_w as f32) as u32;
                            let bb = (layer.bounds.bottom_right().y.0 - viewport_origin[1]).ceil().clamp(0.0, max_h as f32) as u32;
                            let copy_w = br.saturating_sub(bx);
                            let copy_h = bb.saturating_sub(by);
                            if copy_w > 0 && copy_h > 0 {
                                let device = self.device.clone();
                                let bd_src = self.target_pool.acquire(&device, copy_w, copy_h)?;
                                Self::copy_texture_rect(command_buffer, texture, bx, by, copy_w, copy_h, &bd_src.texture)?;
                                self.target_pool.stats.backdrop_captures_executed += 1;
                                let bd_blurred = self.apply_blur_chain(
                                    command_buffer,
                                    bd_src,
                                    copy_w,
                                    copy_h,
                                    layer.backdrop_blur_radius.0,
                                    layer.content_blur_algorithm,
                                )?;
                                let tint_rgba = layer.backdrop_tint.to_rgb();
                                let bd_params = CompositorPassParams {
                                    bounds_origin: [viewport_origin[0] + bx as f32, viewport_origin[1] + by as f32],
                                    bounds_size: [copy_w as f32, copy_h as f32],
                                    content_mask_origin: [layer.content_mask.bounds.origin.x.0, layer.content_mask.bounds.origin.y.0],
                                    content_mask_size: [layer.content_mask.bounds.size.width.0, layer.content_mask.bounds.size.height.0],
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
                                    opacity: 1.0,
                                    blur_sigma: 0.0,
                                    tint_color: [tint_rgba.r, tint_rgba.g, tint_rgba.b, tint_rgba.a],
                                    target_size: [vw, vh],
                                    blur_step: [0.0, 0.0],
                                    clip_origin: [layer.bounds.origin.x.0, layer.bounds.origin.y.0],
                                    clip_size: [layer.bounds.size.width.0, layer.bounds.size.height.0],
                                    blend_mode: 0,
                                    mode: 3,
                                    backdrop_has_tint: u32::from(tint_rgba.a > 0.001),
                                    has_rounded_clip: u32::from(
                                        layer.corner_radii.top_left.0 > 0.0
                                            || layer.corner_radii.top_right.0 > 0.0
                                            || layer.corner_radii.bottom_right.0 > 0.0
                                            || layer.corner_radii.bottom_left.0 > 0.0,
                                    ),
                                    bd_origin: [0.0, 0.0],
                                    bd_inv_bucket: [0.0, 0.0],
                                    bd_max_uv: [0.0, 0.0],
                                    _pad_bd: [0, 0],
                                };
                                self.encode_compositor_quad(
                                    command_buffer,
                                    texture,
                                    None,
                                    &bd_blurred.texture,
                                    None,
                                    &bd_params,
                                    false,
                                    vw,
                                    vh,
                                    viewport_origin,
                                )?;
                                self.target_pool.release(bd_blurred);
                            }
                        }

                        if let Some((prep_target, layer_origin, tex_w, tex_h)) = prep {
                            let mut bd_blend: Option<(MetalPooledTarget, [f32; 2], [f32; 2], [f32; 2])> = None;
                            if layer.blend_mode != CompositorBlendMode::Normal {
                                let cb = layer.transformed_bounds;
                                let b_left = (cb.origin.x.0 - viewport_origin[0]).floor().clamp(0.0, max_w as f32) as u32;
                                let b_top = (cb.origin.y.0 - viewport_origin[1]).floor().clamp(0.0, max_h as f32) as u32;
                                let b_right = (cb.bottom_right().x.0 - viewport_origin[0]).ceil().clamp(0.0, max_w as f32) as u32;
                                let b_bottom = (cb.bottom_right().y.0 - viewport_origin[1]).ceil().clamp(0.0, max_h as f32) as u32;
                                let copy_w = b_right.saturating_sub(b_left);
                                let copy_h = b_bottom.saturating_sub(b_top);
                                if copy_w > 0 && copy_h > 0 {
                                    let device = self.device.clone();
                                    let bd_tex = self.target_pool.acquire(&device, copy_w, copy_h)?;
                                    Self::copy_texture_rect(command_buffer, texture, b_left, b_top, copy_w, copy_h, &bd_tex.texture)?;
                                    self.target_pool.stats.backdrop_captures_executed += 1;
                                    let bw_f = bd_tex.bucket_width.max(1) as f32;
                                    let bh_f = bd_tex.bucket_height.max(1) as f32;
                                    bd_blend = Some((
                                        bd_tex,
                                        [viewport_origin[0] + b_left as f32, viewport_origin[1] + b_top as f32],
                                        [1.0 / bw_f, 1.0 / bh_f],
                                        [(copy_w as f32 - 0.5).max(0.0) / bw_f, (copy_h as f32 - 0.5).max(0.0) / bh_f],
                                    ));
                                }
                            }
                            let (bd_origin, bd_inv_bucket, bd_max_uv, use_replace) = match bd_blend {
                                Some((_, o, inv, mx)) => (o, inv, mx, true),
                                None => ([0.0, 0.0], [0.0, 0.0], [0.0, 0.0], false),
                            };
                            let comp_params = CompositorPassParams {
                                bounds_origin: layer_origin,
                                bounds_size: [tex_w as f32, tex_h as f32],
                                content_mask_origin: [layer.content_mask.bounds.origin.x.0, layer.content_mask.bounds.origin.y.0],
                                content_mask_size: [layer.content_mask.bounds.size.width.0, layer.content_mask.bounds.size.height.0],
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
                                    tex_w as f32 / prep_target.bucket_width.max(1) as f32,
                                    tex_h as f32 / prep_target.bucket_height.max(1) as f32,
                                ],
                                opacity: layer.opacity,
                                blur_sigma: 0.0,
                                tint_color: [1.0; 4],
                                target_size: [vw, vh],
                                blur_step: [0.0, 0.0],
                                clip_origin: [layer.bounds.origin.x.0, layer.bounds.origin.y.0],
                                clip_size: [layer.bounds.size.width.0, layer.bounds.size.height.0],
                                blend_mode: if use_replace { layer.blend_mode as u32 } else { 0 },
                                mode: 0,
                                backdrop_has_tint: 0,
                                has_rounded_clip: u32::from(
                                    layer.corner_radii.top_left.0 > 0.0
                                        || layer.corner_radii.top_right.0 > 0.0
                                        || layer.corner_radii.bottom_right.0 > 0.0
                                        || layer.corner_radii.bottom_left.0 > 0.0,
                                ),
                                bd_origin,
                                bd_inv_bucket,
                                bd_max_uv,
                                _pad_bd: [0, 0],
                            };
                            self.encode_compositor_quad(
                                command_buffer,
                                texture,
                                None,
                                &prep_target.texture,
                                bd_blend.as_ref().map(|(t, _, _, _)| &*t.texture),
                                &comp_params,
                                use_replace,
                                vw,
                                vh,
                                viewport_origin,
                            )?;
                            self.target_pool.release(prep_target);
                            if let Some((bd_tex, _, _, _)) = bd_blend {
                                self.target_pool.release(bd_tex);
                            }
                        }
                    }

                    command_encoder = Self::open_scene_encoder(
                        command_buffer,
                        texture,
                        depth_texture,
                        viewport_size,
                        viewport_origin,
                        depth_scale,
                        None,
                    )?;
                    command_encoder.setDepthStencilState(Some(&self.depth_test_state));
                }
            }
        }
        command_encoder.endEncoding();
        Ok(())
    }

    fn draw_primitives_to_texture(
        &mut self,
        scene: &Scene,
        prepared: &PreparedMetalSceneInstances,
        texture: &ProtocolObject<dyn MTLTexture>,
        viewport_size: Size<DevicePixels>,
        surface_textures: &mut Vec<CFRetained<CVMetalTexture>>,
    ) -> Result<Retained<ProtocolObject<dyn MTLCommandBuffer>>> {
        let encode_start = std::time::Instant::now();
        self.target_pool.begin_frame();
        self.target_pool.stats.compositor_layers_drawn = 0;
        self.target_pool.stats.blur_passes_executed = 0;
        self.target_pool.stats.backdrop_captures_executed = 0;

        let command_queue = self.command_queue.clone();
        let command_buffer = command_queue
            .commandBuffer()
            .context("creating command buffer")?;
        let alpha = if self.opaque { 1. } else { 0. };
        let clear = MTLClearColor { red: 0., green: 0., blue: 0., alpha };
        let vw = i32::from(viewport_size.width).max(1) as f32;
        let vh = i32::from(viewport_size.height).max(1) as f32;

        if scene.needs_backdrop_capture() {
            let device = self.device.clone();
            let main_offscreen = self.target_pool.acquire(&device, vw as u32, vh as u32)?;
            let off_depth = self.offscreen_depth_matching(&main_offscreen.texture)?;
            self.encode_scene_into_target(
                &command_buffer,
                scene,
                prepared,
                &main_offscreen.texture,
                &off_depth,
                viewport_size,
                [0.0, 0.0],
                clear,
                surface_textures,
            )?;
            let blit_params = CompositorPassParams {
                bounds_origin: [0.0, 0.0],
                bounds_size: [vw, vh],
                content_mask_origin: [0.0, 0.0],
                content_mask_size: [vw, vh],
                corner_radii: [0.0; 4],
                transform_row0: [1.0, 0.0],
                transform_row1: [0.0, 1.0],
                transform_translation: [0.0, 0.0],
                uv_offset: [0.0, 0.0],
                uv_scale: [
                    vw / main_offscreen.bucket_width.max(1) as f32,
                    vh / main_offscreen.bucket_height.max(1) as f32,
                ],
                opacity: 1.0,
                blur_sigma: 0.0,
                tint_color: [0.0; 4],
                target_size: [vw, vh],
                blur_step: [0.0, 0.0],
                clip_origin: [0.0, 0.0],
                clip_size: [vw, vh],
                blend_mode: 0,
                mode: 4,
                backdrop_has_tint: 0,
                has_rounded_clip: 0,
                bd_origin: [0.0, 0.0],
                bd_inv_bucket: [0.0, 0.0],
                bd_max_uv: [0.0, 0.0],
                _pad_bd: [0, 0],
            };
            self.encode_compositor_quad(
                &command_buffer,
                texture,
                Some(clear),
                &main_offscreen.texture,
                None,
                &blit_params,
                true,
                vw,
                vh,
                [0.0, 0.0],
            )?;
            self.target_pool.release(main_offscreen);
        } else {
            let depth_texture = self.depth_texture_matching(texture)?;
            self.encode_scene_into_target(
                &command_buffer,
                scene,
                prepared,
                texture,
                &depth_texture,
                viewport_size,
                [0.0, 0.0],
                clear,
                surface_textures,
            )?;
        }

        let stats = self.target_pool.stats;
        gpui::record_compositor_telemetry(CompositorTelemetry {
            backend: 2,
            frame_index: self.target_pool.frame_epoch,
            targets_created: stats.targets_created,
            targets_reused: stats.targets_reused,
            targets_evicted: stats.targets_evicted,
            active_pool_bytes: stats.active_pool_bytes,
            compositor_layers_drawn: stats.compositor_layers_drawn,
            blur_passes_executed: stats.blur_passes_executed,
            backdrop_captures_executed: stats.backdrop_captures_executed,
            last_resolved_blur_algorithm: self.last_resolved_blur_algorithm,
            frame_encode_ms: encode_start.elapsed().as_secs_f64() * 1000.0,
        });

        return Ok(command_buffer);
        #[allow(unreachable_code)]
        {
            let depth_texture = self.depth_texture_matching(texture)?;
            let instance_bindings = &prepared.bindings;""",
        "metal_renderer draw_primitives_to_texture",
    )

    src = replace_once(
        src,
        """                PrimitiveBatch::SubpixelSprites { .. } => unreachable!(),
            }
        }

        command_encoder.endEncoding();

        Ok(command_buffer)""",
        """                PrimitiveBatch::SubpixelSprites { .. } => unreachable!(),
                PrimitiveBatch::CompositorLayers(_) => unreachable!(),
            }
        }

        command_encoder.endEncoding();

        Ok(command_buffer)
        }""",
        "metal_renderer draw_primitives_to_texture closing",
    )

    src = replace_once(
        src,
        "fn build_depth_stencil_state(",
        """fn build_compositor_pipeline_state(
    device: &ProtocolObject<dyn MTLDevice>,
    library: &ProtocolObject<dyn MTLLibrary>,
    label: &str,
    premul_blend: bool,
) -> Result<Retained<ProtocolObject<dyn MTLRenderPipelineState>>> {
    let vertex_fn = library
        .newFunctionWithName(&NSString::from_str("compositor_vertex"))
        .context("locating vertex function compositor_vertex")?;
    let fragment_fn = library
        .newFunctionWithName(&NSString::from_str("compositor_fragment"))
        .context("locating fragment function compositor_fragment")?;

    let descriptor = MTLRenderPipelineDescriptor::new();
    descriptor.setLabel(Some(&NSString::from_str(label)));
    descriptor.setVertexFunction(Some(vertex_fn.as_ref()));
    descriptor.setFragmentFunction(Some(fragment_fn.as_ref()));
    let color_attachment = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
    color_attachment.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
    color_attachment.setBlendingEnabled(premul_blend);
    if premul_blend {
        color_attachment.setRgbBlendOperation(MTLBlendOperation::Add);
        color_attachment.setAlphaBlendOperation(MTLBlendOperation::Add);
        color_attachment.setSourceRGBBlendFactor(MTLBlendFactor::One);
        color_attachment.setSourceAlphaBlendFactor(MTLBlendFactor::One);
        color_attachment.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
        color_attachment.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    }

    device
        .newRenderPipelineStateWithDescriptor_error(&descriptor)
        .with_context(|| format!("creating {label} compositor pipeline"))
}

fn build_depth_stencil_state(""",
        "metal_renderer build_compositor_pipeline_state",
    )

    src = replace_once(
        src,
        """enum GlobalInputIndex {
    ViewportSize = 0,
    DepthScale = 1,
}""",
        """enum GlobalInputIndex {
    ViewportSize = 0,
    DepthScale = 1,
    ViewportOrigin = 6,
}""",
        "metal_renderer GlobalInputIndex ViewportOrigin",
    )

    metal_tests = """
#[cfg(all(any(test, feature = "test-support"), any(target_os = "macos", target_os = "ios")))]
pub mod compositor_tests {
    use super::*;
    use gpui::{
        BorderStyle, Bounds, CompositorBlendMode, CompositorBlurAlgorithm,
        CompositorLayer, ContentMask, Corners, DevicePixels, Edges, Hsla,
        PlatformHeadlessRenderer as _, Point, Quad, Rgba, ScaledPixels, Scene, Size,
        TransformationMatrix, size,
    };
    use std::sync::Arc;

    fn solid_quad(order: u32, x: f32, y: f32, w: f32, h: f32, color: Hsla) -> Quad {
        Quad {
            order,
            border_style: BorderStyle::Solid,
            bounds: Bounds {
                origin: Point { x: ScaledPixels(x), y: ScaledPixels(y) },
                size: Size { width: ScaledPixels(w), height: ScaledPixels(h) },
            },
            content_mask: ContentMask {
                bounds: Bounds {
                    origin: Point { x: ScaledPixels(0.0), y: ScaledPixels(0.0) },
                    size: Size { width: ScaledPixels(512.0), height: ScaledPixels(512.0) },
                },
            },
            corner_radii: Corners::default(),
            border_widths: Edges::default(),
            background: color.into(),
            border_color: Hsla::transparent_black(),
        }
    }

    fn near(actual: [u8; 4], expected: [u8; 4], tol: u8, label: &str) {
        for i in 0..4 {
            let d = actual[i].abs_diff(expected[i]);
            assert!(d <= tol, "{label}: pixel={actual:?} expected={expected:?} ch={i} diff={d}");
        }
    }

    pub fn metal_g2_g5_compositor_and_blur_parity_check() -> Result<()> {
        gpui::set_compositor_blur_algorithm_override(None);
        let mut renderer = MetalHeadlessRenderer::new()?;

        let mut mul_child = Scene::default();
        mul_child.insert_primitive(solid_quad(0, 10.0, 10.0, 44.0, 80.0, Rgba { r: 0.5, g: 0.5, b: 0.5, a: 1.0 }.into()));
        mul_child.finish();

        let mut scr_child = Scene::default();
        scr_child.insert_primitive(solid_quad(0, 70.0, 10.0, 44.0, 80.0, Rgba { r: 0.5, g: 0.5, b: 0.0, a: 1.0 }.into()));
        scr_child.finish();

        let mul_b = Bounds { origin: Point { x: ScaledPixels(10.0), y: ScaledPixels(10.0) }, size: Size { width: ScaledPixels(44.0), height: ScaledPixels(80.0) } };
        let scr_b = Bounds { origin: Point { x: ScaledPixels(70.0), y: ScaledPixels(10.0) }, size: Size { width: ScaledPixels(44.0), height: ScaledPixels(80.0) } };

        let mut scene = Scene::default();
        scene.insert_primitive(solid_quad(0, 0.0, 0.0, 64.0, 128.0, Rgba { r: 0.5, g: 1.0, b: 0.0, a: 1.0 }.into()));
        scene.insert_primitive(solid_quad(1, 64.0, 0.0, 64.0, 128.0, Rgba { r: 0.5, g: 0.0, b: 0.5, a: 1.0 }.into()));
        scene.insert_primitive(CompositorLayer {
            order: 2,
            bounds: mul_b,
            transformed_bounds: mul_b,
            content_mask: ContentMask { bounds: Bounds { origin: Point::default(), size: Size { width: ScaledPixels(128.0), height: ScaledPixels(128.0) } } },
            corner_radii: Corners::default(),
            opacity: 1.0,
            transform: TransformationMatrix::unit(),
            content_blur_radius: ScaledPixels(0.0),
            content_blur_algorithm: CompositorBlurAlgorithm::Auto,
            backdrop_blur_radius: ScaledPixels(0.0),
            backdrop_tint: Hsla::transparent_black(),
            blend_mode: CompositorBlendMode::Multiply,
            content: Arc::new(mul_child),
        });
        scene.insert_primitive(CompositorLayer {
            order: 3,
            bounds: scr_b,
            transformed_bounds: scr_b,
            content_mask: ContentMask { bounds: Bounds { origin: Point::default(), size: Size { width: ScaledPixels(128.0), height: ScaledPixels(128.0) } } },
            corner_radii: Corners::default(),
            opacity: 1.0,
            transform: TransformationMatrix::unit(),
            content_blur_radius: ScaledPixels(0.0),
            content_blur_algorithm: CompositorBlurAlgorithm::Auto,
            backdrop_blur_radius: ScaledPixels(0.0),
            backdrop_tint: Hsla::transparent_black(),
            blend_mode: CompositorBlendMode::Screen,
            content: Arc::new(scr_child),
        });
        scene.finish();
        assert!(scene.needs_backdrop_capture());

        let img = renderer.render_scene_to_image(&scene, size(DevicePixels(128), DevicePixels(128)))?;
        near(img.get_pixel(30, 50).0, [64, 128, 0, 255], 8, "Metal G2 Multiply");
        near(img.get_pixel(90, 50).0, [191, 128, 128, 255], 8, "Metal G2 Screen");
        let t = gpui::latest_compositor_telemetry();
        assert_eq!(t.backend, 2);
        assert!(t.compositor_layers_drawn >= 2);
        assert!(t.backdrop_captures_executed >= 2);

        let mut blur_child = Scene::default();
        blur_child.insert_primitive(solid_quad(0, 16.0, 16.0, 64.0, 64.0, gpui::white()));
        blur_child.finish();
        let b_blur = Bounds { origin: Point { x: ScaledPixels(16.0), y: ScaledPixels(16.0) }, size: Size { width: ScaledPixels(64.0), height: ScaledPixels(64.0) } };
        let mut s_blur = Scene::default();
        s_blur.insert_primitive(CompositorLayer {
            order: 0,
            bounds: b_blur,
            transformed_bounds: b_blur,
            content_mask: ContentMask { bounds: Bounds { origin: Point::default(), size: Size { width: ScaledPixels(128.0), height: ScaledPixels(128.0) } } },
            corner_radii: Corners::default(),
            opacity: 1.0,
            transform: TransformationMatrix::unit(),
            content_blur_radius: ScaledPixels(14.0),
            content_blur_algorithm: CompositorBlurAlgorithm::Auto,
            backdrop_blur_radius: ScaledPixels(0.0),
            backdrop_tint: Hsla::transparent_black(),
            blend_mode: CompositorBlendMode::Normal,
            content: Arc::new(blur_child),
        });
        s_blur.finish();
        let _ = renderer.render_scene_to_image(&s_blur, size(DevicePixels(128), DevicePixels(128)))?;
        assert_eq!(gpui::latest_compositor_telemetry().last_resolved_blur_algorithm, CompositorBlurAlgorithm::DualKawase);

        gpui::set_compositor_blur_algorithm_override(Some(CompositorBlurAlgorithm::GaussianSeparable));
        let _ = renderer.render_scene_to_image(&s_blur, size(DevicePixels(128), DevicePixels(128)))?;
        assert_eq!(gpui::latest_compositor_telemetry().last_resolved_blur_algorithm, CompositorBlurAlgorithm::GaussianSeparable);
        gpui::set_compositor_blur_algorithm_override(None);

        Ok(())
    }
}
"""
    src = _metal_batch_depth(src + metal_tests)
    path.write_text(src, encoding="utf-8")
    return True


def patch_wgpu_context_headless(path: Path) -> bool:
    if not path.exists():
        return False
    src = path.read_text(encoding="utf-8")
    if "cavetto_headless_backends_v1" in src:
        return False
    old = "        let instance = Self::instance(None);"
    new = """        // cavetto_headless_backends_v1: allow DX12 (Windows WARP), Metal (macOS), and Vulkan/GL (Linux) in headless rendering.
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY | wgpu::Backends::GL,
            flags: wgpu::InstanceFlags::default(),
            backend_options: wgpu::BackendOptions::default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            display: None,
        });"""
    src = replace_once(src, old, new, "wgpu_context.rs create_headless instance")
    path.write_text(src, encoding="utf-8")
    return True


def patch_zed_compositor(zed_root: Path) -> bool:
    changed = False
    changed |= patch_gpui_scene(zed_root / "crates" / "gpui" / "src" / "scene.rs")
    changed |= patch_gpui_window(zed_root / "crates" / "gpui" / "src" / "window.rs")
    changed |= patch_wgsl_shaders(zed_root / "crates" / "gpui_wgpu" / "src" / "shaders.wgsl")
    changed |= patch_wgpu_renderer(zed_root / "crates" / "gpui_wgpu" / "src" / "wgpu_renderer.rs")
    changed |= patch_wgpu_context_headless(zed_root / "crates" / "gpui_wgpu" / "src" / "wgpu_context.rs")
    changed |= patch_windows_build_rs(zed_root / "crates" / "gpui_windows" / "build.rs")
    changed |= patch_hlsl_shaders(zed_root / "crates" / "gpui_windows" / "src" / "shaders.hlsl")
    changed |= patch_directx_renderer(zed_root / "crates" / "gpui_windows" / "src" / "directx_renderer.rs")
    changed |= patch_windows_lib_rs(zed_root / "crates" / "gpui_windows" / "src" / "gpui_windows.rs")
    changed |= patch_metal_shaders(zed_root / "crates" / "gpui_apple" / "src" / "shaders.metal")
    changed |= patch_metal_renderer(zed_root / "crates" / "gpui_apple" / "src" / "metal_renderer.rs")
    return changed


def main() -> None:
    root = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(".zed-source")
    changed = patch_zed_compositor(root)
    print(f"GPUI_COMPOSITOR_PATCH_OK:changed={changed}:root={root}")


if __name__ == "__main__":
    main()

