#!/usr/bin/env python3
"""Opt-in Metal GPU Present (T4) instrumentation patch for Zed v1.30.2 gpui_apple.

Writes crates/gpui_apple/src/present_probe.rs, declares `mod present_probe;` in
crates/gpui_apple/src/gpui_apple.rs (keeping cbindgen on metal_renderer.rs clean),
and instruments MetalRenderer::draw with:
  - command_buffer.addCompletedHandler + GPUStartTime/GPUEndTime (GPU execution completion)
  - MTLDrawable::addPresentedHandler + presentedTime() (macOS / physical iOS scanout)
  - CAMetalDrawable::addPresentScheduledHandler: + targetPresentationTimestamp - timeAcquired
    (CoreAnimation scheduled compositor presentation on iOS Simulator / Apple)

All Objective-C selectors are guarded via respondsToSelector:.
Activated strictly at runtime when GPUI_APPLE_PROBE_PRESENT=1 is set.
Default behavior without GPUI_APPLE_PROBE_PRESENT is unchanged.
"""
from __future__ import annotations

from pathlib import Path
import sys

_PRESENT_PROBE_RS = r"""use block2::RcBlock;
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLCommandBuffer, MTLDrawable};
use parking_lot::Mutex;
use std::io::Write as _;
use std::ptr;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

pub fn start() -> Option<Instant> {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    let on = *ENABLED.get_or_init(|| {
        std::env::var_os("GPUI_APPLE_PROBE_PRESENT")
            .is_some_and(|v| !v.is_empty() && v != "0")
    });
    on.then(Instant::now)
}

#[derive(Default)]
struct Aggregate {
    submitted_frames: u64,
    gpu_completed_callbacks: u64,
    presented_callbacks: u64,
    present_scheduled_callbacks: u64,
    completed_pairs: u64,
    supports_add_presented_handler: Option<bool>,
    supports_presented_time: Option<bool>,
    supports_drawable_id: Option<bool>,
    supports_add_present_scheduled_handler: Option<bool>,
    supports_target_presentation_timestamp: Option<bool>,
    supports_gpu_timestamps: Option<bool>,
    presents_with_transaction_count: u64,
    presented_time_nonzero_count: u64,
    presented_time_zero_count: u64,
    target_presentation_nonzero_count: u64,
    last_presented_time_s: Option<f64>,
    last_target_presentation_s: Option<f64>,
    last_drawable_id: Option<usize>,
    draw_to_encode_us: Vec<u64>,
    draw_to_gpu_complete_us: Vec<u64>,
    gpu_exec_us: Vec<u64>,
    draw_to_present_handler_us: Vec<u64>,
    gpu_complete_to_present_handler_us: Vec<u64>,
    draw_to_present_scheduled_us: Vec<u64>,
    acquired_to_target_presentation_us: Vec<u64>,
    inter_present_interval_us: Vec<u64>,
}

fn stats() -> &'static Mutex<Aggregate> {
    static STATS: OnceLock<Mutex<Aggregate>> = OnceLock::new();
    STATS.get_or_init(|| Mutex::new(Aggregate::default()))
}

struct FrameSlot {
    draw_start: Instant,
    encode_done: Instant,
    expect_present: bool,
    gpu_done: Option<Instant>,
    presented: Option<(Instant, Option<f64>, Option<usize>)>,
    finalized: bool,
}

impl FrameSlot {
    fn on_gpu_completed(&mut self, ts: Instant, exec_us: Option<u64>) {
        let gpu_us = ts
            .saturating_duration_since(self.draw_start)
            .as_micros() as u64;
        let encode_us = self
            .encode_done
            .saturating_duration_since(self.draw_start)
            .as_micros() as u64;

        let emit_snapshot = {
            let mut agg = stats().lock();
            agg.gpu_completed_callbacks += 1;
            agg.draw_to_encode_us.push(encode_us);
            agg.draw_to_gpu_complete_us.push(gpu_us);
            if let Some(eu) = exec_us {
                agg.gpu_exec_us.push(eu);
            }
            if !self.expect_present {
                let n = agg.gpu_completed_callbacks;
                if n == 1 || n == 5 || n % 10 == 0 {
                    Some(format_summary(&agg))
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some(line) = emit_snapshot {
            println!("GPUI_APPLE_PRESENT_PROBE:{line}");
            let _ = std::io::stdout().flush();
        }
        self.gpu_done = Some(ts);
        self.try_finalize();
    }

    fn on_presented(
        &mut self,
        ts: Instant,
        presented_time_s: Option<f64>,
        drawable_id: Option<usize>,
    ) {
        {
            let mut agg = stats().lock();
            agg.presented_callbacks += 1;
            if let Some(did) = drawable_id {
                agg.last_drawable_id = Some(did);
            }
            match presented_time_s {
                Some(pt) if pt > 0.0 && pt.is_finite() => {
                    agg.presented_time_nonzero_count += 1;
                    if let Some(prev) = agg.last_presented_time_s {
                        let delta_s = pt - prev;
                        if delta_s > 0.0 && delta_s < 5.0 {
                            agg.inter_present_interval_us
                                .push((delta_s * 1_000_000.0).round() as u64);
                        }
                    }
                    agg.last_presented_time_s = Some(pt);
                }
                _ => {
                    agg.presented_time_zero_count += 1;
                }
            }
        }
        self.presented = Some((ts, presented_time_s, drawable_id));
        self.try_finalize();
    }

    fn try_finalize(&mut self) {
        if !self.expect_present || self.finalized {
            return;
        }
        let (gpu_ts, pres_ts) = match (self.gpu_done, self.presented) {
            (Some(g), Some((p, _, _))) => (g, p),
            _ => return,
        };
        self.finalized = true;

        let pres_us = pres_ts
            .saturating_duration_since(self.draw_start)
            .as_micros() as u64;
        let gpu_to_pres_us = pres_ts.saturating_duration_since(gpu_ts).as_micros() as u64;

        let emit_snapshot = {
            let mut agg = stats().lock();
            agg.completed_pairs += 1;
            agg.draw_to_present_handler_us.push(pres_us);
            agg.gpu_complete_to_present_handler_us.push(gpu_to_pres_us);
            let n = agg.completed_pairs;
            if n == 1 || n == 5 || n % 10 == 0 {
                Some(format_summary(&agg))
            } else {
                None
            }
        };
        if let Some(line) = emit_snapshot {
            println!("GPUI_APPLE_PRESENT_PROBE:{line}");
            let _ = std::io::stdout().flush();
        }
    }
}

pub fn attach(
    command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    mtl_drawable: &ProtocolObject<dyn MTLDrawable>,
    draw_start: Instant,
    presents_with_transaction: bool,
) {
    let encode_done = Instant::now();
    // SAFETY: respondsToSelector: is part of NSObjectProtocol on every Objective-C object.
    let (
        supports_present_handler,
        supports_presented_time,
        supports_drawable_id,
        supports_sched_handler,
        supports_target_ts,
        supports_time_acquired,
        supports_gpu_ts,
    ): (bool, bool, bool, bool, bool, bool, bool) = unsafe {
        (
            objc2::msg_send![mtl_drawable, respondsToSelector: objc2::sel!(addPresentedHandler:)],
            objc2::msg_send![mtl_drawable, respondsToSelector: objc2::sel!(presentedTime)],
            objc2::msg_send![mtl_drawable, respondsToSelector: objc2::sel!(drawableID)],
            objc2::msg_send![mtl_drawable, respondsToSelector: objc2::sel!(addPresentScheduledHandler:)],
            objc2::msg_send![mtl_drawable, respondsToSelector: objc2::sel!(targetPresentationTimestamp)],
            objc2::msg_send![mtl_drawable, respondsToSelector: objc2::sel!(timeAcquired)],
            objc2::msg_send![command_buffer, respondsToSelector: objc2::sel!(GPUEndTime)],
        )
    };

    {
        let mut agg = stats().lock();
        agg.submitted_frames += 1;
        agg.supports_add_presented_handler = Some(supports_present_handler);
        agg.supports_presented_time = Some(supports_presented_time);
        agg.supports_drawable_id = Some(supports_drawable_id);
        agg.supports_add_present_scheduled_handler = Some(supports_sched_handler);
        agg.supports_target_presentation_timestamp = Some(supports_target_ts);
        agg.supports_gpu_timestamps = Some(supports_gpu_ts);
        if presents_with_transaction {
            agg.presents_with_transaction_count += 1;
        }
    }

    let slot = Arc::new(Mutex::new(FrameSlot {
        draw_start,
        encode_done,
        expect_present: supports_present_handler,
        gpu_done: None,
        presented: None,
        finalized: false,
    }));

    let gpu_slot = Arc::clone(&slot);
    let gpu_block = RcBlock::new(
        move |cb_ptr: ptr::NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
            let done_ts = Instant::now();
            let exec_us = if supports_gpu_ts {
                // SAFETY: GPUStartTime / GPUEndTime selectors verified via respondsToSelector:.
                unsafe {
                    let cb = cb_ptr.as_ref();
                    let s: f64 = objc2::msg_send![cb, GPUStartTime];
                    let e: f64 = objc2::msg_send![cb, GPUEndTime];
                    if e >= s && s > 0.0 && (e - s) < 5.0 {
                        Some(((e - s) * 1_000_000.0).round() as u64)
                    } else {
                        None
                    }
                }
            } else {
                None
            };
            gpu_slot.lock().on_gpu_completed(done_ts, exec_us);
        },
    );
    // SAFETY: Metal copies the live block and invokes it after command buffer completion.
    unsafe {
        command_buffer.addCompletedHandler(RcBlock::as_ptr(&gpu_block));
    }

    if supports_sched_handler {
        let sched_block = RcBlock::new(
            move |drawable_ptr: ptr::NonNull<ProtocolObject<dyn MTLDrawable>>| {
                let sched_ts = Instant::now();
                let sched_us = sched_ts.saturating_duration_since(draw_start).as_micros() as u64;
                // SAFETY: selectors verified via respondsToSelector:.
                let (target_ts, acquired_ts) = unsafe {
                    let d = drawable_ptr.as_ref();
                    let t: f64 = if supports_target_ts {
                        objc2::msg_send![d, targetPresentationTimestamp]
                    } else {
                        0.0
                    };
                    let a: f64 = if supports_time_acquired {
                        objc2::msg_send![d, timeAcquired]
                    } else {
                        0.0
                    };
                    (t, a)
                };
                let mut agg = stats().lock();
                agg.present_scheduled_callbacks += 1;
                agg.draw_to_present_scheduled_us.push(sched_us);
                if target_ts > 0.0 && target_ts.is_finite() {
                    agg.target_presentation_nonzero_count += 1;
                    agg.last_target_presentation_s = Some(target_ts);
                    if acquired_ts > 0.0 && target_ts > acquired_ts && (target_ts - acquired_ts) < 2.0 {
                        agg.acquired_to_target_presentation_us
                            .push(((target_ts - acquired_ts) * 1_000_000.0).round() as u64);
                    }
                }
            },
        );
        // SAFETY: Metal/QuartzCore copies the live block and respondsToSelector: verified addPresentScheduledHandler:.
        unsafe {
            let _: () = objc2::msg_send![mtl_drawable, addPresentScheduledHandler: RcBlock::as_ptr(&sched_block)];
        }
    }

    if supports_present_handler {
        let pres_slot = Arc::clone(&slot);
        let pres_block = RcBlock::new(
            move |drawable_ptr: ptr::NonNull<ProtocolObject<dyn MTLDrawable>>| {
                let pres_ts = Instant::now();
                // SAFETY: Metal invokes this handler with a valid MTLDrawable object;
                // selector presence was verified via respondsToSelector: before calling.
                let (presented_time_s, drawable_id) = unsafe {
                    let d = drawable_ptr.as_ref();
                    let pt = if supports_presented_time {
                        let v: f64 = objc2::msg_send![d, presentedTime];
                        Some(v)
                    } else {
                        None
                    };
                    let did = if supports_drawable_id {
                        Some(d.drawableID())
                    } else {
                        None
                    };
                    (pt, did)
                };
                pres_slot
                    .lock()
                    .on_presented(pres_ts, presented_time_s, drawable_id);
            },
        );
        // SAFETY: Metal copies the live block and respondsToSelector: verified addPresentedHandler:.
        unsafe {
            mtl_drawable.addPresentedHandler(RcBlock::as_ptr(&pres_block));
        }
    }
}

fn pct(sorted: &[u64], num: usize, den: usize) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() - 1) * num) / den;
    sorted[idx]
}

fn stats_json(values: &[u64]) -> String {
    if values.is_empty() {
        return "{\"count\":0,\"p50_us\":null,\"p95_us\":null,\"p99_us\":null,\"max_us\":null}"
            .to_owned();
    }
    let mut s = values.to_vec();
    s.sort_unstable();
    format!(
        "{{\"count\":{},\"p50_us\":{},\"p95_us\":{},\"p99_us\":{},\"max_us\":{}}}",
        s.len(),
        pct(&s, 50, 100),
        pct(&s, 95, 100),
        pct(&s, 99, 100),
        s[s.len() - 1],
    )
}

fn opt_bool_json(val: Option<bool>) -> &'static str {
    match val {
        Some(true) => "true",
        Some(false) => "false",
        None => "null",
    }
}

fn format_summary(agg: &Aggregate) -> String {
    let last_pt = match agg.last_presented_time_s {
        Some(v) => format!("{v:.6}"),
        None => "null".to_owned(),
    };
    let last_tpt = match agg.last_target_presentation_s {
        Some(v) => format!("{v:.6}"),
        None => "null".to_owned(),
    };
    let last_did = match agg.last_drawable_id {
        Some(v) => v.to_string(),
        None => "null".to_owned(),
    };
    format!(
        "{{\"submitted_frames\":{},\"gpu_completed_callbacks\":{},\"presented_callbacks\":{},\"present_scheduled_callbacks\":{},\"completed_pairs\":{},\"supports_add_presented_handler\":{},\"supports_presented_time\":{},\"supports_drawable_id\":{},\"supports_add_present_scheduled_handler\":{},\"supports_target_presentation_timestamp\":{},\"supports_gpu_timestamps\":{},\"presents_with_transaction_count\":{},\"presented_time_nonzero_count\":{},\"presented_time_zero_count\":{},\"target_presentation_nonzero_count\":{},\"last_presented_time_s\":{},\"last_target_presentation_s\":{},\"last_drawable_id\":{},\"draw_to_encode_us\":{},\"draw_to_gpu_complete_us\":{},\"gpu_exec_us\":{},\"draw_to_present_handler_us\":{},\"gpu_complete_to_present_handler_us\":{},\"draw_to_present_scheduled_us\":{},\"acquired_to_target_presentation_us\":{},\"inter_present_interval_us\":{}}}",
        agg.submitted_frames,
        agg.gpu_completed_callbacks,
        agg.presented_callbacks,
        agg.present_scheduled_callbacks,
        agg.completed_pairs,
        opt_bool_json(agg.supports_add_presented_handler),
        opt_bool_json(agg.supports_presented_time),
        opt_bool_json(agg.supports_drawable_id),
        opt_bool_json(agg.supports_add_present_scheduled_handler),
        opt_bool_json(agg.supports_target_presentation_timestamp),
        opt_bool_json(agg.supports_gpu_timestamps),
        agg.presents_with_transaction_count,
        agg.presented_time_nonzero_count,
        agg.presented_time_zero_count,
        agg.target_presentation_nonzero_count,
        last_pt,
        last_tpt,
        last_did,
        stats_json(&agg.draw_to_encode_us),
        stats_json(&agg.draw_to_gpu_complete_us),
        stats_json(&agg.gpu_exec_us),
        stats_json(&agg.draw_to_present_handler_us),
        stats_json(&agg.gpu_complete_to_present_handler_us),
        stats_json(&agg.draw_to_present_scheduled_us),
        stats_json(&agg.acquired_to_target_presentation_us),
        stats_json(&agg.inter_present_interval_us),
    )
}
"""

_LIB_ANCHOR = "pub mod metal_renderer;"
_LIB_BLOCK = "pub mod metal_renderer;\nmod present_probe;"

_DRAW_ENTRY_ANCHOR = """    pub fn draw(&mut self, scene: &Scene) {
        let layer = match &self.layer {"""
_DRAW_ENTRY_BLOCK = """    pub fn draw(&mut self, scene: &Scene) {
        let probe_draw_start = crate::present_probe::start();
        let layer = match &self.layer {"""

_COMMIT_ANCHOR = """        if self.presents_with_transaction {"""
_COMMIT_BLOCK = """        if let Some(draw_start) = probe_draw_start {
            crate::present_probe::attach(
                &command_buffer,
                ProtocolObject::from_ref(&*drawable),
                draw_start,
                self.presents_with_transaction,
            );
        }

        if self.presents_with_transaction {"""


def patch_metal_renderer(apple_src_dir: Path) -> bool:
    if apple_src_dir.name == "metal_renderer.rs":
        apple_src_dir = apple_src_dir.parent
    gpui_apple_rs = apple_src_dir / "gpui_apple.rs"
    metal_renderer_rs = apple_src_dir / "metal_renderer.rs"
    present_probe_rs = apple_src_dir / "present_probe.rs"

    changed = False
    if not present_probe_rs.is_file() or present_probe_rs.read_text(encoding="utf-8") != _PRESENT_PROBE_RS:
        present_probe_rs.write_text(_PRESENT_PROBE_RS, encoding="utf-8")
        changed = True

    lib_src = gpui_apple_rs.read_text(encoding="utf-8")
    if "mod present_probe;" not in lib_src:
        if lib_src.count(_LIB_ANCHOR) != 1:
            raise ValueError(f"expected 1 {_LIB_ANCHOR!r} in {gpui_apple_rs}")
        gpui_apple_rs.write_text(lib_src.replace(_LIB_ANCHOR, _LIB_BLOCK, 1), encoding="utf-8")
        changed = True

    mr_src = metal_renderer_rs.read_text(encoding="utf-8")
    if "crate::present_probe::attach(" not in mr_src:
        for label, anchor, replacement in (
            ("draw entry timestamp", _DRAW_ENTRY_ANCHOR, _DRAW_ENTRY_BLOCK),
            ("commit present handlers", _COMMIT_ANCHOR, _COMMIT_BLOCK),
        ):
            count = mr_src.count(anchor)
            if count != 1:
                raise ValueError(f"{label}: expected 1 match in {metal_renderer_rs}, found {count}")
            mr_src = mr_src.replace(anchor, replacement, 1)
        metal_renderer_rs.write_text(mr_src, encoding="utf-8")
        changed = True

    return changed


def main() -> None:
    target = (
        Path(sys.argv[1])
        if len(sys.argv) > 1
        else Path(".zed-source/crates/gpui_apple/src")
    )
    changed = patch_metal_renderer(target)
    print(f"GPUI_APPLE_PRESENT_PATCH_OK:changed={changed}:path={target}")


if __name__ == "__main__":
    main()
