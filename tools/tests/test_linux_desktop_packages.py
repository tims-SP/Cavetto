"""Linux package checks reject stale bundles, private build paths and unsafe installer inputs."""
import io
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch

if sys.platform == "linux":
    tools = Path(__file__).resolve().parents[1]
    with patch.object(sys, "path", [str(tools), str(tools / "e2e"), *sys.path]):
        import linux_desktop as desktop
        import linux_packages as packages


@unittest.skipUnless(sys.platform == "linux", "Linux desktop packaging")
class LinuxDesktopPackageTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)

    def file(self, name, data):
        path = self.root / name
        path.parent.mkdir(exist_ok=True, parents=True)
        path.write_bytes(data)
        return path

    def test_packaged_binary_matches_both_script_and_manifest(self):
        script = self.file("shell.js", b"export default 1")
        manifest = self.file("shell.js.manifest.json", b'{"build_profile":"release"}')
        binary = self.file("cavetto", b"ELF\0" + script.read_bytes() + b"\0" + manifest.read_bytes())
        desktop.verify_embedded(binary, [script, manifest])
        manifest.write_bytes(b'{"build_profile":"debug"}')
        with self.assertRaisesRegex(ValueError, "shell.js.manifest.json"):
            desktop.verify_embedded(binary, [script, manifest])
        script.write_bytes(b"")
        with self.assertRaisesRegex(ValueError, "shell.js"):
            desktop.verify_embedded(binary, [script])

    def test_rejects_non_release_input_to_packaging(self):
        for name in ("debug/cavetto", "release/cavetto-dev-host"):
            with self.assertRaisesRegex(ValueError, "Cargo release"):
                desktop._assemble(self.root, True, None, "x86_64", self.root / name)

    def test_no_private_library_path_or_missing_desktop_command(self):
        binary = self.file("cavetto", b"ELF")
        binary.chmod(0o755)
        with patch.object(desktop, "inspect_elf", return_value="x86_64"):
            for path in ("(RUNPATH) Library runpath: [/build/lib]",
                         "(RPATH) Library rpath: [$ORIGIN/lib]",
                         "(NEEDED) Shared library: [/tmp/lib.so]"):
                with self.subTest(dynamic=path), patch.object(desktop, "run", return_value=path):
                    with self.assertRaisesRegex(ValueError, "library path"):
                        desktop.verify_binary(binary, "x86_64", "1", self.root)
            flags = "--app --apps --feed --check --install --publisher-key"
            for options in (flags.replace("--app ", ""), flags + " --framework", flags + " --token"):
                outputs = ["(NEEDED) Shared library: [libc.so.6]", "cavetto 1", options]
                with self.subTest(help=options), patch.object(desktop, "run", side_effect=outputs):
                    with self.assertRaisesRegex(ValueError, "Missing desktop|Developer control"):
                        desktop.verify_binary(binary, "x86_64", "1", self.root)

    def test_runtime_dependencies_cover_dlopen_and_do_not_require_gpu_drivers(self):
        with patch.object(desktop, "run", return_value="shlibs:Depends=libc6 (>= 2.38), zlib1g"):
            deps = desktop.deb_dependencies(self.root, Path("bin/cavetto")).split(", ")
        for name in ("libxkbcommon-x11-0", "libxkbcommon0", "libx11-6", "libxcb1",
                     "libwayland-client0", "libfontconfig1", "libfreetype6"):
            self.assertIn(name, deps)
        self.assertNotIn("libvulkan1", deps)

    def test_exact_pair_from_current_manifest_only(self):
        names = ["Cavetto-0.1.0-linux-x86_64.tar.gz", "cavetto_0.1.0+local1.0000000000_amd64.deb"]
        for name in names:
            self.file(name, name.encode())
        self.file("old.deb", b"stale")
        sums = self.file("SHA256SUMS", desktop.sums(self.root, names).encode())
        files = packages.checksums(self.root)
        self.assertEqual(set(files), set(names))
        with patch.object(packages.platform, "machine", return_value="x86_64"):
            with self.assertRaisesRegex(AssertionError, "different builds"):
                packages.artifacts(self.root, self.root, files)
        original = sums.read_text()
        for bad in (original + original, original.replace(names[1], "../package.deb"),
                    original.replace(names[0], names[1]), original.splitlines()[0]):
            sums.write_text(bad)
            with self.assertRaises(AssertionError):
                packages.checksums(self.root)
        sums.write_text(original)
        (self.root / names[1]).write_bytes(b"truncated")
        with self.assertRaisesRegex(AssertionError, "checksum"):
            packages.checksums(self.root)

    def test_private_desktop_filters_dev_auth_and_loader_environment(self):
        keys = ("HOME", "DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR",
                "XDG_SESSION_TYPE", "XDG_CURRENT_DESKTOP", "XDG_CONFIG_HOME", "XDG_DATA_HOME",
                "XDG_CACHE_HOME", "WINIT_X11_SCALE_FACTOR")
        isolated = packages.user_env(dict(dict.fromkeys(keys, "test"), PATH="/source/bin",
                                          CAVETTO_DEV_RUNTIME_TOKEN="private", LD_LIBRARY_PATH="/source"))
        self.assertEqual(isolated["PATH"], "/usr/bin:/bin")
        self.assertNotIn("LD_LIBRARY_PATH", isolated)
        self.assertNotIn("CAVETTO_DEV_RUNTIME_TOKEN", isolated)

    def test_archive_rejects_different_directory_and_escaping_link(self):
        archive = self.root / "sample.tar.gz"
        name = "Cavetto-0.1.0-linux-x86_64"
        with tarfile.open(archive, "w:gz") as tar:
            parent = tarfile.TarInfo(name)
            parent.type = tarfile.DIRTYPE
            tar.addfile(parent)
            for entry in (*desktop.installer.PAYLOAD, desktop.installer.SUMS):
                info = tarfile.TarInfo(f"{name}/{entry}")
                if entry == "cavetto":
                    info.type, info.linkname = tarfile.SYMTYPE, "../elsewhere"
                tar.addfile(info, io.BytesIO(b""))
        for candidate in (name, "../" + name):
            with self.assertRaisesRegex(ValueError, "desktop archive"):
                desktop.extract_archive(archive, candidate, self.root)
        self.assertFalse((self.root / name).exists())

    @unittest.skipUnless(shutil.which("dpkg-deb"), "Debian package parser required")
    def test_debian_artifact_rejects_maintainer_scripts_and_unexpected_payload(self):
        self.file("staging/DEBIAN/control", b"Package: cavetto\nVersion: 1\nArchitecture: all\n"
                  b"Maintainer: Test <noreply@example.org>\nDescription: test fixture\n")
        meta = self.root / "staging/DEBIAN"
        meta.chmod(0o755)
        script = self.file("staging/DEBIAN/postinst", b"#!/bin/sh\nexit 0\n")
        script.chmod(0o755)
        self.file("staging/usr/bin/unexpected", b"unexpected")
        for label, message in (("script", "control files"), ("payload", "payload")):
            archive = self.root / (label + ".deb")
            subprocess.run(["dpkg-deb", "--build", meta.parent, archive], check=True, capture_output=True)
            with self.assertRaisesRegex(AssertionError, message):
                packages.check_deb(archive, os.environ)
            script.unlink(missing_ok=True)
