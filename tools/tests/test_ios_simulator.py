"""Check iOS launch evidence processing and failure handling on a build host."""
from contextlib import contextmanager, nullcontext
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

    @contextmanager
    def process(self, data, *, status=0, alive=True, error=b"", pid=381, actions=None):
        (self.root / "tmp").mkdir(exist_ok=True)

        def popen(command, stdout, stderr, env):
            self.assertEqual(command[:3], ["xcrun", "simctl", "launch"])
            self.assertEqual(command[-1], PACKAGE)
            self.assertEqual(len(command), 5)
            nonce = env["SIMCTL_CHILD_CAVETTO_IOS_ATTEMPT"]
            (self.root / "tmp" / f"cavetto-{nonce}.launch").write_bytes(data)
            stdout.write(f"{PACKAGE}: {pid}\n".encode())
            stderr.write(error)
            return Mock(poll=Mock(return_value=status))

        def terminate(command, **kw):
            self.assertEqual(command[2], "terminate")
            if actions is not None:
                actions.append("terminate")

        with patch("subprocess.Popen", side_effect=popen), patch("subprocess.run", side_effect=terminate), \
             patch("subprocess.check_output", return_value=str(self.root)), \
             patch.object(simulator, "alive", side_effect=lambda value: alive if value else None):
            yield
        self.assertEqual(list((self.root / "tmp").iterdir()), [])

    def failed(self, *, error=RuntimeError, timeout=1):
        with self.assertRaises(error):
            with simulator.launched("sim", PACKAGE, self.out, {}, timeout=timeout):
                self.fail("Launch must require matching PIDs, ordered markers and a frame")
        return json.loads((self.out / "launch.json").read_text())

    def test_failure_keeps_only_stage_and_captures_before_teardown(self):
        actions = []
        with self.process(START + b"private path\n", alive=False, actions=actions), \
             patch.object(simulator, "capture", side_effect=lambda *args: actions.append("frame")):
            report = self.failed()
        self.assertEqual(actions, ["frame", "terminate"])
        self.assertNotIn("private path", json.dumps(report))
        self.assertEqual(report["simctl_exit"], 0)
        self.assertEqual(report["simctl_pid"], report["pid"])
        self.assertEqual(report["stage"], "START")
        self.assertIs(report["app_pid_alive"], False)

    def test_simctl_error_keeps_domain_and_code_only(self):
        message = b"(domain=FBSOpenApplicationServiceErrorDomain, code=3): private detail"
        with self.process(b"", status=3, error=message), patch.object(simulator, "capture"):
            report = self.failed()
        self.assertEqual(report["simctl_error"], {"domain": "FBSOpenApplicationServiceErrorDomain", "code": 3})
        self.assertNotIn("private detail", json.dumps(report))
        self.assertIsNone(report["simctl_pid"])
        self.assertIsNone(report["app_pid_alive"])

    def test_launcher_still_pending_with_no_app_receipt_is_inconclusive(self):
        with self.process(b"", status=None), patch.object(simulator, "capture"):
            report = self.failed(error=TimeoutError, timeout=0.05)
        self.assertIsNone(report["simctl_exit"])
        self.assertIsNone(report["pid"])
        self.assertIsNone(report["app_pid_alive"])

    def test_live_os_pid_without_receipt_does_not_prove_a_frame(self):
        with self.process(b""), patch.object(simulator, "capture"):
            report = self.failed(error=TimeoutError, timeout=0.05)
        self.assertEqual(report["simctl_pid"], 381)
        self.assertIsNone(report["pid"])
        self.assertTrue(report["app_pid_alive"])

    def test_control_error_before_window_is_distinct_from_app_exit(self):
        with self.process(START + b"CAVETTO_IOS_RUNTIME:381\nCAVETTO_IOS_ERROR:381\n"), \
             patch.object(simulator, "capture"):
            report = self.failed()
        self.assertTrue(report["app_error"])
        self.assertEqual(report["stage"], "RUNTIME")
        self.assertNotIn("control_attached", report)

    def test_reject_receipt_for_a_different_process(self):
        with self.process(READY, pid=382), patch.object(simulator, "capture"):
            report = self.failed()
        self.assertEqual((report["pid"], report["simctl_pid"]), (381, 382))

    def test_product_needs_no_control_server(self):
        with self.process(READY):
            with simulator.launched("sim", PACKAGE, self.out, {}) as pid:
                self.assertEqual(pid, 381)
        self.assertNotIn("control_attached", json.loads((self.out / "launch.json").read_text()))

    def test_observe_the_fresh_device_path_and_check_both_launch_ids(self):
        args = SimpleNamespace(android_serial=None, ios_udid="sim", ios_system=True, out=self.root)
        with patch.object(Device, "execute", return_value=b"/test"):
            device = Device(args)
        ready = READY.replace(b"CAVETTO_IOS_WINDOW", b"CAVETTO_IOS_CONTROL:381\nCAVETTO_IOS_WINDOW")
        with self.process(ready), patch.object(simulator, "capture"):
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
        with self.process(b""), \
             patch.object(simulator, "capture", side_effect=subprocess.TimeoutExpired("simctl", 20)):
            with self.assertRaises(TimeoutError):
                with simulator.launched("sim", PACKAGE, self.out, {}, timeout=0):
                    self.fail("No frame")
        report = json.loads((self.out / "launch.json").read_text())
        self.assertTrue(report["screenshot_unavailable"])
        self.assertEqual(report["failure"], "TimeoutError")

    def run_smoke(self, *, launch_status=0, fail_command=None, after_resume=None):
        from PIL import Image
        from tools.e2e import foundation_mobile

        def run(command, **kwargs):
            if command[2] == "install" and fail_command == "install":
                self.assertTrue(kwargs["check"])
                raise subprocess.CalledProcessError(163, command)

        def output(command, **kwargs):
            if command[2] == "get_app_container":
                return str(self.root)
            self.assertEqual(command[2], "launch")
            if command[-1] == fail_command:
                raise subprocess.CalledProcessError(163, command)
            pid = 381 if command[-1] == PACKAGE else 382
            return f"{command[-1]}: {pid}\n".encode()

        def capture(udid, path):
            # A cached Home frame can still look correct after process exit.
            image = Image.new("RGB", (40, 40), "black")
            if path.name != "away.png":
                image.paste("white", (0, 0, 20, 40))
            image.save(path)
            if path.name == "resumed.png" and after_resume:
                after_resume(next((self.root / "tmp").glob("*.launch")), live)

        with self.process(READY, status=launch_status), \
             patch.object(foundation_mobile, "fresh_iphone", return_value=nullcontext("sim")), \
             patch("subprocess.run", side_effect=run), patch("subprocess.check_output", side_effect=output), \
             patch.object(simulator, "capture", side_effect=capture), \
             patch.object(simulator, "alive", return_value=True) as live:
            simulator.smoke(self.root / "fixture.zip", PACKAGE, self.out)

    def test_smoke_rejects_exit_after_foreground_acknowledgement(self):
        def exited(receipt, live):
            live.return_value = False

        with self.assertRaisesRegex(RuntimeError, "exited"):
            self.run_smoke(after_resume=exited)
        self.assertFalse((self.out / "resume.json").exists())
        self.assertFalse(json.loads((self.out / "launch.json").read_text())["app_pid_alive"])

    def test_smoke_rejects_late_error_even_with_matching_frame_and_pid(self):
        def failed(receipt, live):
            with receipt.open("ab") as stream:
                stream.write(b"CAVETTO_IOS_ERROR:381\n")

        with self.assertRaisesRegex(RuntimeError, "failed"):
            self.run_smoke(after_resume=failed)
        self.assertFalse((self.out / "resume.json").exists())
        self.assertTrue(json.loads((self.out / "launch.json").read_text())["app_error"])

    def test_smoke_rechecks_the_same_launch_receipt(self):
        def replaced(receipt, live):
            receipt.write_bytes(READY.replace(b"381", b"382"))

        with self.assertRaisesRegex(RuntimeError, "Changed iOS launch receipt"):
            self.run_smoke(after_resume=replaced)
        self.assertFalse((self.out / "resume.json").exists())

    def test_smoke_requires_observable_process_at_resume(self):
        def unknown(receipt, live):
            live.return_value = None

        with self.assertRaisesRegex(RuntimeError, "verify"):
            self.run_smoke(after_resume=unknown)
        self.assertFalse((self.out / "resume.json").exists())

    def test_smoke_propagates_failed_launch_even_with_home_receipt(self):
        with self.assertRaisesRegex(RuntimeError, "simctl launch failed"):
            self.run_smoke(launch_status=163)
        self.assertEqual(json.loads((self.out / "launch.json").read_text())["simctl_exit"], 163)
        self.assertFalse((self.out / "resume.json").exists())

    def test_smoke_propagates_install_and_switch_failures(self):
        for stage in ("install", "com.apple.Preferences", PACKAGE):
            with self.subTest(stage=stage):
                self.out = self.root / stage
                with self.assertRaises(subprocess.CalledProcessError) as failure:
                    self.run_smoke(fail_command=stage)
                self.assertEqual(failure.exception.returncode, 163)
                self.assertFalse((self.out / "resume.json").exists())

    def test_smoke_records_verified_return(self):
        self.run_smoke()
        self.assertEqual(json.loads((self.out / "resume.json").read_text())["pid"], 381)
