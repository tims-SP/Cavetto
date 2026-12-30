"""A CPU raster result must never satisfy the Vulkan compositor lane."""
from importlib import import_module
import io
import json
from pathlib import Path
import sys
import unittest
from unittest.mock import patch
import zipfile

from PIL import Image

from tools.verify_core_targets import check_cpu_effects, digest, verify_cpu_capture


with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1] / "e2e"), *sys.path]):
    x11 = import_module("run-xvfb-e2e")


class CompositorPath(unittest.TestCase):
    def test_independent_rune_captures_before_and_after_xtest(self):
        source = Path(__file__).resolve().parents[2] / "docs/evidence/rune-linux-2026-12-19/effects"
        for path in ("cpu", "gpu"):
            snapshot = json.loads((source / f"{path}.json").read_text())
            x11.validate_effect_stats(snapshot["render"], path)
            self.assertNotEqual(snapshot["artifacts"]["before"], snapshot["artifacts"]["after"])
            for frame, receipt in (("before", "samples"), ("after", "after_samples")):
                image = source / f"{path}-{frame}.png"
                self.assertEqual(digest(image.read_bytes()), snapshot["artifacts"][frame])
                measured = x11.check_effect_pixels(image, snapshot["boxes"])
                self.assertEqual(json.loads(json.dumps(measured)), snapshot[receipt])

    def test_blur_requires_neutral_seams_and_preserved_fields(self):
        source = Path(__file__).resolve().parents[2] / "docs/evidence/rune-linux-2026-12-19/effects"
        boxes = json.loads((source / "cpu.json").read_text())["boxes"]
        with Image.open(source / "cpu-before.png") as image:
            original = image.convert("RGB")
        for name in ("content-blur-auto", "backdrop-stage"):
            box = boxes[name]
            y = round(box["y"] + box["height"] / 2)
            for side in (-1, 1):
                # Keep mean seam intensity or sufficient far contrast.
                for offset, error in ((3, "seam chroma"), (28, "field")):
                    with self.subTest(layer=name, side=side, damage=error):
                        frame = original.copy()
                        x = round(box["x"] + box["width"] / 2 + side * offset)
                        r, g, b = frame.getpixel((x, y))
                        if offset == 3:
                            color = (r + 32, g - 32, b)
                        else:
                            color = tuple(c - side * 40 for c in (r, g, b))
                        frame.paste(color, (x - 1, y - 2, x + 2, y + 3))
                        data = io.BytesIO()
                        frame.save(data, format="PNG")
                        data.seek(0)
                        with self.assertRaisesRegex(AssertionError, error):
                            x11.check_effect_pixels(data, boxes)

    def test_offline_gate_replays_pixels_and_rejects_stale_or_relabelled_captures(self):
        source = Path(__file__).resolve().parents[2] / "docs/evidence/rune-linux-2026-12-19/effects"
        base = "linux-x86_64-uikit-"
        raw = (source / (base + "compositor.png")).read_bytes()
        suite = json.loads((source / (base + "full.json")).read_text())
        self.assertEqual(verify_cpu_capture(suite, raw)["steps"], 20)
        with zipfile.ZipFile(io.BytesIO(), mode="w") as archive:
            archive.writestr("effects-cpu/" + base + "full.json", json.dumps(suite))
            # A local run has no CI source identity and cannot satisfy the CI gate.
            with self.assertRaisesRegex(ValueError, "wrong X11 CPU run"):
                check_cpu_effects(archive, "0" * 40)

        with zipfile.ZipFile(io.BytesIO(), mode="w") as archive:
            archive.writestr("effects-cpu/" + base + "full.json",
                             json.dumps(dict(suite, commit_sha="0" * 40)))
            with self.assertRaisesRegex(ValueError, "forced CPU"):
                check_cpu_effects(archive, "0" * 40)

        effect = suite["os_smoke"]["compositor_e2e"]
        stale = effect["render_stats"]
        for changes in (dict(frame_capture_ok=False), dict(effects_frame=stale),
                        dict(host_benchmark=dict(suite["host_benchmark"], confirmed_frames=[]))):
            with self.assertRaises(ValueError):
                verify_cpu_capture({**suite, **changes}, raw)
        for damage in (dict(screenshot={"sha256": "0"*64}), dict(samples={}), dict(rotated_hit_verified=False),
                       dict(requested_renderer="auto"), dict(requested_renderer="gpu")):
            smoke = dict(suite["os_smoke"], compositor_e2e={**effect, **damage})
            with self.assertRaises(ValueError):
                verify_cpu_capture(dict(suite, os_smoke=smoke), raw)

    def test_actual_software_cpu_selection_is_not_the_forced_cpu_lane(self):
        source = Path(__file__).resolve().parents[2] / "docs/evidence/rune-linux-2026-12-19/effects/selection"
        base = "linux-x86_64-uikit-"
        image = source / (base + "compositor.png")
        suite = json.loads((source / (base + "full.json")).read_text())
        effect = suite["os_smoke"]["compositor_e2e"]
        self.assertEqual(effect["requested_renderer"], "auto")
        self.assertEqual(digest(image.read_bytes()), effect["screenshot"]["sha256"])
        self.assertEqual(json.loads(json.dumps(x11.check_effect_pixels(image, effect["sample_bounds"]))),
                         effect["samples"])
        drawn = effect["drawn_renderers"]
        self.assertEqual(drawn[0], x11.verify_compositor(effect["render_stats"], "auto"))
        self.assertEqual([f["tier"] for f in drawn], ["SoftwareCpu"] * 3)
        self.assertLess(drawn[0]["drawn_frames"], drawn[1]["drawn_frames"])
        self.assertLess(drawn[1]["drawn_frames"], drawn[2]["drawn_frames"])
        with self.assertRaisesRegex(ValueError, "forced CPU"):
            verify_cpu_capture(suite, image.read_bytes())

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

    def test_auto_uses_the_real_path_without_counting_it_as_a_forced_renderer(self):
        env = dict(DISPLAY=":12", VK_DRIVER_FILES="/mesa.json",
                   RUNE_CPU_FIRST="only", RUNE_GPU_BACKEND="wgpu",
                   WGPU_BACKEND="vulkan", WGPU_ADAPTER_NAME="forced")
        self.assertEqual(x11.compositor_env(env, "auto"),
                         dict(DISPLAY=":12", VK_DRIVER_FILES="/mesa.json"))
        self.assertEqual(env["RUNE_CPU_FIRST"], "only")
        for mode, tier, cpu in (("gpu", "SoftwareGpu", 0), ("cpu", "SoftwareCpu", 1)):
            path = dict(renderer=mode, tier=tier, omitted_content_blurs=0, cpu_content_blurs=cpu)
            stats = dict(backend="rune", render_path=path, drawn_frames=4, drawn_content_blur_nodes=1,
                         drawn_backdrop_blur_nodes=1, drawn_group_opacity_nodes=3)
            self.assertEqual(x11.verify_compositor(stats, "auto"),
                             dict(renderer=mode, tier=tier, drawn_frames=4))
            with self.assertRaises(AssertionError):
                x11.verify_compositor(stats, "gpu" if cpu else "cpu")
            for invalid in (dict(renderer="auto"), dict(omitted_content_blurs=1)):
                with self.assertRaises(AssertionError):
                    x11.verify_compositor(dict(stats, render_path={**path, **invalid}), "auto")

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
