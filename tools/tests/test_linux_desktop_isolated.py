"""Exercise the Linux installation sandbox's mounts, tool list, credentials and failure path."""

import importlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
from types import SimpleNamespace
from unittest.mock import patch

if sys.platform == "linux":
    from PIL import Image

    tools = Path(__file__).resolve().parents[1]
    with patch.object(sys, "path", [str(tools), str(tools / "e2e"), *sys.path]):
        isolated = importlib.import_module("run-linux-isolated")
        desktop = importlib.import_module("run-linux-desktop")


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

    def pair(self, marker=b"initial"):
        arch = isolated.platform.machine()
        deb_arch = isolated.linux_packages.desktop.ARCHITECTURES[arch]
        archive = self.file(f"Cavetto-0.1.0-linux-{arch}.tar.gz")
        deb = self.file(f"cavetto_0.1.0+local1.{isolated.sha256(archive)[:10]}_{deb_arch}.deb", marker)
        files = {p.name: isolated.sha256(p) for p in (archive, deb)}
        self.file("SHA256SUMS", "".join(f"{v}  {k}\n" for k, v in files.items()).encode())
        return files

    def test_same_private_package_snapshot_for_checks_and_install(self):
        files = self.pair()
        snapshot = isolated.snapshot(self.temp, self.prefix, files)
        self.pair(b"replacement")
        self.assertEqual(isolated.linux_packages.checksums(snapshot), files)
        with self.assertRaisesRegex(AssertionError, "changed while staging"):
            (self.temp / "other").mkdir()
            isolated.snapshot(self.temp / "other", self.prefix, files)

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
        self.assertEqual(mounts["/run/installation"], str(self.temp / "installation"))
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

    def test_dpkg_owns_only_the_disposable_installation_root(self):
        deb = self.temp / "selected.deb"
        with tempfile.TemporaryFile() as log, patch.object(subprocess, "run") as run:
            run.return_value = subprocess.CompletedProcess([], 0, b'{"uid":0}\nSelecting package\n')
            for phase in (b"I", b"R"):
                self.assertEqual(isolated.package_phase(self.temp, deb, phase, log), {"uid": 0})
                cmd = run.call_args.args[0]
                self.assertEqual(cmd[0], "/usr/bin/bwrap")
                self.assertIn("--disable-userns", cmd)
                for flag, value in [("--cap-drop", "ALL"), ("--uid", "0"), ("--gid", "0")]:
                    self.assertEqual(cmd[cmd.index(flag) + 1], value)
                mounts = [(cmd[n + 1], cmd[n + 2]) for n, value in enumerate(cmd) if value == "--bind"]
                self.assertEqual(mounts, [(str(self.temp / "installation"), "/run/installation")])
                self.assertEqual(cmd[cmd.index("/package.deb") - 1], str(deb))
                self.assertEqual(cmd[-4:], ["/usr/bin/python3", "-I", "/private-dpkg.py", phase.decode()])
            with self.assertRaisesRegex(AssertionError, "Unexpected dpkg"):
                isolated.package_phase(self.temp, deb, b"other", log)
            self.assertEqual(run.call_count, 2)

    def test_application_rejects_extra_privileges_and_shared_root(self):
        for uid, caps, locked, flags, nested in [(0, 0, 1, os.ST_RDONLY, 1), (1000, 1, 1, os.ST_RDONLY, 1),
                                               (1000, 0, 0, os.ST_RDONLY, 1), (1000, 0, 1, 0, 1),
                                               (1000, 0, 1, os.ST_RDONLY, 0)]:
            status = f"CapEff:\t{caps}\nNoNewPrivs:\t{locked}\n"
            with self.subTest(status=status, uid=uid, flags=flags, nested=nested), \
                    patch.object(os, "geteuid", return_value=uid), patch.object(os, "getegid", return_value=uid), \
                    patch.object(os, "statvfs", return_value=SimpleNamespace(f_flag=flags)), \
                    patch.object(Path, "read_text", side_effect=[status, f"{uid} 0 1", f"{uid} 0 1"]), \
                    patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], nested)), \
                    self.assertRaises(RuntimeError):
                isolated.linux_dpkg.isolation()

    def test_minimal_driver_can_boot_from_an_unrelated_directory(self):
        (self.temp / "dpkg").mkdir()
        with patch.object(isolated.linux_packages, "copy_dpkg_inventory"):
            files = isolated.stage(self.temp, [], True)
        self.assertIn("tools/e2e/x11_supervisor.py", files)
        for path in files:
            self.assertTrue(path.endswith(".py"))
            self.assertNotIn(path.split("/")[0], ("apps", "packages", "node_modules", "crates", "dist"))
        self.assertFalse((self.temp / "etc/shadow").exists())
        self.assertIn("/tmp/user", (self.temp / "etc/passwd").read_text())
        shortcuts = self.temp / "etc/xdg/xfce4/xfconf/xfce-perchannel-xml/xfce4-keyboard-shortcuts.xml"
        bindings = ET.parse(shortcuts).findall("./property[@name='xfwm4']/property[@name='default']/property")
        self.assertEqual([(p.get("name"), p.get("value")) for p in bindings], [("<Alt>F4", "close_window_key")])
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
        self.pair()
        with patch.object(isolated.os, "geteuid", return_value=1000), \
                patch.object(subprocess, "check_output", return_value="bubblewrap"), \
                patch.object(isolated, "stage", return_value={}), patch.object(isolated, "sha256"), \
                patch.object(subprocess, "Popen") as run:
            isolated.sha256.return_value = "0" * 64
            run.return_value.wait.return_value = 1
            run.return_value.poll.return_value = 1
            with self.assertRaisesRegex(AssertionError, "Isolated installation failed"):
                isolated.execute(self.prefix, out, False, [])
            self.assertEqual(run.call_count, 1)
            args = run.call_args
            self.assertEqual(args.args[0][0], "/usr/bin/bwrap")
            self.assertEqual(args.kwargs["env"], {"LANG": "C.UTF-8", "PATH": "/usr/bin:/bin"})
            self.assertIs(args.kwargs["stdin"], subprocess.DEVNULL)
            self.assertEqual(json.loads((out / "isolation.json").read_bytes())["status"], "failed")
            with self.assertRaises(FileExistsError):
                isolated.execute(self.prefix, out, False, [])

    def test_interruption_cleans_the_installation_and_rejects_unexpected_requests(self):
        self.pair()
        popen = subprocess.Popen
        # A real child drives the two pipes. No namespace or dpkg is needed
        # for this test of the parent's order, fail-closed exit and cleanup.
        child = """import os, sys
send, receive = map(int, sys.argv[2:])
for op in sys.argv[1]:
    os.write(send, op.encode())
    if os.read(receive, 1) != op.encode():
        sys.exit(22)
sys.exit(23)
"""
        for actions, completed in [("R", []), ("?", []), ("I", ["I"]), ("II", ["I"]), ("IR", ["I", "R"])]:
            private, seen = [], []

            def stage(temp, *args):
                private.append(temp)
                (temp / "dpkg").mkdir()
                (temp / "dpkg/status").touch()
                return {}

            def driver(cmd, **kwargs):
                return popen([sys.executable, "-I", "-c", child, actions, *cmd[-2:]], **kwargs)

            def phase(temp, deb, action, log):
                self.assertEqual(deb.parent, temp / "packages")
                (temp / "simulated-install").touch()
                seen.append(action.decode())
                return {}

            out = self.temp / ("result-" + actions)
            expected = "Isolated installation failed" if actions in ("I", "IR") else "Out-of-order"
            with self.subTest(actions=actions), patch.object(isolated.os, "geteuid", return_value=1000), \
                    patch.object(subprocess, "check_output", return_value="bubblewrap"), \
                    patch.object(isolated, "stage", stage), patch.object(isolated, "package_phase", phase), \
                    patch.object(subprocess, "Popen", driver):
                with self.assertRaisesRegex(AssertionError, expected):
                    isolated.execute(self.prefix, out, False, [])
                self.assertFalse(private[0].exists())
                self.assertEqual(seen, completed)
                self.assertEqual(json.loads((out / "isolation.json").read_bytes())["status"], "failed")

    def test_checksums_reject_special_files_before_reading_them(self):
        os.mkfifo(self.temp / "SHA256SUMS")
        with patch.object(Path, "read_text", side_effect=AssertionError("FIFO read")), \
                self.assertRaisesRegex(AssertionError, "Invalid package file list"):
            isolated.linux_packages.checksums(self.temp)


@unittest.skipUnless(sys.platform == "linux", "Linux installation reports")
class InstallationEvidenceTests(unittest.TestCase):
    def test_archived_installation_preserves_build_identity_exports_and_frames(self):
        # Offline consistency only. Do not treat this historic package as a
        # pass for a different ELF or today's production feature policy.
        root = tools.parent / "docs/evidence/rune-linux-2026-12-19/installation-0115"
        def read(name):
            return json.loads((root / name).read_bytes())

        build = read("build.json")
        package = read("packaging.json")
        summary = read("summary.json")
        assembly = summary["assembly"]
        self.assertEqual(build["source"]["source_digest_list_sha256"], isolated.sha256(root / "source-digests.json"))
        self.assertEqual(build["source"]["assets"], package["inputs"])
        self.assertEqual(build["runtime_elf"]["sha256"], package["elf_sha256"])
        self.assertEqual(assembly["raw_elf_sha256"], package["elf_sha256"])
        self.assertEqual(assembly["gnu_build_id"], build["runtime_elf"]["build_id"])
        self.assertIn(assembly["gnu_build_id"], package["readelf_notes"])
        self.assertEqual(read("cargo-check.json")["cavetto_spidermonkey"]["features"], ["devtools"])
        outer = read("isolation.json")
        self.assertEqual(outer["isolated"], dict.fromkeys(("mnt", "pid", "net", "ipc", "uts"), True))
        self.assertEqual(outer["packages"], assembly["package_files"])
        self.assertEqual(outer["status"], "passed")
        self.assertEqual(outer["exit"], 0)
        self.assertEqual(list(outer["dpkg"]), ["I", "R"])
        self.assertEqual(outer["report_sha256"], isolated.sha256(root / "installed/report.json"))
        report = read("installed/report.json")
        self.assertEqual(report["status"], "passed")
        self.assertEqual(report["packages"], outer["packages"])
        self.assertEqual(report["elf_sha256"], assembly["installed_elf_sha256"])
        self.assertGreater(outer["uid"], 0)
        for stage, credentials in [("ui", report["isolation"]), *outer["dpkg"].items()]:
            self.assertEqual(credentials["uid"], outer["uid"] if stage == "ui" else 0)
            self.assertEqual(credentials["readonly_installation"], stage == "ui")
            self.assertEqual(credentials["cap_eff"], 0)
            self.assertEqual(credentials["no_new_privs"], 1)
            self.assertIs(credentials["nested_userns_denied"], True)
        self.assertEqual([entry["entry"] for entry in report["launches"]],
                         ["gio-launch", "portable-restart", "dpkg-private-root", "dpkg-x11-fallback"])
        for entry in report["launches"]:
            self.assertEqual((entry["exit"], entry["exit_status"]), ("Alt+F4", 0))
        self.assertEqual([(item["after"], item["bytes"], item["sha256"]) for item in report["retained"]],
                         [(stage, *desktop.WELCOME_EXPORT) for stage in ("portable uninstall", "dpkg remove")])
        frames = report["frames"]
        self.assertEqual([f.get("click") for f in frames],
                         ["Reader", "Add to board", "Save as", "Documents", None] + ["Files", None] * 3)
        installed = root / "installed"
        self.assertEqual({f["image"] for f in frames}, {p.name for p in installed.glob("*.png")})
        for row in frames:
            path = installed / row["image"]
            self.assertEqual(isolated.sha256(path), row["sha256"])
            with Image.open(path) as image:
                if "click" in row:
                    x, y = row["point"]
                    self.assertTrue(0 <= x < image.width and 0 <= y < image.height)
                image.verify()
        self.assertEqual(desktop.wayland_evidence(installed / "wayland", report["elf_sha256"]), report["wayland"])
        failure = summary["rejected_attempt"]
        self.assertEqual(isolated.sha256(root / failure["file"]), failure["sha256"])
        self.assertNotEqual(isolated.sha256(root / failure["new_frame"]), failure["sha256"])
