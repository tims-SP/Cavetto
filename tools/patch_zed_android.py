#!/usr/bin/env python3
"""Minimal Zed v1.30.2 patch wiring official-style crates/cavetto-gpui-android-backend and Android gpui_wgpu support."""
from pathlib import Path
import sys


def patch_wgpu_context(path: Path) -> bool:
    src = path.read_text(encoding="utf-8")
    changed = False

    old_inst = """    #[cfg(not(target_family = "wasm"))]
    pub fn instance(display: Option<Box<dyn wgpu::wgt::WgpuHasDisplayHandle>>) -> wgpu::Instance {
        wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN | wgpu::Backends::GL,
            flags: wgpu::InstanceFlags::default(),
            backend_options: wgpu::BackendOptions::default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            display,
        })
    }"""
    new_inst = old_inst + """

    #[cfg(not(target_family = "wasm"))]
    pub fn instance_with_backends(
        display: Option<Box<dyn wgpu::wgt::WgpuHasDisplayHandle>>,
        backends: wgpu::Backends,
    ) -> wgpu::Instance {
        wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            flags: wgpu::InstanceFlags::default(),
            backend_options: wgpu::BackendOptions::default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            display,
        })
    }"""
    if "pub fn instance_with_backends(" not in src:
        assert old_inst in src, f"instance() block not found in {path}"
        src = src.replace(old_inst, new_inst, 1)
        changed = True

    old_sel = """            if reject_software && info.device_type == wgpu::DeviceType::Cpu {
                log::info!(
                    "Skipping software renderer: {} ({:?})",
                    info.name,
                    info.backend
                );
                continue;
            }"""
    new_sel = old_sel + """

            if cfg!(target_os = "android")
                && info.backend == wgpu::Backend::Vulkan
                && info.name.to_ascii_lowercase().contains("swiftshader")
            {
                log::info!(
                    "Skipping Android SwiftShader Vulkan adapter in favor of GLES fallback: {}",
                    info.name
                );
                continue;
            }"""
    if "Skipping Android SwiftShader Vulkan adapter" not in src:
        assert old_sel in src, f"select_adapter_and_device block not found in {path}"
        src = src.replace(old_sel, new_sel, 1)
        changed = True

    old_limits = """        #[cfg(not(target_family = "wasm"))]
        let required_limits = wgpu::Limits::downlevel_defaults()
            .using_resolution(adapter.limits())
            .using_alignment(adapter.limits());"""
    new_limits = """        #[cfg(not(target_family = "wasm"))]
        let required_limits = if adapter.get_info().backend == wgpu::Backend::Gl {
            wgpu::Limits::downlevel_webgl2_defaults()
                .using_resolution(adapter.limits())
                .using_alignment(adapter.limits())
        } else {
            wgpu::Limits::downlevel_defaults()
                .using_resolution(adapter.limits())
                .using_alignment(adapter.limits())
        };"""
    if new_limits not in src:
        assert old_limits in src, f"create_device required_limits block not found in {path}"
        src = src.replace(old_limits, new_limits, 1)
        changed = True

    old_fmt = """        #[cfg(target_family = "wasm")]
        if adapter.get_info().backend == wgpu::Backend::Gl"""
    new_fmt = """        #[cfg(any(target_family = "wasm", target_os = "android"))]
        if adapter.get_info().backend == wgpu::Backend::Gl"""
    if new_fmt not in src:
        assert old_fmt in src, f"select_color_texture_format block not found in {path}"
        src = src.replace(old_fmt, new_fmt, 1)
        changed = True

    old_webgl_orig = """    pub fn uses_webgl_instance_data(&self) -> bool {
        matches!(self.backend, WgpuBackend::Gl) && cfg!(target_family = "wasm")
    }"""
    old_webgl_prev = """    pub fn uses_webgl_instance_data(&self) -> bool {
        matches!(self.backend, WgpuBackend::Gl)
            && (cfg!(target_family = "wasm")
                || self.adapter.limits().max_storage_buffers_per_shader_stage == 0)
    }"""
    new_webgl = """    pub fn uses_webgl_instance_data(&self) -> bool {
        matches!(
            self.backend,
            WgpuBackend::Gl | WgpuBackend::Native(wgpu::Backend::Gl)
        ) && (cfg!(target_family = "wasm")
            || cfg!(target_os = "android")
            || self.adapter.limits().max_storage_buffers_per_shader_stage == 0)
    }"""
    if "WgpuBackend::Native(wgpu::Backend::Gl)" not in src:
        if old_webgl_prev in src:
            src = src.replace(old_webgl_prev, new_webgl, 1)
        else:
            assert old_webgl_orig in src, f"uses_webgl_instance_data block not found in {path}"
            src = src.replace(old_webgl_orig, new_webgl, 1)
        changed = True

    if changed:
        path.write_text(src, encoding="utf-8")
    return changed


def patch_wgpu_renderer(path: Path) -> bool:
    src = path.read_text(encoding="utf-8")
    if "pub fn new_with_backends<" in src:
        return False
    old = """    #[cfg(not(target_family = "wasm"))]
    pub fn new<W>(
        gpu_context: GpuContext,
        window: &W,
        config: WgpuSurfaceConfig,
        compositor_gpu: Option<CompositorGpuHint>,
    ) -> anyhow::Result<Self>
    where
        W: HasWindowHandle + HasDisplayHandle + std::fmt::Debug + Send + Sync + Clone + 'static,
    {
        let window_handle = window
            .window_handle()
            .map_err(|e| anyhow::anyhow!("Failed to get window handle: {e}"))?;

        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            // Fall back to the display handle already provided via InstanceDescriptor::display.
            raw_display_handle: None,
            raw_window_handle: window_handle.as_raw(),
        };

        // Use the existing context's instance if available, otherwise create a new one.
        // The surface must be created with the same instance that will be used for
        // adapter selection, otherwise wgpu will panic.
        let instance = gpu_context
            .borrow()
            .as_ref()
            .map(|ctx| ctx.instance.clone())
            .unwrap_or_else(|| WgpuContext::instance(Some(Box::new(window.clone()))));"""

    new = """    #[cfg(not(target_family = "wasm"))]
    pub fn new<W>(
        gpu_context: GpuContext,
        window: &W,
        config: WgpuSurfaceConfig,
        compositor_gpu: Option<CompositorGpuHint>,
    ) -> anyhow::Result<Self>
    where
        W: HasWindowHandle + HasDisplayHandle + std::fmt::Debug + Send + Sync + Clone + 'static,
    {
        Self::new_with_backends(
            gpu_context,
            window,
            config,
            compositor_gpu,
            wgpu::Backends::VULKAN | wgpu::Backends::GL,
        )
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn new_with_backends<W>(
        gpu_context: GpuContext,
        window: &W,
        config: WgpuSurfaceConfig,
        compositor_gpu: Option<CompositorGpuHint>,
        backends: wgpu::Backends,
    ) -> anyhow::Result<Self>
    where
        W: HasWindowHandle + HasDisplayHandle + std::fmt::Debug + Send + Sync + Clone + 'static,
    {
        let window_handle = window
            .window_handle()
            .map_err(|e| anyhow::anyhow!("Failed to get window handle: {e}"))?;

        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            // Fall back to the display handle already provided via InstanceDescriptor::display.
            raw_display_handle: None,
            raw_window_handle: window_handle.as_raw(),
        };

        // Use the existing context's instance if available, otherwise create a new one.
        // The surface must be created with the same instance that will be used for
        // adapter selection, otherwise wgpu will panic.
        let instance = gpu_context
            .borrow()
            .as_ref()
            .map(|ctx| ctx.instance.clone())
            .unwrap_or_else(|| {
                WgpuContext::instance_with_backends(Some(Box::new(window.clone())), backends)
            });"""
    assert old in src, f"WgpuRenderer::new block not found in {path}"
    path.write_text(src.replace(old, new, 1), encoding="utf-8")
    return True


def patch_gpui_platform_cargo(path: Path) -> bool:
    src = path.read_text(encoding="utf-8")
    if "cavetto-gpui-android-backend" in src:
        return False
    dep = "\n[target.'cfg(target_os = \"android\")'.dependencies]\ncavetto-gpui-android-backend = { path = \"../../../crates/cavetto-gpui-android-backend\" }\n"
    path.write_text(src + dep, encoding="utf-8")
    return True


def patch_gpui_platform_rs(path: Path) -> bool:
    src = path.read_text(encoding="utf-8")
    if 'target_os = "android"' in src:
        return False
    old = '        target_os = "ios" => gpui_ios::current_platform(headless),'
    new = (
        '        target_os = "ios" => gpui_ios::current_platform(headless),\n'
        '        target_os = "android" => cavetto_gpui_android_backend::current_platform(headless),'
    )
    assert old in src, f"ios current_platform arm not found in {path}"
    path.write_text(src.replace(old, new, 1), encoding="utf-8")
    return True


def main() -> None:
    zed_root = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(".zed-source")
    c1 = patch_wgpu_context(zed_root / "crates/gpui_wgpu/src/wgpu_context.rs")
    c2 = patch_wgpu_renderer(zed_root / "crates/gpui_wgpu/src/wgpu_renderer.rs")
    c3 = patch_gpui_platform_cargo(zed_root / "crates/gpui_platform/Cargo.toml")
    c4 = patch_gpui_platform_rs(zed_root / "crates/gpui_platform/src/gpui_platform.rs")
    print(
        f"GPUI_ANDROID_PATCH_OK:wgpu_ctx={c1}:wgpu_ren={c2}:plat_toml={c3}:plat_rs={c4}"
    )


if __name__ == "__main__":
    main()
