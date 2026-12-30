//! Spec: docs/specs/rune-backend.md. Rune's window painter does not opt
//! into software effects. Use the same renderer and window-owned atlases
//! for the affected frames, leaving ordinary frames on its retained path.
use super::RuneView;
use rune::{
    compose::CpuFrame,
    render::{cpu_boot, Instance, Kind},
};

pub(super) const ENABLED: bool = cfg!(any(target_os = "linux", target_arch = "wasm32"));

// Cap the additional premultiplied BGRA frame at 32 MiB, including 4K.
// Content filters still share their own smaller budget.
const MAX_PIXELS: u64 = 8_388_608;
const MAX_SIDE: u32 = 8192;

pub(super) fn fits((width, height): (u32, u32)) -> bool {
    width.min(height) > 0
        && width.max(height) <= MAX_SIDE
        && u64::from(width) * u64::from(height) <= MAX_PIXELS
}

pub(super) fn nested_backdrops(instances: &[Instance]) -> usize {
    // Use actual layer scopes. Rune can fold unneeded groups away, or add
    // scopes that have no counterpart in the application Scene.
    let mut depth = 0usize;
    let mut nested = 0;
    for instance in instances {
        match instance.kind() {
            Some(Kind::Layer) => depth += 1,
            Some(Kind::LayerEnd) => depth = depth.saturating_sub(1),
            Some(Kind::BackdropBlur) if depth > 0 => nested += 1,
            _ => {}
        }
    }
    nested
}

pub(super) fn paint(
    frame: &mut CpuFrame<'_, RuneView>,
    pixels: &mut Vec<u8>,
    hook: &mut cpu_boot::CpuEffectHook<'_>,
) -> Result<(), &'static str> {
    let (width, height) = frame.size;
    if !fits(frame.size) {
        return Err("frame_budget");
    }
    let clear = frame.clear_color();
    let rt = &mut *frame.rt;
    // A live scroll or sticky scope can use local coordinates. Request
    // Rune's isolated window walk at the live DPR to flatten those scopes
    // without changing the hit tree or reading internal spatial tables.
    let flat = if rt.instances().iter().any(|i| i.spatial_id() != 0) {
        let (w, h) = rt.window_viewport();
        let pass = rt
            .paint_rect_at_scale([0., 0., w, h], rt.env().scale)
            .map_err(|_| "viewport")?;
        if pass.size != frame.size || pass.instances.iter().any(|i| i.spatial_id() != 0) {
            return Err("viewport");
        }
        Some(pass)
    } else {
        None
    };
    let (srgb, stops) = flat.as_ref().map_or_else(
        || (rt.srgb_blend(), rt.fade_stops()),
        |p| (p.srgb_blend, p.fade_stops),
    );
    let transparent = rt.transparent();
    let dither = rt.dither();
    let smoothing = rt.font_smoothing();
    let (state, buffers) = rt.split_state_and_paint_mut();
    cpu_boot::fill_masks(buffers.atlas, 1);
    let instances = flat
        .as_ref()
        .map_or(buffers.instances, |p| p.instances.as_slice());
    let mut remaining = MAX_PIXELS;
    // Include rotations and nested isolated groups, not just affine records.
    for layer in instances.iter().filter(|i| i.kind() == Some(Kind::Layer)) {
        let [x, y, w, h] = layer.rect;
        let width = ((x + w).ceil() - x.floor()) as u32;
        let height = ((y + h).ceil() - y.floor()) as u32;
        if width.max(height) > MAX_SIDE {
            return Err("layer_budget");
        }
        remaining = remaining
            .checked_sub(u64::from(width) * u64::from(height))
            .ok_or("layer_budget")?;
    }
    // Preserve the previous completed frame until all preflight checks
    // pass. Once writing begins, no partial pixels may be replayed.
    let bytes = width as usize * height as usize * 4;
    pixels
        .try_reserve_exact(bytes.saturating_sub(pixels.len()))
        .map_err(|_| "allocation")?;
    state.filters.previous_size.set(None);
    pixels.clear();
    pixels.resize(bytes, 0);
    let scene = cpu_boot::Scene::new(instances, buffers.atlas, buffers.images, frame.size, clear)
        .srgb_blend(srgb)
        .fade_stops(stops)
        .lcd(!transparent && flat.is_none() && buffers.atlas.lcd)
        .font_smoothing(smoothing)
        .dither(dither)
        .compositor(true)
        .software_effects(true);
    let mut target = cpu_boot::Target::new(pixels, width, height);
    cpu_boot::paint_with(&scene, &mut target, 1, hook).map_err(|reason| reason.name())?;
    submit(frame, pixels)
}

pub(super) fn submit(
    frame: &mut CpuFrame<'_, RuneView>,
    pixels: &[u8],
) -> Result<(), &'static str> {
    let (width, height) = frame.size;
    if !fits(frame.size) || pixels.len() != width as usize * height as usize * 4 {
        return Err("target");
    }
    let row_bytes = width as usize * 4;
    // Direct writes invalidate Rune's retained tile hashes and publish
    // full damage. Do not touch the target until the entire pass succeeds.
    let mut output = frame.target_mut();
    if output.scissor() != [0, 0, width, height]
        || output
            .row_mut(height - 1)
            .is_none_or(|row| row.len() != row_bytes)
    {
        return Err("target");
    }
    for (y, row) in (0..height).zip(pixels.chunks_exact(row_bytes)) {
        output.row_mut(y).ok_or("target")?.copy_from_slice(row);
    }
    Ok(())
}
