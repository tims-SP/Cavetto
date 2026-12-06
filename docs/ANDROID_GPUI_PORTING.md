# Android GPUI Backend Evaluation (`gpui_android` vs `gpui-mobile`)

Updated: 2026-12-02 UTC (Baseline: `zed-industries/zed` `v1.30.2` vs `itsbalamurali/gpui-mobile` `5fd54f455426`).

## 1. Executive Decision

**Decision for current convergence phase**: **Continue using the bounded community backend (`gpui-mobile` / `gpui-pre 0.3.6` + vendored `gpui-pre-wgpu-0.3.6`) with strict architectural boundary isolation — do NOT maintain a long-term `gpui-mobile` fork and do NOT start a large `gpui_android` port prematurely during runtime/framework benchmarking.**

**Target production unification decision (post-framework selection)**: **Port an official-shaped `gpui_android` backend directly onto Zed `v1.30.2` (`crates/gpui` + `crates/gpui_wgpu`), modeled on Zed's in-tree `crates/gpui_ios` (`3,504` LOC) rather than carrying a forked `gpui-pre` stack.**

| Platform | GPUI Backend Crate Line | Renderer / Surface | Status |
|---|---|---|---|
| Linux | Zed `v1.30.2` (`gpui_linux` + `gpui_wgpu`) | X11/Wayland + Vulkan/GLES | Official Zed `v1.30.2` |
| Windows | Zed `v1.30.2` (`gpui_windows` + `gpui_wgpu`) | Win32/DirectX11 | Official Zed `v1.30.2` |
| macOS | Zed `v1.30.2` (`gpui_macos` + `gpui_apple`) | Cocoa + Metal | Official Zed `v1.30.2` |
| Web | Zed `v1.30.2` (`gpui_web` + `gpui_wgpu`) | Canvas + WebGL2 | Official Zed `v1.30.2` |
| iOS | Zed `v1.30.2` (`gpui_ios` + `gpui_apple`) | UIKit + Metal (`CADisplayLink`) | Official Zed `v1.30.2` |
| Android | `gpui-mobile` (`gpui-pre 0.3.6` + `gpui-pre-wgpu 0.3.6`) | `android-activity` (`NativeActivity`) + `android-gles-only` (`wgpu`) | **Bounded independent backend** (no `gpui_android` in Zed `v1.30.2`) |

---

## 2. Observed Defects & Constraints in the Current `gpui-mobile` Backend

Direct inspection and CI verification across [`platforms/mobile/vendor/gpui-pre-wgpu-0.3.6`](../platforms/mobile/vendor/gpui-pre-wgpu-0.3.6/Cargo.toml) and the retired `platforms/mobile/live_hermes.rs` harness establish five concrete technical constraints/defects:

1. **API & Crate-Line Divergence (`gpui-pre 0.3.6` vs Zed `v1.30.2`)**:
   - Android links against an external `zed@bcf6582` snapshot (`gpui-pre = "=0.3.6"`), while the other five platforms link Zed `v1.30.2`.
   - Zed `v1.30.2` already introduces first-class mobile hooks directly on `gpui::Platform` (`crates/gpui/src/platform.rs`: `on_app_lifecycle(AppLifecyclePhase)`, `on_memory_warning()`, and `gestures() -> Option<Rc<dyn PlatformGestures>>` explicitly documented for iOS and Android), none of which exist in `gpui-pre 0.3.6`.
   - Because of API skew, Android originally required a separate live harness (retired `platforms/mobile/live_hermes.rs`) instead of compiling directly against the Zed `v1.30.2` app code.
2. **Surface & Instance Creation `EGL_BAD_ALLOC` / SwiftShader Vulkan Crash**:
   - In [`wgpu_context.rs`](../platforms/mobile/vendor/gpui-pre-wgpu-0.3.6/src/wgpu_context.rs#L295-L313), requesting `wgpu::Backends::VULKAN | wgpu::Backends::GL` against a single `ANativeWindow` fails with `EGL_BAD_ALLOC` (or `SPIR-V ERROR: 0:0 Invalid source language operand: 10` on Android 35 KVM SwiftShader Vulkan) because `wgpu` initializes surface wrappers for all requested backends before fallback.
   - Our CI currently requires the opt-in `android-gles-only` compile-time feature (`wgpu::Backends::GL`), whereas [`wgpu_atlas.rs`](../platforms/mobile/vendor/gpui-pre-wgpu-0.3.6/src/wgpu_atlas.rs#L405) still defaults to `wgpu::Backends::all()`. A production backend needs runtime Vulkan-first / GLES-fallback surface creation rather than a compile-time GLES-only toggle.
3. **Downlevel GLES Requires Backported Texture-Instance Path**:
   - Under GLES drivers with `max_storage_buffers_per_shader_stage == 0` (such as SwiftShader GLES), `gpui-pre-wgpu 0.3.6` lacked Zed's fix (`#67323`) and required vendoring `requires_texture_instance_data` + `wgpu::Limits::downlevel_webgl2_defaults()` in [`wgpu_context.rs`](../platforms/mobile/vendor/gpui-pre-wgpu-0.3.6/src/wgpu_context.rs#L254-L273).
   - Upstream Zed `v1.30.2` `crates/gpui_wgpu` already maintains this renderer line cleanly without external vendoring.
4. **High Manual Backporting Surface**:
   - Keeping `gpui-mobile` on `gpui-pre 0.3.6` means any Zed `gpui` / `cosmic-text` / `wgpu` / `FramePacer` bugfix or instrumentation hook (such as `T4` GPU Present hooks or IME fixes) cannot be picked cleanly from `.zed-source`; it must be hand-ported onto the `0.3.6` snapshot.
5. **Runtime Lifecycle & IME Coverage Boundary (unverified on physical hardware)**:
   - On-device background/foreground `ANativeWindow` surface destruction/recreation (`InitWindow` / `TermWindow`), physical device Vulkan presentation (`VK_KHR_swapchain` / `EGL_ANDROID_get_frame_timestamps`), soft keyboard IME composition, and OEM GPU variance remain outside emulator-only verification.

*(Note: `armeabi-v7a` being marked `unsupported` is a `hermes-lean-sys` / `expo/ibex` prebuilt archive constraint — no `armv7-linux-androideabi` archive — not a GPUI backend limitation.)*

---

## 3. Primary-Source Option Comparison (Continue vs Fork vs Official Port)

Zed `v1.30.2` inspection (`crates/gpui_platform/src/gpui_platform.rs`, `crates/gpui_wgpu/Cargo.toml`, and `crates/gpui_ios/src/ios/*.rs`):
- `gpui_platform::current_platform` dispatches `ios`, `macos`, `windows`, `linux/freebsd`, and `wasm` via a single `cfg_select!` block (no `target_os = "android"` arm yet).
- `gpui_wgpu` already makes `font-kit` optional (`font-kit = ["dep:font-kit"]`), bundles `cosmic-text = "0.19.0"`, and builds Vulkan + GLES via `wgpu`.
- Zed's official `crates/gpui_ios` implementation totals **`3,504` lines of Rust** (`window.rs` 1,106, `text_input.rs` 1,111, `application.rs` 543, `platform.rs` 519, `events.rs` 128, `display.rs` 97), giving an exact empirical baseline for what an official mobile backend crate requires.

| Criterion | Option 1: Continue Bounded `gpui-mobile` (`gpui-pre 0.3.6`) | Option 2: Maintain Forked `gpui-mobile` Updated to `v1.30.2` | Option 3: Port Official-Style `gpui_android` on Zed `v1.30.2` |
|---|---|---|---|
| **Immediate Engineering Cost** | **Zero** (already green on `arm64-v8a` + `x86_64` Release APK/AAB CI) | **3–5 dev days** (rewrite crate deps & trait signatures to `v1.30.2`, re-verify build/emulator) | **2–4 dev weeks** (~1,800–2,500 LOC Rust + Activity/IME JNI glue + physical device lifecycle/Vulkan/GLES QA) |
| **Long-Term Maintenance Cost** | **Low while isolated** to benchmark harnesses; **High** once product UI/IME grows | **Highest** (solo-maintaining both platform glue AND out-of-tree fork divergences across Zed upgrades) | **Lowest long-term** (shared `gpui`, `gpui_wgpu`, `AppLifecyclePhase`, and text stack with Linux/Windows/macOS/Web/iOS) |
| **Core Architecture Alignment** | 5/6 official + 1 bounded community crate | Unofficial patched fork | **6/6 unified on Zed `v1.30.2`** |
| **Resolves GLES/Vulkan Runtime Switching** | Requires patching vendored `gpui-pre-wgpu` | Must still patch/carry surface adapter logic | Handled directly in `gpui_android` + upstream `gpui_wgpu` |
| **Risk Profile** | Lowest near-term risk for JSI/Hermes convergence | Fork rot without upstream acceptance | Schedule risk if started before framework/device QA setup |

---

## 4. Required Surface for Future `crates/cavetto-gpui-android-backend` (`Zed v1.30.2`)

When moving to Option 3, [`crates/gpui_ios`](https://github.com/zed-industries/zed/tree/v1.30.2/crates/gpui_ios) provides the direct structural blueprint:

| Component | `gpui-mobile` (`gpui-pre 0.3.6`) | Required for Zed `v1.30.2` `gpui_android` |
|---|---|---|
| Entry & Event Loop | `android-activity = "0.6"` (`native-activity`), spawned thread + `ALooper` / `AChoreographer` | `android-activity` polling `PollEvent::Main(MainEvent::...)` + waking `ForegroundExecutor` via `ALooper_wake` |
| `gpui::Platform` trait | `gpui-pre = "=0.3.6"` `Platform` | Implement Zed `v1.30.2` `gpui::Platform`, `on_app_lifecycle(AppLifecyclePhase)`, `on_memory_warning`, and `PlatformDisplay` |
| `gpui::PlatformWindow` | `NativeWindow` + `WgpuRenderer` (`gpui-pre-wgpu 0.3.6`) | `ANativeWindow` suspend/recreate (`InitWindow`/`WindowResized`/`TermWindow`) + Zed `v1.30.2` `gpui_wgpu::WgpuRenderer` (Vulkan primary + runtime GLES fallback, `font-kit` disabled) |
| Frame Pacing | `AChoreographer_postFrameCallback64` | Wire `AChoreographer` VSync callback to `PlatformWindow::on_request_frame` (same model as `CADisplayLink` in `gpui_ios`) |
| Text & IME | `cosmic-text` + `GpuiActivity.java` JNI bridge | Reuse `gpui_wgpu::CosmicTextSystem`; Java/Kotlin `InputConnection` JNI bridge mapped to Zed `v1.30.2` `PlatformInput` / `InputHandler` |
| `gpui_platform` dispatch | Absent | 1 `#[cfg(target_os = "android")]` arm in `gpui_platform::current_platform` |

---

## 5. Actionable Recommendation & Exit Criteria

1. **Now (Architecture & Framework Convergence Phase)**:
   - Keep Android on the current **bounded `gpui-mobile` (`gpui-pre 0.3.6` + `android-gles-only`)** pipeline.
   - Keep [`docs/EXECUTION_STATUS.md`](EXECUTION_STATUS.md) and [`tools/collect_matrix.py`](../tools/collect_matrix.py) strictly marking `gpui_backend: "gpui-mobile-gpui-pre-0.3.6-android-gles-only"` and rejecting `debug` APKs or missing ABI parity.
2. **Do NOT Choose Option 2**:
   - Maintaining a half-forked `gpui-mobile` upgraded piecemeal to `v1.30.2` incurs ongoing merge tax without reaching Zed upstream parity.
3. **Trigger Conditions to Start Option 3 (`gpui_android`)**:
   - Begin the `gpui_android` port only after:
     1. Framework selection (`Svelte` vs `Solid`) and core JSI `Mutation` / `Scene` runtime architecture are locked down; **and**
     2. Physical ARM64 Android test hardware (Vulkan + OEM GLES drivers + soft keyboard IME + background/foreground lifecycle QA) is available in the verification loop.

## Zed v1.30.2 `crates/cavetto-gpui-android-backend` Live KVM AVD Alignment (CI Run `47558965029`)

In addition to keeping the bounded G5/R03 `gpui-mobile` (`gpui-pre 0.3.6`) benchmark baseline (`Run 46936065076`, `six-platform-matrix.yml`) isolated and intact, the P9 Agent GUI Runtime now ships and verifies an official Zed `v1.30.2` Android platform crate (`crates/cavetto-gpui-android-backend`) with no `gpui-pre 0.3.6` compatibility shims:

- **Implementation**: [`crates/cavetto-gpui-android-backend`](../crates/cavetto-gpui-android-backend/Cargo.toml), [`crates/cavetto-dev-host-android`](../crates/cavetto-dev-host-android/Cargo.toml), and [`platforms/mobile/cavetto-dev-host`](../platforms/mobile/cavetto-dev-host/app/build.gradle.kts) with [`tools/patch_zed_android.py`](../tools/patch_zed_android.py) (idempotent `gpui_wgpu` `downlevel_webgl2_defaults()`, `Rgba8Unorm` on Android GL, and `uses_webgl_instance_data` patch).
- **Verified Fixes**:
  - `AndroidPriorityChannel` dispatcher replacement without host-gated `PriorityQueue*` internals (`crates/cavetto-gpui-android-backend/src/android/dispatcher.rs`).
  - `android-activity 0.6` event & lifecycle mapping, double `attach_native_window` guard, and `/system/fonts` + `Roboto` fallback (`crates/cavetto-gpui-android-backend/src/android/platform.rs`).
  - `RequestFrameOptions` scheduling, `PresentMode::Fifo` swapchain match on GLES, and `draw()` retry handling (`crates/cavetto-gpui-android-backend/src/android/window.rs`).
  - Fullscreen manifest theme, `__android_log_write` sink, and `cfg(target_os = "android")` dependency gating so workspace Linux checks compile cleanly with zero warnings.
- **CI Acceptance (`Run 47558965029`, `.github/workflows/cavetto-cross-platform-runtime.yml`)**:
  - `arm64-v8a` & `x86_64` NDK + Gradle APK built; KVM Android 35 AVD (`1920x1200@240dpi`) emitted `ANDROID_E2E_PASS` across all 5 suites (`solid`, `svelte`, `vue`, `react`, `uikit`) with `mobile_sandbox_sqlite`, real `adb shell input tap` (`[1730, 70]` / `[1578, 49]`), and non-uniform `screencap` frames (`max_stddev` `34.83..48.61`).
