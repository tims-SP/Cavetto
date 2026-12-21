"""Check iOS launch evidence processing and failure handling on a build host."""
import json
from pathlib import Path
import subprocess
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from tools.e2e import ios_simulator as simulator
from tools.e2e.foundation_mobile import PACKAGE, TestDevice as Device

START = b"CAVETTO_IOS_START:381\r\n"
READY = (START + b"CAVETTO_IOS_RUNTIME:381\r\nCAVETTO_IOS_WINDOW:381\r\n"
         b"CAVETTO_IOS_FRAME:381\r\nCAVETTO_IOS_HOME_DRAWN:381:12\r\n")


class SimulatorLaunch(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.out = self.root / "attempt"

    def test_ignores_unrelated_output_and_requires_the_same_process_and_order(self):
        self.assertIsNone(simulator.launch_progress(START)["frame"])
        self.assertEqual(simulator.launch_progress(b"unrelated\n" + READY),
                         {"stage": "HOME_DRAWN", "pid": 381, "frame": 12})
        for invalid in [READY.replace(b"WINDOW:381", b"WINDOW:702"),
                        READY.replace(START, b""), READY.replace(b":12", b"")]:
            with self.subTest(invalid=invalid), self.assertRaises(RuntimeError):
                simulator.launch_progress(invalid)

    def process(self, data, status=None):
        def popen(command, stdout, **options):
            self.assertEqual(command[:4], ["xcrun", "simctl", "launch", "--console-pty"])
            stdout.write(data)
            stdout.flush()
            return Mock(poll=Mock(return_value=status))
        return patch("subprocess.Popen", side_effect=popen)

    def test_failure_keeps_only_stage_and_captures_before_teardown(self):
        actions = []
        with self.process(START + b"private path\n", 1), \
             patch.object(simulator, "capture", side_effect=lambda *args: actions.append("frame")), \
             patch("subprocess.run", side_effect=lambda *a, **kw: actions.append("terminate")):
            with self.assertRaisesRegex(RuntimeError, "exited during START"):
                with simulator.launched("sim", PACKAGE, self.out, {}):
                    self.fail("should not accept a PID without Home")
        self.assertEqual(actions, ["frame", "terminate"])
        report = (self.out / "launch.json").read_text()
        self.assertNotIn("private path", report)
        self.assertEqual(json.loads(report)["console_exit"], 1)

    def test_observe_the_fresh_device_path_and_check_both_launch_ids(self):
        args = SimpleNamespace(android_serial=None, ios_udid="sim", ios_system=True, out=self.root)
        with patch.object(Device, "execute", return_value=b"/test"):
            device = Device(args)
        with self.process(READY), patch("subprocess.run"), patch.object(simulator, "capture"):
            with device.launch() as endpoint:
                self.assertEqual(device.pid, 381)
                self.assertTrue(endpoint.startswith("http://127.0.0.1:"))
            with self.assertRaisesRegex(RuntimeError, "reused"):
                with device.launch():
                    self.fail("Cold start must have a new process")
        self.assertEqual(json.loads((self.root / "ios-launch-1/launch.json").read_text())["frame"], 12)
        self.assertEqual(json.loads((self.root / "ios-launch-2/launch.json").read_text())["failure"],
                         "RuntimeError")

    def test_timeout_and_capture_failure_are_distinguishable(self):
        with self.process(b""), patch("subprocess.run"), \
             patch.object(simulator, "capture", side_effect=subprocess.TimeoutExpired("simctl", 20)):
            with self.assertRaises(TimeoutError):
                with simulator.launched("sim", PACKAGE, self.out, {}, timeout=0):
                    self.fail("No frame")
        report = json.loads((self.out / "launch.json").read_text())
        self.assertTrue(report["screenshot_unavailable"])
        self.assertEqual(report["failure"], "TimeoutError")
