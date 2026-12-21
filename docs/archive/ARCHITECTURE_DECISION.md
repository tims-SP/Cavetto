# GPUI + Hermes Architecture Decision Record (ADR)

> **Engine decision (updated 2026-12-16):** [SpiderMonkey Runtime Design](../specs/runtime-and-core.md) supersedes the Hermes *target-engine selection*. SpiderMonkey is the current runtime: SM7 converged the active codebase, packaging and CI onto SpiderMonkey Native/WASI, and Hermes active paths are retired (see [docs/README.md](../README.md) and [migration plan](../specs/runtime-and-core.md)). The recorded Hermes/JSI measurements and wiring below are historical records of the retired implementation, not evidence for SpiderMonkey. Other architecture decisions remain unchanged unless superseded by the [architecture invariants](../ARCHITECTURE_MAP.zh-CN.md).

Status: **Accepted (Post-Convergence Baseline)**
Date: 2026-12-02
Evidence Baseline:
- Same-SHA 6-platform matrix (`Run 46936065076`, commit `1b13e98988cbc82d3a6d31fa3131758e2b5a9b09`, `10/10` jobs `success`, `18/18` live cells, `19/19` Release packages)
- Framework & Pipeline Analysis ([`FRAMEWORK_COMPARISON_ANALYSIS.md`](FRAMEWORK_COMPARISON_ANALYSIS.md))
- macOS `CAMetalDisplayLink` Root Cause ([`R07_MACOS_LATENCY_ROOT_CAUSE.md`](../evidence/R07_MACOS_LATENCY_ROOT_CAUSE.md))
- Metal `T4` & Live SSH Simulator Probe ([`T4_GPU_PRESENT_VALIDATION.md`](../evidence/T4_GPU_PRESENT_VALIDATION.md))
- Android Backend Evaluation ([`ANDROID_GPUI_PORTING.md`](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/docs/specs/gpui-backend.md))

---

## 1. Decision Summary

| Architecture Layer | Decision | Primary Empirical Basis |
|---|---|---|
| **Primary UI Framework** | **Standardize on Solid (`SolidJS 2.0.5` universal renderer)** as the sole UI framework runtime (retiring Svelte/Vue/React per [`SINGLE_FRAMEWORK_SOLID_2_MIGRATION_PLAN.md`](SINGLE_FRAMEWORK_SOLID_2_MIGRATION_PLAN.md)) | Solid beats Svelte on `9/9` targets under identical `180`-op control (`framework_eval_us` P50 **`1.30×–2.13×` faster**), emits `11.4%` fewer natural ops (`47,137` vs `53,215`), and drains synchronous `120`-batch `immediate_burst` **`1.47×–2.70×` faster** on `8/9` targets |
| **JS Runtime & Compilation** | **SpiderMonkey** is the selected target; prefer Mozilla upstream and Servo Mozjs, Native JIT, iOS JITless/PBL, Web WASI. Distribute JS source with local Stencil compilation caches. [Target design](../specs/runtime-and-core.md) and [migration gates](../specs/runtime-and-core.md). The retained distribution baseline remains pinned Meta Hermes (`d412d3bd`, HBC v99, `cavetto-hermes-sys`, Emscripten). | Existing Hermes JSI evidence: `84–631 µs` P50 across `9` runnable targets. See [GitHub Actions probe results](../evidence/SPIDERMONKEY_RUNTIME_PROBE.md) for isolated SpiderMonkey measurements. See the integration evidence for measured development behavior; equivalent product performance and final cutover remain separate gates. |
| **JS ↔ Rust Boundary** | **Lock the typed transactional `Mutation` → `Scene` boundary** ([`crates/cavetto-scene-mutation`](../../crates/cavetto-scene-mutation/src/lib.rs)) with single-frame dirty coalescing | Decouples JS reconciliation from Rust GPUI rendering: `T2→T3` stays `35–492 µs` (`871–938 µs` on Android `libndk_translation`), and zero-delay 120-batch saturation coalesces **`119/120` (`99.17%`)** with `0` dropped frames across all `18` cells |
| **Desktop, Web & iOS Backend** | **Standardize on upstream Zed `v1.30.2`** (`gpui_linux`, `gpui_windows`, `gpui_macos`, `gpui_web`, `gpui_ios` + `gpui_apple`/`gpui_wgpu`) with targeted CI guardrails | Eliminates per-platform UI divergence; headless macOS virtualized VMs require opt-in `GPUI_MACOS_DISABLE_METAL_DISPLAY_LINK=1` fallback and no idle `request_animation_frame()` churn |
| **Android Backend Path** | **Use the official-shaped `crates/cavetto-gpui-android-backend` on Zed `v1.30.2`**, with upstream `gpui` / `gpui_wgpu` and runtime Vulkan-first / GLES-fallback integration; no product/runtime dependency on `gpui-mobile` | The Android backend is in the Cargo workspace and CI builds arm64-v8a/x86_64 APKs and runs Android 35 KVM AVD E2E (including Run `47558965029`); physical OEM-device Vulkan/GLES, lifecycle, and IME validation remains an explicit hardware-QA item |
| **End-to-End Display Timing (`T4`)** | **Keep `t4_gpu_present_latency_ms = null` in non-hardware CI**; restrict real `T4` claims to physical devices instrumented via [`tools/patch_zed_apple_present.py`](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/tools/patch_zed_apple_present.py) & native swapchain/display-timing APIs | Proved headless macOS VMs report `presentedTime() == 0.0` (`610/610` frames) despite `485–1,385 ms` compositor tail stalls, and iOS Simulator strips `addPresentedHandler:` / `presentedTime` (exposing only scheduled `targetPresentationTimestamp`) |

---

### 1.1 UI backend evolution (2026-12-12)

The decisions above define the current GPUI implementation and its platform/graphics paths; they do not make GPUI the permanent identity of Cavetto Runtime. [UI Backend Architecture](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/docs/specs/gpui-backend.md) is the accepted reservation for future backend choice. Keep Solid, Scene/Mutation and the current verified GPUI paths; apply the selected engine migration independently; reuse the selected toolkit's execution pipeline rather than require a duplicate universal GUI engine. This is an architecture constraint only: no second backend, speculative interface extraction, runtime plug-in ABI or new platform matrix is scheduled. Historical measurements below remain GPUI-specific.

## 2. Detailed Architectural Rationale

### 2.1 Why Solid Over Svelte for Production GPUI + Hermes
1. **Isolated Framework Engine Efficiency**: In equal-volume `matched_framework_control` (`60 × 3 = 180` identical ops through Hermes + JSI → `Scene` → `Render`), Solid outperforms Svelte on **all `9/9` targets** (`84–631 µs` vs `164–945 µs` `framework_eval_us` P50).
2. **Frame-Budget Headroom Under Backpressure**:
   - Under sparse `60 Hz` VSync-paced clicks, `T1→T2` frame waiting (`89%–96%` of `T0→T3` on Linux/iOS Sim) hides small JS deltas (`±0.1–0.2 ms`).
   - Once UI updates cross eager pipelines or multi-batch bursts (`windows-x86_64`, `android`, `immediate_burst`), JS/JSI emission speed dictates latency and tail behavior directly: on `android-arm64-v8a`, Solid drops raw `T0→T2` P99 from `46.8 ms` to `19.9 ms` (`-57.5%`) and `immediate_burst` blocking time from `600.5 ms` to `380.8 ms`.
3. **Contract Compatibility & Single-Framework Convergence**: Solid ([`apps/solid`](../../apps/solid), [`renderers/solid.js`](../../renderers/solid.js)) compiles to `v99` HBC against the typed [`Mutation`](../../crates/cavetto-scene-mutation/src/lib.rs#L9-L39) schema (`Create`, `Insert`, `Remove`, `Text`, `Attribute`, `Event`). Historical multi-framework comparison artifacts remain preserved in `benchmarks/results/`, while active development builds and verifies Solid 2.0 as the single UI framework.

### 2.2 Threading, JSI Bridge & Frame Coalescing Contract
- **Foreground Thread Affinity**: Hermes (`HermesBridge`) owns JS execution and synchronously invokes `cavettoEmit` (`MutationCallback`) on the foreground GPUI thread, avoiding cross-thread serialization locks per fine-grained reactive signal update.
- **Transactional Rollback**: Batches decode into [`Mutation`](../../crates/cavetto-scene-mutation/src/lib.rs#L9-L39) arrays and apply transactionally to `Scene`; malformed payloads fail atomically before partial DOM/Scene corruption can reach `Render`.
- **Coalesced `Render` Scheduling**: `Scene` updates mark state dirty and notify the active window once per frame (`119/120` updates coalesced in `immediate_burst`), avoiding `request_animation_frame()` self-spinning while preserving `0` dropped batches.

### 2.3 Platform Backend Convergence (`6/6` Unified on Zed `v1.30.2`; physical Android hardware QA remains open)
- **Six-platform Zed `v1.30.2` baseline (`Linux`, `Windows`, `macOS`, `Web`, `iOS`, `Android`)**: All six product/runtime backends now compile against the same pinned Zed source line. The independent CI runners each check out the pinned source into `.zed-source`; platform-specific integration is maintained through Cavetto's source-preparation patches. The macOS virtual-display fallback remains opt-in ([`tools/patch_zed_macos.py`](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/tools/patch_zed_macos.py)); Apple present instrumentation remains measurement-only ([`tools/patch_zed_apple_present.py`](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/tools/patch_zed_apple_present.py)).
- **Android current path**: [`crates/cavetto-gpui-android-backend`](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/crates/cavetto-gpui-android-backend/Cargo.toml) implements the Zed `v1.30.2` `gpui::Platform` boundary and uses upstream `gpui_wgpu` with runtime Vulkan-first / GLES-fallback surface creation. [`tools/patch_zed_android.py`](https://github.com/tims-SP/Cavetto/blob/d3570cc095b9d5b8c6c1c8ae689e320605c059a9/tools/patch_zed_android.py) wires Android dispatch and backend support into the prepared Zed source. The community `gpui-mobile` / `gpui-pre 0.3.6` line is historical/isolated and is not the current product Host baseline.
- **Remaining Android verification boundary**: Android 35 KVM AVD builds and E2E are present in CI, but this does not prove physical OEM-driver behavior. Real ARM64 hardware validation of Vulkan/GLES switching, Activity/native-window lifecycle, IME composition, memory pressure, and device-specific rendering remains open.

### 2.4 Non-Negotiable Measurement & Acceptance Rules
1. Every benchmark regression run must continue enforcing matrix/perf gates (currently [`tools/collect_perf_baseline.py`](../../tools/collect_perf_baseline.py) and [`tools/collect_standard_baseline.py`](../../tools/collect_standard_baseline.py), historically `tools/collect_matrix.py`): same-SHA pairing, current workload proof, `>= 120` updates/renders, Release profile check, unmasked `outliers_gt_50ms`, and explicit `t4_gpu_present_latency_ms: null` unless physical display scanout hardware instrumentation is attached.
2. Interactive cloud debugging ([`.github/workflows/ssh-debug.yml`](../../.github/workflows/ssh-debug.yml)) uses ephemeral single-use Tailscale authkeys (`TS_API_KEY`) + public-key-only native `sshd`, never weakens acceptance gates, and keeps ad-hoc device/simulator experiments out of production runtime artifacts unless promoted into verified tools and unit tests.

## 3. Application State Management Standard (2026-12-08)

**Decision:** Use **Redux Toolkit** as the default business/application state-management standard for Cavetto first-party applications and templates.

This is an application-development convention, not a Cavetto Runtime dependency:

1. Each logical Application Instance owns an independent Redux Store. Do not create a process-global Store shared by separate applications.
2. Business state, cross-component application state, domain transitions and workflows that benefit from explicit Action/Reducer semantics use Redux Toolkit by default.
3. Transient component state, high-frequency input, animation, gesture, scroll and presentation state remain in the selected UI framework's native reactive system or the appropriate Runtime subsystem.
4. The current application framework retains its native reactivity, component lifecycle and renderer semantics. The Redux adapter is a state observation/integration layer, not a synthetic cross-framework reactive engine.
5. Third-party applications are not required to use Redux. The Development Runtime remains state-library agnostic and observes other stores through registered Debug Providers and inspection adapters.
6. First-party RTK Query networking uses a custom baseQuery that routes through the Cavetto Network Gateway. Unrestricted application Fetch is not a supported egress path.
7. The @cavetto/devtools-redux adapter publishes bounded Action metadata, selected State diffs/checkpoints and async-effect correlation through existing Debug Provider, Trace, Recording and Evidence boundaries. It must not create a separate DevTools timeline/database or serialize the whole Store on every dispatch.

**Rationale:** Explicit Action/Reducer transitions provide a consistent business-state observation boundary for dev-cli, independent model assertions, deterministic recording checkpoints and cross-framework application debugging. The benefit comes from integrating those signals with the existing Dev Runtime, not from forcing every UI update into Redux.

**Verification gate:** The pinned Redux Toolkit version and adapter must be tested against the exact Hermes/HBC build used by Cavetto. Verify Store isolation, subscription semantics for the supported framework, async Listener Middleware correlation, Gateway routing, bounded capture overhead, redaction and deterministic replay comparison before marking the adapter implemented or verified.

This decision does not change the accepted primary UI framework decision (Solid) and does not require changes to the Framework Host Contract.
