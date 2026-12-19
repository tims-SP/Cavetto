"""Unit contracts for native Rune readback. CI captures real windows separately."""
from copy import deepcopy
import unittest

from tools.bench.run_surface_effects import CASES, MODES, summary, validate_frames, validate_probe


def probe_fixture(mode):
    pixels, events = [], []
    for shifted in (False, True):
        for root in range(4):
            edited = shifted and root % 2 == 0
            start = 72 if edited else 92
            for x, y, role in ((145, 65, "blue"), (185, 65, "clipped"), (42, 65, "old"),
                               (157, 65, "edge"), (start + 50, 48, "overlay"),
                               (start + 20, 65, "red"), (start + 40, 65, "seam"),
                               (start + 50, 65, "control")):
                x += 240 * root
                hidden = role in ("clipped", "old") or role == "edge" and edited
                strength = 255 if mode == "plain" else 128
                color = [0, 0, strength]
                if hidden:
                    color = [128, 128, 128]
                elif role == "red":
                    color = [strength, 0, 0]
                elif role == "seam" and mode != "plain":
                    color = [64, 0, 64]
                elif role == "overlay" and mode == "overlay":
                    color = [16, 0, 112]
                elif role in ("control", "overlay") and mode != "plain":
                    color = [6, 0, 122]
                pixels.append(dict(root=root, shifted=shifted, role=role, x=x, y=y, rgb=color))
                if role in ("overlay", "blue", "edge") and not hidden:
                    events.append(dict(root=root, shifted=shifted, node=4, kind="click", point=[x, y]))
    return pixels, events


class SurfaceEffectsEvidence(unittest.TestCase):
    def test_native_hits_and_pixels(self):
        for mode in MODES:
            with self.subTest(mode=mode):
                pixels, events = probe_fixture(mode)
                self.assertEqual(len(events), 22)
                validate_probe(mode, pixels, events)
                for bad in (events[:-1], events[::-1], events + [dict(events[0], point=[185, 65])]):
                    with self.assertRaisesRegex(RuntimeError, "hit mismatch"):
                        validate_probe(mode, pixels, bad)
                with self.assertRaisesRegex(RuntimeError, "readback"):
                    validate_probe(mode, pixels[:-1] + [pixels[0]], events)
                for role in ("blue", "red", "seam", "overlay", "edge"):
                    wrong = deepcopy(pixels)
                    next(p for p in wrong if p["role"] == role)["rgb"] = [0, 255, 0]
                    with self.assertRaisesRegex(RuntimeError, "pixel mismatch"):
                        validate_probe(mode, wrong, events)

    def test_backdrop_must_extend_beyond_the_same_card_blur_tail(self):
        for mode in ("effects", "overlay"):
            pixels, events = probe_fixture(mode)
            for role, value in (("overlay", 6 if mode == "overlay" else 16), ("control", 0)):
                bad = deepcopy(pixels)
                next(p for p in bad if p["role"] == role and p["root"] == 2 and p["shifted"])["rgb"] = [
                    value, 0, 128 - value]
                with self.subTest(mode=mode, role=role), self.assertRaisesRegex(RuntimeError, "pixel mismatch"):
                    validate_probe(mode, bad, events)

    def test_native_pacing_and_effect_counters(self):
        for count, mode in CASES:
            rows = [dict(frame_seq=i+1, paint_interval_us=i+1, through_paint_us=200, tree_us=100,
                         meter_widths=[24+i*(j+1) for j in range(count)],
                         content_blur_nodes=2*count if mode != "plain" else 0,
                         backdrop_blur_nodes=count if mode == "overlay" else 0)
                    for i in range(15)]
            with self.subTest(count=count, mode=mode):
                validate_frames(rows, count, mode)
                self.assertEqual(summary(rows)["samples"], 15)
                self.assertEqual(summary(rows)["paint_interval_us"]["p50"], 8)
                if mode != "plain":
                    with self.assertRaisesRegex(RuntimeError, "content blur"):
                        validate_frames([dict(row, content_blur_nodes=count) for row in rows], count, mode)
                for key in ("frame_seq", "paint_interval_us", "through_paint_us", "content_blur_nodes",
                            "backdrop_blur_nodes", "meter_widths"):
                    bad = deepcopy(rows)
                    if key == "meter_widths":
                        for row in bad:
                            row[key] = [24] * count
                    else:
                        bad[-1][key] = 7 if "nodes" in key else 0
                    with self.assertRaises(RuntimeError):
                        validate_frames(bad, count, mode)
