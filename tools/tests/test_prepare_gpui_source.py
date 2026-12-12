#!/usr/bin/env python3
"""Tests for tools/prepare_gpui_source.py and tools/upstream/gpui.toml (G0)."""
from __future__ import annotations

from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

TOOLS_DIR = Path(__file__).resolve().parent.parent
if str(TOOLS_DIR) not in sys.path:
    sys.path.insert(0, str(TOOLS_DIR))

import prepare_gpui_source as pgs

REPO_ROOT = TOOLS_DIR.parent


def _init_git_tree(root: Path, files: dict[str, str]) -> str:
    for rel, content in files.items():
        p = root / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(content, encoding="utf-8")
    subprocess.check_call(["git", "-C", str(root), "init"], stdout=subprocess.DEVNULL)
    subprocess.check_call(
        ["git", "-C", str(root), "config", "user.email", "test@cavetto.local"],
        stdout=subprocess.DEVNULL,
    )
    subprocess.check_call(
        ["git", "-C", str(root), "config", "user.name", "Cavetto Test"],
        stdout=subprocess.DEVNULL,
    )
    subprocess.check_call(["git", "-C", str(root), "add", "."], stdout=subprocess.DEVNULL)
    subprocess.check_call(
        ["git", "-C", str(root), "commit", "-m", "synthetic zed tree"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    return subprocess.check_output(
        ["git", "-C", str(root), "rev-parse", "HEAD"], text=True
    ).strip()


def _synthetic_zed_files() -> dict[str, str]:
    return {
        "crates/gpui_wgpu/src/wgpu_context.rs": """    #[cfg(not(target_family = "wasm"))]
    pub fn instance(display: Option<Box<dyn wgpu::wgt::WgpuHasDisplayHandle>>) -> wgpu::Instance {
        wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN | wgpu::Backends::GL,
            flags: wgpu::InstanceFlags::default(),
            backend_options: wgpu::BackendOptions::default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            display,
        })
    }
            if reject_software && info.device_type == wgpu::DeviceType::Cpu {
                log::info!(
                    "Skipping software renderer: {} ({:?})",
                    info.name,
                    info.backend
                );
                continue;
            }
        #[cfg(not(target_family = "wasm"))]
        let required_limits = wgpu::Limits::downlevel_defaults()
            .using_resolution(adapter.limits())
            .using_alignment(adapter.limits());
        #[cfg(target_family = "wasm")]
        if adapter.get_info().backend == wgpu::Backend::Gl
    pub fn uses_webgl_instance_data(&self) -> bool {
        matches!(self.backend, WgpuBackend::Gl) && cfg!(target_family = "wasm")
    }
""",
        "crates/gpui_wgpu/src/wgpu_renderer.rs": """    #[cfg(not(target_family = "wasm"))]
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
            .unwrap_or_else(|| WgpuContext::instance(Some(Box::new(window.clone()))));
""",
        "crates/gpui_platform/Cargo.toml": """[target.'cfg(target_os = "ios")'.dependencies]
gpui_ios = { workspace = true }
""",
        "crates/gpui_platform/src/gpui_platform.rs": """        target_os = "ios" => gpui_ios::current_platform(headless),
""",
        "crates/gpui_macos/src/window.rs": """let metal_frames = MetalFrameSource::is_available().then(Rc::<MetalFrames>::default);
""",
    }


def _write_temp_manifest(path: Path, commit: str) -> None:
    path.write_text(
        f'''schema = "cavetto-upstream-gpui-manifest/v1"
repository = "https://github.com/zed-industries/zed"
tag = "v1.30.2"
commit = "{commit}"
checkout_dir = ".zed-source"

[profiles]
base = []
android = ["android"]
macos-ci = ["macos-ci"]

[[patches]]
id = "android"
role = "platform-integration"
target_sha = "{commit}"
script = "tools/patch_zed_android.py"
target_arg = "."
postconditions = [
  {{ path = "crates/gpui_wgpu/src/wgpu_context.rs", contains = "instance_with_backends" }},
  {{ path = "crates/gpui_platform/Cargo.toml", contains = "cavetto-gpui-android-backend" }},
  {{ path = "crates/gpui_platform/src/gpui_platform.rs", contains = "cavetto_gpui_android_backend::current_platform" }},
]

[[patches]]
id = "macos-ci"
role = "ci-environment"
target_sha = "{commit}"
script = "tools/patch_zed_macos.py"
target_arg = "crates/gpui_macos/src/window.rs"
postconditions = [
  {{ path = "crates/gpui_macos/src/window.rs", contains = "GPUI_MACOS_DISABLE_METAL_DISPLAY_LINK" }},
]
''',
        encoding="utf-8",
    )


# The first Cavetto compositor retained the upstream depth code in a dead
# function. Its presence there cannot be used to validate the active encoder.
_METAL_WITHOUT_BATCH_DEPTH = """// cavetto_compositor_v1
pub struct MetalCompositorStats {}
    fn encode_scene_into_target() {
        let mut path_tile_cursor = 0;
        for batch in scene.batches() {
            match batch {
                PrimitiveBatch::Quads(range) => {
                    self.draw_quads(range, instance_bindings, &command_encoder);
                }
                _ => {}
            }
        }
    }

    fn draw_primitives_to_texture() {
        let depth = quad_depth(quad_cursor, depth_scale) as f64;
    }
"""


class TestPrepareGpuiSource(unittest.TestCase):
    def test_metal_compositor_restores_batch_depth_on_existing_checkout(self):
        import patch_zed_compositor as pzc

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            path = root / "crates/gpui_apple/src/metal_renderer.rs"
            path.parent.mkdir(parents=True)
            path.write_text(_METAL_WITHOUT_BATCH_DEPTH)
            manifest = pgs.load_manifest(pgs.DEFAULT_MANIFEST)
            patch = next(p for p in manifest["patches"] if p["id"] == "compositor")
            metal = dict(patch, postconditions=[
                c for c in patch["postconditions"] if c["path"].endswith("metal_renderer.rs")
            ])
            with self.assertRaisesRegex(RuntimeError, "postcondition failed"):
                pgs.verify_postconditions(root, metal)
            self.assertTrue(pzc.patch_metal_renderer(path))
            pgs.verify_postconditions(root, metal)
            result = path.read_text()
            encoder, tail = result.split("    fn draw_primitives_to_texture(")
            self.assertEqual(tail, _METAL_WITHOUT_BATCH_DEPTH.split("    fn draw_primitives_to_texture(")[1])
            self.assertIn("quad_depth(scene_quad_cursor, depth_scale)", encoder)
            self.assertIn("(depth, depth)", encoder)
            self.assertLess(encoder.index("for batch in"), encoder.index("setViewport"))
            self.assertLess(encoder.index("setViewport"), encoder.index("match batch"))
            self.assertLess(encoder.index("scene_quad_cursor +="), encoder.index("self.draw_quads"))
            self.assertFalse(pzc.patch_metal_renderer(path))
            self.assertEqual(path.read_text(), result)
            path.write_text(_METAL_WITHOUT_BATCH_DEPTH.replace("self.draw_quads", "unexpected"))
            with self.assertRaisesRegex(ValueError, "Metal scene quad cursor"):
                pzc.patch_metal_renderer(path)


    def test_canonical_manifest_is_pinned_to_v1_30_2_sha(self):
        manifest = pgs.load_manifest(REPO_ROOT / "tools" / "upstream" / "gpui.toml")
        self.assertEqual(manifest["tag"], "v1.30.2")
        self.assertEqual(
            manifest["commit"], "610ea4b8de1c6e887f03563f067278002f41256e"
        )
        self.assertEqual(
            pgs.resolve_patch_ids(manifest, ["base"]),
            ["segmenter", "compositor"],
        )
        self.assertEqual(
            pgs.resolve_patch_ids(manifest, ["all-runtime"]),
            ["segmenter", "compositor", "android", "macos-ci"],
        )

    def test_rejects_wrong_commit_sha(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            src = t / "zed"
            _init_git_tree(src, _synthetic_zed_files())
            manifest = t / "gpui.toml"
            _write_temp_manifest(manifest, "0" * 40)
            with self.assertRaisesRegex(RuntimeError, "commit mismatch"):
                pgs.apply_and_verify(
                    manifest_path=manifest,
                    source_dir_override=src,
                    profiles=["base"],
                    fetch=False,
                    verify_only=True,
                    repo_root=REPO_ROOT,
                )

    def test_idempotent_patch_profiles_and_verify_only(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            src = t / "zed"
            sha = _init_git_tree(src, _synthetic_zed_files())
            manifest = t / "gpui.toml"
            _write_temp_manifest(manifest, sha)

            # Verify-only fails before patches are applied
            with self.assertRaisesRegex(RuntimeError, "postcondition failed"):
                pgs.apply_and_verify(
                    manifest_path=manifest,
                    source_dir_override=src,
                    profiles=["android", "macos-ci"],
                    fetch=False,
                    verify_only=True,
                    repo_root=REPO_ROOT,
                )

            # First apply succeeds
            res1 = pgs.apply_and_verify(
                manifest_path=manifest,
                source_dir_override=src,
                profiles=["android", "macos-ci"],
                fetch=False,
                verify_only=False,
                repo_root=REPO_ROOT,
            )
            self.assertEqual(res1["patches_verified"], ["android", "macos-ci"])

            # Second apply is idempotent
            res2 = pgs.apply_and_verify(
                manifest_path=manifest,
                source_dir_override=src,
                profiles=["android", "macos-ci"],
                fetch=False,
                verify_only=False,
                repo_root=REPO_ROOT,
            )
            self.assertEqual(res2["patches_verified"], ["android", "macos-ci"])

            # Verify-only passes after patching
            res3 = pgs.apply_and_verify(
                manifest_path=manifest,
                source_dir_override=src,
                profiles=["android", "macos-ci"],
                fetch=False,
                verify_only=True,
                repo_root=REPO_ROOT,
            )
            self.assertTrue(res3["verify_only"])

    def test_segmenter_source_pin(self):
        import patch_zed_segmenter as segmenter
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "Cargo.toml"
            path.write_text(segmenter.ORIGINAL + ' default-features = false }')
            segmenter.patch(path)
            segmenter.patch(path)
            self.assertEqual(path.read_text(), segmenter.PINNED + ' default-features = false }')
            path.write_text("unknown dependency")
            with self.assertRaises(RuntimeError):
                segmenter.patch(path)

    def test_compositor_postcondition_and_marker_idempotence(self):
        import patch_zed_compositor as pzc

        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            src = t / "zed"
            files = {
                "crates/gpui/src/scene.rs": "// unpatched\n",
                "crates/gpui/src/window.rs": "// unpatched\n",
                "crates/gpui_wgpu/src/shaders.wgsl": "// unpatched\n",
                "crates/gpui_wgpu/src/wgpu_renderer.rs": "// unpatched\n",
                "crates/gpui_apple/src/metal_renderer.rs": "// unpatched\n",
                "crates/gpui_windows/src/directx_renderer.rs": "// unpatched\n",
            }
            sha = _init_git_tree(src, files)
            manifest = t / "gpui.toml"
            manifest.write_text(
                f'''schema = "cavetto-upstream-gpui-manifest/v1"
repository = "https://github.com/zed-industries/zed"
tag = "v1.30.2"
commit = "{sha}"
checkout_dir = ".zed-source"

[profiles]
base = ["compositor"]

[[patches]]
id = "compositor"
role = "compositor-effects"
target_sha = "{sha}"
script = "tools/patch_zed_compositor.py"
target_arg = "."
postconditions = [
  {{ path = "crates/gpui/src/scene.rs", contains = "pub struct CompositorLayer" }},
  {{ path = "crates/gpui/src/window.rs", contains = "pub fn paint_compositor_layer" }},
  {{ path = "crates/gpui/src/window.rs", contains = "pub fn with_element_transform" }},
  {{ path = "crates/gpui/src/window.rs", contains = "pub struct HitboxClip" }},
  {{ path = "crates/gpui_wgpu/src/shaders.wgsl", contains = "fn vs_compositor" }},
  {{ path = "crates/gpui_wgpu/src/wgpu_renderer.rs", contains = "pub struct WgpuCompositorStats" }},
]
''',
                encoding="utf-8",
            )

            # Fail closed on missing anchors or missing postconditions
            with self.assertRaises(ValueError):
                pzc.patch_zed_compositor(src)
            with self.assertRaisesRegex(RuntimeError, "postcondition failed"):
                pgs.apply_and_verify(
                    manifest_path=manifest,
                    source_dir_override=src,
                    profiles=["base"],
                    fetch=False,
                    verify_only=True,
                    repo_root=REPO_ROOT,
                )

            # Mark all 6 target files with compositor marker + postconditions -> idempotent & verify passes
            marked_files = {
                "crates/gpui/src/scene.rs": f"// {pzc.MARKER}\npub struct CompositorLayer {{}}\n",
                "crates/gpui/src/window.rs": f"// {pzc.MARKER}\npub fn paint_compositor_layer() {{}}\npub fn with_element_transform() {{}}\npub struct HitboxClip {{}}\n",
                "crates/gpui_wgpu/src/shaders.wgsl": f"// {pzc.MARKER}\nfn vs_compositor() {{}}\n",
                "crates/gpui_wgpu/src/wgpu_renderer.rs": f"// {pzc.MARKER}\npub struct WgpuCompositorStats {{}}\n",
                "crates/gpui_apple/src/metal_renderer.rs": pzc._metal_batch_depth(_METAL_WITHOUT_BATCH_DEPTH),
                "crates/gpui_windows/src/directx_renderer.rs": f"// {pzc.MARKER}\n",
            }
            for rel, body in marked_files.items():
                (src / rel).write_text(body, encoding="utf-8")

            self.assertFalse(pzc.patch_zed_compositor(src))
            res = pgs.apply_and_verify(
                manifest_path=manifest,
                source_dir_override=src,
                profiles=["base"],
                fetch=False,
                verify_only=False,
                repo_root=REPO_ROOT,
            )
            self.assertEqual(res["patches_verified"], ["compositor"])
            self.assertEqual(res["patches_executed"], ["compositor"])


if __name__ == "__main__":
    unittest.main()
