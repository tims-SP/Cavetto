import importlib.util
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

REPO_ROOT = Path(__file__).resolve().parents[2]


def _load(name: str, rel: str):
    spec = importlib.util.spec_from_file_location(name, REPO_ROOT / rel)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


browser_metrics = _load("browser_metrics", "tools/e2e/browser_metrics.py")
collect = _load("collect_standard_baseline", "tools/collect_standard_baseline.py")


class TestBrowserMetrics(unittest.TestCase):
    def test_own_process_has_positive_rss(self):
        rss = browser_metrics.process_rss_kib(os.getpid())
        self.assertIsNotNone(rss)
        self.assertGreater(rss, 0)

    def test_process_tree_contains_self(self):
        pids = browser_metrics.process_tree_pids(os.getpid())
        self.assertIn(os.getpid(), pids)

    def test_tree_rss_covers_at_least_own_process(self):
        own = browser_metrics.process_rss_kib(os.getpid())
        tree = browser_metrics.process_tree_rss_kib(os.getpid())
        self.assertIsNotNone(tree)
        self.assertGreaterEqual(tree, own)

    def test_median_is_stable_across_samples(self):
        # Separate live sampling windows can drift as the test process allocates.
        with patch.object(browser_metrics, "process_tree_rss_kib", side_effect=[120, 900, 100]) as sample:
            median = browser_metrics.median_tree_rss_kib(os.getpid(), samples=3, interval_s=0.0)
        self.assertEqual(sample.call_count, 3)
        self.assertEqual(median, 120)

    def test_missing_pid_returns_none(self):
        self.assertIsNone(browser_metrics.process_rss_kib(2**31 - 1))
        self.assertIsNone(browser_metrics.process_tree_rss_kib(2**31 - 1))


class TestWebMetricCells(unittest.TestCase):
    def _cell(self, **overrides):
        cell = {
            "schema": collect.SUITE_SCHEMA,
            "platform": "web",
            "arch": "wasm32",
            "backend": "rune",
            "execution_mode": "web-wasi-worker",
            "framework": "solid",
            "mode": "full",
            "db5_backend": "web_opfs_worker",
            "t4_gpu_present_latency_ms": None,
            "first_frame_ms": 1875.25,
            "browser_tree_rss_kib": 512000,
            "ua_memory_bytes": 209715200,
        }
        cell.update(overrides)
        return cell

    def test_accepts_web_metrics(self):
        collect.validate_suite_cell(self._cell(), Path("cell.json"))

    def test_rejects_non_positive_first_frame(self):
        with self.assertRaisesRegex(ValueError, "first_frame_ms must be a positive number"):
            collect.validate_suite_cell(self._cell(first_frame_ms=0), Path("cell.json"))

    def test_rejects_bool_metrics(self):
        with self.assertRaisesRegex(ValueError, "browser_tree_rss_kib must be a positive number"):
            collect.validate_suite_cell(self._cell(browser_tree_rss_kib=True), Path("cell.json"))

    def test_still_rejects_filled_t4(self):
        with self.assertRaisesRegex(ValueError, "t4_gpu_present_latency_ms must stay strictly null"):
            collect.validate_suite_cell(self._cell(t4_gpu_present_latency_ms=12.5), Path("cell.json"))

    def test_rejects_bad_os_smoke_metric(self):
        cell = self._cell(os_smoke={"first_frame_ms": 1800, "browser_tree_rss_kib": -1})
        with self.assertRaisesRegex(ValueError, "os_smoke.browser_tree_rss_kib"):
            collect.validate_suite_cell(cell, Path("cell.json"))

    def test_missing_metrics_stay_accepted(self):
        cell = self._cell()
        for key in ("first_frame_ms", "browser_tree_rss_kib", "ua_memory_bytes"):
            cell.pop(key)
        collect.validate_suite_cell(cell, Path("cell.json"))



class TestUnsupportedCells(unittest.TestCase):
    def _cell(self):
        return {
            "schema": collect.SUITE_SCHEMA,
            "mode": "full",
            "platform": "web",
            "arch": "wasm32",
            "backend": "rune",
            "execution_mode": "web-wasi-worker",
            "framework": "solid",
            "browser": "webkit",
            "status": "unsupported",
            "unsupported_reason": "shared_array_buffer_unavailable",
            "first_frame_ms": None,
            "process_rss_kib": None,
            "t4_gpu_present_latency_ms": None,
        }

    def test_unsupported_cell_needs_no_db5_backend(self):
        collect.validate_suite_cell(self._cell(), Path("cell.json"))

    def test_unsupported_cell_requires_reason(self):
        cell = self._cell()
        cell.pop("unsupported_reason")
        with self.assertRaisesRegex(ValueError, "unsupported_reason"):
            collect.validate_suite_cell(cell, Path("cell.json"))

    def test_unsupported_cell_must_not_claim_first_frame(self):
        cell = self._cell()
        cell["first_frame_ms"] = 1200
        with self.assertRaisesRegex(ValueError, "must not report first_frame_ms"):
            collect.validate_suite_cell(cell, Path("cell.json"))


class TestWebTrialEvidence(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with patch.object(sys, "path", [str(REPO_ROOT / "tools/e2e"), *sys.path]):
            cls.harness = _load("web_chrome_e2e", "tools/e2e/run-web-chrome-e2e.py")

    def test_missing_prerequisite_is_persisted_but_does_not_pass(self):
        with tempfile.TemporaryDirectory() as td, patch.dict(os.environ, {"GITHUB_SHA": "a" * 40, "GITHUB_RUN_ID": "9"}):
            folder = Path(td)
            cell = self.harness.record_unavailable(folder, "firefox", "solid", {"sharedArrayBuffer": False}, alive=True)
            self.assertEqual(cell, json.loads((folder / "web-firefox-wasm32-solid-full.json").read_text()))
            self.assertEqual(cell["unsupported_reason"], "shared_array_buffer_unavailable")
            report = collect.collect(folder, None, None, [], "a" * 40, "9")
            self.assertEqual(report["unsupported"], [cell])
            self.assertEqual(report["cells"], [])

    def test_timeout_and_crash_cannot_claim_unsupported(self):
        with tempfile.TemporaryDirectory() as td:
            for alive, reports in ((True, {}), (False, {"crossOriginIsolated": False})):
                with self.subTest(alive=alive), self.assertRaises(RuntimeError):
                    self.harness.record_unavailable(Path(td), "firefox", "solid", reports, alive=alive)
            self.assertFalse(list(Path(td).iterdir()))


if __name__ == "__main__":
    unittest.main()
