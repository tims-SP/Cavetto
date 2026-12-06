#!/usr/bin/env python3
import importlib.util
import json
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location(
    "collect_standard_baseline", ROOT / "tools" / "collect_standard_baseline.py"
)
MOD = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = MOD
assert SPEC.loader is not None
SPEC.loader.exec_module(MOD)


def make_cell(platform="linux", arch="x86_64", framework="solid", mode="full", p50=2500, ops=120, t4=None):
    return {
        "schema": "cavetto-standard-suite/v1",
        "mode": mode,
        "platform": platform,
        "arch": arch,
        "backend": f"zed-v1.30.2-gpui_{platform}",
        "framework": framework,
        "db5_backend": "native_sqlite_wal",
        "sdk_action_rtt_us": {"samples": 5, "p50_us": p50, "p95_us": p50 + 500},
        "host_benchmark": {
            "mode": "matched_workload_step",
            "framework": framework,
            "steps": 30,
            "matched_op_count": ops,
            "p50_us": p50,
            "p95_us": p50 + 500,
            "dropped_or_overwritten": 0,
            "t4_gpu_present_latency_ms": t4,
        },
        "t4_gpu_present_latency_ms": t4,
    }


class TestCollectStandardBaseline(unittest.TestCase):
    def test_rejects_non_null_t4(self):
        with tempfile.TemporaryDirectory() as td:
            p = Path(td) / "cell.json"
            p.write_text(json.dumps(make_cell(t4=16.6)))
            with self.assertRaises(ValueError):
                MOD.collect(Path(td), None, None, [], "sha1", "run1")

    def test_rejects_missing_framework_on_expected_platform(self):
        with tempfile.TemporaryDirectory() as td:
            for fw in ("solid", "svelte", "vue", "react"):
                (Path(td) / f"{fw}.json").write_text(json.dumps(make_cell(framework=fw)))
            with self.assertRaises(ValueError):
                MOD.collect(Path(td), None, None, ["linux"], "sha1", "run1")

    def test_hard_violation_vs_soft_warning_against_baseline(self):
        with tempfile.TemporaryDirectory() as td:
            td_path = Path(td)
            base_dir = td_path / "base"
            base_dir.mkdir()
            base_doc = {
                "schema": "cavetto-standard-baseline/v1",
                "cells": [
                    make_cell(framework="solid", p50=25_000, ops=100),
                    make_cell(framework="svelte", p50=25_000, ops=100),
                ],
            }
            base_file = base_dir / "standard-baseline.json"
            base_file.write_text(json.dumps(base_doc))

            # Soft warning (+40% latency) -> no violation
            cur_dir = td_path / "cur_warn"
            cur_dir.mkdir()
            (cur_dir / "solid.json").write_text(json.dumps(make_cell(framework="solid", p50=35_000, ops=100)))
            (cur_dir / "svelte.json").write_text(json.dumps(make_cell(framework="svelte", p50=25_500, ops=100)))
            rep_warn = MOD.collect(cur_dir, None, base_file, [], "sha2", "run2")
            self.assertEqual(len(rep_warn["violations"]), 0)
            self.assertGreaterEqual(len(rep_warn["warnings"]), 1)

            # Hard violation (> 2.0x latency AND op inflation)
            bad_dir = td_path / "cur_bad"
            bad_dir.mkdir()
            (bad_dir / "solid.json").write_text(json.dumps(make_cell(framework="solid", p50=60_000, ops=120)))
            rep_bad = MOD.collect(bad_dir, None, base_file, [], "sha3", "run3")
            self.assertGreaterEqual(len(rep_bad["violations"]), 2)

            # warn_only_latency keeps matched_op_count violation hard while moving latency to warnings
            rep_warn_lat = MOD.collect(bad_dir, None, base_file, [], "sha4", "run4", warn_only_latency=True)
            self.assertEqual(len(rep_warn_lat["violations"]), 1)
            self.assertIn("matched_op_count", rep_warn_lat["violations"][0])
            self.assertGreaterEqual(len(rep_warn_lat["warnings"]), 2)


if __name__ == "__main__":
    unittest.main()
