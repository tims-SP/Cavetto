# P1 Validation Report: GPU Present (`T4`) Separation on Desktop (`macOS`) & Mobile (`iOS Simulator`)

Verified CI Runs:
- Desktop (`macos-arm64`): Run [`46964392186`](https://github.com/tims-SP/Cavetto/actions/runs/46964392186) (`55ebc5d`), Run [`46970934870`](https://github.com/tims-SP/Cavetto/actions/runs/46970934870) (`e025d90`), & Run [`46992482234`](https://github.com/tims-SP/Cavetto/actions/runs/46992482234) (`bdd7826`)
- Mobile (`ios-arm64-sim`): Run [`46970934870`](https://github.com/tims-SP/Cavetto/actions/runs/46970934870) (`e025d90`) & Run [`46992482234`](https://github.com/tims-SP/Cavetto/actions/runs/46992482234) (`bdd7826`)
- Live SSH Session (`iPhone 16 Pro` / iOS 18.5 Simulator): Run [`46987028728`](https://github.com/tims-SP/Cavetto/actions/runs/46987028728)
- Instrumentation & Extractor: [`tools/patch_zed_apple_present.py`](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/tools/patch_zed_apple_present.py), [`tools/extract_apple_present.py`](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/tools/extract_apple_present.py), retired `.github/workflows/t4-gpu-present-probe.yml`

---

## 1. Purpose & Non-Spoofing Rule

In the 18-cell matrix ([`benchmarks/results/live-hermes.json`](../../benchmarks/results/live-hermes.json)), timing stops at `T3` (`Render` element construction complete), keeping `t4_gpu_present_latency_ms = null`. This validation isolates three genuinely distinct GPU/compositor stages inside Zed `v1.30.2`'s shared `gpui_apple::MetalRenderer::draw` path without ever substituting `T3` for `T4`:

1. **`T2 → T3` (`BenchView::render` / `LiveView::render` body)**: CPU Rust element-tree construction.
2. **`draw_to_encode_us` (`draw()` entry → commit)**: CPU Metal command-buffer encoding.
3. **`draw_to_gpu_complete_us` (`MTLCommandBuffer::addCompletedHandler`)**: GPU command execution completion.
4. **`draw_to_present_handler_us` (`MTLDrawable::addPresentedHandler`) & `gpu_complete_to_present_handler_us`**: Compositor/driver presentation completion and `MTLDrawable::presentedTime()` hardware scanout availability (guarded safely via Objective-C `respondsToSelector:`).

---

## 2. Empirical Results (Run `46970934870`, Commit `e025d90`)

### 2.1 Desktop Representative: `macos :: aarch64-apple-darwin` (`AppleParavirtualizedGraphics` VM)

| Framework | Pairs (`gpu` + `present`) | `T2→T3` Render P50 / P95 (µs) | `draw → encode` P50 (µs) | `draw → GPU complete` P50 / P95 / P99 (µs) | `draw → Present handler` P50 / P95 / P99 (µs) | `GPU complete → Present` P50 / P99 (µs) | `presentedTime() > 0` |
|---|---:|---:|---:|---:|---:|---:|---:|
| **Svelte** | `300 / 300` | `249 / 477` | `210` | `1,774 / 2,767 / 7,136` | **`7,057 / 25,821 / 484,632`** | `5,408 / 482,936` | **`0 / 300`** (`0.0`) |
| **Solid** | `310 / 310` | `84 / 232` | `130` | `1,555 / 2,685 / 6,349` | **`7,156 / 868,652 / 1,384,621`** | `5,702 / 1,383,241` | **`0 / 310`** (`0.0`) |

*(Confirmed repeatable across Run `46964392186`: Svelte `300/300` `gpu_complete` P50 `1,534 µs` vs `present` P50 `6,902 µs` / P99 `185,617 µs`; Solid `310/310` `gpu_complete` P50 `1,837 µs` vs `present` P50 `8,094 µs` / P99 `1,571,891 µs`.)*

### 2.2 Mobile Representative: `ios :: aarch64-apple-ios-sim` (`iOS Simulator` Metal)

| Framework | `gpu_completed_callbacks` | Selector Support (`addPresentedHandler:` / `presentedTime` / `drawableID`) | `T2→T3` Render P50 / P95 (µs) | `draw → encode` P50 (µs) | `draw → GPU complete` P50 / P95 / P99 (µs) | `draw → Present handler` |
|---|---:|---|---:|---:|---:|---|
| **Svelte** | `520` | `false / false / true` | `216 / 363` | `161` | `2,518 / 37,707 / 137,871` | `null` (`unsupported_missing_MTLDrawable_addPresentedHandler_selector`) |
| **Solid** | `530` | `false / false / true` | `166 / 344` | `143` | `2,463 / 20,031 / 164,723` | `null` (`unsupported_missing_MTLDrawable_addPresentedHandler_selector`) |

### 2.3 Extended Automated Probe Verification (Run `46992482234`, Commit `bdd7826`)

After folding the live SSH findings into [`tools/patch_zed_apple_present.py`](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/tools/patch_zed_apple_present.py) and [`tools/extract_apple_present.py`](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/tools/extract_apple_present.py), Run `46992482234` verified all extended probe metrics cleanly across both targets (`3/3` jobs `success`):

| Target (`platform :: triple`) | Framework | Frames (`submitted / gpu / sched / pres`) | `gpu_exec_us` P50 / P95 / P99 (µs) | `draw → sched` P50 / P95 (µs) | `acquired → targetPres` P50 / P95 (µs) | `target_nz` | `hardware_presented_time_status` |
|---|---|---:|---:|---:|---:|---:|---|
| `macos :: aarch64-apple-darwin` | **Svelte** | `281 / 281 / 280 / 280` | `1,197 / 1,655 / 7,495` | `8,260 / 24,901` | `22,866 / 24,348` | `279` | `present_handler_fired_with_zero_presentedTime_count_280` |
| `macos :: aarch64-apple-darwin` | **Solid** | `281 / 281 / 280 / 280` | `1,259 / 3,121 / 7,142` | `8,089 / 18,898` | `22,996 / 24,385` | `279` | `present_handler_fired_with_zero_presentedTime_count_280` |
| `ios :: aarch64-apple-ios-sim` | **Svelte** | `490 / 490 / 490 / 0` | `63 / 162 / 1,309` | `128 / 573` | `30,712 / 32,216` | `486` | `simulator_scheduled_target_presentation_only_count_486` |
| `ios :: aarch64-apple-ios-sim` | **Solid** | `570 / 570 / 570 / 0` | `57 / 220 / 3,563` | `128 / 3,022` | `30,710 / 32,246` | `566` | `simulator_scheduled_target_presentation_only_count_566` |

*(On `macos`, `draw → Present handler` P50/P99 in Run `46992482234` remained `8,359 / 402,747 µs` for Svelte and `8,397 / 1,654,809 µs` for Solid.)*

---

## 3. Critical Conclusions & Rollout Decision

1. **`Render` Complete (`T3`) ≠ GPU Complete ≠ Screen Presentation (`T4`)**:
   - On `macos-arm64`, `T2→T3` takes **`0.08–0.25 ms`**, GPU command execution takes **`1.56–1.77 ms` P50 (`6.35–7.14 ms` P99)**, and `MTLDrawable::addPresentedHandler` fires at **`7.06–7.16 ms` P50** — **but exhibits `485–1,385 ms` P99 virtual-display compositor queueing stalls (`gpu_complete_to_present_handler_us`)** even when `T0→T3` `Render` looks bounded (`18.8–21.5 ms` P99)!
   - Even on `ios-arm64-sim`, GPU execution (`addCompletedHandler`) separates cleanly from `Render` (`137.9–164.7 ms` P99 during burst/transition steps vs `16.3–19.3 ms` `T0→T3` P99).
2. **Exact CI Hardware Limits Observed (Why `T4` Cannot Be Spoofed in Virtualized CI)**:
   - On headless macOS 15 VMs (`AppleParavirtualizedGraphics`), `MTLDrawable::addPresentedHandler` fires reliably (`610/610` frames) and exposes CoreAnimation compositor handoff latency, **but `MTLDrawable.presentedTime()` returns `0.0` on `610/610` frames** (virtual display lacks physical scanout clock).
   - On `iOS Simulator`, CoreSimulator's `CAMetalDrawable` proxy **does not implement `MTLDrawable::addPresentedHandler:` or `presentedTime`** (`respondsToSelector: == false`; calling it unguarded raises an uncaught Objective-C `NSInvalidArgumentException`, observed directly in Run `46964392186`).
3. **Live SSH Debugging Resolution on `iPhone 16 Pro` (iOS 18.5 Simulator, Run `46987028728`)**:
   - Introspecting CoreSimulator `CAMetalDrawable` (`59` Objective-C methods via `class_copyMethodList`) proved Apple strips `addPresentedHandler:` and `presentedTime` from Simulator builds (`#if !TARGET_OS_SIMULATOR`), while leaving:
     - **`MTLCommandBuffer::GPUStartTime` & `GPUEndTime`**: `500/500` frames; actual GPU execution **`exec_p50 = 49–52 µs`** (`P99 = 624 µs`).
     - **Cold-start frame-outlier attribution**: Every >25 ms `draw_to_gpu_complete_us` sample (`83–165 ms` P99) occurred exclusively during **cold-launch frames `1..10`** (`132.1 ms → 38.4 ms`), after which host GPU completion stabilized at **`2.00–2.12 ms` P50**.
     - **`CAMetalDrawable::addPresentScheduledHandler:`**: Fires on `500/500` frames (`86–108 µs` P50).
     - **`CAMetalDrawable::targetPresentationTimestamp` & `timeAcquired`**: Populated inside an active `UIWindow` on `449/449` frames after frame 0 (`targetTimestamp` on exact `16.67 ms` VSync ticks, `targetPresentationTimestamp = targetTimestamp + 16.67 ms`, giving **`~29.7–30.9 ms` scheduled compositor lead over `timeAcquired`** — cleanly distinguished from hardware post-scanout `presentedTime()`).
4. **Decision on Extending to All 6 Platforms**:
   - **Keep `t4_gpu_present_latency_ms = null`** in the CI acceptance matrix (historically `tools/collect_matrix.py`; active [`tools/collect_perf_baseline.py`](../../tools/collect_perf_baseline.py)) because virtualized CI runners (macOS headless VM `presentedTime=0.0`, iOS Simulator lacking `addPresentedHandler:` / only exposing scheduled `targetPresentationTimestamp`, Linux Xvfb+SwiftShader, Android KVM SwiftShader GLES) cannot supply true physical display scanout timestamps.
   - **Next Step When Validating Real Devices**: Use [`tools/patch_zed_apple_present.py`](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/tools/patch_zed_apple_present.py) on physical macOS + physical iOS hardware (where `presentedTime() > 0.0`), and pair with `EGL_ANDROID_get_frame_timestamps` on physical Android hardware + DXGI `IDXGISwapChain::GetFrameStatistics` on Windows + Vulkan `VK_GOOGLE_display_timing` / Wayland presentation feedback on physical Linux.
