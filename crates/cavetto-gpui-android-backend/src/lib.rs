//! Spec: docs/specs/gpui-backend.md (CON-ANDROID-GPUI, CTR-MATRIX-SPEC-V1, CTR-UI-BACKEND-ARCH)
//! Official-shaped Android platform backend for Zed GPUI (`v1.30.2`).
//!
//! Uses `android-activity` (`NativeActivity`), `ndk::native_window::NativeWindow`,
//! and Zed's upstream `gpui_wgpu` (`WgpuRenderer` + `CosmicTextSystem`) with runtime
//! Vulkan-first / GLES-fallback selection and `AppLifecyclePhase` support.

#[cfg(target_os = "android")]
mod android;

#[cfg(target_os = "android")]
pub use android::{
    AndroidPlatform,
    AndroidWindow,
    android_app,
    current_platform,
    dispatcher,
    display,
    platform,
    set_android_app,
    window,
};

#[cfg(not(target_os = "android"))]
pub fn host_stub_info() -> &'static str {
    "cavetto_gpui_android_backend-zed-v1.30.2"
}

#[cfg(test)]
mod tests {
    #[test]
    fn crate_identity_matches_zed_v1_30_2() {
        #[cfg(not(target_os = "android"))]
        assert_eq!(super::host_stub_info(), "cavetto_gpui_android_backend-zed-v1.30.2");
    }
}
