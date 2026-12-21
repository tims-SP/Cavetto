"""Timing and workload contracts for the Rune native-window motion collector."""
from copy import deepcopy
import unittest

from tools.bench.run_motion_host import CASES, distribution, validate_samples


def motion_samples(tracks, frames):
    return [dict(frame_seq=i+7, channels=tracks or 4, seq=(i+1)*(tracks or 5),
                 paint_interval_us=10_000 if i else None, tree_us=170, through_paint_us=360,
                 mutation_us=4, clicks=0 if tracks else min(i, 3), command_gaps=0,
                 shared_proxy=not tracks and i == 1, interruptions=1 if i == 3 else 0,
                 cancelled=not tracks and i == frames-1)
            for i in range(frames)]


class MotionHostBaseline(unittest.TestCase):
    def test_native_draws_are_ordered_and_complete(self):
        for case, (tracks, frames) in CASES.items():
            with self.subTest(case=case):
                samples = motion_samples(tracks, frames)
                validate_samples(samples, tracks, frames, 3)
                with self.assertRaises(RuntimeError):
                    validate_samples(samples[:-1], tracks, frames, 3)
                for i, field, value in [(0, "paint_interval_us", 1), (1, "paint_interval_us", None),
                                       (1, "frame_seq", 7), (2, "command_gaps", 1),
                                       (0, "through_paint_us", 12), (1, "channels", 0)]:
                    broken = deepcopy(samples)
                    broken[i][field] = value
                    with self.assertRaises(RuntimeError):
                        validate_samples(broken, tracks, frames, 3)

    def test_rejects_mirrored_tracks_and_missing_b4_proofs(self):
        for tracks, frames in CASES.values():
            for key in (("seq", "channels") if tracks else
                        ("cancelled", "shared_proxy", "clicks", "interruptions")):
                samples = motion_samples(tracks, frames)
                for sample in samples:
                    sample[key] = 1 if tracks else 0
                with self.subTest(tracks=tracks, key=key), self.assertRaises(RuntimeError):
                    validate_samples(samples, tracks, frames, 3)

    def test_distribution_uses_observed_samples(self):
        values = [13, 24, 2, 8, 4, 17, 5, 41, 7, 22, 9, 8, 5, 12, 16, 10, 24, 23, 34, 36, 6]
        stats = distribution(values)
        self.assertEqual(stats["n"], len(values))
        self.assertEqual(stats["max"], max(values))
        for q in (50, 90, 95, 99):
            self.assertEqual(stats[f"p{q}"], sorted(values)[round((len(values) - 1) * q / 100)])
