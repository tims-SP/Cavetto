#!/usr/bin/env python3
"""Static tests for Stage A acceptance: fixed official cohorts, evidence schema and stage entry (A03/A06/A08)."""
from __future__ import annotations

import copy
from contextlib import redirect_stderr, redirect_stdout
import io
import importlib.util
import json
import subprocess
import sys
import unittest
from unittest.mock import patch
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
NODE_DIR = REPO_ROOT / "tools" / "node-compat"
MANIFEST = NODE_DIR / "official-cohorts.json"


def load_module(name: str, filename: str):
    spec = importlib.util.spec_from_file_location(name, NODE_DIR / filename)
    module = importlib.util.module_from_spec(spec)
    assert spec.loader is not None
    spec.loader.exec_module(module)
    return module


validate_evidence = load_module("validate_evidence", "validate-evidence.py")


def valid_envelope() -> dict:
    return {
        "schema": "cavetto.node-evidence.v1",
        "stage": "A",
        "scope": "unit test sample",
        "version": {"commit": "0" * 40, "tree": "1" * 40, "runtime_commit": "0" * 40},
        "environment": {"platform": "linux", "arch": "x86_64", "runner": "local", "engine": "SpiderMonkey", "build": "local"},
        "parameters": {"level": "module", "commands": [{"name": "docs-catalog", "argv": ["python3", "tools/docs_catalog.py", "--check"]}]},
        "results": {"pass": 1, "fail": 0, "skip": 1, "unverified": 0, "suites": [
            {"name": "a", "status": "PASS"},
            {"name": "b", "status": "SKIP"},
        ]},
        "independent_reference": {"kind": "official Node suite", "verdict": "NOT_RUN", "details": {}},
        "performance": {"runs": [], "median": {}},
        "peak_resources": {},
        "copy_accounting": {"copied_reads": 0, "copied_bytes": 0},
        "authorization_revocation": {},
        "gc_and_close": {"after_gc": {}, "after_close": {}},
        "ci": {"run": None, "url": None, "jobs": [], "artifacts": []},
    }


class TestOfficialCohorts(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))
        cls.cohorts = cls.manifest["cohorts"]

    def test_historical_denominators_are_preserved(self):
        expected = {"baseline": 56, "extended": 16, "r5": 8, "r6": 22, "r7": 14, "r81": 12}
        for key, denominator in expected.items():
            self.assertEqual(self.cohorts[key]["denominator"], denominator, key)
            self.assertEqual(len(self.cohorts[key]["selection"]), denominator, key)
            self.assertEqual(self.cohorts[key]["status"], "frozen", key)
        self.assertEqual(sum(expected.values()), 128)

    def test_r82_is_predeclared_with_fixed_denominator(self):
        r82 = self.cohorts["r82"]
        self.assertEqual(r82["status"], "predeclared")
        self.assertEqual(r82["denominator"], 14)
        self.assertEqual(len(r82["selection"]), 14)
        self.assertEqual(len(set(r82["selection"])), 14)
        self.assertTrue(all(name.startswith("test-") and name.endswith(".js") for name in r82["selection"]))
        self.assertTrue(any("oaep" in name.lower() for name in r82["selection"]))
        self.assertTrue(any(name.startswith("test-webcrypto-") for name in r82["selection"]))

    def test_total_denominator_and_cross_cohort_uniqueness(self):
        seen = set()
        total = 0
        for key, spec in self.cohorts.items():
            total += spec["denominator"]
            for name in spec["selection"]:
                self.assertNotIn(name, seen, f"sample reused across cohorts: {name}")
                seen.add(name)
        self.assertEqual(total, 142)
        self.assertEqual(self.manifest["total_denominator"], total)
        self.assertEqual(self.manifest["node_source_commit"], "5ce7963b998f5e944b6f18def1dbe23e7e2e164d")
        self.assertEqual(self.manifest["reference_node_version"], "24.24.0")

    def test_baseline_script_reads_the_manifest(self):
        source = (NODE_DIR / "official-baseline.cjs").read_text(encoding="utf-8")
        self.assertIn("official-cohorts.json", source)
        self.assertIn("r82_selected", source)
        self.assertIn("cohort:cohortOf[name]", source)
        self.assertNotIn("const r81Selection=[", source)
        self.assertIn("missing official source", source)


class TestEvidenceSchema(unittest.TestCase):
    def test_valid_envelope_passes(self):
        validate_evidence.validate_envelope(valid_envelope())

    def test_skip_cannot_be_counted_as_pass(self):
        data = valid_envelope()
        data["results"]["pass"] = 2
        data["results"]["skip"] = 0
        with self.assertRaises(validate_evidence.ValidationError):
            validate_evidence.validate_envelope(data)

    def test_missing_required_sections_fail(self):
        for section in ("version", "environment", "parameters", "results", "independent_reference",
                        "performance", "peak_resources", "copy_accounting", "authorization_revocation",
                        "gc_and_close", "ci"):
            data = valid_envelope()
            del data[section]
            with self.assertRaises(validate_evidence.ValidationError, msg=section):
                validate_evidence.validate_envelope(data)

    def test_gc_and_close_and_copy_accounting_are_required_shapes(self):
        data = valid_envelope()
        data["gc_and_close"] = {"after_gc": {}}
        with self.assertRaises(validate_evidence.ValidationError):
            validate_evidence.validate_envelope(data)
        data = valid_envelope()
        data["copy_accounting"]["copied_bytes"] = -1
        with self.assertRaises(validate_evidence.ValidationError):
            validate_evidence.validate_envelope(data)


class TestOfficialReport(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))

    def make_report(self) -> dict:
        rows = []
        selected = []
        for cohort, spec in self.manifest["cohorts"].items():
            for index, name in enumerate(spec["selection"]):
                selected.append(name)
                rows.append({
                    "name": name,
                    "cohort": cohort,
                    "node": {"verdict": "SKIP" if (cohort == "r81" and index == 0) else "PASS"},
                    "core": {"verdict": "PASS" if index == 0 else "FAIL"},
                })
        return {
            "node_source": self.manifest["node_source_commit"],
            "node_version": "v24.24.0",
            "selected": selected,
            "results": rows,
            "r82_selected": self.manifest["cohorts"]["r82"]["selection"],
            "cohorts_manifest": {"file": "official-cohorts.json", "total_denominator": 142,
                                 "denominators": {k: v["denominator"] for k, v in self.manifest["cohorts"].items()}},
        }

    def test_separate_verdicts_are_counted_independently(self):
        summary = validate_evidence.validate_official_report(self.make_report(), self.manifest)
        self.assertEqual(summary["sample"], 142)
        self.assertEqual(summary["node_counts"], {"PASS": 141, "SKIP": 1})
        self.assertEqual(summary["core_counts"], {"PASS": 7, "FAIL": 135})
        self.assertEqual(summary["by_cohort"]["r82"]["total"], 14)

    def test_missing_core_verdict_fails(self):
        report = self.make_report()
        del report["results"][0]["core"]["verdict"]
        with self.assertRaises(validate_evidence.ValidationError):
            validate_evidence.validate_official_report(report, self.manifest)

    def test_case_set_must_match_selection(self):
        report = self.make_report()
        report["selected"].append("test-not-selected.js")
        with self.assertRaises(validate_evidence.ValidationError):
            validate_evidence.validate_official_report(report, self.manifest)

    def test_cohort_denominator_drift_fails(self):
        report = self.make_report()
        report["results"][0]["cohort"] = "r82"
        with self.assertRaises(validate_evidence.ValidationError):
            validate_evidence.validate_official_report(report, self.manifest)

    def test_historical_report_without_r82_stays_valid(self):
        report = self.make_report()
        rows = [r for r in report["results"] if r["cohort"] != "r82"]
        report["results"] = rows
        report["selected"] = [r["name"] for r in rows]
        report["r82_selected"] = []
        report.pop("cohorts_manifest", None)
        # Historical evidence has 128 fixed cases; omit r82 from the validator's current-manifest comparison.
        historical = copy.deepcopy(self.manifest)
        historical["cohorts"].pop("r82")
        summary = validate_evidence.validate_official_report(report, historical)
        self.assertEqual(summary["sample"], 128)


class TestStageARunner(unittest.TestCase):
    def test_no_write_retains_the_failed_suite_diagnostic_and_json_exit_status(self):
        runner = load_module("run_stage_a", "run-stage-a.py")
        failure = {"name": "docs-catalog", "status": "FAIL", "duration_ms": 120001,
                   "detail": "timeout after 120s", "exit_code": None, "argv": []}
        out, err = io.StringIO(), io.StringIO()
        with patch.object(sys, "argv", ["run-stage-a.py", "--level", "module", "--no-write"]), \
                patch.object(runner, "node_version", return_value="v22.12.0"), \
                patch.object(runner, "run_suite", return_value=failure), \
                redirect_stdout(out), redirect_stderr(err):
            self.assertEqual(runner.main(), 1)
        self.assertEqual(json.loads(out.getvalue())["FAIL"], 1)
        self.assertIn("docs-catalog", err.getvalue())
        self.assertIn("timeout after 120s", err.getvalue())

    def test_module_level_entry_reports_unverified_instead_of_fake_pass(self):
        proc = subprocess.run(
            [sys.executable, "tools/node-compat/run-stage-a.py", "--level", "module", "--no-write"],
            cwd=REPO_ROOT, capture_output=True, text=True, timeout=180,
        )
        self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
        summary = json.loads(proc.stdout.strip().splitlines()[-1])
        self.assertEqual(summary["level"], "module")
        self.assertEqual(summary["FAIL"], 0)
        node_version = subprocess.run(["node", "--version"], capture_output=True, text=True).stdout.strip()
        if node_version != "v24.24.0":
            self.assertGreaterEqual(summary["UNVERIFIED"], 1)


if __name__ == "__main__":
    unittest.main()