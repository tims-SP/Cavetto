# GPUI Runtime Lab — R01–R11 Execution & Acceptance Status

Authoritative historical baseline: same-SHA CI run [`46897915416`](https://github.com/tims-SP/gpui-runtime-lab/actions/runs/46897915416) on `main` commit `e4ec59dc242eeb68e01d65c988419dd59b88c94d` via [`.github/workflows/six-platform-matrix.yml`](../.github/workflows/six-platform-matrix.yml) (`10/10` jobs `success`, collected and gated by [`tools/collect_matrix.py`](../tools/collect_matrix.py)). This file records R01–R11 platform/benchmark acceptance only; it does not report completion of the Agent Development Runtime, full Scene Host Renderer, real GPUI input bridge or interactive GPUI E2E.

## 1. Acceptance Gates (G1–G5)

| Gate | Requirement | Verified Result (Run `46897915416`) | Status |
|---|---|---|---|
| **G1 Build** | Cross-platform & cross-arch Release builds (`HEAD` HBC v99 + Rust Lean VM / WASM) | All 11 supported targets built cleanly; `windows-arm64` & `android-armeabi-v7a` explicitly marked `unsupported` in [`tools/matrix_spec.json`](../tools/matrix_spec.json) | PASS |
| **G2 Packages** | Binary/archive inspection (`tools/verify_package.py`) across ELF, PE, Mach-O, APK, AAB, IPA, WASM | `19/19` Release packages verified | PASS |
| **G3 Live Matrix** | Same-SHA Hermes HBC → JSI/bridge → Rust Scene → GPUI benchmark `Render` callback evidence | `18/18` cells (`9` targets × `2` frameworks), `120/120` paired `Render` callbacks + screenshot checks; HBC invokes the framework callback directly, not GPUI host input, and BenchView is not the full Scene Host Renderer | PASS |
| **G4 Measurements** | Layered `T0→T3`, paired equal-volume framework control, zero-delay burst coalescing; `T4` stays `null` | Complete across `18/18` cells; `gpu_present_latency_ms = null`, `end_to_end_latency_ms = null` | PASS |
| **G5 Backend Alignment** | Official Zed `v1.30.2` vs documented Android independent backend | Linux, Windows, macOS, Web, iOS on Zed `v1.30.2`; Android on bounded `gpui-pre 0.3.6` GLES (`docs/ANDROID_GPUI_PORTING.md`) | PASS |

## 2. R01–R11 Resolution Summary

- **R01 — Cross-arch build matrix**: Built and tracked `13` target definitions across Linux (`x86_64`, `aarch64`), Windows (`x86_64`, `unsupported` `arm64`), macOS (`arm64`, `x86_64`, plus Universal Mach-O), iOS (`arm64-sim`, `x86_64-sim`, `arm64-device` `.ipa`), Android (`arm64-v8a`, `x86_64`, `unsupported` `armeabi-v7a`), and Web (`wasm32`).
- **R02 — Independent package verification**: [`tools/verify_package.py`](../tools/verify_package.py) verifies ELF/PE/Mach-O headers, `lipo` slices, non-debuggable signed APKs & multi-ABI AABs (`apksigner` + `aapt2`), iOS Simulator bundles & unsigned `.ipa` payloads, and Web WASM artifacts (`19` packages in Run `46897915416`).
- **R03 — Android GPUI backend boundary**: Documented in [`docs/ANDROID_GPUI_PORTING.md`](ANDROID_GPUI_PORTING.md); Android runs signed `:app:assembleRelease` APKs on `gpui-mobile` (`gpui-pre 0.3.6` GLES) across both `arm64-v8a` (`libndk_translation` bridge) and native `x86_64`, while Zed `v1.30.2` does not ship `gpui_android`.
- **R04 — Equal-volume Svelte vs Solid full-pipeline control**: Added `matched_step.hbc` + `matched_framework_control` (`60 × 3 = 180` identical ops through Svelte/Solid framework callback → Hermes JSI → Rust `Scene` → GPUI benchmark `Render` callback) alongside raw natural workloads (`53,215` vs `47,137` ops) and host-only `matched_mutation_control` (`60 × 4 = 240` ops).
- **R05 — True zero-delay unthrottled stress**: Added `stress_benchmarks.immediate_burst` (120 zero-delay synchronous batches) across all runtimes, observing `max_queue_depth = 120` and `0.9917` (119/120) coalescing rate across all `18` cells.
- **R06 — Explicit `T0→T3` layering**: Recorded `t0_to_t1_scene_apply_us`, `t1_to_t2_queue_to_render_entry_us`, `t0_to_t2_jsi_to_render_entry_us`, `t2_to_t3_render_body_us`, and `t0_to_t3_jsi_to_render_complete_us` per cell, keeping `t4_gpu_present_latency_ms = null`.
- **R07 — macOS P99 outlier fix**: Tightened refresh polling cadence (`tick % 9 == 0`, 18 ms) and display wake handling, lowering macOS P99 from `168–1,181 ms` (`168,040` / `1,181,846 µs`) down to `16.9–18.7 ms` (`arm64`) and `18.6–18.8 ms` (`x86_64` Rosetta 2) while retaining raw `outliers_gt_50ms`.
- **R08 — Unified same-SHA acceptance**: [`.github/workflows/six-platform-matrix.yml`](../.github/workflows/six-platform-matrix.yml) + [`tools/collect_matrix.py`](../tools/collect_matrix.py) enforce matching `GITHUB_SHA` across all artifacts (`e4ec59dc242eeb68e01d65c988419dd59b88c94d`, Run `46897915416`), with legacy per-platform `push:` workflows disabled (`workflow_dispatch:` retained).
- **R09 — Statistical & outlier reporting**: Every cell reports `p50_us`, `p90_us`, `p95_us`, `p99_us`, `max_us`, `mean_us`, `stddev_us`, and unmasked `outliers_gt_50ms`.
- **R10 — Protocol & extraction tests**: Extended `tools/test-protocol.mjs` (`normalizeScene` text-node trim/coalescing + edge cases) and Python unit tests (`37/37` tests covering extraction, logcat wrapping, package binary validation, and same-SHA matrix collection).
- **R11 — Documentation & results parity**: [`benchmarks/results/live-hermes.json`](../benchmarks/results/live-hermes.json), [`benchmarks/results/README.md`](../benchmarks/results/README.md), [`docs/ACCEPTANCE.md`](ACCEPTANCE.md), and this status file are aligned with Run `46897915416`.

## 3. Retained Scope Boundaries

- `gpu_present_latency_ms` (`T4`) and `end_to_end_latency_ms` remain `null` across all cells.
- G3 is live runtime/benchmark integration evidence, not full interactive GPUI E2E. A real GPUI event/hit-test path and complete framework Scene Host Renderer remain pending under P1/P2 in [`AGENT_GUI_RUNTIME_PLAN.md`](AGENT_GUI_RUNTIME_PLAN.md).
- Physical mobile devices (`arm64` Android hardware / iPhone hardware) are excluded from the CI acceptance scope; iOS live runs target Simulator and Android live runs target KVM Android 35 AVD (`libndk_translation` + native `x86_64`).
