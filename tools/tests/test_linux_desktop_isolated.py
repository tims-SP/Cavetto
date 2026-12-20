"""Exercise the Linux installation sandbox's mounts, tool list, credentials and failure path."""

import importlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

if sys.platform == "linux":
    tools = Path(__file__).resolve().parents[1]
    with patch.object(sys, "path", [str(tools), str(tools / "e2e"), *sys.path]):
        isolated = importlib.import_module("run-linux-isolated")


@unittest.skipUnless(sys.platform == "linux", "Linux namespaces and package driver")
class LinuxDesktopIsolationTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.temp = Path(temp.name)
        self.driver = self.temp / "driver"
        self.prefix = self.temp / "prefix"

    def file(self, name, data=b"tool", executable=True):
        path = self.prefix / name
        path.parent.mkdir(exist_ok=True, parents=True)
        path.write_bytes(data)
        path.chmod(0o755 if executable else 0o644)
        return path

    def test_selection_copies_only_required_programs_and_versioned_libraries(self):
        self.driver.mkdir()
        self.file("bin/xdotool")
        self.file("bin/sway")
        self.file("bin/other")
        self.file("private-key")
        folder = f"lib/{isolated.platform.machine()}-linux-gnu"
        self.file(folder + "/libc.so.6")
        library = self.file(folder + "/libxdo.so.3.0")
        library.with_name("libxdo.so.3").symlink_to(library.name)
        isolated.extra_tools(self.driver, [self.prefix], False)
        files = {str(p.relative_to(self.driver)) for p in self.driver.rglob("*") if p.is_file()}
        self.assertEqual(files, {"bin/xdotool", "lib/libxdo.so.3"})
        self.assertFalse((self.driver / "lib/libxdo.so.3").is_symlink())
        with self.assertRaisesRegex(AssertionError, "Repeated tool"):
            isolated.extra_tools(self.driver, [self.prefix], True)

    def test_tool_links_cannot_import_other_files(self):
        self.driver.mkdir()
        target = self.file("bin/other")
        tool = target.with_name("Xvfb")
        with self.assertRaisesRegex(AssertionError, "No supported"):
            isolated.extra_tools(self.driver, [self.prefix], True)
        for dest in (target, self.temp / "driver", self.file("private")):
            tool.symlink_to(dest)
            with self.subTest(dest=dest), self.assertRaisesRegex(AssertionError, "under its prefix"):
                isolated.extra_tools(self.driver, [self.prefix], True)
            tool.unlink()
        self.file("bin/Xvfb", executable=False)
        with self.assertRaisesRegex(AssertionError, "Non-executable"):
            isolated.extra_tools(self.driver, [self.prefix], False)

    def test_only_result_is_writable_and_the_only_input_mounts_are_named(self):
        packages, out = self.temp / "input", self.temp / "new"
        names = ["app.tar.gz", "app.deb"]
        with patch.dict(os.environ, LD_PRELOAD="private", DISPLAY=":77", DBUS_SESSION_BUS_ADDRESS="secret"):
            cmd = isolated.command(self.temp, packages, names, out, True)
        self.assertEqual([(cmd[n + 1], cmd[n + 2]) for n, value in enumerate(cmd) if value == "--bind"],
                         [(str(out), "/result")])
        mounts = {cmd[n + 2]: cmd[n + 1] for n, value in enumerate(cmd) if value == "--ro-bind"}
        self.assertEqual(mounts["/etc"], str(self.temp / "etc"))
        self.assertEqual(mounts["/var/lib/dpkg"], str(self.temp / "dpkg"))
        for dest, source in mounts.items():
            if dest in {"/usr/bin", "/usr/sbin", "/usr/share", "/usr/lib", "/usr/lib64"}:
                self.assertEqual(dest, source)
            else:
                self.assertTrue(Path(source).is_relative_to(self.temp))
        self.assertEqual({d for d in mounts if d.startswith("/artifacts")},
                         {"/artifacts/" + name for name in (*names, "SHA256SUMS")})
        env = {cmd[n + 1]: cmd[n + 2] for n, value in enumerate(cmd) if value == "--setenv"}
        self.assertEqual(env, dict(isolated.CLEAN, HOME="/tmp/user", USER="cavetto", PYTHONDONTWRITEBYTECODE="1"))
        for flag in ("--clearenv", "--unshare-all", "--unshare-user", "--disable-userns", "--remount-ro"):
            self.assertIn(flag, cmd)
        self.assertNotIn("--share-net", cmd)
        self.assertNotIn("--dev-bind", cmd)
        self.assertEqual(cmd[-1], "--wayland")

    def test_minimal_driver_can_boot_from_an_unrelated_directory(self):
        with patch.object(isolated.linux_packages, "copy_dpkg_inventory"):
            files = isolated.stage(self.temp, [], True)
        for path in files:
            self.assertTrue(path.endswith(".py"))
            self.assertNotIn(path.split("/")[0], ("apps", "packages", "node_modules", "crates", "dist"))
        self.assertFalse((self.temp / "etc/shadow").exists())
        self.assertIn("/tmp/user", (self.temp / "etc/passwd").read_text())
        for script in ("run-linux-desktop.py", "run-linux-wayland.py"):
            subprocess.run([sys.executable, "-B", self.driver / "tools/e2e" / script, "--help"],
                           cwd=self.temp, capture_output=True, timeout=30, env=isolated.CLEAN, check=True)

    def test_namespace_probe_does_not_accept_missing_or_shared_ids(self):
        self.assertFalse(any(isolated.namespace_checks({}).values()))
        for key in ("mnt", "pid", "net", "ipc", "uts"):
            for value in (Path("/proc/self/ns", key).stat().st_ino, "123", None, True, 0):
                with self.subTest(name=key, value=value):
                    self.assertFalse(isolated.namespace_checks({key + "-namespace": value})[key])

    def test_namespace_failure_never_runs_the_driver_on_the_host(self):
        out = self.temp / "result"
        arch = isolated.platform.machine()
        deb_arch = isolated.linux_packages.desktop.ARCHITECTURES[arch]
        files = {f"Cavetto-0.1.0-linux-{arch}.tar.gz": "a" * 64,
                 f"cavetto_0.1.0+local1.aaaaaaaaaa_{deb_arch}.deb": "b" * 64}
        with patch.object(isolated.os, "geteuid", return_value=1000), \
                patch.object(subprocess, "check_output", return_value="bubblewrap"), \
                patch.object(isolated.linux_packages, "checksums", return_value=files), \
                patch.object(isolated, "stage", return_value={}), patch.object(isolated, "sha256"), \
                patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 1)) as run:
            isolated.sha256.return_value = "0" * 64
            with self.assertRaisesRegex(AssertionError, "Isolated installation failed"):
                isolated.execute(self.temp, out, False, [])
            self.assertEqual(run.call_count, 1)
            args = run.call_args
            self.assertEqual(args.args[0][0], "/usr/bin/bwrap")
            self.assertEqual(args.kwargs["env"], {"LANG": "C.UTF-8", "PATH": "/usr/bin:/bin"})
            self.assertIs(args.kwargs["stdin"], subprocess.DEVNULL)
            self.assertEqual(json.loads((out / "isolation.json").read_bytes())["status"], "failed")
            with self.assertRaises(FileExistsError):
                isolated.execute(self.temp, out, False, [])

    def test_checksums_reject_special_files_before_reading_them(self):
        os.mkfifo(self.temp / "SHA256SUMS")
        with patch.object(Path, "read_text", side_effect=AssertionError("FIFO read")), \
                self.assertRaisesRegex(AssertionError, "Invalid package file list"):
            isolated.linux_packages.checksums(self.temp)
