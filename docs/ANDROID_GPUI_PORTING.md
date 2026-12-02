# Android GPUI Backend Evaluation (`gpui_android` vs `gpui-mobile`)

Updated: 2026-12-02 UTC (Baseline: `zed-industries/zed` `v1.30.2` vs `itsbalamurali/gpui-mobile` `5fd54f455426`).

## 1. Executive Decision

On `main`, Android is explicitly classified as an **independent community backend path** (`gpui-mobile` / `gpui-pre 0.3.6` + vendored `android-gles-only` backport) rather than pretending it shares the Zed `v1.30.2` desktop/Web/iOS `gpui` crate line:

| Platform | GPUI Backend Crate Line | Renderer / Surface | Status |
|---|---|---|---|
| Linux | Zed `v1.30.2` (`gpui_linux` + `gpui_wgpu`) | X11/Wayland + Vulkan/GLES | Official Zed `v1.30.2` |
| Windows | Zed `v1.30.2` (`gpui_windows` + `gpui_wgpu`) | Win32/DirectX11 | Official Zed `v1.30.2` |
| macOS | Zed `v1.30.2` (`gpui_macos`) | Cocoa + Metal | Official Zed `v1.30.2` |
| Web | Zed `v1.30.2` (`gpui_web` + `gpui_wgpu`) | Canvas + WebGL2 | Official Zed `v1.30.2` |
| iOS | Zed `v1.30.2` (`gpui_ios` + `gpui_apple`) | UIKit + Metal (`CADisplayLink`) | Official Zed `v1.30.2` |
| Android | `gpui-mobile` (`gpui-pre 0.3.6` + `gpui-pre-wgpu 0.3.6`) | `android-activity` (`NativeActivity`) + `android-gles-only` (`wgpu 29`) | **Independent backend** (no `gpui_android` in Zed `v1.30.2`) |

Porting Android to Zed `v1.30.2` is feasible without rewriting core layout/rendering because Zed `v1.30.2` already ships `crates/gpui_wgpu` (with `cosmic-text = "0.19.0"`, `wgpu` Vulkan/GLES support, and optional `font-kit`), and `crates/gpui_platform/src/gpui_platform.rs` dispatches OS backends through a single `cfg_select!` block. However, upstream Zed `v1.30.2` has **no** `crates/gpui_android` crate and **no** `target_os = "android"` arm in `gpui_platform`.

---

## 2. Primary-Source API & Dependency Gap Analysis

### 2.1 `gpui_platform::current_platform` dispatch
In Zed `v1.30.2` (`crates/gpui_platform/src/gpui_platform.rs`), `current_platform(headless: bool) -> Rc<dyn Platform>` only matches:
- `target_os = "ios" => gpui_ios::current_platform(headless)`
- `target_os = "macos" => Rc::new(gpui_macos::MacPlatform::new(headless))`
- `target_os = "windows" => Rc::new(gpui_windows::WindowsPlatform::new(headless)...)`
- `any(target_os = "linux", target_os = "freebsd") => gpui_linux::current_platform(headless)`
- `target_family = "wasm" => Rc::new(gpui_web::WebPlatform::new_with_backend(...))`

There is no `target_os = "android"` arm.

### 2.2 Renderer & Text Stack Compatibility (`gpui_wgpu` `v1.30.2`)
- **Zed `v1.30.2` `gpui_wgpu`**: Uses `cosmic-text = "0.19.0"`, `swash`, `etagere`, and `wgpu` with `vulkan` + `gles` backends; `font-kit` is already feature-gated (`optional = true`) so Android can avoid desktop Fontconfig (`font-kit`).
- **Emulator / Driver Risk**: As established in `platforms/mobile/vendor/gpui-pre-wgpu-0.3.6`, SwiftShader Vulkan in Android Emulator (`37.2.13` / Android 35 x86_64 KVM) fails with `SPIR-V ERROR: 0:0 Invalid source language operand: 10` unless GLES backend selection (`Backends::GL`) is used under software/emulator environments. An official `gpui_android` crate must support runtime or feature-based backend preference (`Vulkan` on physical devices, `GLES` fallback on emulators).

### 2.3 Required `gpui_android` Crate Surface (Zed `v1.30.2`)
Compare `gpui-mobile` (`src/android/{mod,jni,host,platform,window,display,dispatcher,frame_source,keyboard,text_input}.rs`) with Zed `v1.30.2` `gpui_ios`:

| Component | `gpui-mobile` (`gpui-pre 0.3.6`) | Required for Zed `v1.30.2` `gpui_android` |
|---|---|---|
| Entry & Event Loop | `android-activity = "0.6"` (`native-activity`), `gpui_android_main()` spawned thread + NDK `ALooper` / `AChoreographer` | `android-activity` (prefer `game-activity` or `native-activity` bridge) polling `PollEvent::Main(MainEvent::...)` and waking `ForegroundExecutor` via `ALooper_wake` |
| `gpui::Platform` trait | `gpui-pre = "=0.3.6"` `Platform` | Align method signatures to Zed `v1.30.2` `gpui::Platform` (including `Capabilities`, `WindowOptions`, executor spawning, clipboard/text system) |
| `gpui::PlatformWindow` | Wraps `ndk::native_window::NativeWindow` + `WgpuRenderer` (`gpui-pre-wgpu 0.3.6`) | Wrap `NativeWindow` lifecycle (`InitWindow` / `WindowResized` / `TermWindow` surface suspend/resume) + Zed `v1.30.2` `gpui_wgpu::WgpuRenderer` |
| `gpui::PlatformDisplay` | `AndroidDisplay` backed by `NativeWindow` + DPI scale (`AConfiguration_getDensity`) | Map `NativeWindow` dimensions + density to Zed `v1.30.2` `PlatformDisplay` & `Bounds<Pixels>` |
| Frame Pacing | `AChoreographer_postFrameCallback` (`frame_source.rs`) driving `request_frame_callback` | Wire `AChoreographer` callback to Zed `v1.30.2` `PlatformWindow::on_request_frame` (analogous to `CADisplayLink` in `gpui_ios`) |
| Text System | `cosmic-text` via `gpui-pre-wgpu` | Reuse `gpui_wgpu::CosmicTextSystem` without `font-kit` |
| Soft Keyboard & IME | `GpuiActivity.java` JNI bridge + `text_input.rs` | JNI/NDK `InputConnection` + `on_input` mapping to Zed `v1.30.2` `PlatformInput` / `InputHandler` |

---

## 3. Porting Cost & Boundary Policy

1. **Estimated Porting Scope**: ~1,800–2,500 LOC of Rust (`crates/gpui_android`) + minimal `AndroidManifest` / `Activity` Kotlin/Java IME glue + a 1-line `target_os = "android"` arm in `gpui_platform` + backend fallback option in `gpui_wgpu`.
2. **Compatibility Acceptance Boundary**:
   - Until `gpui_android` exists on Zed `v1.30.2`, Android **must not** be reported as sharing the same GPUI core implementation as Linux/Windows/macOS/Web/iOS.
   - Android CI builds both Rust (`--release --lib`) and Android Gradle (`:app:assembleRelease` signed with ephemeral CI Release keystore, `android:debuggable="false"`), and records `gpui_backend: "gpui-mobile-gpui-pre-0.3.6-android-gles-only"` alongside full build provenance in every metrics JSON.
