"""Adversarial frames for the 1x UI Kit CPU blur cycle."""
from io import BytesIO
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock

from PIL import Image

from tools.e2e.effect_pixels import EffectSamples, check_blur_step, measure_blur_cycle


class BlurCycle(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        folder = Path(__file__).resolve().parents[2] / "docs/evidence/rune-linux-2026-12-19/effects"
        name = "linux-x86_64-uikit-"
        data = json.loads((folder / (name + "full.json")).read_text())
        sample = data["os_smoke"]["compositor_e2e"]
        cls.control = EffectSamples(folder / (name + "compositor.png"), sample["sample_bounds"])
        cls.previous = sample["render_stats"]

    def capture(self, enabled, swapped):
        image = self.control.frame.copy()
        panel = self.control.bounds["content-blur-auto"]
        x, y = round(panel["x"]), round(panel["y"])
        width, height = round(panel["width"]), round(panel["height"])
        origin = self.control.bounds["content-blur-auto" if enabled else "crisp-sibling"]
        a, b = round(origin["x"]), round(origin["y"])
        content = image.crop((a, b, a + width, b + height))
        if swapped:
            content = content.transpose(Image.Transpose.FLIP_LEFT_RIGHT)
        image.paste(content, (x, y))
        stats = {**self.previous, "revision": self.previous["revision"] + 1,
                 "drawn_frames": self.previous["drawn_frames"] + 1,
                 "drawn_content_blur_nodes": int(enabled),
                 "render_path": {**self.previous["render_path"], "cpu_content_blurs": int(enabled)}}
        return image, stats

    def check(self, image, stats, enabled=True, swapped=False):
        png = BytesIO()
        image.save(png, format="PNG")
        return check_blur_step(self.control, self.previous, stats, png, enabled, swapped)

    def test_fresh_blur_and_unfiltered_complements(self):
        for enabled in (True, False):
            for swapped in (True, False):
                with self.subTest(enabled=enabled, swapped=swapped):
                    result = self.check(*self.capture(enabled, swapped), enabled, swapped)
                    self.assertEqual(result["near"] < 0, swapped)
                    self.assertEqual(abs(result["near"]) < 160, enabled)

    def test_stale_pixels_cannot_pass_with_new_counts(self):
        for enabled, swapped in ((False, False), (True, True), (False, True)):
            with self.subTest(enabled=enabled, swapped=swapped):
                _, stats = self.capture(enabled, swapped)
                with self.assertRaisesRegex(AssertionError, "content-blur-auto"):
                    self.check(self.control.frame, stats, enabled, swapped)

    def test_cycle_checks_its_own_blur_control_before_input(self):
        with TemporaryDirectory() as folder:
            path = Path(folder) / "sharp.png"
            unfiltered, _ = self.capture(False, False)
            unfiltered.save(path)
            capture = Mock(side_effect=RuntimeError("input before validating the control"))
            with self.assertRaisesRegex(AssertionError, "content-blur-auto"):
                measure_blur_cycle(path, self.control.bounds, self.previous, capture)
            capture.assert_not_called()

    def test_cycle_toggles_twice_for_each_color_order_and_stops_at_stale_frame(self):
        order = [(False, False), (True, False), (True, True), (False, True), (True, True), (True, False)]
        with TemporaryDirectory() as folder:
            path = Path(folder) / "control.png"
            self.control.frame.save(path)
            bounds = {k: v for k, v in self.control.bounds.items() if k != "transform-stage"}
            calls = []
            def capture(target, label, index):
                calls.append((target, label, index))
                image, stats = self.capture(*order[index - 1])
                stats["revision"] += index - 1
                stats["drawn_frames"] += index - 1
                target_path = path.with_name(f"step-{index}.png")
                image.save(target_path)
                return target_path, stats

            steps = measure_blur_cycle(path, bounds, self.previous, capture)
            self.assertEqual([entry[2] for entry in calls], list(range(1, 7)))
            self.assertEqual([entry[0] for entry in calls],
                             ["compositor-toggle-blur", "compositor-toggle-blur", "compositor-swap-colors"] * 2)
            self.assertEqual([entry[1] for entry in calls], [
                "Sharp · Dark first", "Blur 6 · Dark first", "Blur 6 · Light first",
                "Sharp · Light first", "Blur 6 · Light first", "Blur 6 · Dark first"])
            self.assertEqual(len({step["file"] for step in steps}), 6)
            self.assertEqual(steps[-1]["samples"], steps[1]["samples"])
            self.assertNotEqual(steps[0]["samples"], steps[1]["samples"])

            def stale(target, label, index):
                image, stats = capture(target, label, index)
                if index == 3:
                    stats["drawn_frames"] -= 1
                return image, stats

            calls.clear()
            with self.assertRaisesRegex(AssertionError, "drawn_frames"):
                measure_blur_cycle(path, bounds, self.previous, stale)
            self.assertEqual(len(calls), 3)

    def test_a_wider_filter_and_polluted_neighbors_are_rejected(self):
        for name in ("crisp-sibling", "content-blur-auto", "backdrop-stage", "opacity-group"):
            image, stats = self.capture(True, False)
            box = self.control.bounds[name]
            x, y = round(box["x"] + box["width"] / 2), round(box["y"] + box["height"] / 2)
            image.paste((116, 116, 116), (x - 5, y - 3, x + 1, y + 3))
            with self.subTest(name=name), self.assertRaisesRegex(AssertionError, name):
                self.check(image, stats)

    def test_stale_frame_missing_path_and_counter_forgery(self):
        image, stats = self.capture(False, False)
        for delta in ({"revision": self.previous["revision"]},
                      {"generation": self.previous["generation"] + 1},
                      {"drawn_frames": self.previous["drawn_frames"]},
                      {"drawn_group_opacity_nodes": 4}, {"drawn_backdrop_blur_nodes": 0},
                      {"drawn_content_blur_nodes": False},
                      *({"render_path": {**stats["render_path"], key: bad}}
                        for key, bad in (("renderer", "gpu"), ("cpu_content_blurs", 1),
                                         ("omitted_content_blurs", 1)))):
            with self.subTest(delta=delta), self.assertRaises(AssertionError):
                self.check(image, {**stats, **delta}, False)
