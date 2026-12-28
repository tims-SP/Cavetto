"""Physical PNG rows must match the virtual range in order, including clipped endpoints."""
import hashlib
from importlib import import_module
import json
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1] / "e2e"), *sys.path]):
    gallery = import_module("run-image-gallery")


class GallerySamples(unittest.TestCase):
    def setUp(self):
        self.range = {"start": 120, "end": 129}
        self.rows = [(234, 18, i) for i in range(120, 129) for _ in range(24)]

    def test_subpixel_boundaries_need_all_physical_pixels(self):
        for start in range(25):
            with self.subTest(start=start):
                pixels = self.rows[start:start + 192]
                sample = gallery.measured_rows(self.range, pixels)
                self.assertEqual(sample["offset"], start)
                self.assertEqual(sample["shown"][0], 120 + (start == 24))
                self.assertEqual(sample["shown"][-1], 128 - (start == 0))

    def test_alt_or_out_of_order_rows_and_stale_ranges_do_not_count(self):
        displayed = self.rows[-192:]
        for bad in (displayed[:-1], displayed[::-1], displayed[:-1] + [(130, 130, 130)],
                    displayed[:23] + [displayed[24]] + displayed[24:]):
            self.assertIsNone(gallery.measured_rows(self.range, bad))
        self.assertIsNone(gallery.measured_rows({"start": 120, "end": 128}, displayed))

    def test_missing_or_impossible_measurements_are_not_accepted(self):
        for bad in ({"start": -1, "end": 7}, {"start": True, "end": 9},
                    {"start": 153, "end": 161}, {"start": 128, "end": 128}):
            with self.assertRaises(AssertionError):
                gallery.measured_rows(bad, self.rows[:192])

    def test_one_correct_column_cannot_hide_a_missing_or_partial_thumbnail(self):
        from PIL import Image

        x, y = 7, 40
        for skip in (0, 7, 24):
            colors = self.rows[skip:skip + 192]
            frame = Image.new("RGB", (120, 240), "white")
            for row, color in enumerate(colors):
                frame.paste(color, (x, y + row, x + 48, y + row + 1))
            self.assertEqual(gallery.measured_frame(self.range, frame, x, y),
                             gallery.measured_rows(self.range, colors))
            for dx, dy in ((0, 0), (47, 191), (11, 23), (13, 24), (40, 96)):
                with self.subTest(skip=skip, pixel=(dx, dy)):
                    bad = frame.copy()
                    bad.putpixel((x + dx, y + dy), (234, 18, 0))
                    self.assertIsNone(gallery.measured_frame(self.range, bad, x, y))
            with self.assertRaises(AssertionError):
                gallery.measured_frame(self.range, frame, x, 49)

    def test_recorded_landmarks_and_ordered_measurements(self):
        from PIL import Image

        base = Path(__file__).resolve().parents[2] / "docs/evidence/rune-linux-2026-12-19/images"
        report = json.loads((base / "summary.json").read_text())

        def event(target, name):
            matches = [e for e in report["events"] if (e["target"], e["event"]) == (target, name)]
            self.assertEqual(len(matches), 1)
            return matches[0]

        for target, y in (("native", 0), ("web", 40)):
            root = base / target
            result = event(target, "scrolled")
            body = (root / "wheel.json").read_bytes()
            self.assertEqual(hashlib.sha256(body).hexdigest(), result["trace_sha256"])
            trace = json.loads(body)
            self.assertEqual(len(trace), result["samples"])
            self.assertEqual(trace[0]["start"], 0)
            self.assertEqual(trace[-1]["start"], 0)
            turn = next(i for i, item in enumerate(trace) if 159 in item["shown"])
            self.assertEqual({v for item in trace[:turn + 1] for v in item["shown"]}, set(range(160)))
            for i, item in enumerate(trace[1:], start=1):
                previous = trace[i - 1]
                direction = 1 if i <= turn else -1
                self.assertEqual(item["wheel"], direction)
                self.assertGreater((item["start"] - previous["start"]) * direction, 0)
                self.assertGreater(item["seq"], previous["seq"])
            for filename, index in (("top", 0), ("bottom", turn), ("back", -1)):
                with Image.open(root / f"{filename}.png") as frame:
                    self.assertEqual(frame.size, (960, 680))
                    rgb = frame.convert("RGB")
                    line = [rgb.getpixel((12, j)) for j in range(y, y + 192)]
                sample = trace[index]
                self.assertEqual(gallery.measured_rows(sample, line),
                                 {k: v for k, v in sample.items() if k not in ("wheel", "seq")})
                self.assertEqual(gallery.measured_frame(sample, rgb, 0, y),
                                 {k: v for k, v in sample.items() if k not in ("wheel", "seq")})
                expected = [(234, 18, (sample["start"] + (sample["offset"] + j) // 24))
                            for j in range(192)]
                for column in range(48):
                    self.assertEqual([rgb.getpixel((column, j)) for j in range(y, y + 192)], expected)
            resized = event(target, "resized")
            self.assertTrue(resized["clicked"])
            self.assertEqual(resized["bounds"]["width"], 60)
        self.assertEqual(event("native", "prepared")["source_sha256"], event("web", "shared-source")["source_sha256"])
        self.assertEqual(event("native", "source")["revision"], event("web", "source")["revision"])


if __name__ == "__main__":
    unittest.main()
