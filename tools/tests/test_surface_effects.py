"""Re-evaluate the recorded X11 samples and spot-check the failed control."""
import csv
import json
from pathlib import Path
import unittest

from tools.bench.run_surface_effects import CASES, MODES, summary, validate_frames, validate_probe

FOLDER = Path(__file__).resolve().parents[2] / "benchmarks/surface-effects"


class SurfaceEffectsEvidence(unittest.TestCase):
    def test_native_hits_and_pixels(self):
        before = json.loads((FOLDER / "before.json").read_text())
        self.assertEqual(before["rgb_at_y65"]["185"], [128] * 3)
        self.assertIn(185, [round(event["point"][0]) for event in before["events"]])
        probes = json.loads((FOLDER / "probes.json").read_text())
        for mode in MODES:
            points = probes[mode]["pixels"]
            events = probes[mode]["events"]
            self.assertEqual(len(events), 22)
            self.assertEqual(len({(p["root"], p["shifted"], p["role"]) for p in points}), 64)
            validate_probe(mode, points, events)

    def test_native_pacing_and_resources(self):
        for path in (FOLDER, FOLDER / "unfocused"):
            with self.subTest(path=path):
                self.check_frames(path)

    def check_frames(self, path):
        report = json.loads((path / "report.json").read_text())
        self.assertIsNone(report["t4_gpu_present_latency_ms"])
        self.assertEqual(report["backend"], 1)
        with (path / "frames.csv").open() as stream:
            data = list(csv.DictReader(stream))
        for count, mode in CASES:
            name = f"{count}-{mode}"
            case = report["cases"][name]
            self.assertEqual(len(case["vm_hwm_kib"]), report["rounds"])
            measured = []
            for trial in range(report["rounds"]):
                rows = [r for r in data if r["case"] == name and int(r["trial"]) == trial]
                self.assertEqual([int(r["sample"]) for r in rows],
                                 list(range(-report["warmup"], report["frames"])))
                samples = [{key: json.loads(value) for key, value in row.items() if key != "case"}
                           for row in rows[report["warmup"]:]]
                validate_frames(samples, count, mode)
                measured.extend(samples)
            for key, value in summary(measured).items():
                self.assertEqual(case[key], value)
