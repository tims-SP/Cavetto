"""Unit checks for the iOS-only acceptance harness. No device or window is involved."""
from contextlib import contextmanager
import hashlib
from importlib import import_module
import json
from pathlib import Path
import plistlib
import subprocess
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

upgrade = import_module("tools.e2e.run-ios-upgrade")
DATA = b"Example\nArticle text"
RECEIPT = {"file": "Documents/article-0123456789abcdef.txt", "status": "saved",
           "bytes": len(DATA), "sha256": hashlib.sha256(DATA).hexdigest()}


class UpgradeTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)

    def test_only_trusted_files_debug_manifest_version_changes(self):
        manifest = self.root / "manifest.json"
        script = self.root / "file-manager.debug.js"
        script.write_bytes(b"source")
        info = {"artifact_id": "file-manager:debug", "build_profile": "debug",
                "artifact_digest": upgrade.digest(script)}
        original = json.dumps(info)
        manifest.write_text(original)
        for version in [1, 2]:
            result = upgrade.files_manifest(manifest, script, version)
            self.assertEqual(json.loads(result), dict(info, version=version))
        self.assertEqual(manifest.read_text(), original)
        for changed in [dict(artifact_id="file-manager:release"), dict(installation="signed"),
                        dict(version=45), dict(artifact_digest="bad")]:
            manifest.write_text(json.dumps({**info, **changed}))
            with self.assertRaises(AssertionError):
                upgrade.files_manifest(manifest, script, 2)

    def test_fixtures_preserve_each_executable_when_cargo_reuses_a_path(self):
        out = self.root / "out"
        out.mkdir()
        original, script = self.root / "original.json", self.root / "files.js"
        script.write_bytes(b"ordinary files")
        original.write_text(json.dumps(dict(artifact_id="file-manager:debug", build_profile="debug",
                                            artifact_digest=upgrade.digest(script))))
        inventory = f"CAVETTO_DEV_FILES_JS={script}\nCAVETTO_DEV_FILES_MANIFEST={original}\n"

        def compile_fixture(target, source, env, report, profile):
            self.assertEqual((target, profile), ("aarch64-apple-ios-sim", "debug"))
            binary = self.root / "cargo-output"
            binary.write_bytes(Path(env["CAVETTO_DEV_FILES_MANIFEST"]).read_bytes() + script.read_bytes())
            return binary

        with patch("subprocess.check_output", return_value=inventory), patch("subprocess.run"), \
             patch.object(upgrade.ios_spidermonkey, "prepare", return_value="config"), \
             patch.object(upgrade.ios_spidermonkey, "target_environment", side_effect=dict), \
             patch.object(upgrade.ios_spidermonkey, "build_executable", side_effect=compile_fixture):
            apps = upgrade.fixtures(self.root, out)
        self.assertEqual(len(apps), 3)
        for index, expected in enumerate([1, 2, 1]):
            app = apps[index]
            info = plistlib.loads((app / "Info.plist").read_bytes())
            self.assertEqual(info["CFBundleVersion"], str(index + 1))
            self.assertEqual(info["CFBundleSupportedPlatforms"], ["iPhoneSimulator"])
            self.assertIn(upgrade.files_manifest(original, script, expected), (app / upgrade.EXE).read_bytes())
        self.assertNotIn("version", json.loads(original.read_bytes()))

    def test_check_installed_version_platform_and_executable_after_install(self):
        fixture = self.root / "v2"
        installed = self.root / "installed"
        for app in [fixture, installed]:
            app.mkdir()
            (app / upgrade.EXE).write_bytes(b"candidate")
        info = dict(CFBundleIdentifier=upgrade.PACKAGE, CFBundleExecutable=upgrade.EXE,
                    CFBundleSupportedPlatforms=["iPhoneSimulator"], CFBundleVersion="2")

        def check(**changes):
            (installed / "Info.plist").write_bytes(plistlib.dumps({**info, **changes}))
            with patch("subprocess.run") as command, patch("subprocess.check_output", return_value=str(installed)):
                result = upgrade.install("sim", fixture, 2)
                command.assert_called_once_with(["xcrun", "simctl", "install", "sim", fixture],
                                                check=True, timeout=180)
                return result
        self.assertEqual(check()["build"], 2)
        for changed in [dict(CFBundleVersion="1"), dict(CFBundleSupportedPlatforms=["iPhoneOS"]),
                        dict(CFBundleIdentifier="app.cavetto.mobile")]:
            with self.assertRaises(AssertionError):
                check(**changed)
        (installed / upgrade.EXE).write_bytes(b"old")
        with self.assertRaises(AssertionError):
            check()

    def test_stale_receipts_or_wrong_bytes_are_rejected(self):
        reader = Mock(return_value=DATA)
        identity, _ = upgrade.verify_receipt(RECEIPT, reader)
        upgrade.verify_receipt(dict(RECEIPT, status="recovered"), reader, identity)
        for changed in [dict(file="../secret"), dict(status="unknown"), dict(bytes=0),
                        dict(sha256="wrong"), dict(file="Documents/article-0123456789abcdee.txt")]:
            with self.assertRaises(AssertionError):
                upgrade.verify_receipt({**RECEIPT, **changed}, reader, identity)
        with self.assertRaises(AssertionError):
            upgrade.verify_receipt(RECEIPT, lambda _: DATA.lower(), identity)

    def exercise(self, *, lost=False, revived=False, enabled=False, stale=False):
        # Test the acceptance predicates and the launch/install order only.
        events = []
        report = dict(installs=[1], retained=[], connections={})

        @contextmanager
        def host():
            events.append("start")
            yield
            events.append("stop")

        def install(build):
            self.assertEqual(events[-1], "stop")
            events.append(f"install-{build}")
            return build

        section = "home"

        def click(name):
            nonlocal section
            if name in ("nav-apps", "nav-home"):
                section = name[4:]
            elif name in ("nav-reader", "nav-board"):
                # In a compact viewport the Apps list is below the fold.
                self.assertEqual(section, "home", "Use the visible Home launcher")

        def cli(command, flag, name):
            self.assertEqual((command, flag), ("query", "--id"))
            if name.startswith("provider-"):
                self.assertEqual(section, "apps")
            if name in ("nav-reader", "nav-board"):
                self.assertEqual(section, "home")
            boot = events.count("start")
            active = boot == 1 or (revived and boot == 3) or (stale and boot == 4)
            labels = {"provider-collect-status": "Allowed",
                      "provider-save-status": "Allowed" if active else "Not allowed",
                      "article-title": "Example", "article-body": "Article text",
                      "board-title": "Missing" if lost and boot > 1 else "Example",
                      "save-blocked": "Saving requires both connections."}
            item = {"name": labels.get(name), "value": json.dumps(RECEIPT),
                    "states": {"enabled": enabled}, "bounds": dict(x=0, y=0, width=20, height=20)}
            return {"boundsConsistent": True, "matches": [item]}

        with patch.object(upgrade, "TestDevice") as device:
            device.return_value.read.return_value = DATA
            upgrade.drive(SimpleNamespace(width=390, height=844), report, install, host=host,
                          cli=cli, click=click, capture=Mock(), no_files=lambda: True)
            self.assertEqual(device.call_count, 4)
        self.assertEqual(events, ["start", "stop", "install-2", "start", "stop", "start", "stop",
                                  "install-3", "start", "stop"])
        self.assertEqual(report["retained"], ["updated", "restarted", "restored-files-v1"])

    def test_upgrade_runs_between_launches_and_expired_grants_stay_expired(self):
        self.exercise()
        for defect in ("revived", "lost", "enabled", "stale"):
            with self.subTest(defect=defect), self.assertRaises(AssertionError):
                self.exercise(**{defect: True})

    def test_shutdown_timeout_is_preparation_failure_not_install_or_launch(self):
        out = self.root / "results"
        cli = self.root / "cavetto-dev"
        cli.touch()
        runtime = "com.apple.CoreSimulator.SimRuntime.iOS-18-0"
        new = "7A06EC2F-E9CF-45F2-9DC2-B009F0F9D793"
        profile = {"deviceTypeIdentifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-15",
                   "udid": "old", "isAvailable": True}
        devices = json.dumps({"devices": {runtime: [profile]}})

        def observed(state):
            return json.dumps({"devices": {runtime: [{"udid": new, "state": state}]}})

        error = subprocess.TimeoutExpired(
            ["xcrun", "simctl", "shutdown", new], 120, stderr=b"private-stderr")
        replies = [devices, new, observed("Shutting Down"), observed("Booted")]
        with patch.object(upgrade.sys, "argv", ["upgrade", "--out", str(out), "--cli", str(cli)]), \
             patch.object(upgrade.sys, "platform", "darwin"), patch("shutil.which", return_value="xcrun"), \
             patch.object(upgrade, "fixtures", return_value=[]), patch.object(upgrade, "install") as install, \
             patch("subprocess.check_output", side_effect=replies), patch("subprocess.run"), \
             patch("subprocess.check_call", side_effect=[None, error, None]) as command, \
             patch("time.sleep") as sleep:
            with self.assertRaises(subprocess.TimeoutExpired):
                upgrade.main()
        install.assert_not_called()
        sleep.assert_called_once_with(2)
        self.assertEqual(command.call_args.args[0][2:], ["delete", new])
        raw = (out / "upgrade.json").read_text()
        report = json.loads(raw)
        self.assertEqual(report["stage"], "prepare-simulator")
        self.assertEqual(report["simctl_timeout"], {"operation": "shutdown", "seconds": 120})
        self.assertNotIn("private", raw)
        self.assertNotIn(new, raw)
        self.assertFalse(report["installs"])
