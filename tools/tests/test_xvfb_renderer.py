"""A CPU raster result must never satisfy the Vulkan compositor lane."""
from importlib import import_module
from pathlib import Path
import sys
import unittest
from unittest.mock import patch


with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1] / "e2e"), *sys.path]):
    x11 = import_module("run-xvfb-e2e")


class CompositorPath(unittest.TestCase):
    def test_launcher_selects_the_requested_backend_without_mutating_the_parent(self):
        env = {"DISPLAY": ":12", "VK_DRIVER_FILES": "/mesa.json"}
        cpu = x11.compositor_env(env, "cpu")
        gpu = x11.compositor_env(env, "gpu")
        self.assertEqual(cpu["DISPLAY"], env["DISPLAY"])
        self.assertEqual(cpu["RUNE_CPU_FIRST"], "only")
        self.assertEqual(cpu["VK_DRIVER_FILES"], "/dev/null")
        self.assertEqual(cpu["VK_ICD_FILENAMES"], "/dev/null")
        self.assertEqual(gpu["RUNE_CPU_FIRST"], "0")
        self.assertEqual(gpu["WGPU_BACKEND"], "vulkan")
        self.assertEqual(gpu["VK_DRIVER_FILES"], "/mesa.json")
        self.assertNotIn("RUNE_CPU_FIRST", env)
        with self.assertRaises(ValueError):
            x11.compositor_env(env, "unknown")

    def test_rejects_relabelled_paths_and_unpainted_layers(self):
        for renderer, fallback in (("cpu", 1), ("gpu", 0)):
            path = dict(renderer=renderer, omitted_content_blurs=0, cpu_content_blurs=fallback)
            stats = dict(backend="rune", render_path=path, drawn_frames=4, drawn_content_blur_nodes=1,
                         drawn_backdrop_blur_nodes=1, drawn_group_opacity_nodes=3)
            x11.validate_effect_stats(stats, renderer)
            for field in ("drawn_frames", "drawn_content_blur_nodes", "drawn_backdrop_blur_nodes",
                          "drawn_group_opacity_nodes"):
                with self.subTest(field=field, renderer=renderer), self.assertRaises(AssertionError):
                    x11.validate_effect_stats({**stats, field: 0}, renderer)
            for replacement in ({"renderer": "cpu" if renderer == "gpu" else "gpu"},
                                {"omitted_content_blurs": 1}, {"cpu_content_blurs": 1 - fallback}):
                with self.subTest(path=replacement), self.assertRaises(AssertionError):
                    x11.validate_effect_stats(dict(stats, render_path={**path, **replacement}), renderer)
