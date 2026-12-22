"""Portable launcher guards and Windows-only execution; no simulated CMD runtime."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

from tools.package_core import launcher


class WindowsLauncherContractTests(unittest.TestCase):
    def test_setup_failures_stop_before_host_and_ready_notice(self):
        for motion in (False, True):
            with self.subTest(motion=motion):
                _, script = launcher("windows", motion)
                self.assertIn('setlocal DisableDelayedExpansion', script)
                self.assertIn('if not defined LOCALAPPDATA exit /b 1', script)
                self.assertIn('if not exist "%data%" mkdir "%data%"\r\nif errorlevel 1 exit /b 1', script)
                self.assertIn('cd /d "%~dp0"\r\nif errorlevel 1 exit /b 1', script)
                self.assertLess(script.index('cd /d'), script.index('echo Ready'))
                self.assertTrue(script.endswith('exit /b %errorlevel%\r\n'))


@unittest.skipUnless(os.name == "nt", "Requires real Windows cmd.exe")
class WindowsLauncherExecutionTests(unittest.TestCase):
    def run_launcher(self, package, data, caller, motion=False):
        name, script = launcher("windows", motion)
        command = package / name
        command.write_bytes(script.encode("utf-8"))
        return subprocess.run([os.environ["COMSPEC"], "/d", "/v:off", "/c", str(command)],
                              cwd=caller, env={**os.environ, "LOCALAPPDATA": str(data)},
                              capture_output=True, timeout=10)

    def test_unwritable_data_stops_before_ready_and_host(self):
        with tempfile.TemporaryDirectory(prefix="Cavetto 空格 ! ") as folder:
            root = Path(folder)
            package = root / "安装 路径 !"
            package.mkdir()
            blocked = root / "not a directory"
            blocked.write_bytes(b"blocked")
            for motion in (False, True):
                with self.subTest(motion=motion):
                    result = self.run_launcher(package, blocked, root, motion)
                    self.assertEqual(result.returncode, 1)
                    self.assertNotIn(b"Ready file", result.stdout)

    def test_missing_host_reports_failure_after_directory_change(self):
        with tempfile.TemporaryDirectory(prefix="Cavetto 空格 ! ") as folder:
            root = Path(folder)
            package = root / "安装 路径 !"
            caller = root / "other working directory"
            package.mkdir()
            caller.mkdir()
            for motion in (False, True):
                with self.subTest(motion=motion):
                    result = self.run_launcher(package, root / "用户 数据 !", caller, motion)
                    self.assertEqual(result.returncode, 9009)
                    self.assertTrue(result.stderr)
                    self.assertFalse(list(root.rglob("ready.json")))
