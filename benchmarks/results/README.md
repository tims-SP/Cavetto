# Six-Platform Cross-Architecture Hermes + Svelte/Solid Acceptance Matrix

**Authoritative same-SHA CI run**: [`46897915416`](https://github.com/tims-SP/gpui-runtime-lab/actions/runs/46897915416) at commit `e4ec59dc242eeb68e01d65c988419dd59b88c94d` (`.github/workflows/six-platform-matrix.yml`, 10/10 jobs `success`, `tools/collect_matrix.py --require-complete`).

- **G1 Build & Host Protocol**: 11 supported target architectures built in Release (`HEAD`-compiled HBC v99 + Rust Lean VM / WASM); 2 targets explicitly documented `unsupported` in `tools/matrix_spec.json` (`windows-arm64`, `android-armeabi-v7a`).
- **G2 Verified Release Packages**: `19` packages verified by `tools/verify_package.py` across ELF/PE/Mach-O headers, `.app`/Universal lipo, `.apk` + multi-ABI `.aab` (non-debuggable), iOS Simulator `.app.zip`, unsigned `arm64` Device `.ipa`, and Web WASM bundle.
- **G3 Live Hermes → GPUI Benchmark-Render Cells**: `18/18` cells passed across all `9` runnable OS/architecture targets × 2 frameworks (Svelte & Solid), each executing `120/120` HBC-triggered framework callback updates through Hermes/JSI/Scene and `120/120` update-paired GPUI benchmark `Render` callbacks with screenshot checks. The HBC helper invokes the framework callback directly; it does not exercise a GPUI host input event or hit testing, and the native BenchView is not the complete framework Scene Host Renderer.
- **G4 GPU Present / Physical-Hardware Display Evidence**: `0/18` (`gpu_present_latency_ms = null`, `end_to_end_latency_ms = null`). Physical device hardware and `T4` display presentation remain intentionally out of scope.
- **G5 Backend Alignment**: Linux, Windows, macOS, Web, and iOS run official Zed `v1.30.2` GPUI (`gpui_linux`, `gpui_windows`, `gpui_macos`, `gpui_web`, `gpui_ios`). Android runs as a documented independent community backend (`gpui-mobile` `gpui-pre 0.3.6` + `android-gles-only`) — see [`docs/ANDROID_GPUI_PORTING.md`](../../docs/ANDROID_GPUI_PORTING.md).

## 1. Cross-Architecture Target & Package Matrix (G1 / G2 / G3 / G5)

| Target ID | OS | Arch | Rust Target | Support Status | G1 Build | G2 Verified Packages | G3 Live Cells | Backend Tier |
|---|---|---|---|---|---|---|---:|---|
| `linux-x86_64` | linux | `x86_64` | `x86_64-unknown-linux-gnu` | `supported_build_package_run` | PASS | PASS (`linux-x86_64-release.tar.gz`) | 2 | official Zed `v1.30.2` |
| `linux-aarch64` | linux | `aarch64` | `aarch64-unknown-linux-gnu` | `supported_build_package_run` | PASS | PASS (`linux-aarch64-release.tar.gz`) | 2 | official Zed `v1.30.2` |
| `windows-x86_64` | windows | `x86_64` | `x86_64-pc-windows-msvc` | `supported_build_package_run` | PASS | PASS (`windows-x86_64-release.zip`) | 2 | official Zed `v1.30.2` |
| `windows-arm64` | windows | `aarch64` | `aarch64-pc-windows-msvc` | `unsupported` | UNSUPPORTED | UNSUPPORTED | 0 | official Zed `v1.30.2` |
| `macos-arm64` | macos | `aarch64` | `aarch64-apple-darwin` | `supported_build_package_run` | PASS | PASS (`arm64` + `universal` `.app` tarballs) | 2 | official Zed `v1.30.2` |
| `macos-x86_64` | macos | `x86_64` | `x86_64-apple-darwin` | `supported_build_package_run` | PASS | PASS (`x86_64` + `universal` `.app` tarballs) | 2 | official Zed `v1.30.2` |
| `ios-arm64-sim` | ios | `arm64-sim` | `aarch64-apple-ios-sim` | `supported_build_package_run` | PASS | PASS (2 × `.app.zip`) | 2 | official Zed `v1.30.2` |
| `ios-x86_64-sim` | ios | `x86_64-sim` | `x86_64-apple-ios` | `supported_build_package` | PASS | PASS (2 × `.app.zip`) | 0 | official Zed `v1.30.2` |
| `ios-arm64-device` | ios | `arm64-device` | `aarch64-apple-ios` | `supported_build_package` | PASS | PASS (2 × unsigned `.ipa`) | 0 | official Zed `v1.30.2` |
| `android-arm64-v8a` | android | `arm64-v8a` | `aarch64-linux-android` | `supported_build_package_run` | PASS | PASS (2 × APK + 2 × multi-ABI AAB) | 2 | independent `gpui-pre 0.3.6` GLES |
| `android-x86_64` | android | `x86_64` | `x86_64-linux-android` | `supported_build_package_run` | PASS | PASS (2 × APK + 2 × multi-ABI AAB) | 2 | independent `gpui-pre 0.3.6` GLES |
| `android-armeabi-v7a` | android | `armeabi-v7a` | `armv7-linux-androideabi` | `unsupported` | UNSUPPORTED | UNSUPPORTED | 0 | independent `gpui-pre 0.3.6` GLES |
| `web-wasm32` | web | `wasm32` | `wasm32-unknown-unknown` | `supported_build_package_run` | PASS | PASS (`web-wasm-release`) | 2 | official Zed `v1.30.2` |

## 2. Layered Raw Workload (`T0 -> T3`) & Paired Framework Comparison (`G4`)

Scope boundary: these G3 cells are live runtime/benchmark integration evidence, not full interactive GPUI E2E. Real GPUI host input and complete Scene rendering are pending. See [the iterative testing and debugging guide](../../docs/ITERATIVE_TESTING_AND_DEBUGGING.md).

All metrics below are from the single same-SHA CI run [`46897915416`](https://github.com/tims-SP/gpui-runtime-lab/actions/runs/46897915416). Latencies are in microseconds (`µs`):
- **T0 → T1**: Hermes JS / JSI / bridge scene commit (`t0_to_t1_scene_apply_us`)
- **T1 → T2**: GPUI scheduler queue until `Render` callback entry (`t1_to_t2_queue_to_render_entry_us`)
- **T0 → T2**: JSI entry to `Render` entry (`p50_us` / `p95_us` / `p99_us`)
- **T2 → T3**: GPUI `Render` body completion (`t2_to_t3_render_body_us`)
- **T4 (`gpu_present_latency_ms` / `end_to_end_latency_ms`)**: `null` across all 18 cells

| Platform / Target | Runner Environment | Raw Svelte / Solid P50 (µs) | Raw Svelte / Solid P95 (µs) | Raw Svelte / Solid P99 (µs) | Outliers >50 ms | Layered P50 T0→T1 / T1→T2 / T2→T3 (Svelte, µs) | Matched-Renderer P50 (Svelte / Solid, µs) | Host Rust Control P50 (Svelte / Solid, µs) |
|---|---|---:|---:|---:|---:|---|---:|---:|
| `linux-x86_64` | Ubuntu 24.04 Xvfb SwiftShader | 28538 / 28447 | 28918 / 28878 | 28987 / 28911 | 0 / 0 | 1118 / 27417 / 292 | 36261 / 36545 | 36914 / 36754 |
| `linux-aarch64` | Ubuntu 24.04 ARM64 Xvfb SwiftShader | 27470 / 27582 | 27766 / 28104 | 27870 / 28223 | 0 / 0 | 1349 / 26133 / 326 | 35269 / 35409 | 35813 / 35715 |
| `windows-x86_64` | Windows x86_64 D3D/WARP | 1518 / 1127 | 2057 / 1362 | 15963 / 16198 | 0 / 0 | 1443 / 71 / 185 | 3036 / 2163 | 655 / 535 |
| `macos-arm64` | macOS 15 Apple Silicon Metal | 8225 / 12126 | 15905 / 17132 | 16898 / 18742 | 1 / 0 | 788 / 7513 / 91 | 10497 / 11208 | 11825 / 11985 |
| `macos-x86_64` | macOS 15 Rosetta 2 Metal | 9743 / 11707 | 16806 / 17893 | 18589 / 18826 | 1 / 0 | 1352 / 8366 / 181 | 8196 / 8156 | 11617 / 12683 |
| `ios-arm64-sim` | iOS Simulator arm64 Metal | 14775 / 13732 | 16190 / 15951 | 16423 / 16195 | 0 / 0 | 862 / 14045 / 90 | 4710 / 4908 | 6195 / 5234 |
| `android-arm64-v8a` | KVM Android 35 AVD (`libndk_translation`, SwiftShader GLES) | 9892 / 4027 | 27678 / 9686 | 31989 / 14543 | 0 / 0 | 6688 / 1630 / 762 | 10894 / 7838 | 1453 / 1153 |
| `android-x86_64` | KVM Android 35 AVD (native `x86_64`, SwiftShader GLES) | 3273 / 2359 | 7283 / 5054 | 11093 / 8208 | 0 / 0 | 2725 / 331 / 215 | 8870 / 6274 | 322 / 546 |
| `web-wasm32` | Headless Chromium SwiftShader WebGL | 12250 / 12490 | 20295 / 21830 | 30270 / 30120 | 0 / 0 | 4990 / 9200 / 45 | 27710 / 27585 | 9985 / 10430 |

Notes on paired fairness:
- **Raw framework workload**: `53,215` Svelte scene ops vs `47,137` Solid scene ops (`120` driver-triggered `click.hbc` framework-callback batches).
- **Equal-volume full-pipeline `matched_framework_control`**: `60 × 3 = 180` identical logical operations executed through Svelte/Solid in Hermes → JSI → Rust `Scene` → GPUI benchmark `Render` callback, eliminating natural op-count asymmetry when comparing frameworks.
- **macOS P99 outlier fix**: Tightening the frame refresh polling cadence (`tick % 9 == 0`, 18 ms) and display wake handling brought macOS P99 down from `168,040 µs` (Svelte) / `1,181,846 µs` (Solid) on older `main` to **`16,898 / 18,742 µs`** (`arm64`) and **`18,589 / 18,826 µs`** (`x86_64` Rosetta 2), while keeping all `outliers_gt_50ms` unmasked in JSON.

## 3. Stress Benchmarks: `timed_burst` vs Zero-Delay `immediate_burst`

| Target | `timed_burst` (60 × 2 ms) Max Queue / Coalescing (Svelte / Solid) | `immediate_burst` (120 × 0 ms) Max Queue / Coalescing (Svelte / Solid) | `immediate_burst` Input Rate (Svelte / Solid, batches/s) | `immediate_burst` Render Rate (Svelte / Solid, fps) |
|---|---|---|---|---|
| `linux-x86_64` | 12 / 14 · 0.90 / 0.92 | 120 / 120 · 0.9917 / 0.9917 | 609.0 / 880.6 | 5.00 / 7.19 |
| `linux-aarch64` | 11 / 14 · 0.88 / 0.92 | 120 / 120 · 0.9917 / 0.9917 | 569.4 / 842.4 | 4.65 / 6.80 |
| `windows-x86_64` | 3 / 2 · 0.15 / 0.12 | 120 / 120 · 0.9917 / 0.9917 | 591.5 / 814.4 | 4.85 / 6.37 |
| `macos-arm64` | 2 / 2 · 0.47 / 0.48 | 120 / 120 · 0.9917 / 0.9917 | 1005.0 / 1403.2 | 7.58 / 10.99 |
| `macos-x86_64` | 3 / 2 · 0.37 / 0.45 | 120 / 120 · 0.9917 / 0.9917 | 469.8 / 676.6 | 3.88 / 5.26 |
| `ios-arm64-sim` | 4 / 5 · 0.72 / 0.72 | 120 / 120 · 0.9917 / 0.9917 | 1043.3 / 1003.3 | 8.47 / 8.20 |
| `android-arm64-v8a` | 1 / 1 · 0.00 / 0.00 | 120 / 120 · 0.9917 / 0.9917 | 203.3 / 295.5 | 0.79 / 1.43 |
| `android-x86_64` | 2 / 1 · 0.02 / 0.00 | 120 / 120 · 0.9917 / 0.9917 | 374.5 / 557.8 | 1.61 / 1.16 |
| `web-wasm32` | 6 / 8 · 0.80 / 0.83 | 120 / 120 · 0.9917 / 0.9917 | 6080.6 / 11964.1 | 5.85 / 7.81 |

Complete per-cell payloads (`latency_layers`, `dynamic_workload_breakdown`, `matched_mutation_control`, `matched_framework_control`, `stress_benchmarks`, `provenance`) and all 19 verified package records are stored in [`benchmarks/results/live-hermes.json`](live-hermes.json).
