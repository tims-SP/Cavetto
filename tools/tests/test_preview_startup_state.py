"""Exercise the Preview state callback without a browser, network or real delays."""

import hashlib
import json
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from tools.e2e import preview_startup_state as reader
from tools.tests import test_preview_startup as preview


# Only the runner's own expression is evaluated. Both sides have independent
# synthetic clocks, so a late return need not imply a slow fetch.
PAGE = r"""
const {script, timeout, scenario, ready} = JSON.parse(require("node:fs").readFileSync(0, "utf8"));
const assert = require("node:assert/strict");
const signal = {aborted:false};
let ms = 0, calls = 0;
function expire() {
  ms = timeout;
  signal.aborted = true;
  throw Error("private timeout");
}
const context = {
  AbortSignal:{timeout(value) { assert.equal(value, timeout); return signal; }},
  performance:{now:() => 80 + ms, getEntriesByName:() => []},
  async fetch(url, options) {
    calls++;
    assert.equal(url, "/bridge/state");
    assert.equal(options.signal, signal);
    assert.equal(options.cache, "no-store");
    if (scenario === "headers") expire();
    ms += 2;
    if (scenario === "http") return {ok:false, status:503};
    return {ok:true, async json() {
      if (scenario === "body") expire();
      ms += 2;
      if (scenario === "pending") return {hostErrors:[], browserReports:{workerBooted:false}};
      return ready;
    }};
  },
};
require("node:vm").runInNewContext("(" + script + ")(" + timeout + ")", context).then(result => {
  assert.equal(calls, 1);
  process.stdout.write(JSON.stringify({result, ms}));
});
"""


@unittest.skipUnless(preview.HAS_PLAYWRIGHT, "Preview runner requires Playwright")
class StartupStateTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which("node"), "Page script requires Node")
    def test_request_window_and_page_phase_are_independent(self):
        runner = preview.startup

        class ResourcesReached(Exception):
            pass

        def run(requests, expected, deadline=120):
            clock = SimpleNamespace(now=0)
            report, calls = {}, []

            def evaluate(script, timeout=None):
                if timeout is None:
                    raise ResourcesReached()
                before, scenario, after = requests[len(calls)]
                calls.append(timeout)
                data = dict(script=script, timeout=timeout, scenario=scenario,
                            ready=preview.StartupEvidenceTests.state("private-page"))
                reply = json.loads(subprocess.check_output(["node", "-e", PAGE], input=json.dumps(data).encode()))
                clock.now += (before + reply["ms"] + after) / 1000
                return reply["result"]

            def advance(seconds):
                clock.now += seconds

            with patch.object(runner.time, "monotonic", lambda: clock.now), \
                    patch.object(runner.time, "sleep", advance), self.assertRaises(expected):
                runner.measure(SimpleNamespace(evaluate=evaluate), None, None, None, report, deadline)
            self.assertEqual(calls, [min(10000, deadline * 1000)] * len(requests))
            self.assertNotIn("private", json.dumps(report))
            self.assertEqual(report["stage"], "startup resources" if expected is ResourcesReached else "startup state")
            return report

        for before, after in ((9997, 0), (0, 9997)):
            with self.subTest(before=before, after=after):
                report = run([(before, "ready", after)], TimeoutError)
                self.assertEqual(report["stateRead"], dict(
                    attempt=1, timeoutMs=10000, elapsedMs=10001, deadlineReached=True,
                    outcome="state", pagePhase="complete", pageMs=4, headersMs=2))
        for requests, deadline in (([(0, "headers", 0)], 120), ([(0, "body", 0)], 120),
                                   ([(0, "pending", 0), (0, "headers", 0)], 120), ([(0, "body", 0)], 0.5)):
            with self.subTest(requests=requests, deadline=deadline):
                report = run(requests, TimeoutError, deadline)
                limit = min(10000, deadline * 1000)
                phase = requests[-1][1]
                detail = dict(attempt=len(requests), timeoutMs=limit, elapsedMs=limit, deadlineReached=True,
                              outcome="timeout", pagePhase=phase, pageMs=limit)
                if phase == "body":
                    detail["headersMs"] = 2
                self.assertEqual(report["stateRead"], detail)
        for delay, error in ((9999, TimeoutError), (0, RuntimeError)):
            with self.subTest(delay=delay):
                report = run([(0, "http", delay)], error)
                self.assertEqual(report["httpStatus"], 503)
                self.assertEqual(report["stateRead"], dict(
                    attempt=1, timeoutMs=10000, elapsedMs=delay + 2, deadlineReached=bool(delay),
                    outcome="http", pagePhase="http", pageMs=2, headersMs=2))
        self.assertNotIn("stateRead", run([(9995, "ready", 0)], ResourcesReached))

    def test_first_state_failure_and_helper_digest_survive_report_serialization(self):
        runner = preview.startup
        scripts = Path(runner.__file__).parent
        clock = SimpleNamespace(now=0)

        def slow_body(*args):
            clock.now = 10
            return {"fetchFailure": "timeout", "message": "private detail", "_stateRead": {
                "phase": "body", "pageMs": 10000, "headersMs": 2, "payload": "private body"}}

        def digest(path):
            return hashlib.sha256(path.read_bytes()).hexdigest() if path.parent == scripts else "0" * 64

        with TemporaryDirectory() as home, patch.object(runner, "running"), \
                patch.object(runner, "control_env", return_value={}), patch.object(runner, "sha256", digest), \
                patch.object(runner, "preview_root", return_value=(Path(home), [Path(home) / "demo.js"])), \
                patch.object(runner.suite, "await_descriptor", return_value={"web_url": "about:blank"}), \
                patch.object(runner, "sync_playwright") as driver, patch.object(runner.time, "monotonic", lambda: clock.now):
            browser = driver.return_value.__enter__.return_value.chromium.launch.return_value
            browser.version = "fixture"
            page = browser.new_page.return_value
            page.evaluate.side_effect = slow_body
            args = SimpleNamespace(kit=Path(home), bundle=None, out=Path(home) / "report", executable="mock")
            with self.assertRaisesRegex(TimeoutError, "startup state"):
                runner.check(args)
            page.evaluate.assert_called_once()
            page.reload.assert_not_called()
            raw = (args.out / "report.json").read_text()
            self.assertNotIn("private", raw)
            self.assertNotIn(home, raw)
            report = json.loads(raw)
        self.assertEqual(report["failure"], dict(phase="cold", stage="startup state", type="TimeoutError"))
        self.assertEqual(report["cold"], {"stateRead": dict(attempt=1, timeoutMs=10000, elapsedMs=10000,
                         deadlineReached=True, outcome="timeout", pagePhase="body", pageMs=10000, headersMs=2)})
        self.assertEqual(report["scripts"]["preview_startup_state.py"], digest(scripts / "preview_startup_state.py"))


class StateReadBoundaryTests(unittest.TestCase):
    def test_expired_window_never_issues_a_read(self):
        page, report = Mock(), {}
        with patch.object(reader.time, "monotonic", return_value=2), self.assertRaisesRegex(TimeoutError, "startup state"):
            reader.read_startup_state(page, 1, report)
        page.evaluate.assert_not_called()
        self.assertEqual(report["stateRead"], dict(attempt=1, timeoutMs=0, deadlineReached=True, outcome="notStarted"))

    def test_old_response_and_invalid_measurements_cannot_invent_page_timings(self):
        for timing in (None, {"phase": "private", "pageMs": float("nan")},
                       {"phase": ["headers"], "pageMs": True, "headersMs": -1},
                       {"phase": "body", "pageMs": 3, "headersMs": 4},
                       {"phase": "body", "pageMs": float("inf"), "headersMs": 1}):
            page, report = Mock(), {}
            page.evaluate.return_value = {"fetchFailure": "timeout", "detail": "private", "_stateRead": timing}
            with self.subTest(timing=timing), patch.object(reader.time, "monotonic", return_value=0), \
                    self.assertRaisesRegex(TimeoutError, "startup state"):
                reader.read_startup_state(page, 120, report)
            page.evaluate.assert_called_once()
            self.assertEqual(report["stateRead"], dict(
                attempt=1, timeoutMs=10000, elapsedMs=0, deadlineReached=False, outcome="timeout"))

    def test_evaluation_failure_preserves_exception_and_does_not_replay_or_copy_message(self):
        page, report = Mock(), {}
        failure = RuntimeError("private detail")
        page.evaluate.side_effect = failure
        with patch.object(reader.time, "monotonic", return_value=0), self.assertRaises(RuntimeError) as caught:
            reader.read_startup_state(page, 120, report)
        self.assertIs(caught.exception, failure)
        page.evaluate.assert_called_once()
        self.assertNotIn("private", json.dumps(report))
        self.assertEqual(report["stateRead"], dict(
            attempt=1, timeoutMs=10000, elapsedMs=0, deadlineReached=False, outcome="evaluationError"))
