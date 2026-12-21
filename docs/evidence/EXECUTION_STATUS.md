# Cavetto — R01–R11 Execution & Acceptance Status

> Historical benchmark and package acceptance evidence. Current feature status belongs to the catalog; the listed workloads reflect their recorded revisions.

Authoritative historical R01–R11 baseline: same-SHA CI run [`46936065076`](https://github.com/tims-SP/Cavetto/actions/runs/46936065076) on `main` commit `1b13e98988cbc82d3a6d31fa3131758e2b5a9b09` via retired `.github/workflows/six-platform-matrix.yml` (`10/10` jobs `success`, collected by retired `tools/collect_matrix.py`; superseded by [`.github/workflows/cavetto-cross-platform-runtime.yml`](../../.github/workflows/cavetto-cross-platform-runtime.yml)). This file records R01–R11 benchmark history in Sections 1–3 and the active P9+ Standard 6-Platform Runtime Acceptance below.

## 1. Acceptance Gates (G1–G5)

| Gate | Requirement | Verified Result (Run `46936065076`) | Status |
|---|---|---|---|
| **G1 Build** | Cross-platform & cross-arch Release builds (`HEAD` HBC v99 + Rust Lean VM / WASM) | All 11 supported targets built cleanly; `windows-arm64` & `android-armeabi-v7a` explicitly marked `unsupported` in [`tools/matrix_spec.json`](../../tools/matrix_spec.json) | PASS |
| **G2 Packages** | Binary/archive inspection (`tools/verify_package.py`) across ELF, PE, Mach-O, APK, AAB, IPA, WASM | `19/19` Release packages verified | PASS |
| **G3 Live Matrix** | Same-SHA Hermes HBC → JSI/bridge → Rust Scene → GPUI benchmark `Render` callback evidence | `18/18` cells (`9` targets × `2` frameworks), `120/120` paired `Render` callbacks + screenshot checks; HBC invokes the framework callback directly, not GPUI host input, and BenchView is not the full Scene Host Renderer | PASS |
| **G4 Measurements** | Layered `T0→T3`, paired equal-volume framework control, zero-delay burst coalescing; `T4` stays `null` | Complete across `18/18` cells; `gpu_present_latency_ms = null`, `end_to_end_latency_ms = null` | PASS |
| **G5 Backend Alignment** | Official Zed `v1.30.2` vs documented Android independent backend | Linux, Windows, macOS, Web, iOS on Zed `v1.30.2`; Android on bounded `gpui-pre 0.3.6` GLES (`docs/ANDROID_GPUI_PORTING.md`) | PASS |

## 2. R01–R11 Resolution Summary

- **R01 — Cross-arch build matrix**: Built and tracked `13` target definitions across Linux (`x86_64`, `aarch64`), Windows (`x86_64`, `unsupported` `arm64`), macOS (`arm64`, `x86_64`, plus Universal Mach-O), iOS (`arm64-sim`, `x86_64-sim`, `arm64-device` `.ipa`), Android (`arm64-v8a`, `x86_64`, `unsupported` `armeabi-v7a`), and Web (`wasm32`).
- **R02 — Independent package verification**: [`tools/verify_package.py`](../../tools/verify_package.py) verifies ELF/PE/Mach-O headers, `lipo` slices, non-debuggable signed APKs & multi-ABI AABs (`apksigner` + `aapt2`), iOS Simulator bundles & unsigned `.ipa` payloads, and Web WASM artifacts (`19` packages in Run `46936065076`).
- **R03 — Android GPUI backend boundary**: Evaluated in [`docs/ANDROID_GPUI_PORTING.md`](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/docs/specs/gpui-backend.md); Android runs signed `:app:assembleRelease` APKs on `gpui-mobile` (`gpui-pre 0.3.6` GLES) across both `arm64-v8a` (`libndk_translation` bridge) and native `x86_64`, while Zed `v1.30.2` does not ship `gpui_android`.
- **R04 — Equal-volume Svelte vs Solid full-pipeline control**: `matched_step.hbc` + `matched_framework_control` (`60 × 3 = 180` identical ops through Svelte/Solid framework callback → Hermes JSI → Rust `Scene` → GPUI benchmark `Render` callback) alongside raw natural workloads (`53,215` vs `47,137` ops) and host-only `matched_mutation_control` (`60 × 4 = 240` ops), analyzed in [`docs/FRAMEWORK_COMPARISON_ANALYSIS.md`](../archive/FRAMEWORK_COMPARISON_ANALYSIS.md).
- **R05 — True zero-delay unthrottled stress**: `stress_benchmarks.immediate_burst` (120 zero-delay synchronous batches) across all runtimes achieves `max_queue_depth = 120` and `0.9917` (119/120) coalescing rate with `0` dropped frames across all `18` cells.
- **R06 — Explicit `T0→T3` layering**: Records `t0_to_t1_scene_apply_us`, `t1_to_t2_queue_to_render_entry_us`, `t0_to_t2_jsi_to_render_entry_us`, `t2_to_t3_render_body_us`, and `t0_to_t3_jsi_to_render_complete_us` per cell, keeping `t4_gpu_present_latency_ms = null`.
- **R07 — macOS multi-second stall root cause & fix**: Diagnosed `CAMetalDisplayLink` stalls (`17.4–48.55 s`) on headless macOS 15 virtual displays (`AppleParavirtualizedGraphics`) while `NSRunLoop`/timers remained unblocked ([`docs/R07_MACOS_LATENCY_ROOT_CAUSE.md`](R07_MACOS_LATENCY_ROOT_CAUSE.md)); added opt-in `GPUI_MACOS_DISABLE_METAL_DISPLAY_LINK` (`CVDisplayLink` fallback in [`tools/patch_zed_macos.py`](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/tools/patch_zed_macos.py)) and removed redundant idle `request_animation_frame()` churn in `bench_view.rs`. Verified `0/120` >50ms outliers on both `arm64` (`max = 18.90 ms`) and `x86_64` Rosetta 2 (`max = 17.19 ms`) in Run `46936065076`.
- **R08 — Unified same-SHA acceptance**: retired `.github/workflows/six-platform-matrix.yml` + retired `tools/collect_matrix.py` enforced matching `GITHUB_SHA`, Svelte/Solid pairing, Live Hermes+JSI proof, `>= 120` mutations & Render callbacks, Release profile/variant checks, duplicate/missing rejection, and strict `null` `T4` in the matrix report (`46936065076`).
- **R09 — Statistical & outlier reporting**: Every cell reports `p50_us`, `p90_us`, `p95_us`, `p99_us`, `max_us`, `mean_us`, `stddev_us`, and unmasked `outliers_gt_50ms`.
- **R10 — Protocol & collector tests**: Verified `tools/test-protocol.mjs` and `41` Python unit tests in `tools/tests/` (adversarial invalid-JSON rejection in `tools/collect_matrix.py` plus Metal/Simulator present probe patching & extraction).
- **R11 — Documentation, ADR & debug parity**: [`benchmarks/results/live-hermes.json`](../../benchmarks/results/live-hermes.json), [`benchmarks/results/README.md`](../../benchmarks/results/README.md), [`docs/FRAMEWORK_COMPARISON_ANALYSIS.md`](../archive/FRAMEWORK_COMPARISON_ANALYSIS.md), [`docs/T4_GPU_PRESENT_VALIDATION.md`](T4_GPU_PRESENT_VALIDATION.md), [`docs/ARCHITECTURE_DECISION.md`](../archive/ARCHITECTURE_DECISION.md), and this status file reflect verified runs (`46936065076`, `46970934870`, and `46992482234`). Interactive Tailscale + OpenSSH runner debugging via [`.github/workflows/ssh-debug.yml`](../../.github/workflows/ssh-debug.yml) is verified across all 4 runner options: `macos-15` (`46987028728`, live SSH session), `ubuntu-24.04` (`46992486979`), `ubuntu-24.04-arm` (`46992491684`), and `windows-latest` (`46992495463`).

## 3. Retained Scope Boundaries

- `gpu_present_latency_ms` (`T4`) and `end_to_end_latency_ms` remain `null` across the 18-cell CI matrix (`tools/collect_matrix.py`). Targeted Metal `T4` validation ([`docs/T4_GPU_PRESENT_VALIDATION.md`](T4_GPU_PRESENT_VALIDATION.md), Runs `46970934870` & `46992482234` + live SSH Run `46987028728` on `iPhone 16 Pro` Simulator) proved why: macOS VMs execute `MTLDrawable::addPresentedHandler` with `presentedTime() == 0.0` (while revealing `402–1,655 ms` P99 compositor handoff stalls), and `iOS Simulator` strips `addPresentedHandler:` / `presentedTime` (exposing `MTLCommandBuffer` `GPUStartTime`/`GPUEndTime`, cold-launch frames `1..10` attribution, `addPresentScheduledHandler:`, and scheduled `targetPresentationTimestamp`).
- G3 is live runtime/benchmark integration evidence, not full interactive GPUI E2E. A real GPUI event/hit-test path and complete framework Scene Host Renderer remain pending under P1/P2 in [`DEVTOOLS_IMPLEMENTATION_PLAN.md`](../specs/dev-runtime-control-plane.md).
- Physical mobile devices (`arm64` Android hardware / iPhone hardware) are excluded from CI acceptance scope; iOS live runs target Simulator and Android live runs target KVM Android 35 AVD (`libndk_translation` + native `x86_64`).

## P9 Six-Platform Runtime Alignment Acceptance (CI Run `47558965029`)

Full six-platform Agent GUI Runtime E2E acceptance on `.github/workflows/cavetto-cross-platform-runtime.yml` (CI Run `47558965029`, commit `fbd19b7`) passed `4/4` jobs across all 6 live Zed `v1.30.2` targets:

| Job | Target & Backend | Frameworks & UIKit | Key Runtime / Persistence / Input Evidence |
| --- | --- | --- | --- |
| `linux-xvfb-and-web-chrome` | Linux Xvfb/Lavapipe & Chrome WASM WebGL2 (`gpui_web`) | `solid`, `svelte`, `vue`, `react`, `uikit` | `XVFB_E2E_PASS` (`1280x800`, `tls: true`, `gen-2`); `WEB_CHROME_E2E_PASS` (`6/6`: 5 on `web_opfs_worker` + `solid` `coop_coep: false` on `web_volatile_memory`, `fetch_gateway_verified: true`, `db5_reload_persisted: true`) |
| `macos-15-cocoa-metal-and-ios-sim` | macOS Cocoa/Metal (`darwin/arm64`) & iOS Simulator Metal (`gpui_ios` `aarch64-apple-ios-sim`) | `solid`, `svelte`, `vue`, `react`, `uikit` (66 components) | `XPLAT_E2E_PASS` (`uikit_66_verified: true`, `frame_capture_ok: true`) + `XPLAT_REPLAY_20X_PASS` (`replays: 20, eventsRecorded: 41`); `IOS_E2E_PASS` (`5/5`, `official-zed-gpui_ios-v1.30.2`, `mobile_sandbox_sqlite`, `1206x2622`, `max_stddev` `52.15..74.54`) |
| `windows-latest-win32-dx11` | Windows Win32/DX11 (`windows/AMD64`) | `solid`, `svelte`, `vue`, `react`, `uikit` (66 components) | `XPLAT_E2E_PASS` (`uikit_66_verified: true`, `frame_capture_ok: true`) + `XPLAT_REPLAY_20X_PASS` (`replays: 20, eventsRecorded: 41`) |
| `android-kvm-avd-gpui-android` | Android KVM AVD `x86_64` + `arm64-v8a` NDK (`official-zed-v1.30.2-gpui_android`) | `solid`, `svelte`, `vue`, `react`, `uikit` | `ANDROID_E2E_PASS` (`5/5`, `mobile_sandbox_sqlite`, `real_input_tap`, `1920x1200`, `max_stddev` `34.83..48.61`) |

- **Benchmark & Exclusion Boundaries**: The historical six-platform Hermes benchmark matrix (retired `six-platform-matrix.yml`, `Run 46936065076`, G1–G5 / R01–R11, strict `T4 = null` in `collect_matrix.py`) was superseded by the unified 6-platform × 4-framework + UIKit standard runtime & baseline suite on real `cavetto-gpui-host-renderer`. `windows-arm64`, `android-armeabi-v7a`, physical mobile devices, and post-P9 TV (`Android TV`/`tvOS`) remain unsupported/out of CI scope.

## P10 Unified 6-Platform × 4-Framework + UIKit Standard Baseline (CI Run `47639392930`)

Full two-tier `.github/workflows/cavetto-cross-platform-runtime.yml` acceptance on CI Run [`47639392930`](https://github.com/tims-SP/Cavetto/actions/runs/47639392930) (`main` commit `aff8dcbbbc4df4537ce43e6797a5e14376af5962`) passed `5/5` jobs (`0` warnings, `0` violations across `43` standard cells collected into [`benchmarks/results/standard-baseline.json`](../../benchmarks/results/standard-baseline.json) and [`benchmarks/results/README.md`](../../benchmarks/results/README.md), with `t4_gpu_present_latency_ms = null`):

| Job | Platform Targets | Suite & Baseline Scope | Result |
|---|---|---|---|
| `gate1-linux-xvfb-and-web-chrome` | Linux Xvfb/Lavapipe (`x86_64`) & Chrome WebGL2 (`wasm32`) | L1–L3 contracts (`npm run test:ts`, `cargo test --workspace`, `verify-hermes.py`, `hermes-gpui-spike` 4-fw) + L4–L6 Linux 9 cells + Chrome 6 cells | PASS (`10m56s`) |
| `gate2-macos-15-cocoa-metal-and-ios-sim` | macOS Cocoa/Metal (`arm64`) & iOS Simulator (`arm64-sim`) | macOS 9 cells (`4-fw` full/bench + `uikit` + 20× replay) + live iOS Simulator 5 cells (`4-fw` + `uikit` + `mobile_sandbox_sqlite`) | PASS (`9m22s`) |
| `gate2-windows-latest-win32-dx11` | Windows Win32/DX11 (`amd64`) | Windows 9 cells (`4-fw` full/bench + `uikit` + 20× replay) | PASS (`4m12s`) |
| `gate2-android-kvm-avd-gpui-android` | Android KVM AVD `x86_64` + `arm64-v8a` NDK (`gpui_android`) | Android 5 cells (`4-fw` + `uikit` + real `adb input tap` smoke + `mobile_sandbox_sqlite`) | PASS (`6m53s`) |
| `gate2-collect-standard-baseline-and-gate` | All 6 Platforms aggregated (`43` cells) | [`tools/collect_standard_baseline.py`](../../tools/collect_standard_baseline.py) schema, 6-platform coverage, `T4 = null`, and tiered regression gate | PASS (`10s`) |

- Note: Following the 4-framework UIKit & renderer alignment (`360/360/360/360` settings theme toggle op parity across `solid`, `svelte`, `vue`, and `react`), all 43 standardized functional cells were updated in [`benchmarks/results/standard-baseline.json`](../../benchmarks/results/standard-baseline.json) and [`benchmarks/results/README.md`](../../benchmarks/results/README.md) from CI Run [`47661156251`](https://github.com/tims-SP/Cavetto/actions/runs/47661156251) (with all 4 live platform jobs passing again in Run [`47664606664`](https://github.com/tims-SP/Cavetto/actions/runs/47664606664)).

## P11 Dedicated 24-Package Standalone Release Performance Suite (CI Run `47664606635`)

Full `.github/workflows/cavetto-performance-suite.yml` acceptance on CI Run [`47664606635`](https://github.com/tims-SP/Cavetto/actions/runs/47664606635) (`main` commit `0d9415251b36f32e76f6593e45e344d35a515277`) passed `5/5` jobs (`0` hard violations, `0` soft warnings across `24/24` completely independent Release packages — stripped of dev RPC/Inspector/debugger and bundling 1 production-minified framework HBC/WASM per artifact — recorded in [`benchmarks/results/perf-baseline.json`](../../benchmarks/results/perf-baseline.json) and [`benchmarks/results/PERFORMANCE_REPORT.md`](../../benchmarks/results/PERFORMANCE_REPORT.md), with `t4_gpu_present_latency_ms = null`):

| Job | Standalone Packages (`4` fw/platform) | Benchmark Scope | Result |
|---|---|---|---|
| `perf-linux-xvfb-and-web-chrome` | `gpui-bench-{solid,svelte,vue,react}` (`x86_64`, `bench-release`) + 4 `gpui_web` WASM/JS bundles (`wasm32`) | Package/HBC sizes, cold start, native/WASM RSS, 2-round warmup, 7 list ops + `uikit_theme_toggle` + `immediate_burst_120`, separated `T0→T1`/`T1→T2`/`T2→T3`/`T0→T3`, non-blank screenshots | PASS (`6m33s`) |
| `perf-macos-15-and-ios-sim` | 4 `macos/aarch64` binaries (`bench-release`) + 4 iOS Simulator `.app` bundles (`gpui_ios` `aarch64-apple-ios-sim`) | All 8 Apple Release packages measured with `CVDisplayLink` / Metal simulator render loop & Mach `task_info` RSS | PASS (`26m13s`) |
| `perf-windows-dx11` | 4 `windows/x86_64` DX11 `.exe` binaries (`bench-release`) | Package/HBC sizes, cold start, `K32GetProcessMemoryInfo` RSS, 7 list ops + UIKit + burst | PASS (`5m10s`) |
| `perf-android-kvm-avd-apks` | 4 flavor Release APKs (`solidRelease`, `svelteRelease`, `vueRelease`, `reactRelease` on `gpui_android` `x86_64` KVM AVD) | APK sizes, cold start, `/proc/self/statm` RSS, logcat chunked JSON extraction & screenshot check | PASS (`9m44s`) |
| `collect-24pkg-perf-baseline-and-gate` | All 6 Platforms × 4 Frameworks (`24` cells) | [`tools/collect_perf_baseline.py`](../../tools/collect_perf_baseline.py) silent-drop guard (`update_10th == 100`, `uikit >= 9`), `dropped_or_overwritten == 0`, strict `T4 = null`, and gate verification | PASS (`11s`) |

