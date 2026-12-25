import hashlib
import json
import os
import shutil
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from tools.build_mobile_bundles import build_all


class MobileSourceTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        base = Path(temporary.name)
        cwd = Path.cwd()
        self.addCleanup(os.chdir, cwd)
        os.chdir(base)
        self.feed = base / "feed.xml"
        self.feed.write_text("<feed/>")
        env = patch.dict(os.environ, CAVETTO_DEV_FEED_XML=str(self.feed))
        env.start()
        self.addCleanup(env.stop)
        Path("dist").mkdir()
        for app in ("shell", "feed-reader", "file-manager", "staging-board",
                    "home", "images", "books", "video", "settings-solid", "uikit-showcase"):
            source = Path(f"dist/{app}.debug.js")
            source.write_text(f"// {app}")
            manifest = {"artifact_id": app + ":debug",
                        "artifact_digest": hashlib.sha256(source.read_bytes()).hexdigest()}
            Path(str(source) + ".manifest.json").write_text(json.dumps(manifest))

    def test_mobile_sources_are_complete_without_a_bytecode_compiler(self):
        with patch("subprocess.check_call") as compiler:
            result = build_all(Path("build"))
            compiler.assert_not_called()
        self.assertEqual(len(result), 21)
        self.assertEqual(Path(result["CAVETTO_DEV_FEED_XML"]), self.feed.resolve())
        for package in ("SOLID", "UIKIT", "SHELL", "READER", "FILES", "BOARD", "HOME", "IMAGES", "BOOKS", "VIDEO"):
            for suffix in ("JS", "MANIFEST"):
                path = Path(result[f"CAVETTO_DEV_{package}_{suffix}"])
                self.assertTrue(path.is_absolute() and path.is_file())

    def test_android_default_welcome_survives_two_bundle_builds(self):
        with patch.dict(os.environ, clear=True):
            first = build_all(Path("build"))
            with patch.dict(os.environ, first):
                second = build_all(Path("build"))
        self.assertNotIn("CAVETTO_DEV_FEED_XML", first)
        self.assertEqual(second, first)
        self.assertEqual(Path(first["CAVETTO_DEV_WELCOME_XML"]).name, "welcome.xml")

    def test_explicit_welcome_file_stays_a_session_feed(self):
        with patch.dict(os.environ, clear=True):
            default = build_all(Path("build"))
            welcome = default["CAVETTO_DEV_WELCOME_XML"]
            with patch.dict(os.environ, CAVETTO_DEV_FEED_XML=welcome):
                explicit = build_all(Path("build"))
        self.assertEqual(explicit["CAVETTO_DEV_FEED_XML"], welcome)
        self.assertNotIn("CAVETTO_DEV_WELCOME_XML", explicit)

    def test_missing_explicit_feed_cannot_become_a_default_on_rebuild(self):
        missing = str(self.feed.with_name("missing.xml"))
        with patch.dict(os.environ, CAVETTO_DEV_FEED_XML=missing, clear=True):
            explicit = build_all(Path("build"))
        with patch.dict(os.environ, explicit, clear=True):
            rebuilt = build_all(Path("build"))
        expected = str(Path(missing).resolve())
        self.assertEqual(explicit["CAVETTO_DEV_FEED_XML"], expected)
        self.assertEqual(rebuilt["CAVETTO_DEV_FEED_XML"], expected)
        self.assertNotIn("CAVETTO_DEV_WELCOME_XML", rebuilt)

    def test_explicit_feed_through_symlinked_directory_stays_explicit(self):
        alias = Path("feed-root")
        alias.symlink_to(self.feed.parent, target_is_directory=True)
        via_link = alias / self.feed.name
        with patch.dict(os.environ, CAVETTO_DEV_FEED_XML=str(via_link), clear=True):
            result = build_all(Path("build"))
        self.assertEqual(Path(result["CAVETTO_DEV_FEED_XML"]), self.feed.resolve())
        self.assertNotIn("CAVETTO_DEV_WELCOME_XML", result)

    def test_invalid_engine_cannot_select_a_compiler(self):
        with self.assertRaisesRegex(ValueError, "Unknown mobile engine"):
            build_all(Path("build"), engine="unknown")

    def test_mobile_sources_reject_modified_provider(self):
        Path("dist/file-manager.debug.js").write_text("changed")
        with self.assertRaisesRegex(ValueError, "digest mismatch"):
            build_all(Path("build"), engine="spidermonkey")


class AndroidSystemFlowTest(unittest.TestCase):
    def test_uses_active_density_and_node_center(self):
        from tools.e2e.foundation_mobile import tap_point
        bounds = {"x":10, "y":120, "width":48, "height":32}
        self.assertEqual(tap_point(bounds, "Physical density: 320\nOverride density: 240\n"), (51,204))
        self.assertEqual(tap_point(bounds, "Physical density: 120"), (34,136))
        with self.assertRaises(ValueError):
            tap_point(bounds, "")
        with self.assertRaises(ValueError):
            tap_point(dict(bounds,x=-20), "Physical density: 480")

    def test_only_restore_known_rotation_states(self):
        from tools.e2e.foundation_mobile import rotation_state
        self.assertEqual(rotation_state("free\n"), ["free"])
        self.assertEqual(rotation_state("lock 0\r\n"), ["lock", "0"])
        for item in ["", "lock", "lock 6", "unavailable"]:
            with self.assertRaises(ValueError):
                rotation_state(item)

    def test_real_device_is_excluded_from_emulator_controls(self):
        from tools.e2e.foundation_mobile import TestDevice
        from types import SimpleNamespace
        device = TestDevice(SimpleNamespace(android_serial="test"))
        with patch.object(device, "execute", return_value=b"0\n") as adb:
            with self.assertRaisesRegex(RuntimeError, "emulator"):
                device.verify_android_lifecycle(None, None, [], None)
            adb.assert_called_once_with("shell", "getprop", "ro.kernel.qemu")


class AndroidStartupTest(unittest.TestCase):
    def setUp(self):
        from tools.e2e import foundation_mobile as mobile
        from types import SimpleNamespace
        self.args = SimpleNamespace(android_serial="test", device_ready_timeout=180)
        self.device = mobile.TestDevice(self.args)
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.session = mobile.MobileRun(Path(directory.name), "android")
        self.now = 100
        self.clock = patch.object(mobile.time, "monotonic", side_effect=lambda: self.now)
        self.clock.start()
        self.addCleanup(self.clock.stop)
        execute = patch.object(self.device, "execute", side_effect=self.execute)
        discovery = patch.object(mobile, "android_token", side_effect=self.discover)
        self.adb = execute.start()
        self.discover_session = discovery.start()
        self.addCleanup(execute.stop)
        self.addCleanup(discovery.stop)

    def execute(self, *args, **kwargs):
        if args[:2] == ("forward", "--remove"):
            return b""
        self.now += 5
        return b"12345\n" if args[0] == "forward" else b""

    def discover(self, *args, **kwargs):
        self.now += 70
        return "fixture"

    def test_slow_discovery_and_layout_share_one_budget_per_launch(self):
        for attempt in range(2):
            with self.device.launch() as endpoint:
                self.assertEqual(endpoint, "http://127.0.0.1:12345")
                self.assertEqual(self.adb.call_args_list[-2].kwargs["timeout"], 180)
                self.assertEqual(self.adb.call_args.kwargs["timeout"], 175)
                self.discover_session.assert_called_with(
                    self.device.tool, "app.cavetto.devhost", "foundation", False, timeout=170)
                self.assertEqual(self.args.device_ready_timeout, 100)
                self.now += 99
                self.session.started({}, {"width": 412, "height": 915}, 179000)
                self.assertEqual(self.args.device_ready_timeout, 180)
            self.adb.assert_called_with("forward", "--remove", "tcp:12345")
            self.assertEqual(len(self.session.starts), attempt + 1)

    def test_missing_private_session_does_not_enter_layout_wait(self):
        self.discover_session.side_effect = TimeoutError("unmatched")
        with self.assertRaisesRegex(TimeoutError, "control session"):
            with self.device.launch():
                self.fail("Unverified session entered layout wait")
        self.adb.assert_called_with("forward", "--remove", "tcp:12345")
        self.assertEqual(self.args.device_ready_timeout, 180)

    def test_custom_deadline_cannot_be_renewed_by_a_late_session(self):
        self.args.device_ready_timeout = 80
        with self.assertRaisesRegex(TimeoutError, "control session"):
            with self.device.launch():
                self.fail("No remaining budget for layout")
        self.assertEqual(self.discover_session.call_args.kwargs["timeout"], 70)
        self.assertEqual(self.args.device_ready_timeout, 80)
        self.adb.assert_called_with("forward", "--remove", "tcp:12345")

    def test_no_first_frame_and_late_probe_both_fail_after_attach(self):
        for late in (False, True):
            with self.assertRaisesRegex(TimeoutError, "first frame"):
                with self.device.launch():
                    self.now += 101
                    if late:
                        self.session.started({}, {"width": 412, "height": 915}, 181000)
                    else:
                        raise TimeoutError("Condition not satisfied")
            self.assertEqual(self.args.device_ready_timeout, 180)
            self.assertFalse(self.session.starts)
            self.adb.assert_called_with("forward", "--remove", "tcp:12345")

    def test_cli_does_not_start_a_second_wait_when_layout_stays_empty(self):
        from importlib import import_module
        from types import SimpleNamespace
        import sys
        from tools.e2e import foundation_mobile as mobile

        runner = import_module("tools.e2e.run-foundation-cli")
        args = self.args
        args.out = self.session.directory
        args.cli, args.profile = "cli", "debug"
        args.task = args.android_system = args.signed = False

        def driver(host, **_):
            with host():
                self.fail("Empty layout passed startup")

        def pending(command, **_):
            self.assertEqual(command[-3:], ["query", "--id", "nav-home"])
            self.now += 4
            return SimpleNamespace(returncode=0, stdout='{"ok":true,"data":{"boundsConsistent":true,"matches":[]}}')

        with patch.dict(sys.modules, foundation_mobile=mobile), \
                patch.object(mobile, "TestDevice", return_value=self.device), \
                patch("subprocess.run", side_effect=pending) as query, patch("time.sleep"), \
                self.assertRaisesRegex(TimeoutError, "first frame"):
            runner.verify(args, {}, args.out, driver=driver)
        self.assertEqual(query.call_count, 25)
        self.assertEqual(self.now, 280)
        self.assertEqual(args.device_ready_timeout, 180)
        self.assertFalse(json.loads((args.out / "mobile-session.json").read_text())["starts"])

    def test_post_launch_timeout_retains_its_own_diagnosis(self):
        with self.assertRaisesRegex(TimeoutError, "^later input$"):
            with self.device.launch():
                self.session.started({}, {"width": 412, "height": 915}, 80000)
                self.now += 200
                raise TimeoutError("later input")


class MobileSessionTest(unittest.TestCase):
    def test_only_read_only_motion_probe_retries_a_busy_first_frame(self):
        from tools.e2e.foundation_mobile import MobileRun
        from unittest.mock import Mock, call
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            session = MobileRun(root, "android")
            session.started({}, {"width":384, "height":779}, 120)
            cli = Mock(side_effect=[RuntimeError("motion.snapshot timed out"),
                                    {"snapshot":{}, "presentation":{}}])

            def until(probe, timeout):
                self.assertFalse(probe())
                partial = json.loads((root / "mobile-session.json").read_text())
                self.assertEqual(partial["starts"][0]["motion_timeouts"], 1)
                self.assertTrue(probe())

            session.wait_for_motion(cli, until, 30)
            self.assertEqual(cli.call_args_list, [call("motion", "snapshot")] * 2)
            self.assertGreaterEqual(session.starts[0]["motion_probe_ms"], 0)
            for error in ["controller rejected", "clock.set_mode timed out"]:
                cli = Mock(side_effect=RuntimeError(error))
                with self.assertRaisesRegex(RuntimeError, error):
                    session.wait_for_motion(cli, until, 30)
                cli.assert_called_once_with("motion", "snapshot")

    def test_preserve_routed_actions_across_termination_and_reject_backend_switch(self):
        from tools.e2e.foundation_mobile import MobileRun
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            session = MobileRun(root, "android")
            target = {"os":"android", "arch":"x86_64", "engine":"spidermonkey"}
            bounds = {"width":384, "height":779}
            session.started(target, bounds, 120)
            session.routed({"routedPublicId":"collect", "route":"host_input", "sceneRevision":5}, 25)
            session.captured("reader", {"capture":"adb", "sha256":"test"})
            with self.assertRaisesRegex(ValueError, "changed"):
                session.started(dict(target, arch="aarch64"), bounds, 123)
            partial = json.loads((root / "mobile-session.json").read_text())
            self.assertEqual(len(partial["starts"]), 1)
            self.assertEqual(partial["routed_inputs"][0]["id"], "collect")
            self.assertEqual(partial["screens"]["reader"]["capture"], "adb")
            self.assertIsNone(partial["physical_present_ms"])
            session.started(target, bounds, 200)
            self.assertEqual(len(session.starts), 2)
            self.assertFalse((root / "report.json").exists())

    def test_matrix_only_accepts_the_requested_mobile_target(self):
        from tools.e2e.core_matrix import read_matrix
        for platform in ["android", "ios"]:
            matrix = {"activeTarget":{"os":platform, "backend":"rune", "executionMode":"native-window", "engine":"spidermonkey", "arch":"aarch64",
                       "buildProfile":"debug", "framework":"foundation", "freshVmReplay":False,
                       "l0_l4_tiers":{"L2_eval_hooks_fakes":False, "L4_paused_frame_eval":False}, "t4_gpu_present_latency_ms":None},
                      "platforms":[{"platform":os, "active":os == platform, "hostInput":None,
                          "offscreenRender":None, "windowCapture":None, "l4Eval":None,
                          "multitouch":"platform_delegated" if os == platform else None}
                          for os in ("windows", "macos", "linux", "web", "android", "ios")]}
            responses = {"matrix":matrix, "capabilities":{"target_os":platform, "capabilities":[
                {"capability":"dev_eval","supported":False},
                {"capability":"debugger_eval_in_frame","supported":False},
                {"capability":"fresh_vm_replay","supported":False}]}}
            read_matrix(responses.__getitem__, platform)
            with self.assertRaises(AssertionError):
                read_matrix(responses.__getitem__, "linux")
            matrix["activeTarget"]["framework"] = "solid"
            with self.assertRaises(AssertionError):
                read_matrix(responses.__getitem__, platform)


class IosSystemFlowTest(unittest.TestCase):
    existing = "A78786F9-F8CF-421D-8BD9-0EDD9D0026C1"
    created = "7A06EC2F-E9CF-45F2-9DC2-B009F0F9D793"
    kind = "com.apple.CoreSimulator.SimDeviceType.iPhone-15"
    runtime = "com.apple.CoreSimulator.SimRuntime.iOS-18-10"

    def profiles(self):
        entry = {"deviceTypeIdentifier": self.kind, "udid": self.existing, "isAvailable": True}
        return {"devices": {
            self.runtime: [entry],
            self.runtime.replace("18-10", "18-9"): [entry],
            self.runtime.replace("18-10", "19-0"): [
                dict(entry, isAvailable=False),
                dict(entry, deviceTypeIdentifier=self.kind.replace("iPhone", "iPad")),
            ],
            self.runtime.replace("iOS", "tvOS"): [entry],
        }}

    def test_select_compatible_iphone_numerically(self):
        from tools.e2e.foundation_mobile import simulator_profile
        self.assertEqual(simulator_profile(self.profiles()), (self.kind, self.runtime))
        entry = self.profiles()["devices"][self.runtime]
        with self.assertRaisesRegex(RuntimeError, "iOS 16"):
            simulator_profile({"devices": {self.runtime.replace("18-10", "15-7"): entry}})

    def test_only_new_simulator_is_deleted_on_failure(self):
        from tools.e2e.foundation_mobile import fresh_iphone
        from unittest.mock import call
        with patch("subprocess.check_output", side_effect=[json.dumps(self.profiles()), self.created]), \
             patch("subprocess.check_call") as command, patch("subprocess.run") as shutdown:
            with self.assertRaisesRegex(RuntimeError, "test failed"):
                with fresh_iphone() as udid:
                    self.assertEqual(udid, self.created)
                    raise RuntimeError("test failed")
            shutdown.assert_called_once_with(["xcrun", "simctl", "shutdown", self.created], check=False)
            self.assertEqual(command.call_args_list, [
                call(["xcrun", "simctl", "bootstatus", self.created, "-b"], timeout=420),
                call(["xcrun", "simctl", "shutdown", self.created], timeout=120),
                call(["xcrun", "simctl", "bootstatus", self.created, "-b"], timeout=420),
                call(["xcrun", "simctl", "delete", self.created]),
            ])

    def test_timed_out_shutdown_requires_exact_device_state(self):
        import subprocess
        from tools.e2e.foundation_mobile import fresh_iphone
        for uid, state, ready in [(self.created, "Shutdown", True), (self.created, "Booted", False),
                                  (self.existing, "Shutdown", False)]:
            after = {"devices": {self.runtime: [{"udid": uid, "state": state}]}}
            commands = [None, subprocess.TimeoutExpired("shutdown", 120), None, None]
            with patch("subprocess.check_output", side_effect=[json.dumps(self.profiles()),
                       self.created, json.dumps(after)]), patch("subprocess.run"), \
                 patch("subprocess.check_call", side_effect=commands) as execute:
                if ready:
                    with fresh_iphone() as udid:
                        self.assertEqual(udid, self.created)
                    self.assertEqual(execute.call_args_list[2].args[0][2], "bootstatus")
                else:
                    with self.assertRaises(subprocess.TimeoutExpired):
                        with fresh_iphone():
                            self.fail("Device still running or wrong simulator")
                self.assertEqual(execute.call_args.args[0][2:], ["delete", self.created])

    def test_refuse_reused_or_invalid_simulator_identity(self):
        from tools.e2e.foundation_mobile import fresh_iphone
        for device in [self.existing.lower(), "-" * 36, "booted"]:
            with patch("subprocess.check_output", side_effect=[json.dumps(self.profiles()), device]), \
                 patch("subprocess.check_call") as command, patch("subprocess.run") as shutdown:
                with self.assertRaisesRegex(RuntimeError, "simulator ID"):
                    with fresh_iphone():
                        self.fail("Unexpected Simulator access")
                command.assert_not_called()
                shutdown.assert_not_called()

    def test_pid_is_specific_to_expected_bundle(self):
        from tools.e2e.foundation_mobile import simulator_pid, PACKAGE
        self.assertEqual(simulator_pid(b"app.cavetto.devhost: 381\n", PACKAGE), 381)
        for result in [b"com.apple.Preferences: 381", b"app.cavetto.devhost: 0",
                       b"app.cavetto.devhost: 381\nother: 1"]:
            with self.assertRaisesRegex(RuntimeError, "launch"):
                simulator_pid(result, PACKAGE)

    def test_ios_launch_waits_for_simctl_and_rejects_reused_cold_pid(self):
        from tools.e2e.foundation_mobile import TestDevice, PACKAGE
        from types import SimpleNamespace

        with patch.object(TestDevice, "execute", return_value=b"/test"):
            device = TestDevice(SimpleNamespace(android_serial=None, ios_udid=self.created, ios_system=False))

        expected = iter([
            ["--terminate-running-process", self.created],
            ["--terminate-running-process", self.created],
            ["--terminate-running-process", self.existing],
        ])

        def launch(argv, *, stdout, check, timeout, env):
            self.assertEqual(argv, ["xcrun", "simctl", "launch", *next(expected), PACKAGE])
            self.assertTrue(check)
            self.assertEqual(timeout, 180)
            self.assertEqual(env["SIMCTL_CHILD_CAVETTO_FRAMEWORK"], "foundation")
            stdout.write(b"app.cavetto.devhost: 381\n")

        with patch("subprocess.run", side_effect=launch):
            with device.launch():
                self.assertEqual(device.pid, 381)
            with self.assertRaisesRegex(RuntimeError, "reused"):
                with device.launch():
                    self.fail("Cold start must have a new process")

            with patch.object(TestDevice, "execute", return_value=b"/test"):
                existing = TestDevice(SimpleNamespace(android_serial=None, ios_udid=self.existing, ios_system=False))
            with existing.launch():
                self.assertEqual(existing.pid, 381)

    def test_ios_launch_retries_once_after_simctl_timeout(self):
        import subprocess
        from tools.e2e.foundation_mobile import TestDevice, PACKAGE
        from types import SimpleNamespace

        with patch.object(TestDevice, "execute", return_value=b"/test"):
            device = TestDevice(SimpleNamespace(android_serial=None, ios_udid=self.created, ios_system=False))

        calls = []

        def side_effect(cmd, *args, **kwargs):
            calls.append((cmd, args))
            if len(calls) == 1:
                raise subprocess.TimeoutExpired(["xcrun", "simctl", "launch"], 180)
            return b"app.cavetto.devhost: 412\n"

        with patch.object(device, "execute", side_effect=side_effect), \
             patch("subprocess.run") as cleanup, \
             patch("time.sleep"):
            with device.launch():
                self.assertEqual(device.pid, 412)
        self.assertEqual(len(calls), 2)
        self.assertEqual(calls[0][1], ("--terminate-running-process", self.created, PACKAGE))
        self.assertEqual(calls[1][1], ("--terminate-running-process", self.created, PACKAGE))
        self.assertEqual(cleanup.call_count, 2)

    def test_app_switch_cannot_hide_process_restart(self):
        from tools.e2e.foundation_mobile import TestDevice
        from types import SimpleNamespace
        with patch.object(TestDevice, "execute", return_value=b"/test"):
            device = TestDevice(SimpleNamespace(android_serial=None, ios_udid=self.created, ios_system=True, out=Path(".")))
        device.pid = 381
        with patch.object(device, "screenshot"), \
             patch.object(device, "execute", side_effect=[b"com.apple.Preferences: 77", b"app.cavetto.devhost: 382"]):
            with self.assertRaisesRegex(RuntimeError, "process restart"):
                device.verify_ios_lifecycle(None, lambda check, timeout: 23, "sample", Path("."))

    def test_frame_comparison_ignores_status_bar_and_refuses_resizing(self):
        from tools.e2e.foundation_mobile import screen_difference
        from PIL import Image
        import io

        def sample(size, value, status):
            result = io.BytesIO()
            pixels = Image.new("RGB", size, (value, 0, 0))
            pixels.paste((status, 0, 0), (0, 0, size[0], size[1] // 10))
            pixels.save(result, format="PNG")
            return result

        self.assertEqual(screen_difference(sample((20, 40), 10, 0), sample((20, 40), 10, 255)), 0)
        self.assertEqual(screen_difference(sample((20, 40), 10, 0), sample((20, 40), 62, 255)), 52)
        with self.assertRaisesRegex(ValueError, "viewport"):
            screen_difference(sample((20, 40), 10, 0), sample((40, 20), 10, 0))


@unittest.skipUnless(os.name == "posix" and shutil.which("flock"), "needs flock")
class MobileContentionTest(unittest.TestCase):
    def test_lock_released_after_success_and_assertion_failure(self):
        import fcntl
        from tools.e2e.foundation_mobile import writer_process, writer_script
        with tempfile.TemporaryDirectory(prefix="test library '") as directory:
            root = Path(directory)
            command = ["sh", "-c", writer_script(root)]
            with (root / ".save.lock").open("a+b") as client:
                with writer_process(command, timeout=3):
                    with self.assertRaises(BlockingIOError):
                        fcntl.flock(client, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    with self.assertRaisesRegex(RuntimeError, "Could not"):
                        with writer_process(command, timeout=3):
                            self.fail("Concurrent lock granted")
                with self.assertRaisesRegex(RuntimeError, "test failed"):
                    with writer_process(command, timeout=3):
                        raise RuntimeError("test failed")
                fcntl.flock(client, fcntl.LOCK_EX | fcntl.LOCK_NB)

    def test_reject_non_emulator_before_locking(self):
        from tools.e2e.foundation_mobile import TestDevice
        from types import SimpleNamespace
        device = TestDevice(SimpleNamespace(android_serial="test"))
        with patch.object(device, "execute", return_value=b"0\n"):
            with self.assertRaisesRegex(RuntimeError, "emulator"):
                device.hold_writer()
