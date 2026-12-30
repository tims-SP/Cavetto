"""Archive and header fixtures only. No simulated desktop or platform signing."""
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import plistlib
import shutil
import stat
import struct
import subprocess
import sys
import tempfile
from threading import Event, current_thread
import unittest

from tools import verify_package as verify
from tools.tests.test_macos_package import macho, universal


def pe(cpu=0x8664, flags=2):
    data = bytearray(512)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 60, 128)
    struct.pack_into("<4sHH12xHHH", data, 128, b"PE\0\0", cpu, 1, 240, flags, 0x20B)
    return bytes(data)


class DesktopReleaseTest(unittest.TestCase):
    windows_notices = ("README.txt", "FFmpeg.LICENSE.txt", "FFmpeg.RELINK.txt", "miniaudio.LICENSE.txt")

    def write_windows_notices(self, root):
        for name in self.windows_notices:
            (root / name).write_text(name, encoding="utf-8")

    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="Cavetto 桌面 ")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.app = self.root / "Cavetto.app"
        self.plist = self.app / "Contents/Info.plist"
        self.mac = self.app / "Contents/MacOS/Cavetto"
        self.mac.parent.mkdir(parents=True)
        self.plist.write_bytes(plistlib.dumps({
            "CFBundleIdentifier": "app.cavetto.desktop", "CFBundleExecutable": "Cavetto",
            "CFBundlePackageType": "APPL", "CFBundleShortVersionString": "0.1.0",
            "CFBundleVersion": "1", "CFBundleSupportedPlatforms": ["MacOSX"],
        }))
        self.mac.write_bytes(universal())
        self.mac.chmod(0o755)

    def inspect(self, kind, path, *args):
        command = Path(verify.__file__).resolve()
        result = subprocess.run([sys.executable, command, "--kind", kind, "--path", path, "--desktop", *args],
                                capture_output=True, check=True, cwd=self.root, timeout=10)
        return json.loads(result.stdout.split(b":", 1)[1])

    def test_windows_inspection_is_distinct_from_dev_host_and_signing(self):
        (self.root / "cavetto-dev-host.exe").write_bytes(pe())
        with self.assertRaisesRegex(ValueError, "Cavetto.exe"):
            verify.verify_desktop_dir(self.root, "windows", ["x86_64"])
        exe = self.root / "Cavetto.exe"
        exe.write_bytes(pe())
        self.write_windows_notices(self.root)
        report = self.inspect("windows", self.root)
        self.assertEqual(report["arch"], "x86_64")
        self.assertEqual(report["signature"], "unchecked")
        for invalid in (pe(flags=0x2002), pe(cpu=0xAA64), pe()[:154]):
            exe.write_bytes(invalid)
            with self.assertRaises(ValueError):
                verify.verify_desktop_dir(self.root, "windows", ["x86_64"])

    def test_signed_members_require_exact_spelling_even_on_windows(self):
        from pathlib import PureWindowsPath
        from tools import desktop_release as desktop
        from unittest.mock import patch

        # Use Windows comparison for relative names while enumerating real local files.
        class Input(type(Path())):
            def relative_to(self, *args, **kwargs):
                return PureWindowsPath(super().relative_to(*args, **kwargs))

        for name in ("Cavetto.exe", *self.windows_notices):
            source = Input(self.root / name)
            source.mkdir()
            for member in ("Cavetto.exe", *self.windows_notices):
                (source / (member.swapcase() if member == name else member)).write_bytes(b"fixture")
            with (self.subTest(name=name), patch.object(desktop, "Path", PureWindowsPath),
                  patch.object(desktop.shutil, "copyfile", side_effect=AssertionError("copied before validation")),
                  self.assertRaisesRegex(ValueError, "Unexpected signed package member")):
                desktop.signed_tree(source, self.root / "stage", "windows", "0.1.0")

    def test_windows_release_inspection_requires_packaged_notices(self):
        root = self.root / "Cavetto"
        root.mkdir()
        (root / "Cavetto.exe").write_bytes(pe())
        self.write_windows_notices(root)
        self.assertEqual(self.inspect("windows", root)["status"], "PASS")

        for name in self.windows_notices:
            with self.subTest(missing=name):
                path = root / name
                path.unlink()
                try:
                    with self.assertRaises(subprocess.CalledProcessError) as error:
                        self.inspect("windows", root)
                    self.assertIn(f"Missing or redirected desktop file {name}".encode(), error.exception.stderr)
                finally:
                    path.write_text(name, encoding="utf-8")

        (root / "FFmpeg.RELINK.txt").write_bytes(b"")
        with self.assertRaises(subprocess.CalledProcessError) as error:
            self.inspect("windows", root)
        self.assertIn(b"Empty Windows desktop notice FFmpeg.RELINK.txt", error.exception.stderr)

    def test_macos_inspects_slices_and_identity(self):
        report = self.inspect("macos", self.app, "--arches", "arm64,x86_64")
        self.assertEqual(report["arches"], ["x86_64", "arm64"])
        for index in (8, 16, 20, 36, 52, 60):
            data = bytearray(universal())
            struct.pack_into("<I", data, index, 0)
            self.mac.write_bytes(data)
            with self.subTest(index=index), self.assertRaises(ValueError):
                verify.verify_desktop_dir(self.app, "macos", report["arches"])
        self.mac.write_bytes(macho(0x0100000C))
        self.assertEqual(self.inspect("macos", self.app)["arches"], ["arm64"])
        info = plistlib.loads(self.plist.read_bytes())
        info["CFBundleIdentifier"] = "app.cavetto.devhost"
        self.plist.write_bytes(plistlib.dumps(info))
        with self.assertRaisesRegex(ValueError, "Info.plist"):
            verify.verify_desktop_dir(self.app, "macos", ["arm64"])

    def test_universal_resources_must_be_present_in_both_executables(self):
        from tools import desktop_release as desktop

        asset = self.root / "shell.js"
        asset.write_bytes(b"current!")
        assets = {asset: desktop.build_media.digest(asset)}
        for wide in (False, True):
            fmt = ">IIQQI4x" if wide else ">5I"
            header = struct.pack(">II", 0xCAFEBABF if wide else 0xCAFEBABE, 2)
            start = len(header) + 2 * struct.calcsize(fmt)
            x86, arm = 0x01000007, 0x0100000C
            for stale in (None, "x86_64", "arm64", "both"):
                with self.subTest(wide=wide, stale=stale):
                    first = macho(x86) + (b"previous" if stale in ("x86_64", "both") else b"current!")
                    second = macho(arm) + (b"previous" if stale in ("arm64", "both") else b"current!")
                    self.mac.write_bytes(header + struct.pack(fmt, x86, 0, start, len(first), 3)
                                         + struct.pack(fmt, arm, 0, start + len(first), len(second), 3)
                                         + first + second + b"current!")  # also outside the executable slices
                    verify.verify_desktop_dir(self.app, "macos", ["arm64", "x86_64"])
                    if stale:
                        with self.assertRaisesRegex(ValueError, "shell.js"):
                            desktop.check_embedded(self.mac, assets)
                    else:
                        desktop.check_embedded(self.mac, assets)

    def test_macos_requires_a_platform_load_command(self):
        uuid_command = struct.pack("<II16x", 0x1B, 24)  # LC_UUID
        self.mac.write_bytes(macho(0x0100000C, uuid_command))
        with self.assertRaisesRegex(ValueError, "Expected macOS platform in Mach-O"):
            verify.verify_desktop_dir(self.app, "macos", ["arm64"])

    @unittest.skipIf(sys.platform == "win32", "POSIX executable mode")
    def test_macos_rejects_unlaunchable_and_redirected_executables(self):
        self.mac.chmod(0o644)
        with self.assertRaisesRegex(ValueError, "executable mode"):
            verify.verify_desktop_dir(self.app, "macos", ["arm64", "x86_64"])
        other = self.mac.rename(self.root / "outside")
        other.chmod(0o755)
        self.mac.symlink_to(other)
        with self.assertRaisesRegex(ValueError, "redirected"):
            verify.verify_desktop_dir(self.app, "macos", ["arm64", "x86_64"])


class DesktopBuildTest(unittest.TestCase):
    def setUp(self):
        from unittest.mock import patch

        temp = tempfile.TemporaryDirectory(prefix="Cavetto 桌面 ")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.target = self.root / "cargo" / "desktop-v1"
        self.target.parent.mkdir()
        self.enterContext(patch.dict(os.environ, CARGO_TARGET_DIR=str(self.target.parent)))

    def test_desktop_respects_offline_cache_and_explicit_archive(self):
        from unittest import mock
        from tools import desktop_assets
        from tools import verify_mozjs_prebuilt as vmp

        manifest = vmp.load_manifest()
        with (tempfile.TemporaryDirectory() as tmp,
              mock.patch.object(vmp, "load_manifest", return_value=manifest),
              mock.patch.object(vmp, "_download_to", side_effect=AssertionError("unexpected download"))):
            target = Path(tmp).resolve()
            cache = target / "mozjs-prebuilt"
            cache.mkdir()
            for key in ("linux-x86_64", "macos-aarch64", "windows-x86_64"):
                with self.subTest(key=key):
                    entry = manifest["targets"][key]
                    payload = key.encode()
                    entry["sha256"] = hashlib.sha256(payload).hexdigest()
                    cached = cache / entry["asset"]
                    cached.write_bytes(payload)
                    env = {"CARGO_NET_OFFLINE": "true", "MOZJS_FROM_SOURCE": "1"}
                    desktop_assets.configure_mozjs(env, target, key)
                    self.assertEqual(env, {"CARGO_NET_OFFLINE": "true", "MOZJS_ARCHIVE": str(cached)})

                    explicit = target / entry["asset"]
                    explicit.write_bytes(b"incorrect")
                    env = {"MOZJS_ARCHIVE": str(explicit)}
                    with self.assertRaisesRegex(ValueError, "sha256 mismatch"):
                        desktop_assets.configure_mozjs(env, target, key)
                    explicit.write_bytes(payload)
                    desktop_assets.configure_mozjs(env, target, key)
                    self.assertEqual(env["MOZJS_ARCHIVE"], str(explicit))
                    explicit.unlink()
                    with self.assertRaisesRegex(ValueError, "missing artifact"):
                        desktop_assets.configure_mozjs(env, target, key)

    def test_desktop_without_a_prebuilt_drops_inherited_archive(self):
        from tools import desktop_assets

        for key in ("linux-aarch64", None):
            env = {"MOZJS_ARCHIVE": "another-platform.tar.gz"}
            desktop_assets.configure_mozjs(env, Path("target"), key)
            self.assertEqual(env, {"MOZJS_FROM_SOURCE": "1"})

    def test_desktop_help_requires_complete_option_names(self):
        from unittest.mock import patch
        from tools import desktop_release as desktop

        flags = "--app --apps --feed --check --install --publisher-key"
        for help_text in (flags, flags.replace("--check", "--check2") + "\nWith --check, verify the supplied releases.",
                          flags + " --listen=localhost", flags + "\n  -t,--token <TOKEN>"):
            outputs = ["cavetto 1", help_text, "Cavetto 1 desktop resources verified"]
            with (self.subTest(options=help_text), patch.object(desktop.subprocess, "run",
                  side_effect=[subprocess.CompletedProcess([], 0, text) for text in outputs])):
                args = self.root, "macos", ["arm64"], "1", self.root
                if help_text == flags:
                    desktop.inspect_launch(*args)
                else:
                    with self.assertRaisesRegex(ValueError, "command surface"):
                        desktop.inspect_launch(*args)

    def test_cargo_receipt_rejects_devtools_or_missing_static_media(self):
        from tools import desktop_release as desktop

        binary = self.root / "cavetto.exe"
        binary.write_bytes(pe())
        def artifact(name, crate, entry, features, kind):
            root = desktop.ROOT / "crates" / crate
            return {"reason": "compiler-artifact", "package_id": crate,
                    "target": {"name": name, "src_path": str(root / "src" / entry), "kind": [kind]},
                    "manifest_path": str(root / "Cargo.toml"), "features": features}

        engine = artifact("cavetto_spidermonkey", "cavetto-spidermonkey", "lib.rs", [], "lib")
        media = artifact("cavetto_host_video", "cavetto-host-video", "lib.rs", [], "lib")
        linked = {"reason": "build-script-executed", "package_id": media["package_id"],
                  "linked_libs": ["static=" + lib for lib in ("cavetto_media", *desktop.build_media.LIBS)]}
        app = artifact("cavetto", "cavetto-dev-host", "bin/cavetto.rs", ["spidermonkey", "bundled-desktop"], "bin")
        app.update(profile={"opt_level": "3", "test": False, "debug_assertions": False}, executable=str(binary),
                   filenames=[str(binary), str(binary.with_suffix(".pdb"))])
        done = {"reason": "build-finished", "success": True}
        def parse(records):
            return desktop.cargo_binary("\n".join(map(json.dumps, records)), binary)
        foundation = artifact("cavetto_foundation_host", "cavetto-foundation-host", "lib.rs", [], "lib")
        host = artifact("cavetto_dev_host", "cavetto-dev-host", "lib.rs", ["bundled-desktop", "spidermonkey"], "lib")
        rows = [engine, media, linked, app, foundation, host, done]
        self.assertEqual(parse(rows), binary)
        for filenames in (None, [], [str(binary.with_suffix(".pdb"))], [str(binary)] * 2, str(binary)):
            with self.subTest(filenames=filenames), self.assertRaisesRegex(ValueError, "executable"):
                parse([*rows[:3], dict(app, filenames=filenames), *rows[4:]])
        for tool in ("cavetto-dev", "cavetto-dev-host", "cavetto-web-bridge"):
            with self.subTest(tool=tool), self.assertRaisesRegex(ValueError, "development"):
                parse([*rows[:-1], {"reason": "compiler-artifact", "target": {"name": tool}}, done])
        for invalid in ([], [host, host], [dict(host, features=[*host["features"], "devtools"])],
                        [dict(host, target=dict(host["target"], src_path=app["target"]["src_path"]))]):
            with self.subTest(host=invalid), self.assertRaisesRegex(ValueError, "cavetto_dev_host"):
                parse([engine, media, linked, app, foundation, *invalid, done])
        target = foundation["target"]
        for invalid in ([], [foundation, foundation], [dict(foundation, manifest_path=engine["manifest_path"])],
                        [dict(foundation, target=dict(target, src_path=engine["target"]["src_path"]))],
                        [dict(foundation, target=dict(target, kind=["bin"]))],
                        *([dict(foundation, features=value)] for value in (["devtools"], ["node-compat"], None, ""))):
            with self.subTest(foundation=invalid), self.assertRaises(ValueError):
                parse([engine, media, linked, app, *invalid, host, done])
        for index, invalid in ((0, dict(engine, features=["devtools"])), (2, dict(linked, linked_libs=[])),
                               (3, dict(app, executable="cavetto-dev-host.exe")), (6, dict(done, success=False))):
            with self.subTest(index=index), self.assertRaises(ValueError):
                parse([*rows[:index], invalid, *rows[index+1:]])

    def test_release_inputs_and_embedded_assets_are_bound_to_the_build(self):
        from tools import desktop_release as desktop
        from tools.package_core import verified_bundle
        from unittest.mock import patch

        entry = self.root / "apps/foundation/shell.tsx"
        entry.parent.mkdir(parents=True)
        entry.write_bytes(b"source")
        entry.with_name("welcome.xml").write_bytes(b"<feed/>")
        asset = self.root / "dist/shell.js"
        asset.parent.mkdir()
        asset.write_bytes(b"script")
        metadata = {"artifact_digest": desktop.build_media.digest(asset), "artifact_id": "shell:release",
                    "build_profile": "release", "framework": "shell", "artifact_format": "source_js",
                    "modules": [{"module_id": "apps/foundation/shell.tsx", "digest": desktop.build_media.digest(entry)}]}
        asset.with_name("shell.js.manifest.json").write_bytes(json.dumps(metadata).encode())
        with patch.object(desktop, "ROOT", self.root), patch.object(desktop, "ROLES", ["shell"]):
            assets = desktop.release_assets(verified_bundle)
            image = self.root / "embedded"
            contents = b"".join(path.read_bytes() for path in assets)
            image.write_bytes(contents)
            desktop.check_embedded(image, assets)
            for invalid in (contents[1:], contents + b"__cavettoDebugEvalWithPermit"):
                image.write_bytes(invalid)
                with self.assertRaises(ValueError):
                    desktop.check_embedded(image, assets)
            welcome = entry.with_name("welcome.xml")
            original_digest = desktop.desktop_assets.digest

            def truncate_before_hash(path):
                if path == welcome:
                    path.write_bytes(b"")
                return original_digest(path)

            with (self.subTest(empty="after stat"), patch.object(desktop.desktop_assets, "digest", truncate_before_hash),
                  self.assertRaises(ValueError)):
                desktop.release_assets(verified_bundle)
            with self.subTest(empty="initial"), self.assertRaises(ValueError):
                desktop.release_assets(verified_bundle)
            with self.subTest(empty="embedded"), self.assertRaises(ValueError):
                desktop.check_embedded(image, {welcome: original_digest(welcome)})
            welcome.write_bytes(b"<feed/>")
            for raced in (asset, asset.with_name("shell.js.manifest.json")):
                with self.subTest(replaced=raced.name):
                    original = raced.read_bytes()

                    def replaced_after_verification(path, **checks):
                        result = verified_bundle(path, **checks)
                        raced.write_bytes(original + b" ")
                        return result

                    try:
                        with self.assertRaisesRegex(ValueError, "Changed desktop release"):
                            desktop.release_assets(replaced_after_verification)
                    finally:
                        raced.write_bytes(original)
            # The manifest briefly belongs to a newer build during verification.
            # Both the recorded assets and the final recheck see the old bytes.
            from tools.package_core import standalone_bundle
            manifest = asset.with_name("shell.js.manifest.json")
            current = manifest.read_bytes()
            stale = json.loads(current)
            stale["modules"][0]["digest"] = "0" * 64
            previous = json.dumps(stale).encode()

            def transient_manifest(path, **checks):
                manifest.write_bytes(current)
                try:
                    return standalone_bundle(path, **checks)
                finally:
                    manifest.write_bytes(previous)

            manifest.write_bytes(previous)
            try:
                with self.assertRaisesRegex(ValueError, "Changed .*manifest"):
                    desktop.release_assets(transient_manifest)
            finally:
                manifest.write_bytes(current)
            entry.write_bytes(b"edited")
            with self.assertRaisesRegex(ValueError, "Stale"):
                desktop.release_assets(verified_bundle)

    def test_round_trip_desktop_archive_members_and_app_metadata(self):
        from tools import desktop_release as desktop
        from unittest.mock import patch

        for system, arch, header, folder in (("windows", "x86_64", pe(), "Cavetto"),
                                             ("macos", "arm64", macho(0x0100000C), "Cavetto.app")):
            with self.subTest(system=system):
                input_binary = self.root / "input"
                input_binary.write_bytes(header)
                root = self.root / folder
                # No download of FFmpeg just to exercise the archive and plist.
                with patch.object(desktop.subprocess, "run") as notices:
                    desktop.stage(root, system, [input_binary], "0.1.0")
                self.assertIn("--offline", notices.call_args.args[0])
                out = self.root / system
                out.mkdir()
                archive = self.root / (system + ".archive")
                unpacked, checksum, original = desktop.archive_and_unpack(root, system, archive, out)
                self.assertEqual(checksum, desktop.build_media.digest(archive))
                self.assertEqual(original, desktop.desktop_assets.package_files(unpacked))
                report = verify.verify_desktop_dir(unpacked, system, [arch])
                self.assertEqual(report["binary_bytes"], len(header))
                self.assertEqual((unpacked / desktop.EXE[system]).read_bytes(), header)

    def test_windows_zip_keeps_exact_member_names_before_extraction(self):
        from pathlib import PureWindowsPath
        from tools import desktop_release as desktop
        from unittest.mock import patch

        root = self.root / "Cavetto"
        root.mkdir()
        (root / "Cavetto.exe").write_bytes(pe())
        collect, write = desktop.desktop_assets.package_files, desktop.zipfile.ZipFile.write

        def windows_files(directory):
            return {PureWindowsPath(name): digest for name, digest in collect(directory).items()}

        def renamed(archive, path, member):
            write(archive, path, "Cavetto/cavetto.EXE")

        with (patch.object(desktop.desktop_assets, "package_files", windows_files),
              patch.object(desktop.zipfile.ZipFile, "write", renamed),
              self.assertRaisesRegex(ValueError, "Archive differs")):
            desktop.archive_and_unpack(root, "windows", self.root / "test.zip", self.root / "work")
        self.assertFalse((self.root / "work").exists())

    def test_macos_release_rejects_truncated_gzip_before_handoff(self):
        from unittest.mock import patch
        from tools import desktop_release as desktop

        version = "0.1.0"
        manifest = self.root / "crates/cavetto-dev-host/Cargo.toml"
        manifest.parent.mkdir(parents=True)
        manifest.write_text(f'[package]\nversion = "{version}"\n', encoding="utf-8")
        binary = self.root / "input"
        binary.write_bytes(macho(0x0100000C))
        delivered = self.root / "delivered"
        delivered.mkdir(mode=0o750)
        original_directory = delivered.stat()
        archive = delivered / f"Cavetto-{version}-macos-arm64-unsigned.tar.gz"
        sums = delivered / "SHA256SUMS"
        tar_open = desktop.tarfile.open

        @contextmanager
        def truncate_written_tar(name=None, mode="r", **kwargs):
            with tar_open(name, mode, **kwargs) as stream:
                yield stream
            if mode == "x:gz":
                with Path(name).open("r+b") as stream:
                    stream.seek(-8, os.SEEK_END)
                    stream.truncate()

        with (patch.object(desktop, "ROOT", self.root),
              patch.dict(desktop.HOSTS, {"macos": sys.platform}),
              patch.object(desktop.subprocess, "check_output", return_value="host: aarch64-apple-darwin\n"),
              patch.object(desktop.subprocess, "run"),
              patch.object(desktop, "release_assets", return_value={}),
              patch.object(desktop, "build", return_value=binary),
              patch.object(desktop, "inspect_launch") as launch):
            desktop.package("macos", delivered, None)
            self.assertCountEqual(delivered.iterdir(), (archive, sums))
            self.assertEqual(sums.read_text("ascii"), f"{desktop.build_media.digest(archive)}  {archive.name}\n")
            extracted = self.root / "extracted"
            shutil.unpack_archive(archive, extracted, filter="data")
            app = extracted / "Cavetto.app"
            self.assertEqual((app / desktop.EXE["macos"]).read_bytes(), binary.read_bytes())
            self.assertEqual(verify.verify_desktop_dir(app, "macos", ["arm64"])["version"], version)
            launch.assert_called_once()
            launch.reset_mock()

            (delivered / "user.txt").write_bytes(b"user files beside the release")
            previous = {path.name: path.read_bytes() for path in delivered.iterdir()}
            with patch.object(desktop.tarfile, "open", side_effect=truncate_written_tar):
                with self.assertRaisesRegex(ValueError, "empty desktop output directory"):
                    desktop.package("macos", delivered, None)
                self.assertEqual({path.name: path.read_bytes() for path in delivered.iterdir()}, previous)
                self.assertTrue(os.path.samestat(delivered.stat(), original_directory))
                self.assertEqual(stat.S_IMODE(delivered.stat().st_mode), stat.S_IMODE(original_directory.st_mode))

                fresh = self.root / "fresh"
                with self.assertRaisesRegex(ValueError, "Invalid macOS gzip archive"):
                    desktop.package("macos", fresh, None)
                self.assertFalse(fresh.exists())
            launch.assert_not_called()

    def test_build_never_populates_its_own_release_output(self):
        from tools import desktop_release as desktop
        from unittest.mock import patch

        for system, arch, universal in (("windows", "x86_64", False), ("macos", "arm64", True)):
            triple = desktop.TRIPLES[system][arch]
            release = self.target / desktop.TRIPLES[system]["x86_64"] / "release"
            for out in (self.target.parent, self.target, self.target / "release", release.parent,
                        release, release / "deps", release.parent / "RELEASE" / "docs",
                        self.target / "mozjs-prebuilt", self.target / "MozJS-Prebuilt" / "packages"):
                with (self.subTest(system=system, out=out),
                      patch.object(desktop.sys, "platform", desktop.HOSTS[system]),
                      patch.object(desktop.subprocess, "check_output", return_value=f"host: {triple}\n"),
                      patch.object(desktop.subprocess, "run") as prepare):
                    with self.assertRaisesRegex(ValueError, "Desktop output overlaps the build directory"):
                        desktop.package(system, out, None, universal)
                    prepare.assert_not_called()
                    self.assertEqual(list(self.target.parent.iterdir()), [])

    def test_signed_output_cannot_change_the_source_tree(self):
        from tools import desktop_release as desktop
        from unittest.mock import patch

        manifest = self.root / "crates/cavetto-dev-host/Cargo.toml"
        manifest.parent.mkdir(parents=True)
        manifest.write_text('[package]\nversion = "1.2.3"\n')
        source = self.root / "Signed"
        source.mkdir()
        receipt = source / "README.txt"
        receipt.write_bytes(b"publisher copy")
        (self.root / "dist").mkdir()
        (self.root / "packages/cavetto-test-sdk").mkdir(parents=True)
        alias = self.root / "alias"
        outputs = [source / "nested/output", self.root / "SIGNED/child"]
        try:
            alias.symlink_to(source, target_is_directory=True)
            outputs.append(alias / "subdirectory/output")
        except OSError:
            pass
        for system, arch in (("windows", "x86_64"), ("macos", "arm64")):
            with (patch.object(desktop, "ROOT", self.root),
                  patch.object(desktop.sys, "platform", desktop.HOSTS[system]),
                  patch.object(desktop.subprocess, "check_output", return_value=f"host: {desktop.TRIPLES[system][arch]}\n"),
                  patch.object(desktop.subprocess, "run") as prepare):
                for out in outputs:
                    with self.subTest(system=system, out=out), self.assertRaisesRegex(ValueError, "signed"):
                        desktop.package(system, out, None, signed_from=source, signer="publisher")
                for name in ("dist", "alias/../dist", "packages/cavetto-test-sdk"):
                    with self.subTest(system=system, source=name), self.assertRaisesRegex(ValueError, "Foundation"):
                        desktop.package(system, self.root / "packages-out", None,
                                        signed_from=self.root / name, signer="publisher")
                prepare.assert_not_called()
                self.assertEqual(list(source.iterdir()), [receipt])
                self.assertEqual(receipt.read_bytes(), b"publisher copy")

    def test_foundation_output_is_reserved_for_signed_and_unsigned_builds(self):
        from tools import desktop_release as desktop
        from unittest.mock import patch

        class Preparing(Exception):
            pass

        manifest = self.root / "crates/cavetto-dev-host/Cargo.toml"
        manifest.parent.mkdir(parents=True)
        manifest.write_text('[package]\nversion = "0.1.0"')
        (self.root / "alias").mkdir()
        for system, arch in (("windows", "x86_64"), ("macos", "arm64")):
            triple = desktop.TRIPLES[system][arch]
            for signing in ({}, {"signed_from": self.root / "Signed", "signer": "publisher"}):
                with (self.subTest(system=system, signed=bool(signing)), patch.object(desktop, "ROOT", self.root),
                      patch.object(desktop.sys, "platform", desktop.HOSTS[system]),
                      patch.object(desktop.subprocess, "check_output", return_value=f"host: {triple}\n"),
                      patch.object(desktop.subprocess, "run", side_effect=Preparing) as prepare):
                    for name in ("dist", "alias/../dist", "dist/shell.js", "Dist/SHELL.JS",
                                 "packages/cavetto-test-sdk",
                                 "dist/shell-deck.js.manifest.json", "dist/books.js.manifest.json/child"):
                        with self.subTest(name=name), self.assertRaisesRegex(ValueError, "overlaps the Foundation"):
                            desktop.package(system, self.root / name, None, **signing)
                    prepare.assert_not_called()
                    with self.assertRaises(Preparing):
                        desktop.package(system, self.root / "dist/packages", None, **signing)
                    prepare.assert_called_once()

    def test_desktop_build_owns_all_slices_until_staging_finishes(self):
        from tools import desktop_release as desktop
        from unittest.mock import patch

        class AtStage(Exception):
            pass

        manifest = self.root / "crates/cavetto-dev-host/Cargo.toml"
        manifest.parent.mkdir(parents=True)
        manifest.write_text('[package]\nversion = "1.2.3"\n', encoding="utf-8")
        other = self.root / "other"
        for system, arch, both in (("windows", "x86_64", False), ("macos", "arm64", False),
                                   ("macos", "arm64", True)):
            reached, release = Event(), Event()

            def pause_owner():
                reached.set()
                if not release.wait(10):
                    raise AssertionError("Desktop build did not resume")

            def build(platform, cpu, assets, target=None):
                owner = current_thread().name.startswith("desktop-builder")
                if owner and both and cpu != arch:
                    pause_owner()  # First slice already checked, second not built.
                cache = target or Path(os.environ["CARGO_TARGET_DIR"]) / "desktop-v1"
                name = "cavetto.exe" if platform == "windows" else "cavetto"
                binary = cache / desktop.TRIPLES[platform][cpu] / "release" / name
                binary.parent.mkdir(parents=True, exist_ok=True)
                binary.write_text(("owner-" if owner else "other-") + cpu, encoding="ascii")
                return binary

            def stage(root, platform, binaries, version):
                if not both and current_thread().name.startswith("desktop-builder"):
                    pause_owner()  # Single executable checked, copy not started.
                raise AtStage([path.read_text("ascii") for path in binaries])

            with (self.subTest(system=system, universal=both),
                  patch.object(desktop, "ROOT", self.root),
                  patch.dict(desktop.HOSTS, {system: sys.platform}),
                  patch.object(desktop.subprocess, "check_output",
                               return_value=f"host: {desktop.TRIPLES[system][arch]}\n"),
                  patch.object(desktop.subprocess, "run") as prepare,
                  patch.object(desktop, "release_assets", return_value={}),
                  patch.object(desktop, "build", build), patch.object(desktop, "stage", stage),
                  ThreadPoolExecutor(1, thread_name_prefix="desktop-builder") as worker):
                owner = worker.submit(desktop.package, system, self.root / "out", None, both)
                try:
                    self.assertTrue(reached.wait(10))
                    alias = self.root / "crates" / ".." / "cargo"
                    with patch.dict(os.environ, CARGO_TARGET_DIR=str(alias)):
                        with self.assertRaises((OSError, AtStage)) as rival:
                            desktop.package(system, other, None)
                    prepare_count = prepare.call_count
                    with patch.dict(os.environ, CARGO_TARGET_DIR=str(self.root / "parallel")):
                        with self.assertRaises(AtStage):
                            desktop.package(system, other, None)
                    with patch.object(desktop, "signed_tree", side_effect=AtStage) as signed:
                        with self.assertRaises(AtStage):
                            desktop.package(system, other, None, signed_from=self.root / "Signed", signer="test")
                        signed.assert_called_once()
                finally:
                    release.set()
                with self.assertRaises(AtStage) as staged:
                    owner.result(timeout=10)
                expected = ["owner-" + arch] + (["owner-x86_64"] if both else [])
                self.assertEqual(staged.exception.args[0], expected)
                self.assertEqual(prepare_count, 1)  # A contender must not rebuild shared assets.
                self.assertIsInstance(rival.exception, OSError)
                self.assertRegex(str(rival.exception), "Cannot lock desktop build directory")
                self.assertFalse(other.exists())
                with patch.object(desktop, "build", side_effect=OSError("build failed")):
                    with self.assertRaisesRegex(OSError, "build failed"):
                        desktop.package(system, other, None)
                with self.assertRaises(AtStage):
                    # Both errors released the lock. Custom packages/ is not a build tree.
                    desktop.package(system, self.target / "packages", None)

    @contextmanager
    def publication_fixture(self, system, arch, header, version="1.2.3"):
        from tools import desktop_release as desktop
        from unittest.mock import patch

        manifest = self.root / "crates/cavetto-dev-host/Cargo.toml"
        manifest.parent.mkdir(parents=True, exist_ok=True)
        manifest.write_text(f'[package]\nversion = "{version}"\n', encoding="utf-8")
        binary = self.root / "input"
        binary.write_bytes(header)
        with (patch.object(desktop, "ROOT", self.root),
              patch.dict(desktop.HOSTS, {system: sys.platform}),
              patch.object(desktop.subprocess, "check_output",
                           return_value=f"host: {desktop.TRIPLES[system][arch]}\n"),
              patch.object(desktop.subprocess, "run"), patch.object(desktop, "release_assets", return_value={}),
              patch.object(desktop, "build", return_value=binary), patch.object(desktop, "inspect_launch")):
            yield

    def test_desktop_publication_checks_the_archive_inspected_and_the_generated_receipt(self):
        from tools import desktop_release as desktop
        from unittest.mock import patch

        check = desktop.desktop_assets.package_files
        lock = desktop.desktop_assets.output_lock

        def change_after_extraction(folder):
            files = check(folder)
            if fault == "extraction":
                for archive in self.root.glob("*/output/Cavetto-*"):
                    archive.write_bytes(b"changed during verification")
            return files

        @contextmanager
        def during_lock(folder, purpose="output"):
            with lock(folder, purpose):
                if purpose == "output" and fault != "extraction":
                    staged, = self.root.glob(f"*/output/{fault}")
                    staged.write_bytes(b"changed before publication")
                yield

        for system, arch, header in (("windows", "x86_64", pe()), ("macos", "arm64", macho(0x0100000C))):
            for index, fault in enumerate(("extraction", "Cavetto-*", "SHA256SUMS")):
                with (self.subTest(system=system, fault=fault), self.publication_fixture(system, arch, header),
                      patch.object(desktop.desktop_assets, "package_files", change_after_extraction),
                      patch.object(desktop.desktop_assets, "output_lock", during_lock)):
                    out = self.root / f"{system}-{index}"
                    out.mkdir()
                    with self.assertRaisesRegex(ValueError, "changed after verification"):
                        desktop.package(system, out, None)
                    self.assertEqual(list(out.iterdir()), [])

    def test_desktop_checks_the_launched_tree_and_final_published_bytes(self):
        from tools import desktop_release as desktop
        from unittest.mock import patch

        publish = desktop.desktop_assets.publish_file

        def launch(root, system, *_):
            if fault == "launch":
                (root / desktop.EXE[system]).write_bytes(b"changed during check")

        def race(source, destination):
            publish(source, destination)
            if destination.name == "SHA256SUMS" and fault != "launch":
                archive, = destination.parent.glob("Cavetto-*")
                other = self.root / "other"
                other.write_bytes(b"another writer")
                other.replace(archive if fault == "archive" else destination)

        for system, arch, header in (("windows", "x86_64", pe()), ("macos", "arm64", macho(0x0100000C))):
            for fault in ("launch", "archive", "receipt"):
                with (self.subTest(system=system, fault=fault), self.publication_fixture(system, arch, header),
                      patch.object(desktop, "inspect_launch", launch),
                      patch.object(desktop.desktop_assets, "publish_file", race)):
                    out = self.root / f"{system}-{fault}"
                    out.mkdir()
                    with self.assertRaisesRegex(ValueError, "changed"):
                        desktop.package(system, out, None)
                    if fault == "launch":
                        self.assertEqual(list(out.iterdir()), [])
                    else:
                        remaining, = out.iterdir()
                        self.assertEqual(remaining.name == "SHA256SUMS", fault == "receipt")
                        self.assertEqual(remaining.read_bytes(), b"another writer")

    def test_interrupt_after_publication_keeps_only_another_writers_files(self):
        from tools import desktop_release as desktop
        from unittest.mock import patch

        # Interrupt after the filesystem operation, before the caller can record success.
        method = "rename" if os.name == "nt" else "link"
        move = getattr(os, method)
        for system, arch, header in (("windows", "x86_64", pe()), ("macos", "arm64", macho(0x0100000C))):
            for receipt in (False, True):
                for replaced in (False, True):
                    out = self.root / f"{system}-{receipt}-{replaced}"
                    out.mkdir()

                    def interrupted(source, destination, *args, **kwargs):
                        move(source, destination, *args, **kwargs)
                        if destination.parent == out and (destination.name == "SHA256SUMS") == receipt:
                            if replaced:
                                other = self.root / "other"
                                other.write_bytes(b"other writer")
                                other.replace(destination)
                            raise KeyboardInterrupt("after publication")

                    with (self.subTest(system=system, receipt=receipt, replaced=replaced),
                          self.publication_fixture(system, arch, header), patch.object(os, method, interrupted)):
                        with self.assertRaisesRegex(KeyboardInterrupt, "after publication"):
                            desktop.package(system, out, None)
                        if replaced:
                            remaining, = out.iterdir()
                            self.assertEqual(remaining.name == "SHA256SUMS", receipt)
                            self.assertEqual(remaining.read_bytes(), b"other writer")
                        else:
                            self.assertEqual(list(out.iterdir()), [])

    def test_failed_output_move_keeps_desktop_archive_retryable(self):
        from tools import desktop_release as desktop
        from unittest.mock import patch

        version = "1.2.3"
        assets = desktop.desktop_assets
        publish = assets.publish_file
        for system, arch, header, extension in (
                ("windows", "x86_64", pe(), "zip"),
                ("macos", "arm64", macho(0x0100000C), "tar.gz")):
            with self.subTest(system=system):
                out = self.root / system
                out.mkdir()
                out.chmod(0o750)
                original_output = out.stat()
                archive = out / f"Cavetto-{version}-{system}-{arch}-unsigned.{extension}"
                sums = out / "SHA256SUMS"

                def fail_output_move(source, destination):
                    if destination == sums:
                        raise OSError("injected desktop output move failure")
                    return publish(source, destination)

                def replace_archive_then_fail(source, destination):
                    if destination == sums:
                        replacement = self.root / "replacement"
                        replacement.write_bytes(b"another writer's archive")
                        replacement.replace(archive)
                    return fail_output_move(source, destination)

                with self.publication_fixture(system, arch, header, version):
                    original_members = set(self.root.iterdir())
                    with patch.object(assets, "publish_file", fail_output_move):
                        with self.assertRaisesRegex(OSError, "injected desktop output move failure"):
                            desktop.package(system, out, None)
                    self.assertEqual(list(out.iterdir()), [])
                    self.assertTrue(original_members <= set(self.root.iterdir()))
                    sidecar, = set(self.root.iterdir()) - original_members
                    self.assertRegex(sidecar.name, r"^\.cavetto-desktop-[0-9a-f]+-[0-9a-f]+\.lock$")
                    self.assertEqual(sidecar.stat().st_size, 0)
                    self.assertTrue(os.path.samestat(out.stat(), original_output))
                    # An audit hook can reject a filesystem operation with a
                    # non-OS exception. Preserve the primary failure on cleanup.
                    failed = ValueError("checksum publication refused")
                    digest = assets.digest

                    def refuse_sums(source, destination):
                        if destination == sums:
                            raise failed
                        return publish(source, destination)

                    def fail_cleanup(path):
                        if path == archive:
                            raise ValueError("checksum unavailable")
                        return digest(path)

                    for cleanup in (False, True):
                        with (self.subTest(cleanup=cleanup), patch.object(assets, "publish_file", refuse_sums),
                              patch.object(assets, "digest", fail_cleanup if cleanup else digest)):
                            try:
                                with self.assertRaises(ValueError) as error:
                                    desktop.package(system, out, None)
                                self.assertIs(error.exception, failed)
                                self.assertEqual(archive.exists(), cleanup)
                                self.assertFalse(sums.exists())
                                if cleanup:
                                    self.assertIn("checksum unavailable", str(getattr(failed, "__notes__", ())))
                            finally:
                                archive.unlink(missing_ok=True)
                    with patch.object(assets, "publish_file", replace_archive_then_fail):
                        with self.assertRaisesRegex(OSError, "injected desktop output move failure"):
                            desktop.package(system, out, None)
                    self.assertEqual(archive.read_bytes(), b"another writer's archive")
                    self.assertFalse(sums.exists())
                    archive.unlink()

                    def overwrite_then_fail(source, destination):
                        if destination == sums:
                            before = archive.stat()
                            with archive.open("r+b") as stream:
                                stream.write(b"edit")
                            os.utime(archive, ns=(before.st_atime_ns, before.st_mtime_ns))
                        return fail_output_move(source, destination)

                    with patch.object(assets, "publish_file", overwrite_then_fail):
                        with self.assertRaisesRegex(OSError, "injected desktop output move failure"):
                            desktop.package(system, out, None)
                    self.assertEqual(archive.read_bytes()[:4], b"edit")
                    self.assertFalse(sums.exists())
                    archive.unlink()

                    for action in ("lstat", "open", "unlink"):
                        original = getattr(Path, action)

                        def deny_cleanup(path, *args, **kwargs):
                            if path == archive:
                                raise PermissionError("rollback denied")
                            return original(path, *args, **kwargs)

                        with (self.subTest(cleanup=action), patch.object(assets, "publish_file", fail_output_move),
                              patch.object(Path, action, deny_cleanup)):
                            with self.assertRaisesRegex(OSError, "injected desktop output move failure") as error:
                                desktop.package(system, out, None)
                            self.assertIn("rollback denied", " ".join(error.exception.__notes__))
                        self.assertTrue(archive.is_file())
                        self.assertFalse(sums.exists())
                        archive.unlink()

                    for raced in (archive, sums):
                        def competing_writer(source, destination):
                            if destination == raced:
                                raced.write_bytes(b"new output from another process")
                            return publish(source, destination)

                        with self.subTest(conflict=raced.name), patch.object(assets, "publish_file", competing_writer):
                            try:
                                with self.assertRaises(FileExistsError):
                                    desktop.package(system, out, None)
                                self.assertEqual(list(out.iterdir()), [raced])
                                self.assertEqual(raced.read_bytes(), b"new output from another process")
                            finally:
                                archive.unlink(missing_ok=True)
                                sums.unlink(missing_ok=True)

                    reached_move, allow_move = Event(), Event()

                    def hold_failing_writer(source, destination):
                        if not current_thread().name.startswith("desktop-owner"):
                            return publish(source, destination)
                        if destination == archive:
                            reached_move.set()
                            if not allow_move.wait(10):
                                raise AssertionError("Timed out waiting for competing desktop packager")
                        return fail_output_move(source, destination)

                    alias = self.root / "crates" / ".." / system
                    with (patch.object(assets, "publish_file", hold_failing_writer),
                          ThreadPoolExecutor(1, thread_name_prefix="desktop-owner") as worker):
                        owner = worker.submit(desktop.package, system, out, None)
                        try:
                            self.assertTrue(reached_move.wait(10))
                            with self.assertRaisesRegex(OSError, "Cannot lock desktop output directory"):
                                desktop.package(system, alias, None)
                        finally:
                            allow_move.set()
                        with self.assertRaisesRegex(OSError, "injected desktop output move failure"):
                            owner.result(timeout=10)
                    self.assertEqual(list(out.iterdir()), [])

                    archive.write_bytes(b"user-owned file")
                    with self.assertRaisesRegex(ValueError, "empty desktop output directory"):
                        desktop.package(system, alias, None)
                    self.assertEqual(archive.read_bytes(), b"user-owned file")
                    archive.unlink()
                    desktop.package(system, alias, None)
                    with self.assertRaisesRegex(ValueError, "empty desktop output directory"):
                        desktop.package(system, out, None)
                self.assertTrue(os.path.samestat(out.stat(), original_output))
                self.assertEqual(stat.S_IMODE(out.stat().st_mode), stat.S_IMODE(original_output.st_mode))
                self.assertCountEqual(out.iterdir(), (archive, sums))
                self.assertEqual(sums.read_text("ascii"), f"{desktop.build_media.digest(archive)}  {archive.name}\n")
                extracted = self.root / f"{system}-extracted"
                shutil.unpack_archive(archive, extracted, filter="data" if system == "macos" else None)
                root = extracted / ("Cavetto.app" if system == "macos" else "Cavetto")
                notice = "Contents/Resources/README.txt" if system == "macos" else "README.txt"
                self.assertEqual((root / desktop.EXE[system]).read_bytes(), header)
                self.assertEqual((root / notice).read_text("utf-8").splitlines()[0], f"Cavetto {version}")
                report = verify.verify_desktop_dir(root, system, [arch])
                if system == "macos":
                    self.assertEqual(report["version"], version)

    def test_command_refuses_wrong_os_or_option_before_build(self):
        from tools import desktop_release as desktop

        command = desktop.ROOT / "tools/package_core.py"
        output = self.root / "release"
        for system in ("windows", "macos"):
            if sys.platform != desktop.HOSTS[system]:
                result = subprocess.run([sys.executable, command, system, "--release", "--out", output],
                                        capture_output=True, cwd=self.root, timeout=10)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(f"native {system} build host".encode(), result.stderr)
        for args in (["macos", "--release", "--deb"], ["windows", "--universal"], ["web", "--release"],
                     ["windows", "--dev-kit"], ["linux", "--dev-kit", "--deb"],
                     ["linux", "--release", "--signed-from", "signed", "--signer", "publisher"]):
            result = subprocess.run([sys.executable, command, *args, "--out", output],
                                    capture_output=True, cwd=self.root, timeout=10)
            self.assertEqual(result.returncode, 2)
        self.assertFalse(output.exists())

    def test_signed_inputs_reject_extra_members_and_changed_notices_before_launch(self):
        from tools import desktop_release as desktop
        from unittest.mock import patch

        inputs = self.root / "input"
        inputs.mkdir()
        (inputs / "Cavetto.exe").write_bytes(pe())
        def notices(path, *args):
            for name in ("README.txt", "FFmpeg.LICENSE.txt", "FFmpeg.RELINK.txt", "miniaudio.LICENSE.txt"):
                (path / name).write_text(name)
        notices(inputs)
        extra = inputs / "unexpected.dll"
        extra.write_bytes(b"untrusted")
        with patch.object(desktop, "write_notices", side_effect=notices):
            with self.assertRaisesRegex(ValueError, "Unexpected signed"):
                desktop.signed_tree(inputs, self.root / "stage", "windows", "0.1.0")
            extra.unlink()
            (inputs / "README.txt").write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError, "Changed documentation"):
                desktop.signed_tree(inputs, self.root / "stage", "windows", "0.1.0")
            notices(inputs)
            desktop.signed_tree(inputs, self.root / "good", "windows", "0.1.0")
        self.assertEqual((self.root / "good/Cavetto.exe").read_bytes(), pe())

    def test_signer_is_required_and_source_is_never_trusted_off_platform(self):
        from tools import desktop_release as desktop

        for system in desktop.HOSTS:
            with self.subTest(system=system), self.assertRaisesRegex(ValueError, "independent publisher"):
                desktop.package(system, self.root, None, signed_from=self.root)
            with self.assertRaises(ValueError):
                desktop.verify_signer(self.root, system, "not an identity")
            if desktop.HOSTS[system] != sys.platform:
                with self.assertRaisesRegex(ValueError, "requires"):
                    desktop.verify_signer(self.root, system, "A" * (10 if system == "macos" else 64))
