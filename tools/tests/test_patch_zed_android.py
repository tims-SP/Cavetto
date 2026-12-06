import shutil
import tempfile
import unittest
from pathlib import Path

from tools import patch_zed_android


class TestPatchZedAndroid(unittest.TestCase):
    def test_patch_zed_android_is_idempotent(self):
        zed_src = Path(".zed-source")
        if not zed_src.is_dir():
            self.skipTest(".zed-source not checked out locally")

        with tempfile.TemporaryDirectory() as td:
            root = Path(td) / ".zed-source"
            for rel in (
                "crates/gpui_wgpu/src/wgpu_context.rs",
                "crates/gpui_wgpu/src/wgpu_renderer.rs",
                "crates/gpui_platform/Cargo.toml",
                "crates/gpui_platform/src/gpui_platform.rs",
            ):
                dst = root / rel
                dst.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(zed_src / rel, dst)

            c1 = patch_zed_android.patch_wgpu_context(root / "crates/gpui_wgpu/src/wgpu_context.rs")
            c2 = patch_zed_android.patch_wgpu_renderer(root / "crates/gpui_wgpu/src/wgpu_renderer.rs")
            c3 = patch_zed_android.patch_gpui_platform_cargo(root / "crates/gpui_platform/Cargo.toml")
            c4 = patch_zed_android.patch_gpui_platform_rs(root / "crates/gpui_platform/src/gpui_platform.rs")

            # Verify expected markers exist after patching
            ctx_src = (root / "crates/gpui_wgpu/src/wgpu_context.rs").read_text(encoding="utf-8")
            self.assertIn("pub fn instance_with_backends(", ctx_src)
            self.assertIn("max_storage_buffers_per_shader_stage == 0", ctx_src)
            self.assertIn("Skipping Android SwiftShader Vulkan adapter", ctx_src)

            ren_src = (root / "crates/gpui_wgpu/src/wgpu_renderer.rs").read_text(encoding="utf-8")
            self.assertIn("pub fn new_with_backends<", ren_src)

            plat_toml = (root / "crates/gpui_platform/Cargo.toml").read_text(encoding="utf-8")
            self.assertIn("cavetto-gpui-android-backend", plat_toml)

            plat_rs = (root / "crates/gpui_platform/src/gpui_platform.rs").read_text(encoding="utf-8")
            self.assertIn('target_os = "android" => cavetto_gpui_android_backend::current_platform(headless)', plat_rs)

            # Second pass must be a strict no-op
            self.assertFalse(patch_zed_android.patch_wgpu_context(root / "crates/gpui_wgpu/src/wgpu_context.rs"))
            self.assertFalse(patch_zed_android.patch_wgpu_renderer(root / "crates/gpui_wgpu/src/wgpu_renderer.rs"))
            self.assertFalse(patch_zed_android.patch_gpui_platform_cargo(root / "crates/gpui_platform/Cargo.toml"))
            self.assertFalse(patch_zed_android.patch_gpui_platform_rs(root / "crates/gpui_platform/src/gpui_platform.rs"))
            _ = (c1, c2, c3, c4)


if __name__ == "__main__":
    unittest.main()
