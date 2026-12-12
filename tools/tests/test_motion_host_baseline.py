"""Consistency of the captured native GPUI samples. No live display is needed."""
import csv
import hashlib
import json
from pathlib import Path
import unittest


class MotionHostBaseline(unittest.TestCase):
    def test_motion_host_evidence(self):
        folder = Path(__file__).resolve().parents[2] / "benchmarks/results/motion-host"
        summary = json.loads((folder / "summary.json").read_text())
        samples = folder / "samples.csv"
        self.assertEqual(hashlib.sha256(samples.read_bytes()).hexdigest(), summary["samples_sha256"])
        self.assertIsNone(summary["t4_gpu_present_latency_ms"])
        self.assertEqual(summary["profile"], "bench-release")
        with samples.open() as stream:
            rows = list(csv.DictReader(stream))
        self.assertEqual({row["case"] for row in rows}, set(summary["cases"]))
        for case, record in summary["cases"].items():
            data = [row for row in rows if row["case"] == case]
            frames = record["browser"]["frames_executed"]
            self.assertEqual(len(data), frames * summary["rounds"])
            report = record["host"]
            self.assertEqual(report["command_gaps"], 0)
            for i in range(summary["rounds"]):
                run = [r for r in data if int(r["round"]) == i]
                self.assertEqual([int(r["frame"]) for r in run], list(range(frames)))
                self.assertEqual(run[0]["paint_interval_us"], "")
                self.assertTrue(all(r["paint_interval_us"] for r in run[1:]))
                self.assertTrue(all(int(r["command_gaps"]) == 0 for r in run))
                if case == "B4":
                    self.assertTrue(any(r["shared_proxy"] == "True" for r in run))
                    self.assertTrue(any(int(r["interruptions"]) > 0 for r in run))
                    self.assertEqual(run[-1]["cancelled"], "True")
                    self.assertEqual(int(run[-1]["clicks"]), summary["native_clicks_per_b4"])
                else:
                    tracks = record["browser"]["track_count"]
                    self.assertEqual([int(r["channels"]) for r in run], [tracks] * frames)
                    self.assertEqual([int(r["seq"]) for r in run], [tracks * (k + 1) for k in range(frames)])
            intervals = [int(r["paint_interval_us"]) for r in data if r["paint_interval_us"]]
            for hz in (60, 120):
                self.assertEqual(report[f"over_{hz}hz_period"], sum(t * hz > 1_000_000 for t in intervals))
            for stage in ("mutation_us", "tree_us", "through_paint_us", "paint_interval_us"):
                times = sorted(int(r[stage]) for r in data if r[stage])
                stats = report[stage]
                self.assertEqual(stats["n"], len(times))
                self.assertEqual(stats["max"], max(times))
                for q in (50, 90, 95, 99):
                    self.assertEqual(stats[f"p{q}"], times[round((len(times) - 1) * q / 100)])
