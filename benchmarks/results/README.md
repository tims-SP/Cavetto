# Six-platform Hermes + Svelte/Solid evidence matrix

This report separates the 12-cell precomputed-scene replay matrix from the newer
real in-process Hermes HBC → JSI → Rust mutation proof. The replay matrix does
**not** claim live Hermes→JSI→GPUI or GPU presentation performance.

| Platform | Framework | Actual GPUI scene | Update→Render P50 | P95 | P99 | Mobile G1 readiness | CI evidence |
|---|---|---|---:|---:|---:|---|---|
| linux | svelte | PASS | 1027 µs | 16127 µs | 32520 µs | — | [Run 45248284872](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45248284872) |
| linux | solid | PASS | 1319 µs | 16227 µs | 16277 µs | — | [Run 45248284872](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45248284872) |
| windows | svelte | PASS | 2258 µs | 16047 µs | 18496 µs | — | [Run 45248296457](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45248296457) |
| windows | solid | PASS | 2533 µs | 16891 µs | 18220 µs | — | [Run 45248296457](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45248296457) |
| macos | svelte | PASS | 10612 µs | 14406 µs | 14531 µs | — | [Run 45293663677](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45293663677) |
| macos | solid | PASS | 10486 µs | 14671 µs | 25503 µs | — | [Run 45293663677](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45293663677) |
| web | svelte | PASS |  10580 µs | 24795 µs | 25150 µs | — | [Run 45266653392](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45266653392) |
| web | solid | PASS |  10815 µs | 25945 µs | 88085 µs | — | [Run 45266653392](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45266653392) |
| ios | svelte | PASS | — | — | — | 21075 ms (2 attempts) | [Run 45286884084](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45286884084) |
| ios | solid | PASS | — | — | — | 1906 ms (1 attempt) | [Run 45286884084](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45286884084) |
| android | svelte | PASS | — | — | — | 6515 ms (2 attempts) | [Run 45291575255](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45291575255) |
| android | solid | PASS | — | — | — | 6130 ms (2 attempts) | [Run 45291575255](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45291575255) |

**Metric definitions:** P50/P95/P99 = elapsed microseconds between scheduled
GPUI state mutation and the next `Render` callback. This excludes real
GPU submission/presentation and any Hermes runtime/JSI propagation.
Each platform uses different runner hardware: compare Svelte/Solid only
within the same run and don't treat mobile G1 polling time as FPS or
framework latency. iOS/Android G1 includes screenshot polling and cold
boot effects, and is not a clean Svelte-vs-Solid speed comparison.

**Measured replay cells:** 8/12.
**Rendered cells:** 12/12.
**Live JSI→Rust Scene integration:** PASS for both frameworks in [Run 45295492997](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45295492997).
**Live JSI→GPUI window integration:** PASS across all six platforms (12/12 cells, including Web live Hermes WASM → Rust `gpui-ui-mutation::Scene` → `gpui_web` Canvas in [Run 45541039158](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45541039158) at commit `13c64a7`).
**GPU Present / full six-platform end-to-end benchmark:** NOT COMPLETE.

**Web evidence update (2026-11-23 UTC):** [Run 45266653392](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45266653392), commit `ab466b89`, artifact `gpui-web-official-canvas-svelte-solid`: both Svelte and Solid JSON files report `status=PASS`, `scheduled_updates=120`, `applied_updates=120`, with 34/35 render callbacks and screenshot PNGs. These are GPUI timer-driven replay callback timings, **not** live Hermes HBC/JSI or GPU Present timings. Chromium console reports a wgpu resize poll timeout warning, but the replay completion markers and metrics were emitted.

**Android GLES render evidence (2026-11-23 UTC):** [Run 45283713120](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45283713120), branch `fix/android-gles-render-fallback`, commit `7d416c782`, artifact `android-emulator-hermes-svelte-solid-evidence`. Downloaded and inspected `svelte-g1.json`, `solid-g1.json`, screenshots `svelte.png` and `solid.png` (1080×2340), emulator logcat and APKs. Both JSON files state `RENDER_PASS` with pixel coverage 92.87%/92.90%, 59 bands. These are **precomputed Hermes scenes**, with `actual_hermes_vm_on_device=false` and `live_jsi_to_gpui=false`; screenshot readiness includes polling and cannot be used as P50/P95/P99. The GLES fix remains on a separate branch, not merged to `main` or PR #9.


**Android PR #5 revalidation (2026-11-23 UTC):** [Run 45291575255](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45291575255), head `e40eebf`, artifact `android-emulator-hermes-svelte-solid-evidence`. Both x86_64 AVD APKs built and both real Android GPUI scenes passed screenshot pixel verification (1080×2340; coverage 92.87%/92.90%; 59 bands). The 6515/6130 ms values are G1 probe elapsed times, not frame latency.

**iOS PR #5 simulator revalidation (2026-11-23 UTC):** [Run 45286884084](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45286884084), head `59cd286`, artifact `gpui-mobile-hermes-svelte-solid-ios-simulator`. Both .app bundles built and passed real simulator screenshot pixel verification (1206×2622). The Svelte/Solid G1 readiness values are 21075/1906 ms, respectively; these include launch/polling effects, not frame latency. Hermes was not running on-device and live JSI remained false.

**macOS Render callback revalidation (2026-11-24 UTC):** [Run 45293663677](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45293663677), commit `615f4c1`, artifact `gpui-macos-svelte-solid-real-window-evidence`. Both real GPUI windows received all 120 scheduled updates; 120/120 were observed by Render callbacks. Metrics are precomputed Hermes scene replay only, not live JSI or GPU Present.

**Live Hermes HBC → JSI → Rust proof (2026-11-24 UTC):** [Run 45295492997](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45295492997), artifact `live-svelte-solid-hermes-jsi-rust-scene`. The actual Svelte and Solid bundles were compiled to HBC and executed in persistent in-process Hermes VMs. Each framework sent eight JSI mutation batches to the Rust Scene; Svelte applied 53,096 operations and Solid 47,018, including a real registered interactive event. HBC version 99; engine digest `sha256-ee46fde82bc5bea2cfa32b2418618efb20f50c4f95c731032b01a9654bc92647`. This validates Hermes→JSI→Rust Scene, not GPUI window rendering, GPU Present or end-to-end latency.

**Live Hermes HBC → JSI → macOS GPUI window (2026-11-24 UTC):** [Run 45297305246](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45297305246), head `8388c75`, artifact `gpui-macos-live-hermes-svelte-solid-evidence`. Both framework bundles ran in persistent in-process Hermes VMs. Svelte and Solid each delivered 120/120 interactive JSI mutation batches and 120/120 Render callbacks, with screenshot pixel checks passing. Svelte JSI-entry→Render P50/P95/P99: 10387/13733/14021 µs; Solid: 10139/13805/15484 µs. This is live GPUI Render timing, not GPU Present or E2E. Full measurements are in `benchmarks/results/live-hermes.json`.


**Live Hermes HBC → JSI → Windows GPUI window (2026-11-24 UTC):** [Run 45301213456](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45301213456), head `b927b19`, artifact `windows-live-hermes-svelte-solid-evidence`. Both Svelte and Solid HBC bundles ran in persistent in-process Hermes VMs inside real official GPUI windows. Both delivered 120/120 interactive mutation batches, 120/120 Render callbacks and passed 1024×768 screenshot pixel checks. Svelte JSI-entry→Render P50/P95/P99: 4500/17151/17850 µs; Solid: 3645/17475/17964 µs. This is not GPU Present or E2E.


## Stage-by-stage acceptance

| Stage | Current result | Evidence / interpretation |
|---|---|---|
| Svelte/Solid HBC build | PASS, 2/2 | Actual `svelte.hbc` and `solid.hbc` artifacts; HBC bytecode v99 |
| Hermes VM execution | PASS | Persistent in-process Hermes VM executed both HBC bundles |
| JSI → Rust Scene | PASS, 2/2 | 8 mutation batches per framework; 53,096 Svelte / 47,018 Solid scene operations |
| JSI → GPUI | PASS, 12/12 | Live bridge on Linux, macOS, Windows, iOS Simulator, Android ARM64 Native Bridge emulator, and Web (Hermes WASM + Emscripten print bridge → Rust Scene → GPUI Web Canvas) |
| GPUI Render callbacks | PASS, 12/12 live cells | Each applied 120/120 updates with aligned Release builds and 120/120 update-paired Render callbacks across all 6 platforms; all 12 screenshots verified |
| JSI-entry → GPUI Render latency | MEASURED, 12/12 | P50/P95/P99 recorded below; stops at GPUI Render callback (not GPU Present or E2E) |
| GPU submission / Present | NOT MEASURED, 0/12 | No trustworthy present/fence timestamp in the current artifacts |
| Full six-platform end-to-end | NOT MEASURED, 0/12 | No cell currently covers the complete production path through presentation |

## Live Hermes HBC → JSI → GPUI Render measurements

These results are separate from the precomputed-scene matrix above. They execute `HEAD`-compiled Svelte/Solid HBC v99 bundles in persistent Hermes Lean VMs (`hermes-lean-sys` `link-lean`, except Web Hermes WASM) using signed/verified Release builds (`android_build_variant="release"` for Android via `:app:assembleRelease`), typed `Mutation` enum with transactional batch rollback, synchronized 120/120 Render callbacks across all 6 platforms, and Zed `v1.30.2` official GPUI on Linux, Windows, macOS, Web, and iOS (`gpui_ios`), while Android runs as a bounded independent backend on `gpui-mobile` (`gpui-pre 0.3.6` + `android-gles-only`). Latencies measure JSI mutation entry to the next GPUI `Render` callback, **not** GPU submission/presentation.

### 1. Raw framework workload (natural op count: 53,215 Svelte vs 47,137 Solid)

| Platform | Framework | Build / Backend | Live VM | Callbacks | P50 | P95 | P99 | Screenshot | CI run |
|---|---|---|---:|---:|---:|---:|---:|---|---|
| macOS (`v1.30.2`) | Svelte | release (`gpui_macos`) | PASS (Lean) | 120/120 | 8243 µs | 15479 µs | 168040 µs | 1024×768 verified | [46854877407](https://github.com/tims-SP/gpui-runtime-lab/actions/runs/46854877407) |
| macOS (`v1.30.2`) | Solid | release (`gpui_macos`) | PASS (Lean) | 120/120 | 13025 µs | 21316 µs | 1181846 µs | 1024×768 verified | [46854877407](https://github.com/tims-SP/gpui-runtime-lab/actions/runs/46854877407) |
| Windows (`v1.30.2`) | Svelte | release (`gpui_windows`) | PASS (Lean) | 120/120 | 1632 µs | 16188 µs | 16415 µs | 1024×768 verified | [46854877368](https://github.com/tims-SP/gpui-runtime-lab/actions/runs/46854877368) |
| Windows (`v1.30.2`) | Solid | release (`gpui_windows`) | PASS (Lean) | 120/120 | 1196 µs | 15959 µs | 16506 µs | 1024×768 verified | [46854877368](https://github.com/tims-SP/gpui-runtime-lab/actions/runs/46854877368) |
| Linux (`v1.30.2`) | Svelte | release (`gpui_linux`) | PASS (Lean) | 120/120 | 29385 µs | 29667 µs | 29723 µs | 1440×1000 verified | [46854877420](https://github.com/tims-SP/gpui-runtime-lab/actions/runs/46854877420) |
| Linux (`v1.30.2`) | Solid | release (`gpui_linux`) | PASS (Lean) | 120/120 | 29376 µs | 29698 µs | 29774 µs | 1440×1000 verified | [46854877420](https://github.com/tims-SP/gpui-runtime-lab/actions/runs/46854877420) |
| iOS (`gpui_ios` `v1.30.2` Simulator) | Svelte | release (`gpui_ios`) | PASS (Lean) | 120/120 | 13819 µs | 16433 µs | 17736 µs | 1206×2622 verified | [46854877401](https://github.com/tims-SP/gpui-runtime-lab/actions/runs/46854877401) |
| iOS (`gpui_ios` `v1.30.2` Simulator) | Solid | release (`gpui_ios`) | PASS (Lean) | 120/120 | 13471 µs | 16559 µs | 19660 µs | 1206×2622 verified | [46854877401](https://github.com/tims-SP/gpui-runtime-lab/actions/runs/46854877401) |
| Android (x86_64 Native Bridge, Release APK) | Svelte | release (`gpui-pre 0.3.6` GLES) | PASS (Lean) | 120/120 | 13426 µs | 33367 µs | 38838 µs | 1080×1920 verified | [46854877401](https://github.com/tims-SP/gpui-runtime-lab/actions/runs/46854877401) |
| Android (x86_64 Native Bridge, Release APK) | Solid | release (`gpui-pre 0.3.6` GLES) | PASS (Lean) | 120/120 | 4672 µs | 10105 µs | 14914 µs | 1080×1920 verified | [46854877401](https://github.com/tims-SP/gpui-runtime-lab/actions/runs/46854877401) |
| Web (`v1.30.2` WASM / SwiftShader GL) | Svelte | release (`gpui_web`) | PASS (WASM) | 120/120 | 16040 µs | 24675 µs | 41285 µs | 1200×950 verified | [46851155331](https://github.com/tims-SP/gpui-runtime-lab/actions/runs/46851155331) |
| Web (`v1.30.2` WASM / SwiftShader GL) | Solid | release (`gpui_web`) | PASS (WASM) | 120/120 | 12725 µs | 23890 µs | 34630 µs | 1200×950 verified | [46851155331](https://github.com/tims-SP/gpui-runtime-lab/actions/runs/46851155331) |

### 2. Matched-mutation control (60 × 4 = 240 ops) & Continuous stress burst (120 batches)

| Platform | Framework | Control P50 | Stress Max Queue | Stress Coalescing | Input Rate | Render Rate |
|---|---|---:|---:|---:|---:|---:|
| macOS | Svelte / Solid | 15372 / 12789 µs | 2 / 3 | 0.46 / 0.45 | 111.6 / 107.2 batches/s | 60.0 / 58.2 fps |
| Windows | Svelte / Solid | 717 / 696 µs | 2 / 2 | 0.12 / 0.12 | 63.0 / 63.0 batches/s | 55.3 / 54.8 fps |
| Linux | Svelte / Solid | 37523 / 37518 µs | 12 / 14 | 0.90 / 0.93 | 246.4 / 296.3 batches/s | 23.4 / 21.6 fps |
| iOS | Svelte / Solid | 5344 / 5890 µs | 4 / 4 | 0.60 / 0.68 | 151.9 / 191.7 batches/s | 59.6 / 60.0 fps |
| Android (Release APK) | Svelte / Solid | 1557 / 1502 µs | 1 / 2 | 0.00 / 0.01 | 1.6 / 1.6 batches/s | 1.5 / 1.6 fps |
| Web | Svelte / Solid | 13345 / 10660 µs | 8 / 8 | 0.84 / 0.83 | 176.2 / 196.1 batches/s | 27.3 / 31.9 fps |

Dynamic GPUI window workload breakdowns (8 ops via `dynamic_step.hbc`: counter, theme dark/light, window slide/restore, 1000-row keyed reorder, collapse/restore) and complete provenance metadata are recorded per cell in `benchmarks/results/live-hermes.json`.


Windows evidence was downloaded and checked from artifact `windows-live-hermes-svelte-solid-evidence`: both runtime logs contain `GPUI_LIVE_HERMES_VM_READY`, `GPUI_WINDOW_CREATED`, the complete `GPUI_REPLAY_BENCH_RESULT` JSON and `GPUI_REPLAY_BENCH_PASS`; both PNGs are 1024×768 and nonblank. macOS evidence was downloaded and checked from artifact `gpui-macos-live-hermes-svelte-solid-evidence`; both metrics JSONs report 120/120 interactive JSI batches and Render callbacks, and both 1024×768 screenshots contain rendered pixels.

**Live Hermes HBC → JSI → Rust Scene (before GPUI):** [Run 45301192353](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45301192353) passed for both frameworks. Actual HBC files were present in the downloaded artifact (Svelte 190,719 bytes; Solid 44,302 bytes; HBC bytecode v99). Runtime logs report 8 JSI mutation batches each, with 53,096 Svelte and 47,018 Solid Rust Scene operations. This proves HBC execution and JSI→Rust Scene application, but by itself does not prove GPUI Render.

**Current live integration coverage:** 12/12 cells across all six platforms (Linux + macOS + Windows + iOS Simulator + Android ARM64 Native Bridge emulator + Web Hermes WASM). The separate precomputed-scene matrix remains 12/12 rendered and 8/12 with replay callback P50/P95/P99. `gpu_present_latency_ms` and `end_to_end_latency_ms` remain null for every live cell; GPU Present, physical mobile hardware execution, and full end-to-end performance are **not measured**.

**In-flight platform revalidation (2026-11-24 UTC):** Linux live GPUI/Hermes [Run 45301209053](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45301209053) is accepted for both frameworks (120/120 HBC/JSI updates; 49 Svelte and 51 Solid update-paired Render samples). macOS rerun [45302554758](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45302554758) failed on an illegal `Window::request_animation_frame()` call inside `WindowHandle::update`; that call was removed and the new macOS-only driver serializes each update until its Render callback. Runs [45304488111](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45304488111) and [45304496117](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45304496117) are revalidating this fix on head `efc1d1c`. iOS run [45302935498](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45302935498) failed because the upstream non-live `open_main_window` helper became dead code under `--features live-hermes`; `prepare_live_hermes.py` now gates it out, and corrected runs [45304491737](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45304491737) / [45304499390](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45304499390) are testing the fix on `efc1d1c`. Android run [45303550230](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45303550230) reached emulator startup but its downloaded log shows `HV_UNSUPPORTED` / `failed to initialize HVF: Invalid argument` on the hosted macOS runner; no app build or render was completed. The workflow now uses `-accel off -gpu swiftshader_indirect` (commit `6a70a1c`) and Android run [45304742243](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45304742243) is queued. Android is not counted as live pass until real HBC/JSI metrics and screenshots exist. Web remains GPUI Web Canvas replay over precomputed Hermes scene data, without in-process Web Hermes/JSI→GPUI evidence.


**Live Hermes HBC → JSI → Linux GPUI window (2026-11-24 UTC):** [Run 45301209053](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45301209053), head `b927b19`, artifact `gpui-linux-live-hermes-svelte-solid-evidence`. Both actual framework HBC bundles executed in in-process Hermes VMs inside official GPUI windows under Xvfb. Each delivered 120/120 interactive JSI batches and passed a 1440×1000 screenshot pixel check. Svelte produced 49 valid Render callbacks (P50/P95/P99 11224/13264/13544 µs); Solid produced 51 (3934/15859/21466 µs). The strict minimum remains 20 valid samples; this metric ends at GPUI Render, not GPU Present.

**Live Hermes HBC → JSI → iOS GPUI Simulator window (2026-11-24 UTC):** [Run 45315768761](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45315768761), head `7d80c7b`, artifact `gpui-ios-live-hermes-svelte-solid-evidence`. Both actual framework HBC bundles executed in persistent in-process Hermes VMs inside GPUI Mobile iOS Simulator apps (`1206×2622`). Svelte delivered 120/120 interactive JSI batches and 120/120 update-paired Render callbacks (53,215 scene operations; P50/P95/P99 `5938 / 11759 / 13558 µs`); Solid delivered 120/120 batches and 120/120 callbacks (47,137 scene operations; P50/P95/P99 `5591 / 11125 / 12910 µs`). Both simulator screenshots passed pixel verification. **Boundary:** iOS Simulator execution is not physical iPhone hardware, and latencies stop at the GPUI `Render` callback (`gpu_present_latency_ms` and `end_to_end_latency_ms` are `null`).

**Live Hermes HBC → JSI → Android ARM64 Native Bridge GPUI window (2026-11-24 UTC):** [Run 45424142856](https://github.com/tims-SP/rust-gpui-demo/actions/runs/45424142856), head `0756250`, artifact `gpui-android-arm64-native-bridge-live-hermes-svelte-solid-evidence`. Both `arm64-v8a` APKs (packaging `libgpui_mobile_example.so`, `libgpui_mobile.so`, and NDK `libc++_shared.so`, built with the opt-in `gpui-pre-wgpu` `android-gles-only` backport) installed with `primaryCpuAbi=arm64-v8a` and ran on a KVM-accelerated x86_64 Android 35 emulator via `libndk_translation.so` ARM64 Native Bridge and SwiftShader GLES (`1080×1920`). Svelte delivered 120/120 interactive JSI batches and 120/120 update-paired Render callbacks (53,215 scene operations; P50/P95/P99 `22647 / 51201 / 52839 µs`); Solid delivered 120/120 batches and 120/120 callbacks (47,137 scene operations; P50/P95/P99 `11087 / 18474 / 20722 µs`). Both `1080×1920` screenshots passed pixel verification (`background_hits=29149` and `29155`). **Boundary:** x86_64 KVM emulator with `libndk_translation.so` Native Bridge + SwiftShader GLES is not physical ARM64 Android hardware, and latencies stop at the GPUI `Render` callback (`gpu_present_latency_ms` and `end_to_end_latency_ms` are `null`).
