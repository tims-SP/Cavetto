# Hermes GPUI six-platform comparison (Svelte 5 versus Solid)

Baseline `main` (`4b5d5a4`, PR #9 merged) establishes six-platform Release live Hermes → GPUI Render synchronization (12/12 cells, 120/120 Render callbacks). Current branch `align/zed-v1.30.2-and-lean-vm` aligns official GPUI targets onto Zed `v1.30.2`, switches native Hermes to Lean VM (`link-lean`), upgrades `ui-mutation` to a typed `Mutation` enum with transactional batch rollback, migrates iOS from community `gpui-mobile` to official Zed `gpui_ios`, and documents the independent `gpui_android` porting gap.

## Current implemented scope

- Frameworks: Svelte 5.59 experimental custom renderer (`adapters/svelte`) and SolidJS 1.9.15 universal renderer (`adapters/solid`), compiled to HBC (`v99`) or WASM-linked JS.
- Native Hermes: `expo/ibex` (`24cd0ae8cdd20106bed04cd3a4a2378d1dd81995`, upstream Hermes `d412d3bd851278712c20cca25d094e32641a0465`) using `hermes-lean-sys` with `features = ["link-lean"]` (Lean VM, HBC bytecode only).
- Mutation engine: `crates/ui-mutation` provides a typed `Mutation` enum (`Create`, `Insert`, `Remove`, `Text`, `Attribute`, `Event`) with positional JSON array + tagged object decoding and transactional batch rollback on failure.
- Official Zed GPUI (`v1.30.2`): Linux, Windows, macOS, Web, and iOS (`crates/gpui_ios` via `platforms/mobile/ios_official_live.rs`).
- Android: Remains on community `gpui-mobile` (`gpui-pre 0.3.6` + `android-gles-only` backport) pending an independent `gpui_android` crate (`gpui::Platform` + `gpui::PlatformWindow` over `android-activity` + `gpui_wgpu`), because Zed `v1.30.2` does not ship `gpui_android`.

## Platforms & acceptance boundaries

- Desktop (`Linux`, `Windows`, `macOS`), `Web` (Headless Chromium + SwiftShader), `iOS` (Simulator + unsigned `.ipa` via `gpui_ios`), and `Android` (x86_64 KVM emulator + `libndk_translation` + SwiftShader GLES) verify live Hermes → `Scene` → GPUI Render synchronization.
- Reported latencies measure JSI Mutation callback entry to GPUI `Render` completion, not physical GPU Present or full user-input-to-display end-to-end latency (`gpu_present_latency_ms` and `end_to_end_latency_ms` remain `null`).

See `docs/EXECUTION_STATUS.md` and `docs/ACCEPTANCE.md` for detailed status and evidence constraints.
