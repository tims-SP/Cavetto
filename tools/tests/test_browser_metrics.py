import importlib.util
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import MagicMock, Mock, patch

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

    def test_median_excludes_incomplete_samples_and_preserves_missing(self):
        for values, expected in [([None, None, None], None), ([110, None, 130], 120)]:
            with self.subTest(values=values), patch.object(browser_metrics, "process_tree_rss_kib",
                                                           side_effect=values):
                self.assertEqual(browser_metrics.median_tree_rss_kib(10, 3, 0), expected)

    def test_linux_tree_does_not_credit_a_child_after_the_root_exits_or_is_replaced(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(sys, "platform", "linux"), \
                patch.object(browser_metrics, "PROC_ROOT", Path(directory)):
            def process(pid, parent, start, state="S"):
                folder = Path(directory) / str(pid)
                folder.mkdir(exist_ok=True)
                (folder / "status").write_text(f"PPid:\t{parent}\n")
                # The command can contain spaces and delimiters. Start time is stat field 22.
                (folder / "stat").write_text(f"{pid} (renderer ) page) {state} {parent} " +
                                              "0 " * 17 + f"{start} 0 0\n")
            process(11, 10, 95)
            process(12, 11, 96)
            process(13, 9, 97)
            for event in ("steady", "missing", "exit", "reused", "zombie", "detached", "unreadable"):
                process(10, 9, 90)
                process(11, 10, 95)

                def sample(pid):
                    if pid == 10 and event == "missing":
                        return None
                    if pid == 11:
                        if event == "exit":
                            (Path(directory) / "10" / "stat").unlink()
                        elif event == "reused":
                            process(10, 9, 99)
                        elif event == "zombie":
                            process(10, 9, 90, "Z")
                        elif event == "detached":
                            process(11, 9, 95)
                        elif event == "unreadable":
                            return None
                    return {10: 80, 11: 15, 12: 4, 13: 900}[pid]

                with self.subTest(event=event), patch.object(browser_metrics, "process_rss_kib", side_effect=sample):
                    self.assertEqual(browser_metrics.process_tree_rss_kib(10), 99 if event == "steady" else None)

    def test_darwin_tree_uses_one_numeric_sample_without_unrelated_processes(self):
        rows = "  10  9  80\n 11 10 15\n 12 11 4\n 13 9 16\n invalid row\n"
        with patch.object(sys, "platform", "darwin"), patch(
            "subprocess.check_output", return_value=rows
        ) as sample:
            self.assertEqual(browser_metrics.process_tree_rss_kib(10), 99)
            sample.assert_called_once()
            self.assertEqual(browser_metrics.process_rss_kib(10), 80)
            self.assertEqual(set(browser_metrics.process_tree_pids(10)), {10, 11, 12})
            self.assertIsNone(browser_metrics.process_tree_rss_kib(19))

    def test_darwin_failed_sample_has_no_memory_value(self):
        with patch.object(sys, "platform", "darwin"), patch(
            "subprocess.check_output", side_effect=OSError("unavailable")
        ):
            self.assertIsNone(browser_metrics.process_tree_rss_kib(os.getpid()))
            self.assertIsNone(browser_metrics.process_rss_kib(os.getpid()))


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

    def test_web_debug_requires_explicit_unsupported_receipts(self):
        harness = self.harness
        target = {"scope_debug_supported": False, "source_breakpoints_supported": False,
                  "engine": "spidermonkey", "execution_mode": "web-wasi-worker",
                  "backend": "rune", "generation_id": "gen-2"}
        denied = {"ok": False, "error": {"code": "UNSUPPORTED_CAPABILITY", "message": "private"}}
        with patch.object(harness.subprocess, "run") as run:
            run.return_value = Mock(returncode=2, stdout=json.dumps(denied))
            receipts = harness.check_web_debug("cli", "local", "private", 1, target, "gen-2")
            self.assertEqual(set(receipts), {"snapshot", "set-variable", "eval-frame", "breakpoint"})
            self.assertEqual(run.call_count, 4)
            self.assertNotIn("private", str(receipts))
            for status, output in [(0, json.dumps(denied)), (1, "private"), (2, "private"),
                                   (2, '{"ok":true}'), (2, '{"ok":false,"error":{"code":"STALE_PAUSE"}}')]:
                run.return_value = Mock(returncode=status, stdout=output)
                with self.assertRaises(AssertionError) as failure:
                    harness.check_web_debug("cli", "local", "private", 1, target, "gen-2")
                self.assertNotIn("private", str(failure.exception))
            for invalid in [{}, dict(target, scope_debug_supported=True),
                            dict(target, source_breakpoints_supported=None), dict(target, generation_id="gen-1"),
                            dict(target, engine="spidermonkey-other"), dict(target, execution_mode="headless"),
                            dict(target, backend="other")]:
                run.reset_mock()
                with self.assertRaises(AssertionError):
                    harness.check_web_debug("cli", "local", "private", 1, invalid, "gen-2")
                run.assert_not_called()

    @unittest.skipUnless(hasattr(os, "pread"), "The isolated X11 runner uses positional file reads")
    def test_ready_waits_for_a_complete_record_and_leaves_writer_at_eof(self):
        with tempfile.TemporaryFile(buffering=0) as stream:
            stream.write(b'log\nCAVETTO_WEB_BRIDGE_READY:{"engine":"spider')
            process = Mock()

            def publish():
                if process.poll.call_count == 2:
                    stream.write(b'monkey-worker"}\n')
                return None

            process.poll.side_effect = publish
            ready = self.harness.bridge_ready(process, stream, timeout=2)
            self.assertEqual(ready, {"engine": "spidermonkey-worker"})
            self.assertEqual(stream.tell(), os.fstat(stream.fileno()).st_size)

    @unittest.skipUnless(hasattr(os, "pread"), "The isolated X11 runner uses positional file reads")
    def test_ready_rejects_partial_invalid_and_oversize_records_without_echoing(self):
        process = Mock()
        process.poll.return_value = None
        for suffix, reason in [(b"", TimeoutError), (b"\n", RuntimeError), (b"x" * 65536, RuntimeError)]:
            with self.subTest(reason=reason, length=len(suffix)), tempfile.TemporaryFile(buffering=0) as stream:
                stream.write(b'CAVETTO_WEB_BRIDGE_READY:{"preview_test_key":"private-fixture"' + suffix)
                with self.assertRaises(reason) as error:
                    self.harness.bridge_ready(process, stream, timeout=.1)
                self.assertNotIn("private-fixture", str(error.exception))

    def test_chromium_keyring_is_private_and_stopped_on_failure(self):
        harness = self.harness
        env = {"XDG_RUNTIME_DIR": "/private/run", "DBUS_SESSION_BUS_ADDRESS": "private"}
        with patch.object(harness.shutil, "which", return_value="/bin/gnome-keyring-daemon"), \
                patch.object(harness.secrets, "token_hex", return_value="one-use-secret"), \
                patch.object(harness.subprocess, "Popen") as spawn, \
                patch.object(harness.subprocess, "run") as wait:
            daemon = spawn.return_value
            daemon.stdin = MagicMock()
            daemon.poll.return_value = None
            with self.assertRaisesRegex(RuntimeError, "browser failed"):
                with harness.chromium_keyring(env):
                    wait.assert_called_once()
                    self.assertIs(wait.call_args.kwargs["env"], env)
                    self.assertIs(spawn.call_args.kwargs["env"], env)
                    self.assertNotIn("one-use-secret", str(spawn.call_args))
                    daemon.stdin.__enter__.return_value.write.assert_called_once_with(b"one-use-secret")
                    raise RuntimeError("browser failed")
            daemon.terminate.assert_called_once()
            daemon.wait.assert_called_once()

    def test_chromium_without_gnome_keyring_keeps_normal_startup(self):
        with patch.object(self.harness.shutil, "which", return_value=None), \
                patch.object(self.harness.subprocess, "Popen") as spawn:
            with self.harness.chromium_keyring({}):
                spawn.assert_not_called()

    def test_startup_diagnostics_distinguish_missing_layout_without_rpc_payloads(self):
        state = {"hostErrors": ["private"], "frameSeq": 5, "telemetryCount": 4,
                 "browserReports": {"workerBooted": True, "firstContentFrame": {"revision": 3},
                                    "engine": "private", "pageBootId": "private", "sharedArrayBuffer": "private"}}
        query = {"boundsConsistent": False, "matches": [{"name": "private"}]}
        summary = self.harness.startup_summary(state, query)
        self.assertFalse(self.harness.startup_summary({}, {})["bridgeStateReceived"])
        waiting = self.harness.startup_summary({"ok": True}, {})
        self.assertTrue(waiting["bridgeStateReceived"])
        self.assertFalse(waiting["pageReported"])
        self.assertTrue(summary["pageReported"])
        self.assertEqual(summary["hostErrorCount"], 1)
        self.assertTrue(summary["workerBooted"])
        self.assertEqual(summary["firstContentRevision"], 3)
        self.assertEqual(summary["matches"], 1)
        self.assertFalse(summary["positiveBounds"])
        self.assertNotIn("private", json.dumps(summary))
        query["matches"][0]["bounds"] = {"width": 5, "height": 2}
        self.assertTrue(self.harness.startup_summary(state, query)["positiveBounds"])
        self.assertFalse(self.harness.startup_summary(state, query)["ready"])
        query.update(totalMatches=1, boundsConsistent=True, sceneRevision=4, renderedSceneRevision=3)
        self.assertFalse(self.harness.startup_summary(state, query)["ready"])
        query["renderedSceneRevision"] = 4
        self.assertTrue(self.harness.startup_summary(state, query)["ready"])
        query["totalMatches"] = 2
        self.assertFalse(self.harness.startup_summary(state, query)["ready"])
        self.assertFalse(self.harness.startup_summary({}, {})["positiveBounds"])

    def test_missing_prerequisite_is_persisted_but_does_not_pass(self):
        with tempfile.TemporaryDirectory() as td, patch.dict(os.environ, {"GITHUB_SHA": "a" * 40, "GITHUB_RUN_ID": "9"}):
            folder = Path(td)
            cell = self.harness.record_unavailable(folder, "firefox", "solid", {"sharedArrayBuffer": False}, alive=True)
            self.assertEqual(cell, json.loads((folder / "web-firefox-wasm32-solid-full.json").read_text()))
            self.assertEqual(cell["unsupported_reason"], "shared_array_buffer_unavailable")
            report = collect.collect(folder, None, None, [], "a" * 40, "9")
            self.assertEqual(report["unsupported"], [cell])
            self.assertEqual(report["cells"], [])

    def test_canvas_measurement_excludes_browser_and_preview_chrome(self):
        from PIL import Image
        geometry = {"screenX": 0, "screenY": 0, "canvasLeft": 0, "canvasTop": 0,
                    "outerHeight": 240, "innerHeight": 210, "canvasWidth": 320, "canvasHeight": 210}
        image = Image.new("RGB", (320, 240), "black")
        image.paste("white", (0, 0, 320, 70))
        with self.assertRaisesRegex(RuntimeError, "Blank Rune"):
            self.harness.canvas_measurement(image, geometry)
        image.paste("white", (40, 120, 160, 152))
        measured = self.harness.canvas_measurement(image, geometry)
        self.assertEqual(measured["region"], [8, 78, 312, 232])
        self.assertEqual(len(measured["rgb_sha256"]), 64)
        with self.assertRaisesRegex(RuntimeError, "No visible"):
            self.harness.canvas_measurement(image, {**geometry, "screenX": 512})

    def test_timeout_and_crash_cannot_claim_unsupported(self):
        with tempfile.TemporaryDirectory() as td:
            for alive, reports in ((True, {}), (False, {"crossOriginIsolated": False})):
                with self.subTest(alive=alive), self.assertRaises(RuntimeError):
                    self.harness.record_unavailable(Path(td), "firefox", "solid", reports, alive=alive)
            self.assertFalse(list(Path(td).iterdir()))


if __name__ == "__main__":
    unittest.main()
