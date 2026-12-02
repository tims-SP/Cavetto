# Hermes GPUI six-platform comparison (Svelte 5 versus Solid)

`main` aligns official GPUI targets onto Zed `v1.30.2`, runs native Hermes in Lean VM (`link-lean`) and browser Hermes in WASM, uses typed `Mutation` enum with transactional batch rollback (`crates/ui-mutation`), migrates iOS from community `gpui-mobile` to official Zed `gpui_ios`, builds signed Release APKs (`:app:assembleRelease`) for Android with automatic `main` CI verification, and records raw, dynamic-breakdown, matched-control, and continuous-stress benchmark metrics with explicit provenance.

## Current implemented scope

- **Frameworks**: Svelte 5.59 experimental custom renderer (`adapters/svelte`) and SolidJS 1.9.15 universal renderer (`adapters/solid`), compiled to HBC (`v99`) from `HEAD` on every CI run.
- **Native & Web Hermes**: `expo/ibex` (`24cd0ae8cdd20106bed04cd3a4a2378d1dd81995`, upstream Hermes `d412d3bd851278712c20cca25d094e32641a0465`) using `hermes-lean-sys` with `features = ["link-lean"]` (Lean VM, HBC bytecode only) natively and Emscripten WASM in Chromium.
- **Mutation engine**: `crates/ui-mutation` provides a typed `Mutation` enum (`Create`, `Insert`, `Remove`, `Text`, `Attribute`, `Event`) with positional JSON array + tagged object decoding, transactional batch rollback on failure, and deterministic `matched_control_batch` helpers.
- **Official Zed GPUI (`v1.30.2`)**: Linux, Windows, macOS, Web (`gpui_web`), and iOS (`crates/gpui_ios` via `platforms/mobile/ios_official_live.rs`).
- **Android independent backend (`gpui-mobile` / `gpui-pre 0.3.6`)**: Zed `v1.30.2` does not ship `gpui_android`; Android builds signed `:app:assembleRelease` APKs (verified non-debuggable via `aapt2` and `apksigner`) on `gpui-mobile` + `android-gles-only` backport as an explicitly bounded independent backend (see [docs/ANDROID_GPUI_PORTING.md](docs/ANDROID_GPUI_PORTING.md)).

## Benchmark methodology & acceptance boundaries

- Every live runner executes four explicitly separated phases:
  1. **Raw framework workload** (`120/120` synchronized click-driven JSI → `Render` callbacks; preserves each framework's natural mutation count: `53,215` Svelte vs `47,137` Solid operations).
  2. **Dynamic GPUI window workload breakdown** (counter, dark/light theme, slide window, `1000`-row keyed reorder, collapse/expand via `dynamic_step.hbc`).
  3. **Matched-mutation control group** (`60 × 4 = 240` identical `ui-mutation` ops across Svelte/Solid hosts).
  4. **Continuous unthrottled stress burst** (`120` back-to-back batches measuring queue depth, coalescing rate, input rate, and render FPS).
- Desktop (`Linux`, `Windows`, `macOS`), `Web` (Headless Chromium + SwiftShader WebGL), `iOS` (Simulator + unsigned `.ipa` via `gpui_ios`), and `Android` (x86_64 KVM emulator + `libndk_translation` + SwiftShader GLES) verify live Hermes → `Scene` → GPUI Render synchronization.
- Reported latencies measure JSI Mutation callback entry to GPUI `Render` completion, not physical GPU Present or full user-input-to-display end-to-end latency (`gpu_present_latency_ms` and `end_to_end_latency_ms` remain `null`).

See [docs/EXECUTION_STATUS.md](docs/EXECUTION_STATUS.md), [docs/ANDROID_GPUI_PORTING.md](docs/ANDROID_GPUI_PORTING.md), and [docs/ACCEPTANCE.md](docs/ACCEPTANCE.md) for detailed status and evidence constraints.
