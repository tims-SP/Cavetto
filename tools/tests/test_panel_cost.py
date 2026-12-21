"""The panel gate must preserve visibility, input ownership, timing and teardown."""
from copy import deepcopy
import json
from pathlib import Path
import tempfile
import unittest

from tools.bench.run_panel_cost import CASES, TARGETS, check, digest, save


def measurement(case):
    mounted = 1 if case == "single" else 20
    visible = mounted if case in ("single", "all") else 12
    hidden_updates = 8 if case == "hidden" else 0
    frames = []
    for i in range(108):
        clicks = []
        if i < len(TARGETS):
            clicks.append(dict(index=TARGETS[i] % visible, to_owner_us=5, to_commit_us=8, to_paint_us=11))
        frames.append(dict(visible_commits=visible, hidden_commits=hidden_updates, paint_interval_us=20 if i else None,
                           update_us=3, tree_us=4, through_paint_us=10, clicks=clicks))
    resources = []
    for phase in ("all_warmed", "measured", "detached", "closed"):
        workers = 0 if phase == "closed" else min(8, mounted)
        mounts = mounted if phase in ("all_warmed", "measured") else 0
        attached = visible if phase == "measured" else mounts
        resources.append(dict(phase=phase, instances=workers, workers=workers, mounted=mounts,
                              attached=attached, provider_nodes=mounts*5, rendered_nodes=attached*4,
                              pss_kib=10, rss_kib=15, private_kib=8, open_fds=5, threads=workers+2))
    return dict(backend="rune", latency_origin="native_event_sink", visible=visible,
                suspended=case == "suspended", all_visible_warmup=24, visibility_warmup=16,
                drain=14, frames=frames, resources=resources)


class PanelMeasurement(unittest.TestCase):
    def test_mount_worker_and_residency_counters_are_verified_in_each_phase(self):
        for case in CASES:
            actual = measurement(case)
            check(case, actual)
            for i, key in ((0, "workers"), (0, "provider_nodes"), (1, "attached"), (1, "rendered_nodes"),
                           (2, "mounted"), (2, "rendered_nodes"), (3, "workers")):
                with self.subTest(case=case, phase=i, key=key), self.assertRaisesRegex(RuntimeError, "resource"):
                    broken = deepcopy(actual)
                    broken["resources"][i][key] += 1
                    check(case, broken)
            for key in ("rss_kib", "pss_kib", "threads", "private_kib", "open_fds"):
                with self.subTest(case=case, key=key), self.assertRaisesRegex(RuntimeError, "resource"):
                    broken = deepcopy(actual)
                    broken["resources"][-1][key] = 0
                    check(case, broken)

    def test_lost_draws_wrong_owner_and_suspended_commits_fail(self):
        for case in CASES:
            for key, value in (("all_visible_warmup", 23), ("visibility_warmup", 15), ("drain", 13),
                               ("backend", "headless"), ("latency_origin", "injected")):
                with self.subTest(case=case, key=key), self.assertRaises(RuntimeError):
                    check(case, dict(measurement(case), **{key: value}))
            for i, key, value in ((0, "paint_interval_us", 1), (1, "paint_interval_us", None),
                                  (2, "paint_interval_us", -1), (3, "through_paint_us", 6),
                                  (4, "visible_commits", 0), (5, "hidden_commits", 1),
                                  (6, "update_us", -1), (7, "tree_us", True)):
                with self.subTest(case=case, key=key), self.assertRaises(RuntimeError):
                    broken = measurement(case)
                    broken["frames"][i][key] = value
                    check(case, broken)
            for key, value in (("index", 100), ("to_owner_us", -1), ("to_commit_us", 4), ("to_paint_us", 7)):
                with self.subTest(case=case, key=key), self.assertRaises(RuntimeError):
                    broken = measurement(case)
                    broken["frames"][0]["clicks"][0][key] = value
                    check(case, broken)
        for duplicate in (False, True):
            broken = measurement("all")
            clicks = broken["frames"][1]["clicks"]
            if duplicate:
                clicks.append(dict(clicks[0]))
            else:
                clicks.clear()
            with self.assertRaises(RuntimeError):
                check("all", broken)
        broken = measurement("hidden")
        broken["frames"].pop()
        with self.assertRaises(RuntimeError):
            check("hidden", broken)

    def test_summary_uses_the_recorded_samples_and_hashes(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            save(folder, {}, {(case, 0): measurement(case) for case in CASES})
            summary = json.loads((folder / "summary.json").read_text())
            for table in ("frames", "clicks", "resources"):
                self.assertEqual(summary[table + "_sha256"], digest(folder / (table + ".csv")))
            self.assertEqual(summary["cases"]["all"]["click_commits"], len(TARGETS))
            self.assertEqual(summary["cases"]["all"]["timings"]["paint_interval_us"]["n"], 107)
            self.assertEqual(summary["cases"]["hidden"]["hidden_commits"], 108*8)
            self.assertEqual(summary["cases"]["suspended"]["hidden_commits"], 0)
