#!/usr/bin/env python3
"""Opt-in Metal GPU Present (T4) instrumentation patch for Zed v1.30.2 gpui_apple.

Instruments MetalRenderer::draw with:
  - command_buffer.addCompletedHandler (GPU execution completion)
  - MTLDrawable::addPresentedHandler + presentedTime() (driver/compositor present)

Activated strictly at runtime when GPUI_APPLE_PROBE_PRESENT=1 is set.
Default behavior without GPUI_APPLE_PROBE_PRESENT is unchanged.
"""
from __future__ import annotations

from pathlib import Path
import sys

_HELPER_ANCHOR = "const MAX_INSTANCE_BUFFER_SIZE: usize = 256 * 1024 * 1024;"
_HELPER_BLOCK = """const MAX_INSTANCE_BUFFER_SIZE: usize = 256 * 1024 * 1024;

mod present_probe {
    use std::io::Write as _;
    use std::sync::{Arc, OnceLock};
    use std::time::Instant;

    pub fn enabled() -> bool {
        static ENABLED: OnceLock<bool> = OnceLock::new();
        *ENABLED.get_or_init(|| {
            std::env::var_os("GPUI_APPLE_PROBE_PRESENT")
                .is_some_and(|v| !v.is_empty() && v != "0")
        })
    }

    #[derive(Default)]
    struct Aggregate {
        submitted_frames: u64,
        gpu_completed_callbacks: u64,
        presented_callbacks: u64,
        completed_pairs: u64,
        presents_with_transaction_count: u64,
        presented_time_nonzero_count: u64,
        presented_time_zero_count: u64,
        last_presented_time_s: Option<f64>,
        last_drawable_id: Option<usize>,
        draw_to_encode_us: Vec<u64>,
        draw_to_gpu_complete_us: Vec<u64>,
        draw_to_present_handler_us: Vec<u64>,
        gpu_complete_to_present_handler_us: Vec<u64>,
        inter_present_interval_us: Vec<u64>,
    }

    fn stats() -> &'static parking_lot::Mutex<Aggregate> {
        static STATS: OnceLock<parking_lot::Mutex<Aggregate>> = OnceLock::new();
        STATS.get_or_init(|| parking_lot::Mutex::new(Aggregate::default()))
    }

    pub struct FrameSlot {
        draw_start: Instant,
        encode_done: Instant,
        presents_with_transaction: bool,
        gpu_done: Option<Instant>,
        presented: Option<(Instant, f64, usize)>,
        finalized: bool,
    }

    impl FrameSlot {
        pub fn new(
            draw_start: Instant,
            encode_done: Instant,
            presents_with_transaction: bool,
        ) -> Arc<parking_lot::Mutex<Self>> {
            {
                let mut agg = stats().lock();
                agg.submitted_frames += 1;
                if presents_with_transaction {
                    agg.presents_with_transaction_count += 1;
                }
            }
            Arc::new(parking_lot::Mutex::new(Self {
                draw_start,
                encode_done,
                presents_with_transaction,
                gpu_done: None,
                presented: None,
                finalized: false,
            }))
        }

        pub fn on_gpu_completed(&mut self, ts: Instant) {
            {
                let mut agg = stats().lock();
                agg.gpu_completed_callbacks += 1;
            }
            self.gpu_done = Some(ts);
            self.try_finalize();
        }

        pub fn on_presented(&mut self, ts: Instant, presented_time_s: f64, drawable_id: usize) {
            {
                let mut agg = stats().lock();
                agg.presented_callbacks += 1;
                agg.last_drawable_id = Some(drawable_id);
                if presented_time_s > 0.0 && presented_time_s.is_finite() {
                    agg.presented_time_nonzero_count += 1;
                    if let Some(prev) = agg.last_presented_time_s {
                        let delta_s = presented_time_s - prev;
                        if delta_s > 0.0 && delta_s < 5.0 {
                            agg.inter_present_interval_us
                                .push((delta_s * 1_000_000.0).round() as u64);
                        }
                    }
                    agg.last_presented_time_s = Some(presented_time_s);
                } else {
                    agg.presented_time_zero_count += 1;
                }
            }
            self.presented = Some((ts, presented_time_s, drawable_id));
            self.try_finalize();
        }

        fn try_finalize(&mut self) {
            if self.finalized {
                return;
            }
            let (Some(gpu_ts), Some((pres_ts, _pt, _did))) = (self.gpu_done, self.presented) else {
                return;
            };
            self.finalized = true;

            let encode_us = self
                .encode_done
                .saturating_duration_since(self.draw_start)
                .as_micros() as u64;
            let gpu_us = gpu_ts
                .saturating_duration_since(self.draw_start)
                .as_micros() as u64;
            let pres_us = pres_ts
                .saturating_duration_since(self.draw_start)
                .as_micros() as u64;
            let gpu_to_pres_us = pres_ts.saturating_duration_since(gpu_ts).as_micros() as u64;

            let emit_snapshot = {
                let mut agg = stats().lock();
                agg.completed_pairs += 1;
                agg.draw_to_encode_us.push(encode_us);
                agg.draw_to_gpu_complete_us.push(gpu_us);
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

    fn format_summary(agg: &Aggregate) -> String {
        let last_pt = match agg.last_presented_time_s {
            Some(v) => format!("{v:.6}"),
            None => "null".to_owned(),
        };
        let last_did = match agg.last_drawable_id {
            Some(v) => v.to_string(),
            None => "null".to_owned(),
        };
        format!(
            "{{\"submitted_frames\":{},\"gpu_completed_callbacks\":{},\"presented_callbacks\":{},\"completed_pairs\":{},\"presents_with_transaction_count\":{},\"presented_time_nonzero_count\":{},\"presented_time_zero_count\":{},\"last_presented_time_s\":{},\"last_drawable_id\":{},\"draw_to_encode_us\":{},\"draw_to_gpu_complete_us\":{},\"draw_to_present_handler_us\":{},\"gpu_complete_to_present_handler_us\":{},\"inter_present_interval_us\":{}}}",
            agg.submitted_frames,
            agg.gpu_completed_callbacks,
            agg.presented_callbacks,
            agg.completed_pairs,
            agg.presents_with_transaction_count,
            agg.presented_time_nonzero_count,
            agg.presented_time_zero_count,
            last_pt,
            last_did,
            stats_json(&agg.draw_to_encode_us),
            stats_json(&agg.draw_to_gpu_complete_us),
            stats_json(&agg.draw_to_present_handler_us),
            stats_json(&agg.gpu_complete_to_present_handler_us),
            stats_json(&agg.inter_present_interval_us),
        )
    }
}"""

_DRAW_ENTRY_ANCHOR = """    pub fn draw(&mut self, scene: &Scene) {
        let layer = match &self.layer {"""
_DRAW_ENTRY_BLOCK = """    pub fn draw(&mut self, scene: &Scene) {
        let probe_draw_start = present_probe::enabled().then(std::time::Instant::now);
        let layer = match &self.layer {"""

_COMMIT_ANCHOR = """        if self.presents_with_transaction {"""
_COMMIT_BLOCK = """        if let Some(draw_start) = probe_draw_start {
            let encode_done = std::time::Instant::now();
            let slot = present_probe::FrameSlot::new(
                draw_start,
                encode_done,
                self.presents_with_transaction,
            );
            let gpu_slot = std::sync::Arc::clone(&slot);
            let gpu_block = RcBlock::new(
                move |_: ptr::NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
                    gpu_slot.lock().on_gpu_completed(std::time::Instant::now());
                },
            );
            // SAFETY: Metal copies the live block and invokes it after command buffer completion.
            unsafe {
                command_buffer.addCompletedHandler(RcBlock::as_ptr(&gpu_block));
            }
            let pres_slot = std::sync::Arc::clone(&slot);
            let pres_block = RcBlock::new(
                move |drawable_ptr: ptr::NonNull<ProtocolObject<dyn MTLDrawable>>| {
                    let pres_ts = std::time::Instant::now();
                    // SAFETY: Metal invokes this handler with a valid MTLDrawable object.
                    let (presented_time_s, drawable_id) = unsafe {
                        let d = drawable_ptr.as_ref();
                        let pt: f64 = objc2::msg_send![d, presentedTime];
                        (pt, d.drawableID())
                    };
                    pres_slot
                        .lock()
                        .on_presented(pres_ts, presented_time_s, drawable_id);
                },
            );
            let mtl_drawable: &ProtocolObject<dyn MTLDrawable> =
                ProtocolObject::from_ref(&*drawable);
            // SAFETY: Metal copies the live block and invokes it when the drawable presents.
            unsafe {
                mtl_drawable.addPresentedHandler(RcBlock::as_ptr(&pres_block));
            }
        }

        if self.presents_with_transaction {"""


def patch_metal_renderer(metal_renderer_rs: Path) -> bool:
    src = metal_renderer_rs.read_text(encoding="utf-8")
    if "mod present_probe {" in src and "mtl_drawable.addPresentedHandler" in src:
        return False

    for label, anchor, replacement in (
        ("helper module", _HELPER_ANCHOR, _HELPER_BLOCK),
        ("draw entry timestamp", _DRAW_ENTRY_ANCHOR, _DRAW_ENTRY_BLOCK),
        ("commit present handlers", _COMMIT_ANCHOR, _COMMIT_BLOCK),
    ):
        count = src.count(anchor)
        if count != 1:
            raise ValueError(f"{label}: expected 1 match in {metal_renderer_rs}, found {count}")
        src = src.replace(anchor, replacement, 1)

    metal_renderer_rs.write_text(src, encoding="utf-8")
    return True


def main() -> None:
    target = (
        Path(sys.argv[1])
        if len(sys.argv) > 1
        else Path(".zed-source/crates/gpui_apple/src/metal_renderer.rs")
    )
    changed = patch_metal_renderer(target)
    print(f"GPUI_APPLE_PRESENT_PATCH_OK:changed={changed}:path={target}")


if __name__ == "__main__":
    main()
