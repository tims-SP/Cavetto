"""Negative checks for SDK session continuity. No graphical hosts are started here."""

from contextlib import nullcontext, redirect_stdout
from importlib import import_module
from io import StringIO
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, call, patch

with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1] / "e2e"), *sys.path]):
    sessions = import_module("run-project-sessions")
    preview = import_module("run-web-project")


class SessionContinuity(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.ready = Path(temp.name) / "ready"
        self.ready.touch()
        self.input = {"value": ""}
        self.web = SimpleNamespace(target="web", ready=self.ready, node=lambda _: self.input)
        self.web.worker = object()
        self.web.page = SimpleNamespace(workers=[self.web.worker])
        self.state = dict(browserReports=dict(pageBootId="initial"), generation=1)
        self.web.state = lambda: self.state

    def test_page_refresh_or_worker_replacement_loses_the_original_session(self):
        session = sessions.Session(self.web)
        self.state["browserReports"]["pageBootId"] = "fresh"
        with self.assertRaises(AssertionError):
            session.check()
        self.state["browserReports"]["pageBootId"] = "initial"
        self.web.page.workers = [object()]
        with self.assertRaises(AssertionError):
            session.check()

    def test_an_unchanged_window_number_does_not_prove_the_same_native_owner(self):
        pid = "101"
        window = SimpleNamespace(wid="12", active=lambda: None, command=lambda *args: pid)
        native = SimpleNamespace(target="native", ready=self.ready, window=window,
                                 node=lambda _: self.input, engine_observation=lambda: dict(generation=1))
        session = sessions.Session(native)
        pid = "102"
        with self.assertRaises(AssertionError):
            session.check()

    def test_same_named_replacement_descriptor_is_not_continuity(self):
        session = sessions.Session(self.web)
        other = self.ready.with_suffix(".new")
        other.touch()
        other.replace(self.ready)
        with self.assertRaises(AssertionError):
            session.check()

    def test_unexpected_peer_input_is_detected_before_an_edit_can_hide_it(self):
        session = sessions.Session(self.web)
        self.input["value"] = "sent to the other host"
        with self.assertRaises(AssertionError):
            session.check()


class OverlappingHosts(unittest.TestCase):
    def test_a_boundary_failure_on_the_last_reopen_stops_before_input(self):
        build = {"revision": "rev-a"}
        for survivor in ("native", "web"):
            native, web = Mock(target="native"), Mock(target="web")
            for host in (native, web):
                host.check_map.return_value = build["revision"]
                host.ready.exists.return_value = False
            web.check_boundaries.side_effect = [None, None, AssertionError("unexpected access")]
            live = Mock()
            peers = [Mock(original=(attempt,)) for attempt in range(3)]
            hosts = (native, web) if survivor == "native" else (web, native)
            opened = [nullcontext(host) for host in [live, *peers]]
            with (self.subTest(survivor=survivor), patch.object(sessions, "opened", side_effect=opened),
                  patch.object(sessions, "project_artifact", return_value=build)):
                with self.assertRaisesRegex(AssertionError, "unexpected access"):
                    sessions.exercise(*hosts, build=build)
                self.assertEqual(web.check_boundaries.call_count, 3)
                native.check_boundaries.assert_not_called()
                self.assertEqual(live.edit.call_count, 4)
                peers[-1].edit.assert_not_called()


class PreviewLifecycle(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        project = self.project = object.__new__(preview.Project)
        project.root = project.output = project.temp = Path(temp.name)
        project.ready = project.root / "ready"
        project.ready.write_text('{"preview_url":"http://127.0.0.1:1/"}')
        project.env = {}
        project.record = Mock()
        project.browser = Mock()
        self.context = project.browser.new_context.return_value
        self.page = self.context.new_page.return_value
        self.page.is_closed.return_value = False
        self.launch = self.enterContext(patch.object(preview.subprocess, "Popen"))
        self.process = self.launch.return_value
        self.process.poll.return_value = None

    def test_setup_errors_close_the_new_context(self):
        for step in (self.context.new_page, self.launch):
            with self.subTest(step=step):
                self.context.close.reset_mock()
                step.side_effect = OSError("setup error")
                with self.assertRaisesRegex(OSError, "setup error"), self.project.preview_host(False):
                    self.fail("failed startup reached the application")
                self.context.close.assert_called_once_with()
                step.side_effect = None

    def test_context_close_failure_still_stops_and_reaps_preview(self):
        self.context.close.side_effect = RuntimeError("context close")
        self.process.wait.side_effect = [subprocess.TimeoutExpired("test process", 15), 0]
        with self.assertRaisesRegex(RuntimeError, "context close"), self.project.preview_host(False):
            pass
        self.process.send_signal.assert_called_once_with(signal.SIGTERM)
        self.process.kill.assert_called_once_with()
        self.assertEqual(self.process.wait.call_args_list, [call(timeout=15), call()])

    def test_failure_reports_only_structured_diagnostics(self):
        marker = "raw diagnostic from temporary session"

        def launch(*_args, stdout, **_kwargs):
            print(marker, file=stdout)
            return self.process

        self.launch.side_effect = launch
        output = StringIO()
        with redirect_stdout(output), self.assertRaisesRegex(RuntimeError, "scenario"), self.project.preview_host(False):
            listeners = {name: handler for (name, handler), _ in self.page.on.call_args_list}
            listeners["console"](SimpleNamespace(type="error", text=marker))
            listeners["pageerror"](RuntimeError(marker))
            raise RuntimeError("scenario")
        self.assertNotIn(marker, output.getvalue() + str(self.project.record.call_args_list))
        self.project.record.assert_any_call("failed", error="RuntimeError", exit_status=None)
        self.page.screenshot.assert_called_once()
        self.context.close.assert_called_once_with()
        self.process.wait.assert_called_once_with(timeout=15)

    def test_stale_descriptor_after_normal_exit_still_fails(self):
        with self.assertRaisesRegex(AssertionError, "stale Web Preview"), self.project.preview_host(False):
            pass
