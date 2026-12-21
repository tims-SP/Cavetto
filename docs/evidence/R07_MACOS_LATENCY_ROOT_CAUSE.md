# R07: macOS Multi-Second Render Latency Anomaly — Root Cause & Verification Report

> **Status:** Historical root-cause and verification report snapshot; current behavior is owned by source and DOM-PLT.

## 1. Anomaly Description
On macOS 15 GitHub Actions runners (`arm64` Apple Silicon and `x86_64` Rosetta 2), live Hermes -> GPUI benchmarks (`Run 46897915416`) exhibited intermittent **3.69 s – 52.66 s** render stalls despite median latencies of 8.2–12.1 ms:
- `macos-arm64` Svelte: `sample_index=1` reached `t0_to_t2 = 4,881,705 µs` (`t1_to_t2_queue_us = 4,879,813 µs`, while `t0_to_t1_apply_us = 1,892 µs`, `t2_to_t3_body_us = 604 µs`).
- `macos-x86_64` Svelte: `sample_index=0` reached `t0_to_t2 = 3,690,966 µs` (`t1_to_t2_queue_us = 3,686,918 µs`) and `dynamic_workload_breakdown` `collapse` reached `52,664,753 µs`.

## 2. Diagnostic Call-Chain Trace
Branch `diag/r07-macos-trace` instrumented `platforms/native/bench_view.rs` (passive 20 ms watchdog thread + per-stage timers) and Zed `v1.30.2` (`gpui_macos::window::metal_frame`, `gpui::window::on_request_frame`, `gpui_apple::metal_renderer::draw`):

1. **Run `46930957959`** (baseline Zed `v1.30.2` `CAMetalDisplayLink` with existing `_window.request_animation_frame()`):
   - Reproduced `17,386 ms` (`x86_64` `raw step 0`), `41,829 ms` (`x86_64` `raw step 1`), `23,655 ms` (`arm64` `theme_light`), `48,241 ms` (`x86_64` `collapse`), and `48,551 ms` (`x86_64` `collapse`).
   - Exact recorded signals during the stalls:
     - **JSI -> Scene (`t0 -> t1`)**: `3.3 – 7.3 ms` (unblocked).
     - **Main thread (`NSRunLoop` / `DispatchQueue.main`)**: **not blocked** — `executor.timer(2ms).await` resumed `2,256 – 6,249` times during each wait (`max_timer_await_us = 29 – 225 ms`; no multi-second watchdog stalls).
     - **Window visibility & pacing**: `R07_MAC_OCCLUSION:visible=true`, `active_at_submit=true`, `FramePacer` deferred `0` frames (`R07_GPUI_PACER_DEFER` count = 0).
     - **Refresh requests vs Render callbacks**: `bench_view.rs` issued `251 – 695` `cx.notify(); window.refresh(); async_cx.refresh();` calls (`< 2.9 ms` each), yet `CAMetalDisplayLinkDelegate::metalDisplayLink:needsUpdate:` (`R07_MAC_METAL_FRAME`) stopped firing for **`17.4s – 48.55s`** even with `paused=false`.
2. **Run `46933779968`** (controlled test removing `_window.request_animation_frame()` while keeping `CAMetalDisplayLink`):
   - Exposed the pause/resume failure mode: when no update was dirty on a tick, `MetalFrames::end_frame(used_drawable=false)` called `CAMetalDisplayLink.setPaused(true)` (`used=false:paused=true`). Subsequent `window.refresh()` / `metal_frames.wake()` (`setPaused(false)`) stalled **46.9 s** on `step 3` (`663` wakes) and **never woke again** on `step 9` (`834` wakes, `renders_delta=0`, `observed=false`).

## 3. Root Cause
In Zed `v1.30.2` (`.zed-source/crates/gpui_macos/src/window.rs`), `MacWindow::open` unconditionally uses `MetalFrameSource` (`CAMetalDisplayLink` via `gpui_apple::display_link`) whenever the OS exposes `CAMetalDisplayLink` (macOS 14+). Under headless macOS 15 virtualized displays (`AppleParavirtualizedGraphics`), `CAMetalDisplayLink` stalls delivery of `metalDisplayLink:needsUpdate:` for seconds (up to 48.5 s) after heavy Metal drawables or across `setPaused(true) -> setPaused(false)` transitions, while `MetalFrames::wake()` has no non-`CAMetalDisplayLink` wake path. Meanwhile, `platforms/native/bench_view.rs` carried a legacy `#[cfg(target_os = "macos")] _window.request_animation_frame()` call that continuously churned idle Metal drawables (`~1,069` renders for 120 updates).

## 4. Minimal Fix
1. [`tools/patch_zed_macos.py`](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/tools/patch_zed_macos.py): Add an opt-in `GPUI_MACOS_DISABLE_METAL_DISPLAY_LINK` env guard to `crates/gpui_macos/src/window.rs` so Zed falls back to its built-in `FrameSource::DisplayLink` (`CVDisplayLink` + `DispatchSource`, `DisplayLinkMode::Detached`) when `GPUI_MACOS_DISABLE_METAL_DISPLAY_LINK=1` is set on virtualized macOS CI displays, leaving default physical-Mac behavior unchanged.
2. `platforms/native/bench_view.rs` (retired in clean-break rebrand): Remove the redundant `#[cfg(target_os = "macos")] _window.request_animation_frame();` idle frame spin.

## 5. Before vs After Verification (`Run 46897915416` / `46930957959` vs `Run 46934672089`)

| Run / Config | `arm64` P50 / P99 / Max (ms) | `x86_64` P50 / P99 / Max (ms) | `collapse` (ms) | Outliers >50 ms |
|---|---:|---:|---:|---:|
| Before (`46897915416`, `CAMetalDisplayLink`) | 8.2 / 16.9 / **4,881.7** | 9.7 / 18.6 / **3,691.0** | **52,664.8** | 2 (3.69 s, 4.88 s) |
| Diag (`46930957959`, `CAMetalDisplayLink` + trace) | — / — / **23,634.9** (`theme_light`) | — / — / **41,748.5** | **48,237.7 – 48,551.5** | 4 multi-second stalls |
| After (`46934672089`, `CVDisplayLink` fallback, 5 runs / 600 frames) | 8.0–8.3 / 17.4–21.0 / **29.6** | 7.0–11.4 / 15.4–16.5 / **31.3** | **12.0 – 25.0** | **0 / 600** |
