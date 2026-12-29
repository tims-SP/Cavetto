#!/usr/bin/env python3
from copy import deepcopy
import importlib.util
import json
import subprocess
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
        "schema": "cavetto-standard-suite/v2",
        "mode": mode,
        "platform": platform,
        "arch": arch,
        "backend": "rune",
        "execution_mode": "web-wasi-worker" if platform == "web" else "native-window",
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


def web_ci_cell(framework):
    # The bridge reports its own WAL. Browser persistence is measured in os_smoke.
    full_probe = framework == "solid"
    smoke = dict(browser="chromium", coop_coep=True, engine="spidermonkey-worker",
                 browser_db5_backend="web_opfs_worker", first_frame_ms=1,
                 fetch_gateway_verified=full_probe, db5_reload_persisted=full_probe)
    cell = dict(make_cell("web", "wasm32", framework), browser="chromium", coop_coep=True,
                first_frame_ms=1, commit_sha="a" * 40, ci_run_id="200", os_smoke=smoke,
                wasm_rune_web=True, spidermonkey_worker=True, fetch_gateway_verified=full_probe,
                db5_reload_persisted=full_probe)
    if full_probe:
        cell["scenario_replay"] = dict(replays=5, total_ms=10, events_recorded=5)
    return cell


class TestCollectStandardBaseline(unittest.TestCase):
    def collect(self, *docs, expected=(), strict=False):
        with tempfile.TemporaryDirectory() as td:
            for i, doc in enumerate(docs):
                (Path(td) / f"{i}.json").write_text(json.dumps(doc))
            return MOD.collect(Path(td), None, None, list(expected), "a" * 40, "200", ci_gate=strict)

    def unsupported(self, **changes):
        return {
            "schema": MOD.SUITE_SCHEMA, "platform": "web", "arch": "wasm32",
            "backend": "rune", "mode": "full", "browser": "webkit",
            "framework": "solid", "status": "unsupported", "unsupported_reason": "no_worker",
            "t4_gpu_present_latency_ms": None, **changes,
        }

    def test_reports_unsupported_separately_and_never_uses_it_for_coverage(self):
        solid = make_cell("web", "wasm32")
        uikit = make_cell("web", "wasm32", "uikit")
        skip = self.unsupported()
        report = self.collect(solid, uikit, skip, expected=["web"])
        self.assertEqual([solid, uikit], report["cells"])
        self.assertEqual([skip], report["unsupported"])
        self.assertIn("no_worker", MOD.render_markdown(report))
        with self.assertRaisesRegex(ValueError, "required full"):
            self.collect(skip, self.unsupported(framework="uikit"), expected=["web"])
        for key, value in (("t4_gpu_present_latency_ms", 20), ("unsupported_reason", " "), ("platform", ""),
                           ("os_smoke", {"first_frame_ms": 12}), ("host_benchmark", solid["host_benchmark"])):
            with self.subTest(key=key), self.assertRaises(ValueError):
                self.collect(dict(skip, **{key: value}))

    def test_coverage_requires_same_target_browser_and_mode(self):
        linux = make_cell(framework="uikit")
        for alternate in (make_cell(mode="bench"), make_cell(arch="aarch64")):
            with self.subTest(alternate=alternate), self.assertRaisesRegex(ValueError, "required full"):
                self.collect(linux, alternate, expected=["linux"])
        for changes in ({"browser": "firefox"}, {"coop_coep": False}):
            with self.subTest(changes=changes), self.assertRaisesRegex(ValueError, "required full"):
                self.collect(make_cell("web", "wasm32", "uikit"), dict(make_cell("web", "wasm32"), **changes),
                             expected=["web"])

    def test_rejects_failed_unknown_or_unmeasured_cells(self):
        solid = make_cell()
        for changes in (
            {"execution_mode": "native-headless"}, {"status": "failed"}, {"mode": "other"}, {"backend": "different"},
            {"first_frame_ms": float("nan")}, {"t4_gpu_present_latency_ms": 12},
            {"sdk_action_rtt_us": None}, {"host_benchmark": None},
            {"sdk_action_rtt_us": {"samples": False, "p50_us": 1, "p95_us": 1}},
            {"host_benchmark": dict(solid["host_benchmark"], p95_us=0)},
            {"host_benchmark": dict(solid["host_benchmark"], dropped_or_overwritten=1)},
            {"host_benchmark": dict(solid["host_benchmark"], t4_gpu_present_latency_ms=1)},
        ):
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                self.collect(dict(solid, **changes))
        for key in ("mode", "execution_mode", "t4_gpu_present_latency_ms"):
            with self.subTest(key=key), self.assertRaises(ValueError):
                self.collect({k: v for k, v in solid.items() if k != key})

    def test_host_measurement_belongs_to_the_framework_and_has_no_errors(self):
        cell = make_cell(mode="bench")
        for mode in ("interactive_host_action", "matched_workload_step"):
            host = dict(cell["host_benchmark"], mode=mode)
            self.collect(dict(cell, host_benchmark=host))
            for changes in ({"framework": "redux"}, {"error": "aborted"}):
                with self.subTest(mode=mode, changes=changes), self.assertRaises(ValueError):
                    self.collect(dict(cell, host_benchmark={**host, **changes}))
        for changes in ({"error": "failed"}, {"os_smoke": {"errors": ["missing frame"]}}):
            with self.subTest(changes=changes), self.assertRaisesRegex(ValueError, "errors"):
                self.collect(dict(cell, **changes))

    def test_sdk_fallback_must_have_actual_rtt_samples(self):
        cell = make_cell("web", "wasm32")
        frames = [dict(event_sequence=i, store_sequence=2*i, scene_revision=i+6,
                       frame_id=f"web-frame-{i}", rtt_us=22) for i in range(1, 6)]
        cell["host_benchmark"] = {"mode": "sdk_host_input_fallback", "steps": 5, "framework": "solid",
                                  "confirmed_frames": frames, "dropped_or_overwritten": 0,
                                  "t4_gpu_present_latency_ms": None}
        self.assertEqual([cell], self.collect(cell)["cells"])
        kit = dict(cell, framework="uikit", host_benchmark=dict(cell["host_benchmark"], framework="uikit",
                                                               mode="sdk_ui_act_fallback"))
        self.assertEqual([kit], self.collect(kit)["cells"])
        for changes in ({"confirmed_frames": None}, {"confirmed_frames": frames[:-1]},
                        {"mode": "sdk_host_input_fallback"}, {"framework": "solid"}):
            with self.subTest(changes=changes), self.assertRaisesRegex(ValueError, "SDK"):
                self.collect(dict(kit, host_benchmark={**kit["host_benchmark"], **changes}))
        for field in ("event_sequence", "store_sequence", "scene_revision", "frame_id", "rtt_us"):
            for value in (None, False, 0 if field == "rtt_us" else frames[0][field]):
                invalid = [*frames[:-1], {**frames[-1], field: value}]
                with self.subTest(field=field, value=value), self.assertRaisesRegex(ValueError, "SDK frame"):
                    self.collect(dict(kit, host_benchmark=dict(kit["host_benchmark"], confirmed_frames=invalid)))
        cell["host_benchmark"]["steps"] = 6
        with self.assertRaisesRegex(ValueError, "too few"):
            self.collect(cell)

    def test_source_identity_is_checked_per_cell_and_parity_document(self):
        meta = {"commit_sha": "a" * 40, "ci_run_id": "200"}
        solid = dict(make_cell(), first_frame_ms=1, scenario_replay={"replays": 20, "total_ms": 10, "events_recorded": 20}, **meta)
        parity = {"schema": MOD.PARITY_SCHEMA, "frameworks": ["solid"], "uikit_components": 81,
                  "t4_gpu_present_latency_ms": None, **meta}
        self.assertTrue(self.collect(solid, parity, strict=True)["source_matched"])
        self.assertFalse(self.collect(make_cell())["source_matched"])
        with self.assertRaisesRegex(ValueError, "commit_sha"):
            self.collect(make_cell(), strict=True)
        with self.assertRaisesRegex(ValueError, "commit_sha"):
            self.collect(dict(solid, commit_sha="b" * 40))
        with self.assertRaisesRegex(ValueError, "ci_run_id"):
            self.collect(solid, dict(parity, ci_run_id="201"), strict=True)
        with self.assertRaisesRegex(ValueError, "duplicate parity"):
            self.collect(solid, parity, parity)
        with self.assertRaisesRegex(ValueError, "Duplicate cell"):
            self.collect(solid, solid)

    def test_ci_gate_requires_workflow_cells_and_replay_proof(self):
        identity = {"commit_sha": "a" * 40, "ci_run_id": "200"}
        measured = dict(identity, first_frame_ms=1)
        parity = {"schema": MOD.PARITY_SCHEMA, "frameworks": ["solid"], "uikit_components": 81,
                  "t4_gpu_present_latency_ms": None, **identity}
        replay = {"replays": 20, "total_ms": 10, "events_recorded": 20}
        solid = dict(make_cell(), scenario_replay=replay, **measured)
        uikit = dict(make_cell(framework="uikit"), **measured)
        bench = dict(make_cell(mode="bench"), sdk_action_rtt_us={"samples": 0}, **measured)
        self.collect(parity, solid, uikit, bench, strict=True, expected=["linux"])
        with self.assertRaisesRegex(ValueError, "required full"):
            self.collect(parity, solid, uikit, strict=True, expected=["linux"])
        with self.assertRaisesRegex(ValueError, "Missing .*parity"):
            self.collect(solid, uikit, bench, strict=True, expected=["linux"])
        with self.assertRaisesRegex(ValueError, "recorded replays"):
            self.collect(parity, dict(solid, scenario_replay=None), uikit, bench, strict=True, expected=["linux"])
        with self.assertRaisesRegex(ValueError, "first_frame_ms"):
            self.collect(parity, solid, uikit, dict(bench, first_frame_ms=None), strict=True, expected=["linux"])

        cells = [web_ci_cell(fw) for fw in ("solid", "uikit", "redux")]
        self.collect(*cells, strict=True, expected=["web"])
        with self.assertRaisesRegex(ValueError, "required full"):
            self.collect(*cells[:2], strict=True, expected=["web"])
        with self.assertRaisesRegex(ValueError, "required full"):
            self.collect(*cells[:2], dict(cells[2], browser="firefox"), strict=True, expected=["web"])

    def test_web_ci_requires_actual_worker_in_each_measured_cell(self):
        cells = [web_ci_cell(fw) for fw in ("solid", "uikit", "redux")]
        for current in cells:
            rest = [cell for cell in cells if cell is not current]
            for field in ("spidermonkey_worker", "wasm_rune_web"):
                for value in (None, False, 1, "true"):
                    bad = dict(current)
                    if value is None:
                        del bad[field]
                    else:
                        bad[field] = value
                    with self.subTest(fw=current["framework"], field=field, value=value):
                        with self.assertRaisesRegex(ValueError, "Web Worker"):
                            self.collect(*rest, bad, strict=True, expected=["web"])
        historical = make_cell("web", "wasm32")
        self.assertEqual([historical], self.collect(historical)["cells"])

    def test_web_ci_checks_browser_measurements_and_solid_reload(self):
        cell = web_ci_cell("solid")
        smoke = cell["os_smoke"]
        for change in (None, {}, dict(smoke, engine="spidermonkey"), dict(smoke, browser="webkit"),
                       dict(smoke, coop_coep=1), dict(smoke, browser_db5_backend="native_sqlite_wal"),
                       dict(smoke, first_frame_ms=2)):
            with self.subTest(smoke=change), self.assertRaisesRegex(ValueError, "Web Worker"):
                self.collect(dict(cell, os_smoke=change), strict=True)
        for field in ("db5_reload_persisted", "fetch_gateway_verified"):
            for value in (None, False, 1):
                for bad in (dict(cell, **{field: value}),
                            dict(cell, os_smoke=dict(smoke, **{field: value}))):
                    with self.subTest(field=field, value=value), self.assertRaisesRegex(ValueError, field):
                        self.collect(bad, strict=True)

    def test_android_ci_separates_release_launch_from_debug_control(self):
        sample = {"width": 1920, "height": 1200, "max_stddev": 11.5, "sha256": "c" * 64}
        release = {"apk_variant": "release", "library_sha256": "b" * 64, "pid": 321, "focused": True,
                   "run_as_denied": True, "draw": True, "screenshot": sample}
        smoke = {"apk_variant": "debug", "library_sha256": "b" * 64, "release_smoke": release,
                 "real_input_tap": [150, 80], "screenshot": sample}
        cell = dict(make_cell("android", framework="uikit"), db5_backend="mobile_sandbox_sqlite",
                    commit_sha="a" * 40, ci_run_id="200", first_frame_ms=33.2)
        self.collect(dict(cell, os_smoke=smoke), strict=True)
        for bad in (None, {}, dict(smoke, apk_variant="release"), dict(smoke, library_sha256="d" * 64),
                    dict(smoke, release_smoke=dict(release, run_as_denied=False)),
                    dict(smoke, release_smoke=dict(release, focused=1)),
                    dict(smoke, release_smoke=dict(release, error="launch failed")),
                    dict(smoke, release_smoke=dict(release, draw=False)),
                    dict(smoke, release_smoke=dict(release, screenshot=dict(sample, max_stddev=0))),
                    dict(smoke, screenshot=dict(sample, sha256="missing")),
                    dict(smoke, real_input_tap=[1920, 50]), dict(smoke, real_input_tap=[1, -1])):
            with self.subTest(smoke=bad), self.assertRaises(ValueError):
                self.collect(dict(cell, os_smoke=bad), strict=True)
        # Earlier reports remain available for historical comparisons.
        self.collect(cell, strict=False)

    def test_historical_measurements_never_pass_the_current_regression_gate(self):
        baseline = ROOT / "benchmarks/results/standard-baseline.json"
        raw = json.loads(baseline.read_text())
        with self.assertRaisesRegex(ValueError, "incompatible suite schema"):
            self.collect(make_cell(), raw["cells"][0])
        with tempfile.TemporaryDirectory() as td:
            (Path(td) / "current.json").write_text(json.dumps(make_cell()))
            with self.assertRaisesRegex(ValueError, "invalid standard baseline"):
                MOD.collect(Path(td), None, baseline, [], "local", "0")
            candidate = MOD.collect(Path(td), None, Path(td) / "missing.json", [], "local", "0")
        self.assertEqual(candidate["comparison_status"], "unverified")
        self.assertIn("unverified", MOD.render_markdown(candidate))

    def test_ci_rejects_untraceable_and_self_comparisons(self):
        cell = dict(make_cell(framework="uikit"), commit_sha="a" * 40, ci_run_id="3", first_frame_ms=50)
        with tempfile.TemporaryDirectory() as td:
            path = Path(td)
            (path / "current.json").write_text(json.dumps(cell))
            baseline = path / "reference.json"
            reference = dict(schema=MOD.BASELINE_SCHEMA, cells=[dict(cell, ci_run_id="1")],
                             source_matched=True, ci_run_id="1", commit_sha="a" * 40,
                             comparison_status="unverified", t4_gpu_present_latency_ms=None, violations=[])
            for matched, run, recorded in ((False, "1", "1"), (True, "3", "3"), (True, "1", "2")):
                baseline.write_text(json.dumps(dict(reference, cells=[dict(cell, ci_run_id=recorded)],
                                                    source_matched=matched, ci_run_id=run)))
                with self.assertRaisesRegex(ValueError, "independently recorded CI baseline"):
                    MOD.collect(path, None, baseline, [], "a" * 40, "3", ci_gate=True)
            baseline.write_text(json.dumps(reference))
            report = MOD.collect(path, None, baseline, [], "a" * 40, "3", ci_gate=True)
            self.assertEqual(report["comparison_status"], "compared")

    def test_ci_validates_independently_collected_replays_parity_and_host_proofs(self):
        with tempfile.TemporaryDirectory() as td:
            path = Path(td)
            platforms = ["linux", "web"]
            docs = [web_ci_cell(fw) for fw in ("solid", "uikit", "redux")]
            for fw, mode in (("solid", "full"), ("solid", "bench"), ("uikit", "full")):
                cell = dict(make_cell(framework=fw, mode=mode), first_frame_ms=3)
                if fw == "solid" and mode == "full":
                    cell["scenario_replay"] = dict(replays=20, events_recorded=20, total_ms=30)
                docs.append(cell)
            docs.append(dict(schema=MOD.PARITY_SCHEMA, frameworks=["solid"],
                             uikit_components=81, t4_gpu_present_latency_ms=None))
            for run in ("1", "2"):
                folder = path / run
                folder.mkdir()
                for i, doc in enumerate(docs):
                    (folder / f"{i}.json").write_text(json.dumps(dict(doc, commit_sha="a" * 40, ci_run_id=run)))
            reference = MOD.collect(path / "1", None, None, platforms, "a" * 40, "1", ci_gate=True)
            self.assertEqual(reference["comparison_status"], "unverified")

            def compare(report):
                baseline = path / "reference.json"
                baseline.write_text(json.dumps(report))
                return MOD.collect(path / "2", None, baseline, platforms, "a" * 40, "2",
                                   warn_only_latency=True, ci_gate=True)

            self.assertEqual(compare(reference)["comparison_status"], "compared")
            for name, change in {
                "worker": lambda r: r["cells"][0].update(spidermonkey_worker=False),
                "replay": lambda r: r["cells"][3].pop("scenario_replay"),
                "replay error": lambda r: r["cells"][3]["scenario_replay"].update(errors=["diverged"]),
                "SDK error": lambda r: r["cells"][0]["sdk_action_rtt_us"].update(error="timeout"),
                "bench SDK error": lambda r: r["cells"][4]["sdk_action_rtt_us"].update(error="timeout"),
                "coverage": lambda r: r["cells"].pop(4),
                "missing parity": lambda r: r.pop("parity"),
                "parity source": lambda r: r["parity"].update(commit_sha="b" * 40),
                "parity status": lambda r: r["parity"].update(status="failed"),
                "framework": lambda r: r["cells"][4]["host_benchmark"].update(framework="redux"),
                "missing T4": lambda r: r.pop("t4_gpu_present_latency_ms"),
                "measured T4": lambda r: r.update(t4_gpu_present_latency_ms=16),
                "failed": lambda r: r.update(comparison_status="failed"),
                "violations": lambda r: r.update(violations=["failed"]),
                "unsupported": lambda r: r["unsupported"].append(r["cells"][0]),
            }.items():
                with self.subTest(name=name), self.assertRaises(ValueError):
                    broken = deepcopy(reference)
                    change(broken)
                    compare(broken)
            for changed in (dict(steps=1), dict(mode="interactive_host_action")):
                previous = deepcopy(reference)
                previous["cells"][4]["host_benchmark"].update(changed)
                self.assertEqual(compare(previous)["comparison_status"], "failed")

    def test_rejects_non_null_t4(self):
        with tempfile.TemporaryDirectory() as td:
            p = Path(td) / "cell.json"
            p.write_text(json.dumps(make_cell(t4=16.6)))
            with self.assertRaises(ValueError):
                MOD.collect(Path(td), None, None, [], "sha1", "run1")

    def test_rejects_missing_framework_on_expected_platform(self):
        with tempfile.TemporaryDirectory() as td:
            (Path(td) / "solid.json").write_text(json.dumps(make_cell(framework="solid")))
            with self.assertRaises(ValueError):
                MOD.collect(Path(td), None, None, ["linux"], "sha1", "run1")

    def test_cli_preserves_inputs_and_references_before_writing_either_report(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            cell = root / "suite" / "nested" / "cell.json"
            cell.parent.mkdir(parents=True)
            cell.write_text(json.dumps(make_cell()))
            parity = root / "contract.json"
            parity.write_text(json.dumps(dict(schema=MOD.PARITY_SCHEMA, frameworks=["solid"], uikit_components=81,
                                              t4_gpu_present_latency_ms=None)))
            baseline = root / "baseline.json"
            baseline.write_text(json.dumps(dict(schema=MOD.BASELINE_SCHEMA, cells=[make_cell()])))
            baseline.with_suffix(".md").write_text("prior reference")
            alias = root / "linked.json"
            alias.hardlink_to(cell)
            report, summary = root / "report.json", root / "report.md"

            def run(output, markdown, *extra):
                return subprocess.run([sys.executable, "-B", MOD.__file__, "--suite-dir", root / "suite",
                                       "--parity-json", parity, "--baseline", baseline, "--out-json", output,
                                       "--out-md", markdown, *extra], capture_output=True)

            def snapshot():
                return {path: path.read_bytes() for path in root.rglob("*") if path.is_file()}

            original = snapshot()
            for output, markdown in ((baseline, summary), (report, baseline.with_suffix(".md")),
                                     (cell, summary), (report, parity), (alias, summary), (report, report)):
                with self.subTest(output=output, markdown=markdown):
                    result = run(output, markdown, "--no-baseline-check")
                    self.assertEqual(result.returncode, 2, result.stderr)
                    self.assertEqual(snapshot(), original)
            result = run(report, summary)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(json.loads(report.read_text())["comparison_status"], "compared")
            self.assertIn("compared", summary.read_text(encoding="utf-8"))
            for path, content in original.items():
                self.assertEqual(path.read_bytes(), content)
            for existing in (baseline, baseline.with_suffix(".md")):
                saved = snapshot()
                result = run(report, summary, "--write-baseline")
                self.assertEqual(result.returncode, 2, result.stderr)
                self.assertEqual(snapshot(), saved)
                existing.unlink()

    def test_hard_violation_vs_soft_warning_against_baseline(self):
        with tempfile.TemporaryDirectory() as td:
            td_path = Path(td)
            base_dir = td_path / "base"
            base_dir.mkdir()
            base_doc = {
                "schema": "cavetto-standard-baseline/v2",
                "cells": [
                    make_cell(framework="solid", p50=25_000, ops=100),
                    make_cell(framework="uikit", p50=25_000, ops=100),
                ],
            }
            base_file = base_dir / "standard-baseline.json"
            base_file.write_text(json.dumps(base_doc))

            # Soft warning (+40% latency) -> no violation
            cur_dir = td_path / "cur_warn"
            cur_dir.mkdir()
            (cur_dir / "solid.json").write_text(json.dumps(make_cell(framework="solid", p50=35_000, ops=100)))
            (cur_dir / "uikit.json").write_text(json.dumps(make_cell(framework="uikit", p50=25_500, ops=100)))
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
