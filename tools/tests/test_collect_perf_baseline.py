import json
import sys
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path

from tools import collect_perf_baseline as cpb
from tools.bench.benchmark_evidence import PACKAGE_SCHEMA


def make_cell(os_name: str, fw: str, uikit_ops: int = 9, update_ops: int = 100, pkg_bytes: int = 1_000_000, t4=None):
    dist = {
        "samples": 120,
        "min_us": 1000,
        "p50_us": 2000,
        "p95_us": 3000,
        "p99_us": 3500,
        "max_us": 3600,
        "mean_us": 2100.0,
        "stddev_us": 400.0,
        "cv_pct": 19.0,
    }
    cases = []
    for cid in cpb.REQUIRED_CASE_IDS:
        ops = update_ops if cid == "partial_update_10th" else (uikit_ops if cid == "uikit_theme_toggle" else 12000)
        count = cpb.ITERATIONS[cid]
        dist["samples"] = count
        cases.append({
            "case_id": cid,
            "warmup_runs": 2,
            "iterations": count,
            "op_count_per_step": ops,
            "total_ops": ops * count,
            "js_scene": dict(dist),
            "queue_wait": dict(dist),
            "host_paint": dict(dist),
            "frame_total": dict(dist),
        })
    return {
        "schema": PACKAGE_SCHEMA,
        "commit_sha": "a" * 40,
        "ci_run_id": "1234",
        "bundle_sha256": "b" * 64,
        "frame_seq": 225,
        "painted_revision": 150,
        "framework": fw,
        "os": os_name,
        "arch": {"web": "wasm32", "ios": "aarch64"}.get(os_name, "x86_64"),
        "backend": "rune",
        "implementation": "anomalyco/rune@" + "b" * 40,
        "execution_mode": "web-native-js" if os_name == "web" else "native-window",
        "os_smoke": {"screenshot": {"width": 600, "height": 320, "max_stddev": 21.5}},
        **({"abi": "x86_64", "package_abis": ["arm64-v8a", "x86_64"]} if os_name == "android" else {}),
        **({"execution_env": "ios-simulator"} if os_name == "ios" else {}),
        "build_profile": "release",
        "artifact_bytes": pkg_bytes,
        "bundle_bytes": 95000,
        "cold_start_ms": 220.0,
        "peak_rss_kib": None if os_name == "web" else 350000,
        "peak_wasm_memory_kib": 24576 if os_name == "web" else None,
        "cases": cases,
        "immediate_burst_120": {
            "steps": 120,
            "total_ops": 120,
            "js_scene_total_us": 5000,
            "frame_flush_total_us": 48000,
            "dropped_or_overwritten": 0,
            "js_scene": dict(dist, samples=120),
        },
        "t4_gpu_present_latency_ms": t4,
    }


def write_reference(path, cells):
    entries = {cell["os"]: cell for cell in cells}
    reference = {
        "schema": cpb.BASELINE_SCHEMA,
        "commit_sha": "c" * 40,
        "ci_run_id": "23",
        "violations": [],
        "cells": [
            dict(entries.get(os_name, make_cell(os_name, "solid")), commit_sha="c" * 40, ci_run_id="23")
            for os_name in cpb.EXPECTED_PLATFORMS
        ],
        "t4_gpu_present_latency_ms": None,
    }
    path.write_text(json.dumps(reference), encoding="utf-8")


def set_latency(cell, low, median):
    cell["cases"][1]["js_scene"].update(
        min_us=low, p50_us=median, p95_us=median * 2, p99_us=median * 2,
        max_us=median * 3, mean_us=median,
    )


class TestCollectPerfBaseline(unittest.TestCase):
    def test_validates_all_6_platform_cells_and_renders_markdown(self):
        with tempfile.TemporaryDirectory() as td:
            d = Path(td)
            for plat in cpb.EXPECTED_PLATFORMS:
                for fw in cpb.EXPECTED_FRAMEWORKS:
                    (d / f"{plat}-{fw}.json").write_text(json.dumps(make_cell(plat, fw)), encoding="utf-8")
            cells = cpb.load_cells([d], cpb.EXPECTED_PLATFORMS)
            self.assertEqual(len(cells), 6)
            md = cpb.render_markdown({
                "schema": cpb.BASELINE_SCHEMA,
                "comparison_status": "unverified",
                "commit_sha": "abc",
                "ci_run_id": "1",
                "generated_at_utc": "2026-12-06T00:00:00Z",
                "cells": cells,
                "warnings": [],
                "violations": [],
            })
            self.assertIn("Solid 2.0", md)
            self.assertIn("create_1k", md)

    def test_rejects_silent_uikit_or_non_null_t4(self):
        with tempfile.TemporaryDirectory() as td:
            d = Path(td)
            (d / "linux-solid.json").write_text(json.dumps(make_cell("linux", "solid", uikit_ops=5)), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "uikit_theme_toggle"):
                cpb.load_cells([d], ("linux",))

            (d / "linux-solid.json").write_text(json.dumps(make_cell("linux", "solid", t4=1.5)), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "T4 must be strictly null"):
                cpb.load_cells([d], ("linux",))

    def test_enforces_size_bloat_and_tiered_latency_gate(self):
        with tempfile.TemporaryDirectory() as td:
            d = Path(td)
            base_path = d / "perf-baseline.json"
            base_cells = [make_cell(plat, "solid") for plat in ("linux", "macos")]
            write_reference(base_path, base_cells)

            curr = [make_cell(plat, "solid") for plat in ("linux", "macos")]
            # +35% jitter -> warning only
            curr[0]["cases"][0]["js_scene"]["p50_us"] = 2700
            # +8% package bloat -> hard violation
            curr[1]["artifact_bytes"] = 1_080_000
            warnings, violations = cpb.compare_against_baseline(curr, base_path)
            self.assertEqual(len(warnings), 1)
            self.assertEqual(len(violations), 1)
            self.assertIn("artifact_bytes bloated", violations[0])

            # GC P50 spike (63ms -> 178ms) with stable min_us -> warning only; true min_us regression -> hard fail
            gc_base = d / "gc-base.json"
            c_base = make_cell("macos", "solid")
            set_latency(c_base, 45_000, 63_500)
            write_reference(gc_base, [c_base])

            c_gc = make_cell("macos", "solid")
            set_latency(c_gc, 46_000, 178_000)
            w_gc, v_gc = cpb.compare_against_baseline([c_gc], gc_base)
            self.assertEqual(len(v_gc), 0)
            self.assertEqual(len(w_gc), 1)

            c_real = make_cell("macos", "solid")
            set_latency(c_real, 120_000, 140_000)
            _, v_real = cpb.compare_against_baseline([c_real], gc_base)
            self.assertEqual(len(v_real), 1)


    def test_rejects_wrong_identity_impossible_proofs_and_partial_arrays(self):
        for mutate in (
            lambda c: c.update(frame_seq=1),
            lambda c: c.update(backend="unobserved"),
            lambda c: c.update(execution_mode="native-headless"),
            lambda c: c.update(bundle_bytes=True),
            lambda c: c.update(bundle_sha256=""),
            lambda c: c.update(build_profile="debug"),
            lambda c: c.update(peak_rss_kib=None),
            lambda c: c.pop("t4_gpu_present_latency_ms"),
            lambda c: c.update(os_smoke={"screenshot": None}),
            lambda c: c["cases"][0].update(iterations=1),
            lambda c: c["cases"][1].update(case_id="create_1k"),
            lambda c: c["cases"][2].update(total_ops=1201),
            lambda c: c["cases"][3]["host_paint"].update(samples=0),
            lambda c: c["cases"][4]["js_scene"].update(mean_us=float("inf")),
            lambda c: c["cases"][5]["frame_total"].update(p99_us=0),
            lambda c: c["cases"][6]["frame_total"].update(mean_us=float("nan")),
            lambda c: c["cases"][7].update(total_ops=0),
            lambda c: c["immediate_burst_120"].update(dropped_or_overwritten=False),
            lambda c: c["immediate_burst_120"].update(frame_flush_total_us=5),
            lambda c: c["immediate_burst_120"]["js_scene"].update(samples=119),
        ):
            cell = make_cell("linux", "solid")
            mutate(cell)
            with self.subTest(line=mutate.__code__.co_firstlineno), self.assertRaises(ValueError):
                cpb.validate_cell(cell, Path("fixture.json"))

    def test_incomplete_self_comparison_and_mixed_source_are_not_baselines(self):
        current = [make_cell("linux", "solid")]
        with tempfile.TemporaryDirectory() as td:
            ref = Path(td) / "reference.json"
            write_reference(ref, current)
            data = json.loads(ref.read_text())
            data["cells"].pop()
            ref.write_text(json.dumps(data))
            with self.assertRaisesRegex(ValueError, "missing"):
                cpb.compare_against_baseline(current, ref)
            write_reference(ref, current)
            data = json.loads(ref.read_text())
            with self.assertRaisesRegex(ValueError, "own"):
                cpb.compare_against_baseline([data["cells"][0]], ref)
            other = make_cell("web", "solid")
            first = Path(td) / "linux.json"
            first.write_text(json.dumps(current[0]))
            for key, value in (("ci_run_id", "1235"), ("commit_sha", "0" * 40), ("bundle_sha256", "0" * 64)):
                second = Path(td) / "web.json"
                second.write_text(json.dumps(dict(other, **{key: value})))
                with self.subTest(key=key), self.assertRaises(ValueError):
                    cpb.load_cells([first, second], ("linux", "web"))
            with self.assertRaisesRegex(ValueError, "Duplicate"):
                cpb.load_cells([first, first], ("linux",))
            with self.assertRaisesRegex(ValueError, "source"):
                cpb.load_cells([first], ("linux",), ("d" * 40, "1234"))
            first.write_text("{")
            with self.assertRaises(ValueError):
                cpb.load_cells([first], ("linux",))

    def test_no_reference_records_unverified_and_does_not_claim_pass(self):
        with tempfile.TemporaryDirectory() as td:
            ref = Path(td) / "reference.json"
            current = Path(td) / "run.json"
            current.write_text(json.dumps(make_cell("web", "solid")))
            result = Path(td) / "status.json"
            args = ["collector", str(current), "--expected-platforms", "web",
                    "--baseline", str(ref), "--out-json", str(result)]
            with patch.object(sys, "argv", args), patch.object(cpb, "source_identity", return_value=("a" * 40, "1234")):
                self.assertEqual(cpb.main(), 2)
                self.assertEqual(json.loads(result.read_text())["comparison_status"], "unverified")
                write_reference(ref, [])
                self.assertEqual(cpb.main(), 0)
                self.assertEqual(json.loads(result.read_text())["comparison_status"], "passed")


if __name__ == "__main__":
    unittest.main()
