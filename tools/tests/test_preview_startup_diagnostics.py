"""Only fixed CLI action categories belong in Preview startup evidence."""
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from tools.e2e.dev_credentials import control_failure
from tools.tests import test_preview_startup as preview


def rejection(code, message):
    payload = {"error": {"code": code, "message": message}, "detail": "private body"}
    return subprocess.CompletedProcess(["private-cli"], 2, json.dumps(payload), "private stderr")


class ActionDiagnosticsTests(unittest.TestCase):
    def test_action_classification_excludes_untrusted_codes_messages_and_partial_reasons(self):
        failed = {"code": "HOST_ACTION_FAILED"}
        timeout = {**failed, "category": "Rune paint timeout"}
        prefix = "Timed out waiting for Rune to paint revision 47 ("
        for code, message, expected in (
            ("HOST_ACTION_FAILED", prefix + "older snapshot, budget 1200ms)", {**timeout, "paintReason": "older snapshot"}),
            ("HOST_ACTION_FAILED", prefix + "older snapshot-private, budget 1200ms)", timeout),
            ("HOST_ACTION_FAILED", "Stale Web input geometry private", {**failed, "category": "stale Web coordinates"}),
            ("HOST_ACTION_FAILED", "private", failed),
            ("HOST_ACTION_EXPIRED", "private", {"code": "HOST_ACTION_EXPIRED"}),
            ("HOST_ACTION_RESULT_UNKNOWN", "private", {"code": "HOST_ACTION_RESULT_UNKNOWN"}),
            ("PRIVATE_BUSINESS_CODE", prefix + "no new frame, budget 1200ms)", {}),
            (["HOST_ACTION_FAILED"], "private", {}),
        ):
            with self.subTest(code=code, message=message):
                error = control_failure("act", rejection(code, message))
                self.assertEqual(error.action_details, expected)
        other = control_failure("query", rejection("HOST_ACTION_FAILED", "Stale Web input geometry"))
        self.assertFalse(hasattr(other, "action_details"))


@unittest.skipUnless(preview.HAS_PLAYWRIGHT, "Web acceptance requires Playwright")
class StartupReportTests(unittest.TestCase):
    def test_act_failure_records_safe_reason_and_duration_once_without_confirming_or_replaying(self):
        startup = preview.startup
        failure = rejection("HOST_ACTION_FAILED", "Timed out waiting for Rune to paint revision 47 "
                            "(frame late by 219ms, budget 1200ms, last painted 46) /private/project")
        accepted = subprocess.CompletedProcess([], 0, "{}", "")
        assets = [dict(path=path, start=1, end=3, bytes=1) for path in (
            "/bridge/source", "/pkg/cavetto_rune_web_host_bg.wasm", "/pkg/cavetto_spidermonkey.wasm")]
        with TemporaryDirectory() as home, patch.object(startup, "running"), \
                patch.object(startup, "preview_root", return_value=(Path(home), [Path(home) / "demo.js"])), \
                patch.object(startup, "provenance", return_value={}), \
                patch.object(startup.suite, "await_descriptor", return_value={"web_url": "about:blank"}), \
                patch.object(startup.suite, "wait_bounds"), patch.object(startup, "sync_playwright") as driver, \
                patch.object(subprocess, "run", side_effect=[accepted, failure]) as run:
            browser = driver.return_value.__enter__.return_value.chromium.launch.return_value
            browser.version = "fixture"
            page = browser.new_page.return_value
            page.evaluate.side_effect = [preview.StartupEvidenceTests.state("private-page"), assets]
            args = SimpleNamespace(kit=Path(home), bundle=None, out=Path(home) / "report", executable="mock")
            with self.assertRaisesRegex(RuntimeError, "Rune paint timeout, late frame"):
                startup.check(args)
            self.assertEqual([call.args[0][3] for call in run.call_args_list], ["acquire", "act"])
            page.reload.assert_not_called()
            raw = (args.out / "report.json").read_text()
            self.assertNotIn("private", raw)
            self.assertNotIn(home, raw)
            report = json.loads(raw)
        self.assertEqual(report["cold"]["actions"], [])
        failure = report["failure"]
        self.assertGreaterEqual(failure.pop("cliMs"), 0)
        self.assertEqual(failure, {"phase": "cold", "stage": "showcase-slider-inc", "type": "RuntimeError",
                                   "command": "act", "code": "HOST_ACTION_FAILED",
                                   "category": "Rune paint timeout", "paintReason": "late frame"})
