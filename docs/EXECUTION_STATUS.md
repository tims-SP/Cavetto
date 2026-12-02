# GPUI Runtime Lab — R01–R11 Execution & Acceptance Status

Authoritative baseline: same-SHA CI run [`46936065076`](https://github.com/tims-SP/gpui-runtime-lab/actions/runs/46936065076) on `main` commit `1b13e98988cbc82d3a6d31fa3131758e2b5a9b09` via [`.github/workflows/six-platform-matrix.yml`](../.github/workflows/six-platform-matrix.yml) (`10/10` jobs `success`, collected and strictly gated by [`tools/collect_matrix.py`](../tools/collect_matrix.py)).

## 1. Acceptance Gates (G1–G5)

| Gate | Requirement | Verified Result (Run `46936065076`) | Status |
|---|---|---|---|
| **G1 Build** | Cross-platform & cross-arch Release builds (`HEAD` HBC v99 + Rust Lean VM / WASM) | All 11 supported targets built cleanly; `windows-arm64` & `android-armeabi-v7a` explicitly marked `unsupported` in [`tools/matrix_spec.json`](../tools/matrix_spec.json) | PASS |
| **G2 Packages** | Binary/archive inspection (`tools/verify_package.py`) across ELF, PE, Mach-O, APK, AAB, IPA, WASM | `19/19` Release packages verified | PASS |
| **G3 Live Matrix** | Same-SHA `live-Hermes-HBC-in-process` → JSI/bridge → GPUI `Render` across runnable targets | `18/18` cells (`9` targets × `2` frameworks), `120/120` paired `Render` callbacks + screenshot checks | PASS |
| **G4 Measurements** | Layered `T0→T3`, paired equal-volume framework control, zero-delay burst coalescing; `T4` stays `null` | Complete across `18/18` cells; `gpu_present_latency_ms = null`, `end_to_end_latency_ms = null` | PASS |
| **G5 Backend Alignment** | Official Zed `v1.30.2` vs documented Android independent backend | Linux, Windows, macOS, Web, iOS on Zed `v1.30.2`; Android on bounded `gpui-pre 0.3.6` GLES (`docs/ANDROID_GPUI_PORTING.md`) | PASS |

## 2. R01–R11 Resolution Summary

- **R01 — Cross-arch build matrix**: Built and tracked `13` target definitions across Linux (`x86_64`, `aarch64`), Windows (`x86_64`, `unsupported` `arm64`), macOS (`arm64`, `x86_64`, plus Universal Mach-O), iOS (`arm64-sim`, `x86_64-sim`, `arm64-device` `.ipa`), Android (`arm64-v8a`, `x86_64`, `unsupported` `armeabi-v7a`), and Web (`wasm32`).
- **R02 — Independent package verification**: [`tools/verify_package.py`](../tools/verify_package.py) verifies ELF/PE/Mach-O headers, `lipo` slices, non-debuggable signed APKs & multi-ABI AABs (`apksigner` + `aapt2`), iOS Simulator bundles & unsigned `.ipa` payloads, and Web WASM artifacts (`19` packages in Run `46936065076`).
- **R03 — Android GPUI backend boundary**: Evaluated in [`docs/ANDROID_GPUI_PORTING.md`](ANDROID_GPUI_PORTING.md); Android runs signed `:app:assembleRelease` APKs on `gpui-mobile` (`gpui-pre 0.3.6` GLES) across both `arm64-v8a` (`libndk_translation` bridge) and native `x86_64`, while Zed `v1.30.2` does not ship `gpui_android`.
- **R04 — Equal-volume Svelte vs Solid full-pipeline control**: `matched_step.hbc` + `matched_framework_control` (`60 × 3 = 180` identical ops through Svelte/Solid → Hermes JSI → `Scene` → GPUI `Render`) alongside raw natural workloads (`53,215` vs `47,137` ops) and host-only `matched_mutation_control` (`60 × 4 = 240` ops), analyzed in [`docs/FRAMEWORK_COMPARISON_ANALYSIS.md`](FRAMEWORK_COMPARISON_ANALYSIS.md).
- **R05 — True zero-delay unthrottled stress**: `stress_benchmarks.immediate_burst` (120 zero-delay synchronous batches) across all runtimes achieves `max_queue_depth = 120` and `0.9917` (119/120) coalescing rate with `0` dropped frames across all `18` cells.
- **R06 — Explicit `T0→T3` layering**: Records `t0_to_t1_scene_apply_us`, `t1_to_t2_queue_to_render_entry_us`, `t0_to_t2_jsi_to_render_entry_us`, `t2_to_t3_render_body_us`, and `t0_to_t3_jsi_to_render_complete_us` per cell, keeping `t4_gpu_present_latency_ms = null`.
- **R07 — macOS multi-second stall root cause & fix**: Diagnosed `CAMetalDisplayLink` stalls (`17.4–48.55 s`) on headless macOS 15 virtual displays (`AppleParavirtualizedGraphics`) while `NSRunLoop`/timers remained unblocked ([`docs/R07_MACOS_LATENCY_ROOT_CAUSE.md`](R07_MACOS_LATENCY_ROOT_CAUSE.md)); added opt-in `GPUI_MACOS_DISABLE_METAL_DISPLAY_LINK` (`CVDisplayLink` fallback in [`tools/patch_zed_macos.py`](../tools/patch_zed_macos.py)) and removed redundant idle `request_animation_frame()` churn in `bench_view.rs`. Verified `0/120` >50ms outliers on both `arm64` (`max = 18.90 ms`) and `x86_64` Rosetta 2 (`max = 17.19 ms`) in Run `46936065076`.
- **R08 — Unified same-SHA acceptance**: [`.github/workflows/six-platform-matrix.yml`](../.github/workflows/six-platform-matrix.yml) + [`tools/collect_matrix.py`](../tools/collect_matrix.py) enforce matching `GITHUB_SHA`, Svelte/Solid pairing, Live Hermes+JSI proof, `>= 120` mutations & Render callbacks, Release profile/variant checks, duplicate/missing rejection, and strict `null` `T4` in the matrix report (`46936065076`).
- **R09 — Statistical & outlier reporting**: Every cell reports `p50_us`, `p90_us`, `p95_us`, `p99_us`, `max_us`, `mean_us`, `stddev_us`, and unmasked `outliers_gt_50ms`.
- **R10 — Protocol & collector tests**: Verified `tools/test-protocol.mjs` and `39` Python unit tests in `tools/tests/` (including adversarial invalid-JSON rejection in `tools/collect_matrix.py`).
- **R11 — Documentation & results parity**: [`benchmarks/results/live-hermes.json`](../benchmarks/results/live-hermes.json), [`benchmarks/results/README.md`](../benchmarks/results/README.md), [`docs/FRAMEWORK_COMPARISON_ANALYSIS.md`](FRAMEWORK_COMPARISON_ANALYSIS.md), and this status file match Run `46936065076`.

## 3. Retained Scope Boundaries

- `gpu_present_latency_ms` (`T4`) and `end_to_end_latency_ms` remain `null` across the 18-cell CI matrix (`tools/collect_matrix.py`). Targeted Metal `T4` validation ([`docs/T4_GPU_PRESENT_VALIDATION.md`](T4_GPU_PRESENT_VALIDATION.md), Run `46970934870`) confirmed why: macOS VMs execute `MTLDrawable::addPresentedHandler` with `presentedTime() == 0.0` (while revealing `485–1,385 ms` P99 compositor handoff stalls), and `iOS Simulator` omits the `addPresentedHandler:` selector entirely.
- Physical mobile devices (`arm64` Android hardware / iPhone hardware) are excluded from CI acceptance scope; iOS live runs target Simulator and Android live runs target KVM Android 35 AVD (`libndk_translation` + native `x86_64`).
