"""Replay the exact CPU samples and compare each full 1x panel to its original."""
import hashlib
import json
from pathlib import Path
import unittest

from PIL import Image, ImageOps

from tools.e2e import effect_pixels


ROOT = Path(__file__).resolve().parents[2] / "docs/evidence/rune-linux-2026-12-28/cpu-blur"
PANEL = "content-blur-auto"
CONTROLS = ("crisp-sibling", "backdrop-stage", "opacity-group")


class CPUBlurArchive(unittest.TestCase):
    def test_four_hosts_same_candidate(self):
        data = json.loads((ROOT / "summary.json").read_text())
        self.assertEqual(data["revision"], "09b4e11c45f10ec618de9fdeb5ddd4aba7219e2c")
        self.assertEqual(set(data["runs"]), {"linux", "chromium", "firefox", "webkit"})
        for host, run in data["runs"].items():
            with self.subTest(host=host):
                self.replay(ROOT / host, run)

    def replay(self, folder, run):
        rows, bounds = run["frames"], run["bounds"]
        keys = ["baseline", "1", "2", "3", "4", "5", "6", "omitted", "restored"]
        self.assertEqual(set(rows), set(keys))
        web = folder.name != "linux"
        self.assertEqual(run["scope"], "Web Preview" if web else "Linux X11")

        def checked(key, expected):
            path = folder / (key + ".png")
            self.assertEqual(hashlib.sha256(path.read_bytes()).hexdigest(), expected, key)
            return path

        def capture(target, label, step):
            row = rows[str(step)]
            self.assertEqual((row["target"], row["label"]), (target, label))
            return folder / f"{step}.png", row["stats"]

        def crop(image, name):
            box = bounds[name]
            self.assertEqual(box["scaleFactor"], 1)
            self.assertEqual(box["coordinateSpace"], "window-logical")
            x, y = box["x"], box["y"]
            area = (round(x), round(y), round(x + box["width"]), round(y + box["height"]))
            self.assertTrue(0 <= area[0] < area[2] <= image.width)
            self.assertTrue(0 <= area[1] < area[3] <= image.height)
            return image.crop(area)

        original = {}
        for key in keys:
            row = rows[key]
            self.assertEqual(row["stats"]["render_path"]["tier"], "SoftwareCpu")
            with Image.open(checked(key, row["sha256"])) as source:
                frame = source.convert("RGB")
            if not original:
                original = {name: crop(frame, name) for name in (*CONTROLS, PANEL)}
                self.assertEqual(original[PANEL].size, (112, 48))
                self.assertNotEqual(original[PANEL], original["crisp-sibling"])
            for name in CONTROLS:
                self.assertEqual(crop(frame, name), original[name], (key, name))
            expected = original["crisp-sibling" if key in ("1", "4", "omitted") else PANEL]
            if key in ("3", "4", "5"):
                expected = ImageOps.mirror(expected)
            self.assertEqual(crop(frame, PANEL), expected, key)

        baseline = folder / "baseline.png"
        effect_pixels.check_effect_pixels(baseline, bounds)
        cycle = effect_pixels.measure_blur_cycle(baseline, bounds, rows["baseline"]["stats"], capture)
        for index, observation in enumerate(cycle, 1):
            self.assertEqual(observation["samples"], rows[str(index)]["samples"])
        phases = effect_pixels.measure_blur_degradation(folder / "6.png", bounds, rows["6"]["stats"], capture)
        box = bounds[PANEL]
        center = [box["x"] + box["width"] / 2, box["y"] + box["height"] / 2]
        for key, observation in phases.items():
            row = rows[key]
            self.assertEqual(row["result"], observation["result"])
            self.assertEqual(row["samples"], observation["samples"])
            self.assertEqual(row["point"], center if web else list(map(round, center)))
            if web:
                checked(key + "-hud", row["hud_sha256"])
                if key == "omitted":
                    self.assertIn("Content blur was skipped on 1 layer.", row["notice"])
                else:
                    self.assertNotIn("Content blur was skipped", row["notice"])
