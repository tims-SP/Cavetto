"""Local release and debug artifacts must be complete before staging."""
import hashlib
from contextlib import chdir
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch

from tools.package_core import launcher, package, stage, stage_bundle, verified_bundle


@unittest.skipUnless(sys.platform == "linux", "Linux desktop packaging")
class LinuxPackageEntryTests(unittest.TestCase):
    def test_module_entry_uses_package_local_linux_builders(self):
        from tools import linux_desktop

        # A package caller need not add tools/ itself to the module search path.
        with patch.dict(sys.modules, linux_desktop=None):
            sys.modules.pop("tools.package_core", None)
            for flags in (["--dev-kit"], ["--release"], ["--release", "--deb"]):
                with (self.subTest(flags=flags),
                      patch.object(sys, "argv", ["package_core", "linux", *flags, "--out", "build"]),
                      patch.object(linux_desktop, "package_devkit") as devkit,
                      patch.object(linux_desktop, "package") as release):
                    entry = runpy.run_module("tools.package_core", run_name="__main__")
                    if "--dev-kit" in flags:
                        devkit.assert_called_once_with(Path("build"), entry["stage_web_assets"])
                        release.assert_not_called()
                    else:
                        release.assert_called_once_with(Path("build"), "--deb" in flags, entry["standalone_bundle"])
                        devkit.assert_not_called()

    def test_desktop_modes_cannot_stage_inside_the_simulator_application(self):
        from tools import linux_desktop

        out = "target/ios-dev-app/CavettoDevHost.app/downloads"
        with patch.dict(sys.modules):
            sys.modules.pop("tools.package_core", None)
            for flag in ("--dev-kit", "--release"):
                with (self.subTest(flag=flag),
                      patch.object(sys, "argv", ["package_core", "linux", flag, "--out", out]),
                      patch.object(linux_desktop, "package_devkit") as devkit,
                      patch.object(linux_desktop, "package") as release):
                    with self.assertRaisesRegex(ValueError, "iOS simulator application"):
                        runpy.run_module("tools.package_core", run_name="__main__")
                    devkit.assert_not_called()
                    release.assert_not_called()


class WebPackageTests(unittest.TestCase):
    def test_missing_reactor_cannot_create_an_unannounced_browser_only_package(self):
        with tempfile.TemporaryDirectory() as temp, chdir(temp):
            out = Path("package")
            with self.assertRaisesRegex(ValueError, "Missing Web video reactor"):
                stage(out, "web")
            self.assertFalse(out.exists())


@unittest.skipUnless(os.name == "posix", "Web preview archive includes a POSIX launcher")
class WebLauncherTests(unittest.TestCase):
    def test_no_implicit_override_and_unmodified_explicit_path(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            package = root / "Web kit"
            (package / "bin").mkdir(parents=True)
            name, script = launcher("web")
            command = package / name
            command.write_text(script)
            # Capture the exact argument boundaries seen by the packaged ELF.
            binary = package / "bin/cavetto-web-bridge"
            binary.write_text('#!/bin/sh\nprintf "%s\\0" "$@"\n')
            binary.chmod(0o700)
            def launch(*args):
                return subprocess.run(["/bin/sh", command, *args], env={**os.environ, "XDG_DATA_HOME": folder},
                                      cwd=root, text=True, capture_output=True, timeout=5)

            plain = launch()
            plain.check_returncode()
            self.assertNotIn("--feed", plain.stdout)
            for path in ("选择 * my feed.xml", "-rss.xml", str(root / "input" / "a b.xml")):
                explicit = launch(path)
                explicit.check_returncode()
                self.assertEqual(explicit.stdout, plain.stdout + "--feed\0" + str(root / path) + "\0")
            for invalid in (("",), ("one.xml", "two.xml")):
                self.assertEqual(launch(*invalid).returncode, 2)


class CoreStageTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.enterContext(chdir(temp.name))
        self.enterContext(patch.dict(os.environ))
        os.environ.pop("CARGO_TARGET_DIR", None)
        self.host = Path("target/debug/cavetto-dev-host")
        self.host.parent.mkdir(parents=True)
        for binary in (self.host, self.host.with_name("cavetto-dev")):
            binary.write_bytes(b"fixture")
            binary.chmod(0o755)
        feed = Path("apps/foundation/welcome.xml")
        feed.parent.mkdir(parents=True)
        feed.write_bytes(b"<rss/>")
        Path("dist").mkdir()
        for app in ("shell", "shell-deck", "feed-reader", "staging-board", "file-manager",
                    "home", "images", "books", "video", "uikit-showcase"):
            script = Path(f"dist/{app}.js")
            script.write_text(app)
            digest = hashlib.sha256(script.read_bytes()).hexdigest()
            script.with_suffix(".js.manifest.json").write_text(json.dumps({
                "artifact_id": f"{app}:release", "build_profile": "release",
                "framework": app, "artifact_format": "source_js",
                "artifact_digest": digest, "code_revision": "rev-" + digest[:12],
            }))

    @unittest.skipUnless(sys.platform == "linux", "Linux bundle directory links")
    def test_stage_refuses_redirected_bundle_directories_before_copy(self):
        alias = Path("redirect")
        alias.symlink_to("dist", target_is_directory=True)
        with self.assertRaisesRegex(ValueError, "bundle input directory"):
            stage_bundle(alias, Path("staged"), "shell", debug=False)
        self.assertFalse(Path("staged").exists())
        with self.assertRaisesRegex(ValueError, "bundle staging directory"):
            stage_bundle(Path("dist"), alias, "shell", debug=False)
        staged = Path("staged")
        staged.mkdir()
        untouched = Path("untouched")
        untouched.write_bytes(b"keep")
        (staged / "shell.js").symlink_to(untouched.resolve())
        with self.assertRaisesRegex(ValueError, "bundle staging file"):
            stage_bundle(Path("dist"), staged, "shell", debug=False)
        self.assertEqual(untouched.read_bytes(), b"keep")

    def test_stage_keeps_the_selected_manifest_across_a_concurrent_rebuild(self):
        from tools.package_core import copy_required

        def racing_copy(source, destination):
            if source.name == "shell.js":
                source.write_bytes(b"replacement")
                digest = hashlib.sha256(source.read_bytes()).hexdigest()
                manifest = source.with_suffix(".js.manifest.json")
                data = json.loads(manifest.read_bytes())
                manifest.write_text(json.dumps({**data, "artifact_digest": digest,
                                               "code_revision": "rev-" + digest[:12]}))
            copy_required(source, destination)

        with patch("tools.package_core.copy_required", side_effect=racing_copy):
            with self.assertRaisesRegex(ValueError, "Changed bundle manifest"):
                stage_bundle(Path("dist"), Path("out"), "shell", debug=False)

    def test_stage_does_not_overwrite_an_occupied_manifest_or_copy_a_partial_bundle(self):
        target = Path("out")
        target.mkdir()
        manifest = target / "shell.js.manifest.json"
        manifest.write_bytes(b"keep")
        with self.assertRaisesRegex(ValueError, "Occupied bundle staging file"):
            stage_bundle(Path("dist"), target, "shell", debug=False)
        self.assertFalse((target / "shell.js").exists())
        self.assertEqual(manifest.read_bytes(), b"keep")

    def test_core_stages_only_the_configured_debug_tools(self):
        for platform in ("linux", "macos", "windows", "web"):
            host = "cavetto-web-bridge" if platform == "web" else "cavetto-dev-host"
            suffix = ".exe" if platform == "windows" else ""
            names = ["cavetto-dev" + suffix, host + suffix]
            for setting in (None, "", "separate build", str(Path.cwd() / "absolute")):
                with (self.subTest(platform=platform, setting=setting), patch.dict(os.environ),
                      patch("tools.package_core._require_video"), patch("tools.package_core.stage_web_assets"),
                      tempfile.TemporaryDirectory() as tmp):
                    if setting is not None:
                        os.environ["CARGO_TARGET_DIR"] = setting
                    bindir = Path(setting or "target") / "debug"
                    bindir.mkdir(parents=True, exist_ok=True)
                    for name in names:
                        old = Path("target/debug") / name
                        old.write_bytes(b"stale")
                        old.chmod(0o755)
                        (bindir / name).write_bytes(name.encode())
                        (bindir / name).chmod(0o755)
                    root = Path(tmp) / "kit"
                    stage(root, platform)
                    self.assertEqual({p.name: p.read_bytes() for p in (root / "bin").iterdir()},
                                     {name: name.encode() for name in names})
                    if setting:
                        (bindir / names[1]).unlink()
                        with self.assertRaises(FileNotFoundError):
                            stage(Path(tmp) / "missing", platform)
                        (bindir / names[1]).write_bytes(b"")
                        with self.assertRaises(ValueError):
                            stage(Path(tmp) / "empty", platform)
                        if platform != "windows" and os.name == "posix":
                            host_file = bindir / names[1]
                            host_file.write_bytes(b"not executable")
                            host_file.chmod(0o644)
                            with self.assertRaises(ValueError):
                                stage(Path(tmp) / "non-executable", platform)

    def test_mobile_development_inputs_are_required_before_publication(self):
        apk = Path("platforms/mobile/cavetto-dev-host/app/build/outputs/apk/debug/app-debug.apk")
        apk.parent.mkdir(parents=True)
        app = Path("target/ios-dev-app/CavettoDevHost.app")
        app.parent.mkdir(parents=True)
        out = Path("out")
        for target, path in (("android-emulator", apk), ("ios-simulator", app)):
            path.touch()
            with self.subTest(target=target), self.assertRaises(ValueError):
                package(target, out)
            path.unlink()
        self.assertFalse((out / "SHA256SUMS").exists())
        apk.write_bytes(b"application")
        app.mkdir()
        (app / "Info.plist").write_bytes(b"launch")
        exe = app / "cavetto_dev_host_ios"
        exe.touch()
        with self.assertRaises(ValueError):
            package("ios-simulator", out)
        exe.write_bytes(b"binary")
        exe.chmod(0o755)
        package("ios-simulator", out)
        with tarfile.open(out / "Cavetto-ios-simulator-dev.tar.gz") as archive:
            self.assertEqual(archive.extractfile("CavettoDevHost.app/" + exe.name).read(), b"binary")
        android = Path("android-out")
        package("android-emulator", android)
        self.assertEqual((android / "Cavetto-android-emulator-dev.apk").read_bytes(), b"application")

    def ios_bundle(self):
        app = Path("target/ios-dev-app/CavettoDevHost.app")
        signatures = app / "_CodeSignature"
        signatures.mkdir(parents=True)
        (app / "Info.plist").write_bytes(b"metadata")
        binary = app / "cavetto_dev_host_ios"
        binary.write_bytes(b"binary")
        binary.chmod(0o755)
        (signatures / "CodeResources").write_bytes(b"resource index")
        return app

    def test_other_development_packages_cannot_pollute_a_later_simulator_archive(self):
        app = self.ios_bundle()
        apk = Path("platforms/mobile/cavetto-dev-host/app/build/outputs/apk/debug/app-debug.apk")
        apk.parent.mkdir(parents=True)
        apk.write_bytes(b"application")
        for target in ("android-emulator", "linux", "windows", "macos", "web"):
            with self.subTest(target=target), self.assertRaisesRegex(ValueError, "iOS simulator application"):
                package(target, app / "assets" / target)
        self.assertFalse((app / "assets").exists())
        package("android-emulator", app.parent / "android")
        package("ios-simulator", app.parent)
        with tarfile.open(app.parent / "Cavetto-ios-simulator-dev.tar.gz") as archive:
            self.assertEqual(set(archive.getnames()), {
                app.name, app.name + "/Info.plist", app.name + "/cavetto_dev_host_ios",
                app.name + "/_CodeSignature", app.name + "/_CodeSignature/CodeResources",
            })

    @unittest.skipIf(os.name == "nt", "Requires unprivileged symbolic links")
    def test_ios_bundle_cannot_include_its_output(self):
        app = self.ios_bundle()
        alias = Path("alias")
        alias.symlink_to(app, target_is_directory=True)
        for output in (app, app / "out", alias / "out"):
            with self.subTest(output=output), self.assertRaises(ValueError):
                package("ios-simulator", output)
        with self.assertRaisesRegex(ValueError, "iOS simulator application"):
            package("android-emulator", alias / "out")
        self.assertFalse((app / "out").exists())
        self.assertFalse((app / "SHA256SUMS").exists())

    @unittest.skipIf(os.name == "nt", "Requires unprivileged symbolic links")
    def test_ios_bundle_includes_signed_resources_but_rejects_links_and_special_files(self):
        app = self.ios_bundle()
        out = app.parent
        package("ios-simulator", out)
        bundle = out / "Cavetto-ios-simulator-dev.tar.gz"
        with tarfile.open(bundle) as archive:
            item = archive.extractfile(app.name + "/_CodeSignature/CodeResources")
            self.assertEqual(item.read(), b"resource index")
        receipt = out / "SHA256SUMS"
        before = bundle.read_bytes(), receipt.read_bytes()
        extra = app / "_CodeSignature/extra"
        for target in (app / "cavetto_dev_host_ios", app):
            extra.symlink_to(target.resolve(), target_is_directory=target.is_dir())
            with self.subTest(target=target), self.assertRaises(ValueError):
                package("ios-simulator", out)
            extra.unlink()
            self.assertEqual((bundle.read_bytes(), receipt.read_bytes()), before)
        if hasattr(os, "mkfifo"):
            os.mkfifo(extra)
            with self.assertRaises(ValueError):
                package("ios-simulator", out)
            self.assertEqual((bundle.read_bytes(), receipt.read_bytes()), before)

    @unittest.skipIf(os.name == "nt", "Requires unprivileged symbolic links")
    def test_mobile_development_outputs_cannot_follow_replaced_inputs(self):
        source = Path("original")
        source.mkdir()
        (source / "binary").write_bytes(b"content")
        for target, entry, actual in (
            ("android-emulator", "platforms/mobile/cavetto-dev-host/app/build/outputs/apk/debug/app-debug.apk",
             source / "binary"),
            ("ios-simulator", "target/ios-dev-app/CavettoDevHost.app", source),
        ):
            with self.subTest(target=target):
                path = Path(entry)
                path.parent.mkdir(parents=True)
                path.symlink_to(actual.resolve(), target_is_directory=actual.is_dir())
                with self.assertRaises(ValueError):
                    package(target, Path("out"))
                self.assertFalse(Path("out/SHA256SUMS").exists())

    def test_development_package_only_replaces_its_own_unchanged_output(self):
        out = Path("build")
        out.mkdir()
        unrelated = out / "notes.txt"
        unrelated.write_bytes(b"keep")
        archive = out / "Cavetto-linux-dev.tar.gz"
        receipt = out / "SHA256SUMS"
        for binary in (b"first", b"replacement"):
            self.host.write_bytes(binary)
            package("linux", out)
            with tarfile.open(archive) as packed:
                self.assertEqual(packed.extractfile("Cavetto-linux-dev/bin/cavetto-dev-host").read(), binary)
            checksum = hashlib.sha256(archive.read_bytes()).hexdigest()
            self.assertEqual(receipt.read_bytes(), f"{checksum}  {archive.name}\n".encode())
        previous = receipt.read_bytes()
        archive.write_bytes(b"user edit")
        with self.assertRaises(ValueError):
            package("linux", out)
        self.assertEqual(archive.read_bytes(), b"user edit")
        self.assertEqual(receipt.read_bytes(), previous)
        self.assertEqual(unrelated.read_bytes(), b"keep")

    def test_development_package_preserves_desktop_and_devkit_receipts(self):
        for name in ("Cavetto-1.0.0-linux-x86_64.tar.gz", "Cavetto-DevKit-linux-x86_64.tar.gz"):
            with self.subTest(name=name):
                out = Path(name.split(".tar")[0])
                out.mkdir()
                archive = out / name
                archive.write_bytes(b"previous")
                previous = f"{hashlib.sha256(archive.read_bytes()).hexdigest()}  {name}\n".encode()
                (out / "SHA256SUMS").write_bytes(previous)
                with self.assertRaises(ValueError):
                    package("linux", out)
                self.assertEqual({p.name: p.read_bytes() for p in out.iterdir()},
                                 {name: b"previous", "SHA256SUMS": previous})

    @unittest.skipUnless(os.name == "posix", "POSIX symbolic links")
    def test_redirected_development_directory_is_rejected_before_staging(self):
        target = Path("user")
        target.mkdir()
        out = Path("distribution")
        out.symlink_to(target, target_is_directory=True)
        with self.assertRaisesRegex(ValueError, "Redirected"):
            package("linux", out)
        self.assertEqual(list(target.iterdir()), [])

    @unittest.skipUnless(os.name == "posix", "POSIX symbolic links")
    def test_development_package_does_not_write_through_redirected_files(self):
        for name in ("Cavetto-linux-dev.tar.gz", "SHA256SUMS"):
            with self.subTest(name=name):
                out = Path("redirect-" + name)
                out.mkdir()
                target = Path("notes.txt").absolute()
                target.write_bytes(b"keep")
                (out / name).symlink_to(target)
                with self.assertRaises((ValueError, FileExistsError)):
                    package("linux", out)
                self.assertEqual(target.read_bytes(), b"keep")
                self.assertEqual(list(out.iterdir()), [out / name])
                self.assertTrue((out / name).is_symlink())

    def test_core_requires_the_release_for_each_launch_slot(self):
        stage(Path("ok"), "linux")
        self.assertEqual(Path("ok/dist/shell.js").read_bytes(), b"shell")
        # A complete, internally consistent bundle can still occupy the wrong slot.
        for suffix in (".js", ".js.manifest.json"):
            Path("dist/shell" + suffix).write_bytes(Path("dist/books" + suffix).read_bytes())
        with self.assertRaisesRegex(ValueError, "shell"):
            stage(Path("swapped"), "linux")

    def test_core_launchers_cannot_open_node_or_stale_builds(self):
        manifest = Path("dist/uikit-showcase.js.manifest.json")
        original = json.loads(manifest.read_bytes())
        for key, value in (("node_compat", True), ("framework", "books"),
                           ("code_revision", "rev-outdated"), ("artifact_format", "bytecode"),
                           ("installation", "sdk"), ("capabilities", [])):
            with self.subTest(key=key):
                manifest.write_text(json.dumps({**original, key: value}))
                with self.assertRaisesRegex(ValueError, "uikit-showcase"):
                    stage(Path(key), "linux")

    def test_release_must_declare_its_framework_and_format(self):
        manifest = Path("dist/shell.js.manifest.json")
        original = json.loads(manifest.read_bytes())
        for key in ("framework", "artifact_format"):
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, "standalone release bundle for shell"):
                manifest.write_text(json.dumps({k: v for k, v in original.items() if k != key}))
                stage(Path(key), "linux")

    def test_empty_host_cannot_ship(self):
        self.host.write_bytes(b"")
        with self.assertRaisesRegex(ValueError, "cavetto-dev-host"):
            stage(Path("empty"), "linux")


class BundleTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.source = Path(temp.name) / "home.js"
        self.source.write_bytes(b"console.log('home')")
        self.manifest = self.source.with_suffix(".js.manifest.json")
        self.metadata = {"artifact_digest": hashlib.sha256(self.source.read_bytes()).hexdigest()}

    def save(self):
        self.manifest.write_text(json.dumps(self.metadata), encoding="utf-8")

    def test_valid_release_and_debug(self):
        self.save()
        self.assertEqual(verified_bundle(self.source), (self.manifest, self.metadata))
        source_map = self.source.with_suffix(".js.map")
        source_map.write_bytes(b'{"version":3}')
        self.metadata.update(sourcemap_file=source_map.name,
                             sourcemap_digest=hashlib.sha256(source_map.read_bytes()).hexdigest())
        self.save()
        self.assertEqual(verified_bundle(self.source), (self.manifest, self.metadata))
        source_map.write_bytes(b"wrong")
        with self.assertRaisesRegex(ValueError, "source map digest"):
            verified_bundle(self.source)
        source_map.unlink()
        with self.assertRaisesRegex(ValueError, "Cannot read"):
            verified_bundle(self.source)

    @unittest.skipUnless(sys.platform == "linux", "Linux bundle asset links")
    def test_matching_digests_do_not_admit_redirected_bundle_assets(self):
        source_map = self.source.with_suffix(".js.map")
        source_map.write_bytes(b'{"version":3}')
        self.metadata.update(sourcemap_file=source_map.name,
                             sourcemap_digest=hashlib.sha256(source_map.read_bytes()).hexdigest())
        self.save()
        for part in (self.source, self.manifest, source_map):
            with self.subTest(part=part):
                original = part.rename(part.with_name("original"))
                part.symlink_to(original)
                with self.assertRaisesRegex(ValueError, "Invalid"):
                    verified_bundle(self.source)
                part.unlink()
                original.rename(part)

    def test_duplicate_release_fields_never_default_to_the_last_value(self):
        for duplicate in ('"build_profile":"debug","build_profile":"release"',
                          '"artifact_digest":"other"',
                          '"modules":[{"digest":"old","digest":"new"}]'):
            self.manifest.write_text("{" + duplicate + "," + json.dumps(self.metadata)[1:])
            with self.subTest(duplicate=duplicate), self.assertRaisesRegex(ValueError, "Duplicate"):
                verified_bundle(self.source)

    def test_missing_or_invalid_manifest(self):
        for data in (None, b"{", b"null", b"[]", b"{}"):
            with self.subTest(data=data):
                if data is not None:
                    self.manifest.write_bytes(data)
                with self.assertRaises(ValueError):
                    verified_bundle(self.source)

    def test_tampered_or_empty_source(self):
        self.save()
        self.source.write_bytes(b"wrong")
        with self.assertRaisesRegex(ValueError, "bundle digest"):
            verified_bundle(self.source)
        self.source.write_bytes(b"")
        self.metadata["artifact_digest"] = hashlib.sha256(b"").hexdigest()
        self.save()
        with self.assertRaisesRegex(ValueError, "Invalid JavaScript"):
            verified_bundle(self.source)

    def test_empty_source_map_cannot_be_verified_by_its_own_digest(self):
        source_map = self.source.with_suffix(".js.map")
        source_map.write_bytes(b"")
        self.metadata.update(sourcemap_file=source_map.name, sourcemap_digest=hashlib.sha256(b"").hexdigest())
        self.save()
        with self.assertRaisesRegex(ValueError, "source map"):
            verified_bundle(self.source)

    def test_map_must_be_next_to_its_exact_bundle(self):
        self.metadata["sourcemap_digest"] = "0" * 64
        for name in (None, "../other", "app.js.map", "/tmp/map"):
            with self.subTest(name=name):
                self.metadata["sourcemap_file"] = name
                self.save()
                with self.assertRaisesRegex(ValueError, "source map path"):
                    verified_bundle(self.source)
