import json
import tempfile
import unittest
from pathlib import Path

from tools import collect_perf_baseline as cpb


def make_cell(os_name: str, fw: str, uikit_ops: int = 9, update_ops: int = 100, pkg_bytes: int = 1_000_000, t4=None):
    dist = {
        "samples": 8,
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
        cases.append({
            "case_id": cid,
            "warmup_runs": 2,
            "iterations": 8,
            "op_count_per_step": ops,
            "total_ops": ops * 8,
            "js_scene": dict(dist),
            "queue_wait": dict(dist),
            "gpui_paint": dict(dist),
            "frame_total": dict(dist),
        })
    return {
        "schema": "cavetto-perf-package/v1",
        "framework": fw,
        "os": os_name,
        "arch": "x86_64",
        "backend": f"zed-v1.30.2-gpui_{os_name}",
        "build_profile": "release",
        "artifact_bytes": pkg_bytes,
        "bundle_bytes": 95000,
        "cold_start_ms": 220.0,
        "peak_rss_kib": 350000,
        "cases": cases,
        "immediate_burst_120": {
            "steps": 120,
            "total_ops": 120,
            "js_scene_total_us": 5000,
            "frame_flush_total_us": 48000,
            "dropped_or_overwritten": 0,
            "js_scene": dict(dist),
        },
        "t4_gpu_present_latency_ms": t4,
    }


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
                "schema": "cavetto-perf-baseline/v1",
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
            base_path.write_text(json.dumps({"cells": base_cells}), encoding="utf-8")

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
            c_base["cases"][1]["js_scene"]["min_us"] = 45_000
            c_base["cases"][1]["js_scene"]["p50_us"] = 63_500
            gc_base.write_text(json.dumps({"cells": [c_base]}), encoding="utf-8")

            c_gc = make_cell("macos", "solid")
            c_gc["cases"][1]["js_scene"]["min_us"] = 46_000
            c_gc["cases"][1]["js_scene"]["p50_us"] = 178_000
            w_gc, v_gc = cpb.compare_against_baseline([c_gc], gc_base)
            self.assertEqual(len(v_gc), 0)
            self.assertEqual(len(w_gc), 1)

            c_real = make_cell("macos", "solid")
            c_real["cases"][1]["js_scene"]["min_us"] = 120_000
            c_real["cases"][1]["js_scene"]["p50_us"] = 140_000
            _, v_real = cpb.compare_against_baseline([c_real], gc_base)
            self.assertEqual(len(v_real), 1)


if __name__ == "__main__":
    unittest.main()
