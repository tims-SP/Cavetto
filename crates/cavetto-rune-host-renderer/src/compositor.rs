//! Spec: docs/specs/rune-backend.md. CPU content filters consume only an
//! isolated Rune layer. The default GPU path retains its native layer blur.
use crate::RuneView;
use rune::{
    compose::{CacheTrim, Compositor, CpuEffectSite, CpuFrame, Frame},
    effect, App, AppSpec, El,
};
use std::cell::Cell;

mod software;

const CONTENT_BLUR: u32 = 1;
const MAX_SIGMA: f32 = 64.0;
const PIXEL_BUDGET: usize = 2_097_152;

#[derive(Default)]
pub(super) struct Filters {
    attached: bool,
    requested: Cell<usize>,
    drawn: Cell<usize>,
    has_backdrop: Cell<bool>,
    pub(super) allow_affine: Cell<bool>,
    viewport: Cell<Option<(u32, u32, u32)>>,
    // The painter's existing scratch may still contain a complete draw.
    // Clear eligibility at publication, before overwrite or on path change.
    pub(super) previous_size: Cell<Option<(u32, u32)>>,
    retry_projection: Cell<bool>,
    pub(super) awaiting_draw: Cell<bool>,
    pub(super) rejected: Cell<Option<&'static str>>,
    pub(super) software_drawn: Cell<bool>,
    pub(super) omitted_nested: Cell<usize>,
    pub(super) software_failure: Cell<Option<&'static str>>,
}

impl Filters {
    pub(super) fn reset(&self) {
        self.requested.set(0);
        self.has_backdrop.set(false);
        self.retry_projection.set(false);
        self.allow_affine.set(false);
        self.reset_draw();
    }

    // A backend handover or CPU retry can reuse the same built view.
    // Report only this paint attempt, never the previous backend's counts.
    fn reset_draw(&self) {
        self.drawn.set(0);
        self.software_drawn.set(false);
        self.omitted_nested.set(0);
        self.software_failure.set(None);
    }

    pub(super) fn backdrop(&self) {
        self.has_backdrop.set(true);
    }

    pub(super) fn begin_view(&self, cx: &rune::Cx<RuneView>) -> rune::RendererKind {
        self.reset();
        let kind = cx.renderer_kind();
        if !self.attached || !software::ENABLED {
            return kind;
        }
        if kind.is_gpu() && self.rejected.get().is_none() && !self.awaiting_draw.get() {
            return kind;
        }
        let (w, h) = cx.window_size();
        let scale = cx.env().scale;
        let key = (w.to_bits(), h.to_bits(), scale.to_bits());
        if self.viewport.replace(Some(key)) != Some(key) {
            self.rejected.set(None);
            self.previous_size.set(None);
        }
        // A failed CPU pass stays projected across Motion samples until
        // the Scene, viewport, DPR or actual renderer changes.
        if self.rejected.get().is_some() || self.awaiting_draw.get() {
            return rune::RendererKind::Cpu;
        }
        self.allow_affine.set(software::fits((
            (w * scale).round() as u32,
            (h * scale).round() as u32,
        )));
        kind
    }

    pub(super) fn drawn(&self) -> usize {
        self.drawn.get()
    }

    pub(super) fn omitted(&self) -> usize {
        self.requested.get().saturating_sub(self.drawn())
    }

    pub(super) fn blur(&self, el: El, sigma: f32, accepts_children: bool) -> El {
        self.requested.set(self.requested.get() + 1);
        if !self.attached || !accepts_children || !(0. < sigma && sigma <= MAX_SIGMA) {
            return el;
        }
        // An absolute, non-interactive slot runs after the subtree. Bleed
        // accounts for transparent pixels out to the filter's support.
        let bleed = (sigma * 3.).ceil();
        let filter = effect(CONTENT_BLUR)
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .effect_data([sigma, bleed, 0., 0.])
            .effect_bleed(bleed);
        el.layer_isolated(true).child(filter)
    }
}

impl RuneView {
    /// Attach the same painter to native and Web windows, including benchmarks.
    /// A raw offscreen Runtime has no compositor and reports omitted filters.
    pub fn application(mut self, spec: AppSpec<Self>) -> App<Self> {
        self.filters.attached = true;
        let app = spec.with_state(self).compositor(Painter::default());
        // Desktop combines this guard with its window shortcut handler.
        #[cfg(target_family = "wasm")]
        let app = app.on_key_capture(|view, _, tx| view.capture_recovery_key(tx));
        app
    }

    // Declining capture still lets Rune move focus, type-select a menu item
    // or scroll a viewport before we present the recovered layout.
    #[cfg(any(
        target_family = "wasm",
        target_os = "linux",
        target_os = "macos",
        target_os = "windows"
    ))]
    pub(super) fn capture_recovery_key(&self, tx: &mut rune::Tx) -> bool {
        if !self.input_blocked() {
            return false;
        }
        tx.live_only();
        true
    }
}

type Pixel = [u8; 4];

#[derive(Default)]
struct Painter {
    pixels: Vec<Pixel>,
    scratch: Vec<Pixel>,
    software_pixels: Vec<u8>,
}

impl Compositor<RuneView> for Painter {
    fn render(&mut self, frame: &mut Frame<'_, RuneView>) {
        frame.rt.state.filters.reset_draw();
        frame.rt.state.filters.previous_size.set(None);
        self.software_pixels = Vec::new();
        frame.draw_ui();
        if frame.rt.state.filters.rejected.take().is_some()
            || frame.rt.state.filters.awaiting_draw.get()
        {
            // Restore unprojected geometry on the next real GPU view.
            frame.rt.invalidate();
            frame.request_redraw();
        }
    }

    fn supports_cpu(&self) -> bool {
        true
    }

    fn render_cpu(&mut self, frame: &mut CpuFrame<'_, RuneView>) {
        let filters = &frame.rt.state.filters;
        filters.reset_draw();
        let nested = if filters.has_backdrop.get() {
            software::nested_backdrops(frame.rt.instances())
        } else {
            0
        };
        filters.omitted_nested.set(nested);
        // Replaying a complete frame (or clearing it) does not execute
        // any filters from the current tree, even after a GPU handoff.
        if filters.retry_projection.get() {
            retry_projection(frame, &self.software_pixels);
            return;
        }
        // Look at the submitted layers, including a GPU-built view when
        // device loss hands this same frame to the CPU compositor.
        let affine = software::ENABLED
            && frame
                .rt
                .instances()
                .iter()
                .any(|i| i.is_affine_layer() || i.is_perspective_layer());
        let new_scene = filters.awaiting_draw.get() && filters.rejected.get().is_none();
        let rejected = filters.rejected.get();
        let backdrop = software::ENABLED && nested > 0;
        // Actual matrices always take priority over the view's intended
        // projection, including when a new Scene arrives during recovery.
        if affine || backdrop {
            let mut pixels = std::mem::take(&mut self.software_pixels);
            let mut count = 0;
            let result = software::paint(frame, &mut pixels, &mut self.blur_hook(&mut count));
            self.software_pixels = pixels;
            let filters = &frame.rt.state.filters;
            match result {
                Ok(()) => {
                    filters.viewport.set(Some(viewport(frame)));
                    filters.previous_size.set(Some(frame.size));
                    filters.drawn.set(count);
                    filters.software_drawn.set(true);
                    filters.software_failure.set(rejected);
                    filters.omitted_nested.set(0);
                    if new_scene {
                        frame.rt.invalidate();
                        frame.request_redraw();
                    }
                    return;
                }
                Err(reason) if affine => {
                    // The built tree carries the full matrix. Never let
                    // Rune drop it for paint while leaving it in the hit tree.
                    filters.rejected.set(rejected.or(Some(reason)));
                    retry_projection(frame, &self.software_pixels);
                    return;
                }
                Err(reason) => filters.software_failure.set(Some(reason)),
            }
        }
        if let Some(reason) = rejected {
            frame.rt.state.filters.software_failure.set(Some(reason));
        }
        frame.rt.state.filters.previous_size.set(None);
        let mut count = 0;
        // Rune can retry a failed paint in degraded mode during device loss.
        // Only a completed draw may contribute to the published count.
        let result = if frame.rt.state.filters.requested.get() == 0 {
            frame.draw_ui()
        } else {
            frame.draw_ui_with(&mut self.blur_hook(&mut count))
        };
        // A replacement Scene can arrive before the projected draw. Give
        // it one usable frame, then reassess without the old failure.
        if result.is_ok() && new_scene {
            frame.rt.invalidate();
            frame.request_redraw();
        }
        frame
            .rt
            .state
            .filters
            .drawn
            .set(if result.is_ok() { count } else { 0 });
    }

    fn trim_caches(&mut self, trim: CacheTrim) -> bool {
        if !matches!(trim, CacheTrim::Active) {
            *self = Self::default();
        }
        false // This compositor owns no GPU resources.
    }
}

fn viewport(frame: &CpuFrame<'_, RuneView>) -> (u32, u32, u32) {
    let (w, h) = frame.rt.viewport();
    (w.to_bits(), h.to_bits(), frame.rt.env().scale.to_bits())
}

// A CPU frame without a draw is still presented. During a preflight
// failure keep the last complete software draw only for the same live
// Scene and viewport. Media can be revoked independently of the Scene.
fn retry_projection(frame: &mut CpuFrame<'_, RuneView>, pixels: &[u8]) {
    let key = viewport(frame);
    let state = &frame.rt.state;
    let repeat = state.filters.previous_size.get() == Some(frame.size)
        && state.filters.viewport.get() == Some(key)
        && !state.media.attached()
        && state.shared.0.try_lock().is_some_and(|host| {
            host.generation == state.generation
                && host.scene.same_snapshot(&state.scene)
                && host.media_binding().is_none()
        });
    if !repeat || software::submit(frame, pixels).is_err() {
        frame.rt.state.filters.previous_size.set(None);
        let height = frame.size.1;
        let mut target = frame.target_mut();
        for y in 0..height {
            if let Some(row) = target.row_mut(y) {
                row.fill(255);
            }
        }
    }
    let filters = &frame.rt.state.filters;
    filters.viewport.set(Some(key));
    filters.software_failure.set(filters.rejected.get());
    filters.retry_projection.set(true);
    filters.awaiting_draw.set(true);
    frame.rt.state.rendered.set(super::DrawState::AwaitingView);
    // A release after recovery must not activate a pre-projection hit.
    frame.rt.cancel_pointer();
    frame.rt.invalidate();
    frame.request_redraw();
}

impl Painter {
    fn blur_hook<'a>(
        &'a mut self,
        count: &'a mut usize,
    ) -> impl FnMut(&mut CpuEffectSite<'_>) + 'a {
        let mut budget = PIXEL_BUDGET;
        move |site| {
            if site.mark == CONTENT_BLUR && self.blur(site, &mut budget) {
                *count += 1;
            }
        }
    }

    fn blur(&mut self, site: &mut CpuEffectSite<'_>, budget: &mut usize) -> bool {
        let sigma = site.data[0] * site.scale;
        if !site.in_layer
            || site.target.scissor() != site.scissor
            || !sigma.is_finite()
            || sigma <= 0.
            || sigma > MAX_SIGMA
            // An unrepresentable kernel must not spend a later layer's budget.
            || narrow_weight(sigma * sigma) == 0
        {
            return false;
        }
        let Some((rows, columns)) = blur_region(
            site.instance.rect,
            site.origin,
            site.scissor,
            site.data[1] * site.scale,
        ) else {
            return false;
        };
        let width = columns.len() / 4;
        let height = rows.len();
        let Some(n) = width.checked_mul(height) else {
            return false;
        };
        if n > *budget || columns.end > site.target.stride() {
            return false;
        }
        self.pixels.clear();
        self.scratch.clear();
        if self.pixels.try_reserve_exact(n).is_err() || self.scratch.try_reserve_exact(n).is_err() {
            return false;
        }
        // At this point in painter order the target contains the isolated
        // subtree. Snapshot only our slot, including bleed, before changing
        // any row. This also checks every strided row before the first write.
        for row in rows.clone() {
            let Some(bytes) = site
                .target
                .row_mut(row)
                .and_then(|line| line.get(columns.clone()))
            else {
                return false;
            };
            self.pixels.extend_from_slice(bytes.as_chunks::<4>().0);
        }
        self.scratch.resize(n, [0; 4]);
        if !filter(&mut self.pixels, &mut self.scratch, width, height, sigma) {
            return false;
        }
        for (row, line) in rows.zip(self.pixels.chunks_exact(width)) {
            // Rune bounds the slice to the current scissor, including padding
            // between successive rows in the underlying layer allocation.
            let Some(target) = site.target.row_mut(row) else {
                return false;
            };
            target[columns.clone()].copy_from_slice(line.as_flattened());
        }
        *budget -= n;
        true
    }
}

// The slot rectangle is in window pixels, while target rows are local
// to the isolated layer and start at the left edge of the scissor. Use
// the slot's actual bleed, excluding the rasterizer's extra guard pixel.
fn blur_region(
    [x, y, w, h]: [f32; 4],
    [ox, oy]: [f32; 2],
    [sx, sy, sw, sh]: [u32; 4],
    bleed: f32,
) -> Option<(std::ops::Range<u32>, std::ops::Range<usize>)> {
    if ![x, y, w, h, ox, oy, bleed].into_iter().all(f32::is_finite)
        || w <= 0.
        || h <= 0.
        || bleed < 0.
    {
        return None;
    }
    let left = ((x - bleed - ox).floor() as u32).max(sx);
    let top = ((y - bleed - oy).floor() as u32).max(sy);
    let right = ((x + w + bleed - ox).ceil() as u32).min(sx.checked_add(sw)?);
    let bottom = ((y + h + bleed - oy).ceil() as u32).min(sy.checked_add(sh)?);
    if left >= right || top >= bottom {
        return None;
    }
    let start = ((left - sx) as usize).checked_mul(4)?;
    let end = ((right - sx) as usize).checked_mul(4)?;
    Some((top..bottom, start..end))
}

fn narrow_weight(variance: f32) -> u32 {
    let side = (variance * 0.5 * 65_536.).round() as u32;
    // Both neighbours together can change a channel by at most
    // 2 * 255 * side before the fixed-point rounding in narrow_transpose.
    if side <= 32_767 / (2 * 255) {
        0
    } else {
        side
    }
}

// Three separable box filters approximate a Gaussian. Each axis of a
// discrete box with radius r has variance r*(r+1)/3. Distribute the target
// variance over the two nearest radii. All channels remain premultiplied.
fn filter(pixels: &mut [Pixel], scratch: &mut [Pixel], w: usize, h: usize, sigma: f32) -> bool {
    let variance = sigma * sigma;
    // At variance 2/3 the three taps are all 1/3, exactly the first
    // radius-one box. Switching at the rounded pass count jumps too early.
    if variance < 2. / 3. {
        let weight = narrow_weight(variance);
        if weight == 0 {
            return false;
        }
        narrow_transpose(pixels, scratch, w, h, weight);
        narrow_transpose(scratch, pixels, h, w, weight);
        return true;
    }
    let low = (((1. + 4. * variance).sqrt() - 1.) * 0.5).floor();
    let larger = ((variance - low * (low + 1.)) * 3. / (2. * (low + 1.))).round() as usize;
    for pass in 0..3 {
        let radius = low as usize + usize::from(pass < larger);
        if radius > 0 {
            box_transpose(pixels, scratch, w, h, radius);
            box_transpose(scratch, pixels, h, w, radius);
        }
    }
    true
}

fn narrow_transpose(input: &[Pixel], output: &mut [Pixel], w: usize, h: usize, side: u32) {
    let center = 65_536 - 2 * side;
    for (y, row) in input.chunks_exact(w).enumerate() {
        for (x, pixel) in row.iter().enumerate() {
            let left = row.get(x.wrapping_sub(1)).copied().unwrap_or_default();
            let right = row.get(x + 1).copied().unwrap_or_default();
            output[x * h + y] = std::array::from_fn(|i| {
                let weighted = u32::from(pixel[i]) * center
                    + (u32::from(left[i]) + u32::from(right[i])) * side;
                ((weighted + 32_768) >> 16) as u8
            });
        }
    }
}

// A moving sum keeps work linear in the number of pixels, even for large
// radii. Samples beyond the isolated layer are transparent, never adjacent UI.
fn box_transpose(
    input: &[Pixel],
    output: &mut [Pixel],
    width: usize,
    height: usize,
    radius: usize,
) {
    let divisor = (2 * radius + 1) as u32;
    for (y, row) in input.chunks_exact(width).enumerate() {
        let mut sum = [radius as u32; 4];
        for pixel in row.iter().take(radius) {
            for c in 0..4 {
                sum[c] += u32::from(pixel[c]);
            }
        }
        for x in 0..width {
            if let Some(incoming) = row.get(x + radius) {
                for c in 0..4 {
                    sum[c] += u32::from(incoming[c]);
                }
            }
            output[x * height + y] = sum.map(|v| (v / divisor) as u8);
            if x >= radius {
                for c in 0..4 {
                    sum[c] -= u32::from(row[x - radius][c]);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_isolation_preserves_app_opacity_through_nested_groups() {
        use rune::{col, Color, Env, Runtime};

        let mut rt = Runtime::new(
            (
                Filters {
                    attached: true,
                    ..Default::default()
                },
                1.0_f32,
            ),
            |(filters, opacity), _| {
                filters.reset();
                let child = col()
                    .key("inner")
                    .size(12., 12.)
                    .fill(Color::srgb(0xff0000));
                let parent = col()
                    .key("outer")
                    .size(24., 24.)
                    .layer_opacity(*opacity)
                    .child(filters.blur(child, 1., true));
                col().child(filters.blur(parent, 1., true))
            },
            (32., 32.),
            Env::new(false, 1.),
        );
        rt.set_renderer_kind(rune::RendererKind::Cpu);
        for alpha in [1.0, 1.0_f32.next_down(), 0.5, 1.0] {
            rt.update(|state, tx| {
                state.1 = alpha;
                tx.instant();
            });
            rt.frame(0.);
            assert_eq!(
                rt.instances().iter().filter(|i| i.layer_isolated()).count(),
                2
            );
            let nodes = rt.elements();
            for key in ["outer", "inner"] {
                let node = nodes
                    .iter()
                    .find(|el| el.key.as_deref() == Some(key))
                    .unwrap();
                assert_eq!(node.layer_opacity, alpha);
            }
            assert_eq!(rt.state.0.omitted(), 2);
        }
    }

    #[test]
    fn moving_window_matches_transparent_padding_for_rectangular_and_tiny_layers() {
        for (w, h) in [(1, 1), (3, 1), (4, 7), (121, 28)] {
            let pixels = (0..w * h)
                .map(|x| [x as u8, (x * 7) as u8, 100, 255])
                .collect::<Vec<_>>();
            for radius in [1, 2, 4, 27, 64] {
                let mut result = vec![[0; 4]; pixels.len()];
                box_transpose(&pixels, &mut result, w, h, radius);
                for y in 0..h {
                    for x in 0..w {
                        let a = x.saturating_sub(radius);
                        let b = w.min(x + radius + 1);
                        let row = &pixels[y * w + a..y * w + b];
                        let expected = std::array::from_fn(|i| {
                            let sum = row.iter().map(|p| usize::from(p[i])).sum::<usize>();
                            ((sum + radius) / (2 * radius + 1)) as u8
                        });
                        assert_eq!(result[x * h + y], expected);
                    }
                }
            }
        }
    }

    #[test]
    fn smooths_the_seam_and_keeps_both_fields_distinct() {
        let mut pixels = (0..112 * 48)
            .map(|n| {
                let intensity = if n % 112 < 56 { 16 } else { 240 };
                [intensity, intensity, intensity, 255]
            })
            .collect::<Vec<_>>();
        let mut scratch = vec![[0; 4]; pixels.len()];
        assert!(filter(&mut pixels, &mut scratch, 112, 48, 6.));
        let at = |x: usize| pixels[24 * 112 + x][0];
        let near = at(59) - at(53);
        assert!(near > 0 && near < 179);
        assert_eq!(at(84) - at(28), 224);
        assert!(pixels
            .iter()
            .all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]));
    }

    #[test]
    fn subpixel_animation_does_not_jump_to_a_whole_pixel_blur() {
        let mut pixels = [[0; 4]; 25];
        pixels[12] = [255; 4];
        assert!(filter(&mut pixels, &mut [[0; 4]; 25], 5, 5, 0.25));
        assert!(pixels[12][3] > 200 && pixels[12][3] < 255);
        assert_eq!(pixels[11], pixels[13]);
        assert_eq!(pixels[7], pixels[17]);
        assert!(pixels[11][3] > 0 && pixels[7][3] > 0);
    }

    #[test]
    fn a_subpixel_blur_meets_the_first_box_without_an_opacity_jump() {
        let impulse = |sigma| {
            let mut pixels = [[0; 4]; 25];
            pixels[12] = [255, 128, 0, 255];
            assert!(filter(&mut pixels, &mut [[0; 4]; 25], 5, 5, sigma));
            assert_eq!(pixels[11], pixels[13]);
            assert_eq!(pixels[7], pixels[17]);
            assert!(pixels[7][3].abs_diff(pixels[11][3]) <= 1);
            assert!(pixels
                .iter()
                .all(|&[r, g, b, a]| r == a && g <= a && b == 0));
            pixels
        };
        for (before, after) in [(0.57, 0.58), (0.81, 0.82)] {
            let a = impulse(before);
            let b = impulse(after);
            assert!(a[12][3] >= b[12][3]);
            for i in [7, 11, 12] {
                assert!(a[i][3].abs_diff(b[i][3]) <= 5, "{before} -> {after}: {i}");
            }
        }
        assert!((110..=118).contains(&impulse(0.58)[12][3]));
        assert_eq!(impulse(0.82)[12][3], 28);
    }

    #[test]
    fn idle_trim_releases_the_cpu_buffers() {
        let mut painter = Painter {
            pixels: vec![[0; 4]; 64],
            scratch: vec![[0; 4]; 64],
            software_pixels: vec![0; 256],
        };
        assert!(!painter.trim_caches(CacheTrim::Rest { all: true }));
        assert_eq!(painter.software_pixels.capacity(), 0);
        assert_eq!(
            (painter.pixels.capacity(), painter.scratch.capacity()),
            (0, 0)
        );
    }

    #[test]
    fn isolated_slots_share_the_budget_and_preserve_unfiltered_pixels() {
        use rune::{col, render::cpu_boot, Color, Env, Runtime};

        let mut rt = Runtime::new(
            (
                Filters {
                    attached: true,
                    ..Default::default()
                },
                1.0_f32,
            ),
            |(filters, sigma), _| {
                filters.reset();
                let mut root = col().w_full().h_full().fill(Color::srgb(0x00ff00));
                for (x, blur) in [(6., *sigma), (38., 1.), (70., 1.)] {
                    let card = col()
                        .absolute(x, 6.)
                        .size(20., 20.)
                        .fill(Color::srgb(0xff0000))
                        .child(col().size(10., 20.).fill(Color::srgb(0x0000ff)));
                    root = root.child(filters.blur(card, blur, true));
                }
                root
            },
            (96., 32.),
            Env::new(false, 1.),
        );
        rt.set_renderer_kind(rune::RendererKind::Cpu);
        let mut painter = Painter::default();
        let mut paint = |sigma: f32, mut available: usize| {
            rt.update(|state, tx| {
                state.1 = sigma;
                tx.instant();
            });
            rt.frame(0.);
            let buffers = rt.paint_buffers_mut();
            let scene = cpu_boot::Scene::new(
                buffers.instances,
                buffers.atlas,
                buffers.images,
                (96, 32),
                [0.; 4],
            );
            let mut pixels = vec![[0; 4]; 96 * 32];
            let mut target = cpu_boot::Target::new(pixels.as_flattened_mut(), 96, 32);
            let mut draws = Vec::new();
            cpu_boot::paint_with(&scene, &mut target, 1, &mut |site| {
                assert_eq!(site.mark, CONTENT_BLUR);
                assert!(site.backdrop.is_none());
                draws.push(painter.blur(site, &mut available));
            })
            .unwrap();
            (pixels, draws, available)
        };
        // Only the 20px card plus its 3px bleed on both sides is sampled.
        const SLOT: usize = 26 * 26;
        let (pixels, draws, left) = paint(1., 2 * SLOT);
        assert_eq!(draws, [true, true, false]);
        assert_eq!(left, 0);
        assert_eq!(pixels[16 * 96 + 32], [0, 255, 0, 255]);
        assert_eq!(pixels[16 * 96 + 79], [255, 0, 0, 255]);
        assert_eq!(pixels[16 * 96 + 80], [0, 0, 255, 255]);
        assert_eq!(pixels[16 * 96 + 15], pixels[16 * 96 + 47]);
        assert!(pixels[16 * 96 + 15][2] > 0);
        let (recovered, draws, left) = paint(0.0001, 2 * SLOT);
        assert_eq!(draws, [false, true, true]);
        assert_eq!(left, 0);
        assert_eq!(recovered[16 * 96 + 15], [255, 0, 0, 255]);
        assert_eq!(recovered[16 * 96 + 79], pixels[16 * 96 + 15]);
        // The largest side weight that cannot change an eight-bit channel
        // must leave both remaining slots available, just like zero.
        let (unchanged, draws, left) = paint(0.0442, 2 * SLOT);
        assert_eq!(draws, [false, true, true]);
        assert_eq!(left, 0);
        assert_eq!(unchanged, recovered);
        let mut dot = [[255; 4]];
        assert!(filter(&mut dot, &mut [[0; 4]], 1, 1, 0.0445));
        assert!(dot[0][3] < 255);
        let (_, draws, left) = paint(1., SLOT - 1);
        assert_eq!(draws, [false; 3]);
        assert_eq!(left, SLOT - 1);
        assert_eq!(paint(MAX_SIGMA, PIXEL_BUDGET).1, [true; 3]);
        assert_eq!(paint(MAX_SIGMA + 1., PIXEL_BUDGET).1, [true; 2]);
        let (repeated, _, _) = paint(1., 2 * SLOT);
        assert!(pixels == repeated);
    }
}
