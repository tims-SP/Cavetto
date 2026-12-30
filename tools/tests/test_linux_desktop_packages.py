"""Linux package checks reject stale bundles, private build paths and unsafe installer inputs."""
import importlib
import io
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
from types import SimpleNamespace
from unittest.mock import patch

if sys.platform == "linux":
    from PIL import Image, ImageDraw
    tools = Path(__file__).resolve().parents[1]
    with patch.object(sys, "path", [str(tools), str(tools / "e2e"), *sys.path]):
        import linux_desktop as desktop
        import linux_packages as packages
        import video_window
        from package_core import verified_bundle
        installed = importlib.import_module("run-linux-desktop")
        upgrade = importlib.import_module("run-portable-upgrade")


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

    def test_interrupted_first_copy_cannot_publish_even_a_dangling_launcher(self):
        local = self.root / ".local"
        base = local / "lib/cavetto-desktop"
        profile = local / "share/cavetto"
        self.file(".local/lib/cavetto-desktop/.stage-test/payload/cavetto", b"partial")
        upgrade.require_unpublished(self.root, profile)
        for path in (base / "current", base / "previous", local / "bin/cavetto",
                     local / "bin/cavetto-manage", local / packages.ENTRY, local / packages.ICON, profile):
            with self.subTest(path=path):
                path.parent.mkdir(exist_ok=True, parents=True)
                path.symlink_to("missing")
                with self.assertRaisesRegex(AssertionError, "First install"):
                    upgrade.require_unpublished(self.root, profile)
                self.assertTrue(path.is_symlink())
                path.unlink()

    def test_interrupted_copy_retry_cannot_leave_a_stage_or_dangling_pointer(self):
        upgrade.require_staging_cleared(self.root)
        marker = self.root / ".preparing-v1"
        marker.symlink_to(".stage-missing")
        with self.assertRaisesRegex(AssertionError, "staging"):
            upgrade.require_staging_cleared(self.root)
        marker.unlink()
        (self.root / ".stage-test").mkdir()
        with self.assertRaisesRegex(AssertionError, "staging"):
            upgrade.require_staging_cleared(self.root)

    def test_video_probe_rejects_clipping_icons_empty_interiors_and_wrong_window_size(self):
        image = Image.new("RGB", (960, 680))
        image.paste("blue", (44, 271, 684, 631))
        self.assertEqual(video_window.surface(image, "blue"), (44, 271, 684, 631))
        self.assertIsNone(video_window.surface(image, "red"))
        image.paste("black", (44, 623, 684, 631))
        self.assertIsNone(video_window.surface(image, "blue"))
        image.paste("red", (6, 6, 24, 24))
        self.assertIsNone(video_window.surface(image, "red"))
        image = Image.new("RGB", image.size)
        ImageDraw.Draw(image).rectangle((44, 271, 683, 630), outline="blue")
        self.assertIsNone(video_window.surface(image, "blue"))
        with self.assertRaisesRegex(AssertionError, "application size"):
            video_window.surface(image.resize((1152, 1040)), "blue")

    def test_default_window_capture_pair_rejects_changed_frames_and_restart(self):
        archive = tools.parent / "docs/evidence/rune-linux-2026-12-19/media-0442"
        web = shutil.copytree(archive / "web-window", self.root / "web")
        linux = shutil.copytree(archive / "installed", self.root / "linux")
        bundle = "2f28c1a8a5db5ea85c2313aba5bcebf313dc1d21948c2405893176a1f0a0b2c5"
        report = json.loads((linux / "report.json").read_bytes())
        self.assertEqual(video_window.compare(web, linux, bundle), report["desktop_sha256"])
        for folder, name in ((web, "ready"), (linux, "ready"), (linux, "playing")):
            path = folder / (name + ".png")
            original = path.read_bytes()
            path.write_bytes(original + b"changed")
            with self.subTest(frame=path), self.assertRaisesRegex(AssertionError, "changed " + path.name):
                video_window.compare(web, linux, bundle)
            path.write_bytes(original)
        path = web / "report.json"
        source = json.loads(path.read_bytes())
        for field, value in (("held", 3), ("held_seconds", 0), ("first", 0),
                             ("first_elapsed", 4), ("advanced", 2), ("toolbar", {})):
            path.write_text(json.dumps({**source, field: value}))
            with self.subTest(field=field), self.assertRaises(AssertionError):
                video_window.compare(web, linux, bundle)

    def test_devkit_binaries_require_native_executable_files(self):
        if platform.machine() not in desktop.ARCHITECTURES:
            self.skipTest("unsupported Linux CPU")
        # Real ELF fixtures exercise readelf, not host behaviour.
        source = self.root / "debug"
        source.mkdir()
        names = ("cavetto-dev", "cavetto-dev-host", "cavetto-web-bridge")
        for name in names:
            shutil.copy("/bin/true", source / name)
        arch = platform.machine()
        stage = self.root / "kit"
        desktop.stage_devkit_bins(source, stage, arch)
        for name in names:
            self.assertTrue(os.access(stage / "bin" / name, os.X_OK))
            self.assertEqual((stage / "bin" / name).read_bytes(), (source / name).read_bytes())
        with self.assertRaisesRegex(ValueError, "architecture mismatch"):
            desktop.stage_devkit_bins(source, stage, "aarch64" if arch == "x86_64" else "x86_64")
        bridge = source / names[-1]
        bridge.chmod(0o644)
        with self.assertRaisesRegex(ValueError, "executable development tool"):
            desktop.stage_devkit_bins(source, stage, arch)
        bridge.unlink()
        with self.assertRaises(FileNotFoundError):
            desktop.stage_devkit_bins(source, stage, arch)
        bridge.symlink_to("/bin/true")
        with self.assertRaisesRegex(ValueError, "executable development tool"):
            desktop.stage_devkit_bins(source, stage, arch)

    def test_devkit_rechecks_its_empty_output_after_staging(self):
        self.file("packages/cavetto-sdk/README.md", b"kit")

        def pack(*args):
            self.assertEqual(args[:2], ("npm", "pack"))
            with tarfile.open(args[-1] / "cavetto-sdk-1.tgz", "w:gz") as sdk:
                for name in ("package/package.json", "package/dist/cli.mjs", "package/dist/notes.tsx"):
                    member = tarfile.TarInfo(name)
                    member.size = 2
                    sdk.addfile(member, io.BytesIO(b"{}"))
            if collision:
                (out / collision).write_bytes(b"another writer")

        archive = "Cavetto-DevKit-linux-x86_64.tar.gz"
        for collision in ("", archive, "SHA256SUMS", "notes.txt"):
            with (self.subTest(collision=collision), patch.object(desktop, "ROOT", self.root),
                  patch.object(desktop.platform, "machine", return_value="x86_64"),
                  patch.dict(os.environ, SOURCE_DATE_EPOCH="1"), patch.object(desktop, "run", pack),
                  patch.object(desktop, "stage_devkit_bins"), patch.object(desktop, "append_notices")):
                out = self.root / ("output-" + collision)
                if collision:
                    with self.assertRaises((ValueError, FileExistsError)):
                        desktop.package_devkit(out, lambda _, root: root.mkdir())
                    self.assertEqual({p.name: p.read_bytes() for p in out.iterdir()},
                                     {collision: b"another writer"})
                else:
                    desktop.package_devkit(out, lambda _, root: root.mkdir())
                    self.assertEqual((out / "SHA256SUMS").read_text(), desktop.sums(out, [archive]))
                    with tarfile.open(out / archive) as kit:
                        self.assertIn("cavetto-dev/SHA256SUMS", kit.getnames())

    def test_devkit_staging_failure_keeps_previous_outputs(self):
        def fail(_, root):
            root.mkdir()
            (root / "partial").touch()
            raise ValueError("incomplete Web kit")

        with patch.object(desktop.platform, "machine", return_value="x86_64"), \
                patch.dict(os.environ, SOURCE_DATE_EPOCH="1"):
            with self.assertRaisesRegex(ValueError, "incomplete Web kit"):
                desktop.package_devkit(self.root, fail)
            self.assertEqual(list(self.root.iterdir()), [])
            previous = self.file("SHA256SUMS", b"previous")
            with self.assertRaisesRegex(ValueError, "empty directory"):
                desktop.package_devkit(self.root, fail)
            self.assertEqual(previous.read_bytes(), b"previous")

    def release_files(self):
        self.file("apps/foundation/welcome.xml", b"<feed/>")
        shared = self.file("node_modules/ui/node_modules/dep/index.js", b"export default 1")
        for role in ("shell", "images"):
            source = self.file(f"dist/{role}.js", b"bundled")
            entry = self.file(f"apps/foundation/{role}.tsx", b"source")
            manifest = {
                "framework": role, "artifact_id": role + ":release", "build_profile": "release",
                "artifact_format": "source_js", "artifact_digest": desktop.digest_file(source),
                "modules": [{"module_id": p.relative_to(self.root).as_posix(), "digest": desktop.digest_file(p)}
                            for p in (entry, shared)],
            }
            self.file(f"dist/{role}.js.manifest.json", json.dumps(manifest).encode())
        return shared

    def desktop_inputs(self):
        with patch.object(desktop, "ROOT", self.root), patch.object(desktop, "ROLES", ("shell", "images")):
            return desktop.verify_inputs(verified_bundle)

    def test_desktop_rechecks_source_even_when_the_compiled_bundle_is_unchanged(self):
        shared = self.release_files()
        assets = self.desktop_inputs()
        self.assertEqual(len(assets), 6)
        han = desktop.build_han
        self.assertEqual(assets[han.asset(han.FONT)], han.OTF)
        shared.write_bytes(b"export default 2")
        with self.assertRaisesRegex(ValueError, "Stale release module in shell"):
            self.desktop_inputs()
        shared.unlink()
        with self.assertRaisesRegex(ValueError, "Missing release input"):
            self.desktop_inputs()

    def test_shared_modules_are_rechecked_after_the_last_role(self):
        for change in ("edit", "remove", "link"):
            shared = self.release_files()

            def racing_bundle(source, **options):
                info = verified_bundle(source, **options)
                if source.name == "images.js":
                    if change == "edit":
                        shared.write_bytes(b"export default 2")
                    elif change == "remove":
                        shared.unlink()
                    else:
                        saved = shared.rename(shared.with_name("other.js"))
                        shared.symlink_to(saved)
                return info

            with (self.subTest(change=change), patch.object(desktop, "ROOT", self.root),
                  patch.object(desktop, "ROLES", ("shell", "images")), self.assertRaises(ValueError)):
                desktop.verify_inputs(racing_bundle)
            shared.unlink(missing_ok=True)

    def test_linux_binds_the_original_release_to_verification_and_staging(self):
        self.release_files()
        assets = self.desktop_inputs()
        manifest = self.root / "dist/shell.js.manifest.json"
        original = manifest.read_bytes()
        stale = json.loads(original)
        stale["modules"][0]["digest"] = "0" * 64
        manifest.write_text(json.dumps(stale))

        def transient(path, **checks):
            before = manifest.read_bytes()
            try:
                manifest.write_bytes(original)
                return verified_bundle(path, **checks)
            finally:
                manifest.write_bytes(before)

        with (patch.object(desktop, "ROOT", self.root), patch.object(desktop, "ROLES", ("shell",)),
              self.assertRaisesRegex(ValueError, "Changed .*manifest")):
            desktop.verify_inputs(transient)
        manifest.write_bytes(original)
        # Even a binary matching a subsequent build must not replace the one verified.
        script = self.root / "dist/shell.js"
        script.write_bytes(b"new bundle")
        image = self.file("cavetto", b"".join(path.read_bytes() for path in assets))
        with self.assertRaisesRegex(ValueError, "stale embedded release asset: shell.js"):
            desktop.verify_embedded(image, assets)

    def test_linux_does_not_build_into_foundation_resources(self):
        with (patch.object(desktop.platform, "machine", return_value="x86_64"),
              patch.object(desktop.platform, "system", return_value="Linux"),
              patch.object(desktop, "ROOT", self.root), patch.object(desktop, "media_sources") as prepare):
            for path in ("dist", "dist/shell.js", "dist/images.js.manifest.json/nested"):
                with self.subTest(path=path), self.assertRaisesRegex(ValueError, "overlaps the Foundation build"):
                    desktop.package(self.root / path, False, verified_bundle)
            prepare.assert_not_called()

    def test_every_role_requires_its_own_entry_and_agrees_on_shared_inputs(self):
        self.release_files()
        path = self.root / "dist/images.js.manifest.json"
        manifest = json.loads(path.read_text())
        entry, shared = manifest["modules"]
        for modules in (None, [], [shared], [entry, entry], [entry, None],
                        [entry, {"module_id": []}], [entry, {**shared, "digest": "0" * 64}]):
            path.write_text(json.dumps({**manifest, "modules": modules}))
            with self.subTest(modules=modules), self.assertRaises(ValueError):
                self.desktop_inputs()

    def test_release_cannot_import_the_test_sdk_even_with_a_matching_digest(self):
        self.release_files()
        path = self.root / "dist/images.js.manifest.json"
        info = json.loads(path.read_text())
        for package in ("packages/cavetto-test-sdk", "node_modules/@cavetto/test-sdk",
                        "node_modules/reader/node_modules/@cavetto/test-sdk"):
            name = f"{package}/index.mjs"
            source = self.root / name
            source.parent.mkdir(parents=True, exist_ok=True)
            source.write_bytes(b"export const test = true;")
            module = {"module_id": name, "digest": desktop.digest_file(source)}
            path.write_text(json.dumps({**info, "modules": [*info["modules"], module]}))
            with self.subTest(module=name), self.assertRaisesRegex(ValueError, "test SDK"):
                self.desktop_inputs()

            # A case-insensitive checkout can expose the same module through
            # a different spelling. The manifest still has the correct digest.
            alias = name.upper()
            variant = self.root / alias
            if not variant.exists():
                variant.parent.mkdir(parents=True, exist_ok=True)
                os.link(source, variant)
            row = dict(module, module_id=alias)
            path.write_text(json.dumps({**info, "modules": [*info["modules"], row]}))
            with (self.subTest(module=alias), patch.object(sys, "platform", "darwin"),
                  self.assertRaisesRegex(ValueError, "test SDK")):
                self.desktop_inputs()

    def test_desktop_rejects_path_aliases_and_linked_directories(self):
        shared = self.release_files()
        with patch.object(desktop, "ROOT", self.root):
            for name in (str(shared), "C:/dist/shell.js", "./dist/shell.js", "dist//shell.js",
                         "dist/../dist/shell.js", "dist\\shell.js", "dist", "dist/shell.js\0"):
                with self.subTest(name=name), self.assertRaises(ValueError):
                    desktop.release_input(name)
        for name in ("dist", "apps/foundation/welcome.xml", "node_modules/ui", "dist/shell.js.manifest.json"):
            path = self.root / name
            target = path.rename(path.with_name("original"))
            path.symlink_to(target)
            with self.subTest(link=name), self.assertRaisesRegex(ValueError, "Redirected release input"):
                self.desktop_inputs()
            path.unlink()
            target.rename(path)

    def cargo_artifact(self, project, target):
        host = project / "crates/cavetto-dev-host"
        source = host / "src/bin/cavetto.rs"
        manifest = host / "Cargo.toml"
        binary = target / "release/cavetto"
        self.file(source, b"fn main() {}")
        self.file(manifest, b'[package]\nname = "cavetto-dev-host"\nversion = "0.1.0"')
        self.file(binary, b"test binary").chmod(0o755)
        return {
            "reason": "compiler-artifact", "package_id": "path+" + host.as_uri() + "#0.1.0",
            "manifest_path": str(manifest), "features": ["bundled-desktop", "spidermonkey"],
            "target": {"name": "cavetto", "kind": ["bin"], "crate_types": ["bin"], "test": True,
                       "src_path": str(source), "required-features": ["bundled-desktop"]},
            "profile": {"test": False, "debug_assertions": False, "opt_level": "3", "debuginfo": 0},
            "filenames": [str(binary)], "executable": str(binary), "fresh": False,
        }

    def adapter_artifact(self, project, crate):
        engine = project / "crates" / crate
        manifest = self.file(engine / "Cargo.toml", f'[package]\nname = "{crate}"\nversion = "0.1.0"'.encode())
        source = self.file(engine / "src/lib.rs", b"pub struct Runtime;")
        return {
            "reason": "compiler-artifact", "package_id": "path+" + engine.as_uri() + "#0.1.0",
            "manifest_path": str(manifest), "fresh": True,
            "features": ["spidermonkey", "bundled-desktop"] if crate == "cavetto-dev-host" else [],
            "target": {"name": crate.replace("-", "_"), "kind": ["lib"], "crate_types": ["lib"],
                       "src_path": str(source)},
        }

    def video_artifacts(self, project, target):
        crate = project / "crates/cavetto-host-video"
        manifest = self.file(crate / "Cargo.toml", b'[package]\nname = "cavetto-host-video"\nversion = "0.1.0"')
        source = self.file(crate / "src/lib.rs", b"mod player;")
        out = target / "release/build/cavetto-host-video/abc/out"
        self.file(out / "libcavetto_media.a", b"!<arch>\nmember")
        package = "path+" + crate.as_uri() + "#0.1.0"
        video = {"reason": "compiler-artifact", "package_id": package, "manifest_path": str(manifest),
                 "target": {"name": "cavetto_host_video", "kind": ["lib"], "crate_types": ["lib"],
                            "src_path": str(source)}}
        links = {"reason": "build-script-executed", "package_id": package, "out_dir": str(out),
                 "linked_libs": ["static=cavetto_media", "static=avformat", "static=avcodec",
                                 "static=swresample", "static=swscale", "static=avutil", "dl", "m"]}
        return video, links

    def test_cargo_media_link_requires_local_crate_and_static_artifacts(self):
        target = self.root / "target"
        artifact = self.cargo_artifact(self.root, target)
        engine = self.adapter_artifact(self.root, "cavetto-spidermonkey")
        foundation = self.adapter_artifact(self.root, "cavetto-foundation-host")
        host = self.adapter_artifact(self.root, "cavetto-dev-host")
        video, links = self.video_artifacts(self.root, target)
        done = {"reason": "build-finished", "success": True}

        def check(*components):
            rows = (engine, foundation, host, *components, artifact, done)
            return desktop.cargo_release("\n".join(map(json.dumps, rows)), target)

        with patch.object(desktop, "ROOT", self.root):
            self.assertEqual(check(links, video), target / "release/cavetto")
            output = target / "private"
            private = self.cargo_artifact(self.root, output)
            _, private_links = self.video_artifacts(self.root, output)

            def split(binary, script):
                rows = (engine, foundation, host, video, script, binary, done)
                return desktop.cargo_release("\n".join(map(json.dumps, rows)), output, build_dir=target)

            self.assertEqual(split(private, links), output / "release/cavetto")
            with self.assertRaisesRegex(ValueError, "executable"):
                split(artifact, links)
            with self.assertRaisesRegex(ValueError, "native media archive"):
                split(private, private_links)
            for pair in ((links,), (video,), (video, video, links), (video, links, links),
                         ({**video, "manifest_path": engine["manifest_path"]}, links),
                         (video, {**links, "package_id": "other#0.1.0"}),
                         (video, {**links, "out_dir": str(target / "debug/build/out")}),
                         (video, {**links, "linked_libs": [*links["linked_libs"], "dylib=avutil"]}),
                         (video, {**links, "linked_libs": None})):
                with self.subTest(unexpected=pair), self.assertRaises(ValueError):
                    check(*pair)
            for extra in ("static=avcodec", "dylib=avcodec:renamed", "dylib=other:avcodec"):
                with self.subTest(extra=extra), self.assertRaisesRegex(ValueError, "static media"):
                    check(video, {**links, "linked_libs": [*links["linked_libs"], extra]})
            for index in range(6):
                altered = links["linked_libs"].copy()
                altered[index] = altered[index].replace("static=", "dylib=")
                with self.assertRaisesRegex(ValueError, "static media"):
                    check(video, {**links, "linked_libs": altered})
            path = Path(links["out_dir"]) / "libcavetto_media.a"
            for data in (b"", b"wrong archive", b"!<arch>\n"):
                path.write_bytes(data)
                with self.assertRaisesRegex(ValueError, "static media"):
                    check(video, links)
            path.unlink()
            path.symlink_to(self.file("other.a", b"!<arch>\nmember"))
            with self.assertRaisesRegex(ValueError, "redirected"):
                check(video, links)

    def test_media_freshness_includes_external_script_headers_and_sources(self):
        native = "crates/cavetto-host-video/"
        names = ["tools/build_media.py", native + "Cargo.toml", native + "build.rs"]
        names.extend(native + "native/" + name for name in
                     ("audio.c", "audio.h", "convert.c", "decoder.c", "decoder.h", "internal.h", "future.h"))
        sources = [self.file(name, b"source") for name in names]
        with patch.object(desktop, "ROOT", self.root):
            expected = desktop.media_sources()
            self.assertEqual(set(expected), set(names))
            for path in sources:
                path.write_bytes(b"modified")
                with self.subTest(name=path.name), self.assertRaisesRegex(ValueError, "Media sources changed"):
                    desktop._assemble(self.root, False, None, "x86_64", self.root / "release/cavetto",
                                      media=expected, assets={})
                path.write_bytes(b"source")
            sources[-1].unlink()
            sources[-1].symlink_to(sources[0])
            with self.assertRaisesRegex(ValueError, "Redirected"):
                desktop.media_sources()

    def test_dynamic_media_and_malformed_needed_are_rejected(self):
        def entry(soname):
            return f" 0x0000000000000001 (NEEDED)    Shared library: [{soname}]\n"

        valid = entry("libc.so.6") + entry("libavif.so.16") + entry("libstdc++.so.6")
        desktop.verify_dynamic(valid)
        for tag in ("FILTER", "AUXILIARY", "AUDIT", "DEPAUDIT"):
            with self.subTest(tag=tag), self.assertRaisesRegex(ValueError, "filter or audit"):
                desktop.verify_dynamic(valid + f"({tag}) Library: [other.so]\n")
        for soname in ("libavcodec.so.62", "libavutil.so", "libswscale.so.8.1.100", "libswresample.so",
                       "libavformat.so.62", "libavfilter.so", "libmpv.so.2", "libminiaudio.so",
                       "libAVDevice.so.1", "libpostproc-custom.so", "libcavetto_media.so",
                       "libasound.so.2", "libpulse.so.0", "libpulse-simple.so.0"):
            with self.subTest(soname=soname), self.assertRaisesRegex(ValueError, "shared media"):
                desktop.verify_dynamic(valid + entry(soname))
        for text in ("", "No dynamic section", valid + "(NEEDED) Shared library: [broken",
                     valid + entry(""), valid + entry("lib codec.so"), valid + "( needed ) malformed"):
            with self.assertRaises(ValueError):
                desktop.verify_dynamic(text)

    @staticmethod
    def fixture_notices():
        values = dict(desktop.NOTICES)
        values[desktop.FONT_NOTICE] = desktop.build_han.asset("OFL.txt").read_bytes()
        return values

    def test_portable_guide_preserves_notices_and_rejects_changed_sections(self):
        guide = self.file("archive/README.txt", b"Cavetto\n")
        originals = {name: b"\n" + token + b"\r\nraw" for name, token in desktop.NOTICES.items()
                     if name != desktop.FONT_NOTICE}

        def emit(*args):
            self.assertIn("--offline", args)
            self.assertEqual(args[1], desktop.ROOT / "tools/build_media.py")
            for name, data in originals.items():
                (Path(args[-1]) / name).write_bytes(data)

        with patch.object(desktop, "run", side_effect=emit):
            desktop.append_notices(guide)
        originals[desktop.FONT_NOTICE] = self.fixture_notices()[desktop.FONT_NOTICE]
        self.assertEqual(desktop.read_notices(guide), originals)
        data = guide.read_bytes()
        read = Path.read_bytes

        def replaced(path):
            content = read(path)
            if path == guide:
                guide.write_bytes(b"replacement")
            return content

        with patch.object(Path, "read_bytes", replaced):
            self.assertEqual(desktop.deb_documents(guide)["README"], data)
        for altered in (data[:-8], data + data, data.replace(b"MIT No Attribution", b""),
                        data.replace(b"Cavetto Han Regular", b"Modified Han Regular"),
                        data.replace(b"tools/build_media.py", b""), data.replace(b"FFmpeg.LICENSE", b"else")):
            guide.write_bytes(altered)
            with self.assertRaises(ValueError):
                desktop.read_notices(guide)

    def debian_fixture(self, arch, after_extract=None):
        root = self.root / "portable"
        archive = self.root / "fixture.deb"
        for name, data in (("cavetto", b"fixture"), ("cavetto.svg", b"<svg/>"),
                           ("cavetto.desktop.in", b"[Desktop Entry]\nType=Application\nName=Test\nExec=@EXEC@\n")):
            self.file(root / name, data)
        guide = self.file(root / "README.txt", b"Cavetto\n")
        for name, token in self.fixture_notices().items():
            with guide.open("ab") as stream:
                stream.write(f"\n===== BEGIN {name} =====\n".encode() + token + f"\n===== END {name} =====\n".encode())

        def run(*args, **kwargs):
            if args[0] == "desktop-file-validate":
                return ""
            result = subprocess.check_output(args, text=True, cwd=kwargs.get("cwd"), env=kwargs.get("env")).strip()
            if after_extract and args[:2] == ("dpkg-deb", "-x"):
                after_extract(args[-1])
            return result

        with (patch.object(desktop, "deb_dependencies", return_value="libc6"),
              patch.object(desktop, "verify_binary"), patch.object(desktop, "run", side_effect=run)):
            desktop.write_deb(root, archive, arch, "1.0.0", "local1", 1700000000,
                              desktop.desktop_assets.package_files(root))
        return root, archive

    @unittest.skipUnless(shutil.which("dpkg-deb"), "Debian package parser required")
    def test_debian_round_trip_requires_only_the_original_files(self):
        for change in ("extra", "directory", "entry", "icon", "link", "fifo"):
            def mutate(root):
                icon = root / "usr" / packages.ICON
                if change == "extra":
                    (root / "usr/bin/cavetto-dev").write_bytes(b"tool")
                elif change == "directory":
                    (root / "usr/lib").mkdir()
                elif change == "entry":
                    entry = root / "usr" / packages.ENTRY
                    entry.write_bytes(entry.read_bytes().replace(b"Name=Test", b"Name=Other"))
                elif change == "icon":
                    icon.unlink()
                elif change == "link":
                    icon.unlink()
                    icon.symlink_to(self.root / "portable/cavetto.svg")
                else:
                    os.mkfifo(root / "usr/bin/pipe")

            with self.subTest(change=change), self.assertRaises(ValueError):
                self.debian_fixture("x86_64", mutate)

    @unittest.skipUnless(shutil.which("dpkg-deb"), "Debian package parser required")
    def test_real_debian_archive_recommends_alsa_and_matches_portable_licenses(self):
        root, archive = self.debian_fixture("x86_64")
        guide = root / "README.txt"
        packages.check_deb(archive, os.environ)
        recommends = desktop.run("dpkg-deb", "-f", archive, "Recommends").split(", ")
        self.assertIn("libasound2t64 | libasound2", recommends)
        self.assertNotIn("mpv", recommends)
        extracted = self.root / "unpacked"
        desktop.run("dpkg-deb", "-x", archive, extracted)
        docs = extracted / "usr/share/doc/cavetto"
        self.assertEqual((docs / "README").read_bytes(), guide.read_bytes())
        for name, text in desktop.read_notices(guide).items():
            self.assertEqual((docs / name).read_bytes(), text)
            self.assertIn(text, (docs / "copyright").read_bytes())

    @unittest.skipUnless(all(shutil.which(tool) for tool in ("dpkg", "dpkg-deb", "desktop-file-validate")),
                         "Debian installation tools required")
    def test_private_dpkg_keeps_relinking_terms_when_generic_docs_are_excluded(self):
        arch = platform.machine()
        system = Path("/var/lib/dpkg/status")
        if os.geteuid() == 0 or arch not in desktop.ARCHITECTURES or not system.is_file():
            self.skipTest("Use an unprivileged user on a supported Debian host")
        if b"\nPackage: cavetto\n" in b"\n" + system.read_bytes():
            self.skipTest("The private inventory requires a host without a Cavetto installation")
        root, archive = self.debian_fixture(arch)
        env = {"HOME": str(self.root), "PATH": "/usr/sbin:/usr/bin:/sbin:/bin", "LC_ALL": "C"}
        _, arguments = packages.dpkg(archive, root, self.root, env)
        packages.remove_deb(arguments, self.root, env)
        packages.command([*arguments, "--path-exclude=/usr/share/doc/*", "--path-include=/usr/share/doc/*/copyright",
                          "--install", archive], self.root, env)
        docs = self.root / "dpkg-root/usr/share/doc/cavetto"
        self.assertEqual({p.name for p in docs.iterdir()}, {"copyright"})
        combined = (docs / "copyright").read_bytes()
        for content in desktop.read_notices(root / "README.txt").values():
            self.assertIn(content, combined)
        packages.remove_deb(arguments, self.root, env)

    def test_offline_build_requires_cached_spidermonkey_before_building(self):
        env = {"CARGO_NET_OFFLINE": "true", "CARGO_TARGET_DIR": str(self.root)}
        with (patch.dict(os.environ, env, clear=True),
              patch.object(desktop.desktop_assets.mozjs, "_download_to", side_effect=AssertionError("offline fetch")),
              patch.object(subprocess, "run") as run):
            with self.assertRaisesRegex(ValueError, "missing artifact for linux-x86_64"):
                desktop.build("x86_64", verified_bundle)
            run.assert_not_called()

    def test_target_directory_uses_cargo_working_directory(self):
        project = self.root / "nested" / "源码 100%\u2028测试"
        library = {"reason": "compiler-artifact", "target": {"name": "cavetto", "kind": ["lib"]}}
        other = {"reason": "compiler-artifact", "target": {"name": "other", "kind": ["bin"]}}
        done = {"reason": "build-finished", "success": True}
        for configured in (None, "cache/build", str(self.root / "outside")):
            env = {"CARGO_TARGET_DIR": configured} if configured else {}
            target = project / (configured or "target") / "desktop-v1"
            artifact = self.cargo_artifact(project, target)
            artifact["fresh"] = configured is None
            events = "\n".join(json.dumps(e, ensure_ascii=False)
                               for e in (library, self.adapter_artifact(project, "cavetto-spidermonkey"),
                                         self.adapter_artifact(project, "cavetto-foundation-host"),
                                         self.adapter_artifact(project, "cavetto-dev-host"), artifact, other,
                                         *self.video_artifacts(project, target), done))
            with (self.subTest(target=configured), patch.dict(os.environ, env, clear=True),
                  patch.object(desktop, "ROOT", project), patch.object(desktop, "verify_inputs"),
                  patch.object(desktop.desktop_assets.mozjs, "load_manifest", return_value={"targets": {}}),
                  patch.object(subprocess, "run") as run):
                run.return_value.stdout = events
                binary, _ = desktop.build("x86_64", verified_bundle)
                assets = run.call_args_list[0]
                self.assertEqual(assets.args[0], ["node", "tools/build.mjs", "--foundation"])
                self.assertEqual(assets.kwargs["cwd"], project)
                self.assertEqual(run.call_args.kwargs["cwd"], project)
                self.assertEqual(run.call_args.kwargs["env"]["CARGO_TARGET_DIR"], str(target))
                self.assertIn("--message-format=json-render-diagnostics", run.call_args.args[0])
                self.assertEqual(binary, target / "release/cavetto")

    def test_success_exit_does_not_substitute_for_complete_cargo_metadata(self):
        target = self.root / "target"
        artifact = self.cargo_artifact(self.root, target)
        engine = self.adapter_artifact(self.root, "cavetto-spidermonkey")
        foundation = self.adapter_artifact(self.root, "cavetto-foundation-host")
        host = self.adapter_artifact(self.root, "cavetto-dev-host")
        done = {"reason": "build-finished", "success": True}
        with patch.object(desktop, "ROOT", self.root):
            for messages in ([], [done], [artifact], [artifact, {"reason": "build-finished"}],
                             [artifact, {**done, "success": False}], [artifact, artifact, done],
                             [done, artifact], [artifact, done, done], [None, done]):
                with self.subTest(events=messages), self.assertRaises(ValueError):
                    desktop.cargo_release("\n".join(map(json.dumps, [engine, foundation, host, *messages])), target)
            with self.assertRaises(ValueError):
                desktop.cargo_release("not-json\n" + json.dumps(done), target)

    def test_dependency_features_are_checked_even_when_the_desktop_flags_are_correct(self):
        target = self.root / "target"
        artifact = self.cargo_artifact(self.root, target)
        engine = self.adapter_artifact(self.root, "cavetto-spidermonkey")
        foundation = self.adapter_artifact(self.root, "cavetto-foundation-host")
        host = self.adapter_artifact(self.root, "cavetto-dev-host")
        done = {"reason": "build-finished", "success": True}
        with patch.object(desktop, "ROOT", self.root):
            def check(*dependencies):
                rows = (*dependencies, *self.video_artifacts(self.root, target), artifact, done)
                return desktop.cargo_release("\n".join(map(json.dumps, rows)), target)

            for adapter in (engine, foundation, host):
                peers = [row for row in (engine, foundation, host) if row is not adapter]
                for fresh in (True, False):
                    current = {**adapter, "fresh": fresh}
                    self.assertEqual(check(current, *peers), target / "release/cavetto")
                    for features in (["devtools"], ["node-compat"], [*adapter["features"], "control-server"], None, ""):
                        with (self.subTest(crate=adapter["package_id"], features=features, fresh=fresh),
                              self.assertRaisesRegex(ValueError, "features")):
                            check({**current, "features": features}, *peers)
                with self.assertRaisesRegex(ValueError, "Incomplete"):
                    check(*peers)
                with self.assertRaisesRegex(ValueError, "Ambiguous"):
                    check(adapter, *peers, adapter)
                with self.assertRaisesRegex(ValueError, "source"):
                    check({**adapter, "manifest_path": peers[0]["manifest_path"]}, *peers)
                with self.assertRaisesRegex(ValueError, "source"):
                    check({**adapter, "target": {**adapter["target"], "src_path": peers[0]["target"]["src_path"]}}, *peers)
            with self.assertRaisesRegex(ValueError, "Unexpected Cargo desktop executable"):
                check(engine, foundation, host, {"reason": "compiler-artifact",
                      "target": {"name": "extra", "kind": ["bin"]}, "executable": "release/extra"})
            with self.assertRaisesRegex(ValueError, "control server"):
                check(engine, foundation, host, {"reason": "compiler-artifact", "target": {"name": "cavetto_dev_mcp"}})
            for tool in ("cavetto-dev", "cavetto-dev-host", "cavetto-web-bridge"):
                with self.subTest(tool=tool), self.assertRaisesRegex(ValueError, "development"):
                    check(engine, foundation, host, {"reason": "compiler-artifact", "target": {"name": tool}})

    def test_release_metadata_binds_executable_to_profile_features_and_entry(self):
        target = self.root / "target"
        artifact = self.cargo_artifact(self.root, target)
        engine = self.adapter_artifact(self.root, "cavetto-spidermonkey")
        foundation = self.adapter_artifact(self.root, "cavetto-foundation-host")
        host = self.adapter_artifact(self.root, "cavetto-dev-host")
        done = {"reason": "build-finished", "success": True}

        def check(**overrides):
            rows = (engine, foundation, host, {**artifact, **overrides}, done)
            return desktop.cargo_release("\n".join(map(json.dumps, rows)), target)

        with patch.object(desktop, "ROOT", self.root):
            for key in ("package_id", "manifest_path", "target", "features", "profile", "executable", "filenames"):
                with self.subTest(missing=key), self.assertRaises(ValueError):
                    check(**{key: None})
            for key, bad in (("src_path", str(self.root / "other.rs")), ("required-features", []),
                             ("name", "cavetto-dev-host"), ("kind", ["lib"]), ("crate_types", ["rlib"])):
                with self.subTest(target_field=key), self.assertRaises(ValueError):
                    check(target={**artifact["target"], key: bad})
            for key, bad in (("test", True), ("debug_assertions", True), ("test", 0),
                             ("opt_level", "0"), ("opt_level", 3), ("opt_level", None)):
                with self.subTest(profile_field=key, value=bad), self.assertRaisesRegex(ValueError, "optimized"):
                    check(profile={**artifact["profile"], key: bad})
            for features in (["bundled-desktop"], ["bundled-desktop", "control-server"],
                             [*artifact["features"], "default"], [*artifact["features"], "spidermonkey"]):
                with self.subTest(features=features), self.assertRaisesRegex(ValueError, "features"):
                    check(features=features)
            with self.assertRaisesRegex(ValueError, "source"):
                check(package_id=artifact["package_id"].replace("#0.1.0", "#0.2.0"))
            with self.assertRaisesRegex(ValueError, "executable"):
                check(executable=str(target / "debug/cavetto"))
            binary = Path(artifact["executable"])
            binary.chmod(0o644)
            with self.assertRaisesRegex(ValueError, "executable"):
                check()
            binary.unlink()
            with self.assertRaisesRegex(ValueError, "executable"):
                check()
            stub = self.file("target/debug/cavetto", b"debug")
            stub.chmod(0o755)
            binary.symlink_to(stub)
            with self.assertRaisesRegex(ValueError, "executable"):
                check()

    def test_package_isolates_cargo_output_from_reusable_build_directory(self):
        cache = self.root / "cache/desktop-v1"
        shared = self.file(cache / "release/cavetto", b"first build")
        outputs = []

        def command(args, **kwargs):
            if args[0] != "cargo":
                return None
            env = kwargs["env"]
            output = Path(env["CARGO_TARGET_DIR"])
            self.assertEqual(output.parent, cache)
            self.assertTrue(output.is_dir())
            self.assertNotIn(output, outputs)
            outputs.append(output)
            self.assertEqual(env["CARGO_BUILD_BUILD_DIR"], str(cache))
            artifact = self.cargo_artifact(self.root, output)
            rows = (self.adapter_artifact(self.root, "cavetto-spidermonkey"),
                    self.adapter_artifact(self.root, "cavetto-foundation-host"),
                    self.adapter_artifact(self.root, "cavetto-dev-host"), artifact,
                    *self.video_artifacts(self.root, cache),
                    {"reason": "build-finished", "success": True})
            self.file(cache / "release/next", b"second build").replace(shared)
            return subprocess.CompletedProcess(args, 0, stdout="\n".join(map(json.dumps, rows)))

        def assemble(out, deb, bundle, arch, binary, **kwargs):
            self.assertEqual(binary, outputs[-1] / "release/cavetto")
            self.assertEqual(binary.read_bytes(), b"test binary")
            self.assertEqual(kwargs["cargo_digest"], desktop.digest_file(binary))

        with (patch.object(desktop, "ROOT", self.root),
              patch.dict(os.environ, {"CARGO_TARGET_DIR": "cache"}, clear=True),
              patch.object(desktop.platform, "machine", return_value="x86_64"),
              patch.object(desktop, "media_sources", return_value={}),
              patch.object(desktop, "verify_inputs", return_value={}),
              patch.object(desktop.desktop_assets.mozjs, "load_manifest", return_value={"targets": {}}),
              patch.object(subprocess, "run", side_effect=command),
              patch.object(desktop, "_assemble", side_effect=assemble) as staged):
            for _ in range(2):
                desktop.package(self.root / "target/linux-desktop", False, verified_bundle)
                self.assertFalse(outputs[-1].exists())
                self.assertTrue(cache.is_dir())
            self.assertEqual(staged.call_count, 2)

    def test_a_second_build_cannot_replace_the_executable_before_staging(self):
        binary = self.file("target/desktop-v1/release/cavetto", b"first build")
        self.file("crates/cavetto-dev-host/Cargo.toml", b'[package]\nversion = "1.0.0"\n')
        previous = self.file("target/linux-desktop/previous.deb", b"previous")

        def sources():
            if build.called:
                self.file("target/desktop-v1/release/next", b"second build").replace(binary)
            return {}

        with (patch.object(desktop, "ROOT", self.root), patch.dict(os.environ, SOURCE_DATE_EPOCH="10"),
              patch.object(desktop.platform, "machine", return_value="x86_64"),
              patch.object(desktop, "build", return_value=(binary, {})) as build,
              patch.object(desktop, "media_sources", side_effect=sources),
              patch.object(desktop, "run", side_effect=AssertionError("unexpected strip")) as run):
            with self.assertRaisesRegex(ValueError, "Cargo executable changed before staging"):
                desktop.package(previous.parent, True, verified_bundle)
            run.assert_not_called()
        self.assertEqual(list(previous.parent.iterdir()), [previous])
        self.assertEqual(previous.read_bytes(), b"previous")

    def test_a_changed_staging_copy_is_rejected_before_stripping(self):
        binary = self.file("release/cavetto", b"release")

        def changed(source, target, mode):
            target.write_bytes(b"unrelated")

        with patch.object(desktop, "copy", side_effect=changed), patch.object(desktop, "run") as run:
            with self.assertRaisesRegex(ValueError, "changed while staging"):
                desktop.stage(self.root / "output", binary, strip=True)
            run.assert_not_called()

    def test_release_rejects_build_paths_even_in_stripped_payloads(self):
        home = self.root / "build user"
        project = home / "代码"
        cache = self.root / "media"
        cargo = self.root / "cargo"
        target = self.root / "target"
        env = dict(HOME=str(home), RUSTUP_HOME=str(home / ".rustup"),
                   CARGO_HOME=str(cargo), CAVETTO_MEDIA_CACHE=str(cache),
                   CARGO_TARGET_DIR=str(target))
        binary = self.file("release/cavetto", b"cavetto/cargo/git/lib.rs\0/usr/share/fonts/")
        with patch.dict(os.environ, env), patch.object(desktop, "ROOT", project):
            desktop.verify_embedded(binary, {})
            for path in (home / ".rustup", project, cargo, cache, target):
                with self.subTest(path=path):
                    binary.write_bytes(b"\x7fELF\0" + os.fsencode(path / "file") + b"\0")
                    with self.assertRaisesRegex(ValueError, "build path") as error:
                        desktop.verify_embedded(binary, {})
                    self.assertNotIn(str(home), str(error.exception))

    def test_prebuilt_dependency_can_share_ci_home_but_not_current_build_roots(self):
        home = Path("/home/runner")
        project = home / "work/Cavetto/Cavetto"
        external = b"/home/runner/work/mozjs/mozjs/target/debug/build/include/fmt/format.h\0"
        binary = self.file("release/cavetto", external)
        with patch.dict(os.environ, HOME=str(home), clear=True), patch.object(desktop, "ROOT", project):
            desktop.verify_embedded(binary, {})
            for local in (project / "lib.rs", home / ".cargo/registry/source.rs"):
                binary.write_bytes(external + os.fsencode(local))
                with self.assertRaisesRegex(ValueError, "build path"):
                    desktop.verify_embedded(binary, {})

    def test_release_preserves_compiler_flags_and_maps_specific_roots_last(self):
        project = self.root / "代码 and 'quotes' $HOME"
        prior = self.file("existing wrapper", b'#!/bin/sh\nprintf "%s\\0" "$@"\n')
        prior.chmod(0o700)
        with patch.object(desktop, "ROOT", project), patch.dict(
                os.environ, HOME=str(self.root), CARGO_HOME="local cache", RUSTC_WRAPPER=str(prior)):
            env = os.environ.copy()
            desktop.remap_build_paths(env, self.root)
            args = ["rustc", "-C", "link-arg=a b", "--cfg", "from_target"]
            raw = subprocess.check_output([env["RUSTC_WRAPPER"], *args])
            actual = os.fsdecode(raw).rstrip("\0").split("\0")
            self.assertEqual(actual[:len(args)], args)
            prefixes = [s.split("=", 1)[1].rsplit("=", 1)[0] for s in actual[len(args):]]
            self.assertLess(prefixes.index(str(self.root)), prefixes.index(str(project)))
            self.assertLess(prefixes.index(str(project)), prefixes.index(str(project / "local cache")))

    @unittest.skipUnless(shutil.which("cargo"), "Cargo path mapping probe")
    def test_release_remaps_absolute_source_after_cargo_resolves_flags(self):
        array = 'rustflags=["--cfg", "chosen", "--check-cfg=cfg(chosen)"]'
        settings = ['[build]\nrustflags="--cfg chosen --check-cfg=cfg(chosen)"',
                    '[build]\n' + array, """[target.'cfg(target_os = "linux")']\n""" + array]
        for i, config in enumerate(settings):
            project = self.root / f"项目 {i}"
            self.file(project / ".cargo/config.toml", config.encode())
            self.file(project / "Cargo.toml", b'[package]\nname="probe"\nversion="0.1.0"\nedition="2021"\n')
            self.file(project / "src/main.rs", b'include!(concat!(env!("CARGO_MANIFEST_DIR"), "/payload.rs"));')
            self.file(project / "payload.rs", b'fn main(){println!("{} {}", file!(), cfg!(chosen));}')
            with self.subTest(config=config), patch.object(desktop, "ROOT", project):
                env = {k: v for k, v in os.environ.items() if k in ("PATH", "HOME", "CARGO_HOME", "RUSTUP_HOME",
                                                                   "RUSTUP_TOOLCHAIN", "LD_LIBRARY_PATH")}
                desktop.remap_build_paths(env, project)
                output = desktop.run("cargo", "run", "--quiet", "--offline", cwd=project, env=env)
                self.assertEqual(output, "cavetto/source/payload.rs true")

    def test_packaged_binary_matches_both_script_and_manifest(self):
        script = self.file("shell.js", b"export default 1")
        manifest = self.file("shell.js.manifest.json", b'{"build_profile":"release"}')
        assets = {p: desktop.digest_file(p) for p in (script, manifest)}
        binary = self.file("cavetto", b"ELF\0" + script.read_bytes() + b"\0" + manifest.read_bytes())
        desktop.verify_embedded(binary, assets)
        original = binary.read_bytes()
        for marker in (b"cavetto-debugger-inspector.js", b"__cavettoDebugEvalWithPermit"):
            binary.write_bytes(original + b"\x00" + marker)
            with self.subTest(marker=marker), self.assertRaisesRegex(ValueError, "debugger"):
                desktop.verify_embedded(binary, assets)
        binary.write_bytes(original)
        manifest.write_bytes(b'{"build_profile":"debug"}')
        with self.assertRaisesRegex(ValueError, "shell.js.manifest.json"):
            desktop.verify_embedded(binary, assets)
        script.write_bytes(b"")
        with self.assertRaisesRegex(ValueError, "shell.js"):
            desktop.verify_embedded(binary, assets)

    def test_rejects_non_release_input_to_packaging(self):
        for name in ("debug/cavetto", "release/cavetto-dev-host"):
            with self.assertRaisesRegex(ValueError, "Cargo release"):
                desktop._assemble(self.root, True, None, "x86_64", self.root / name, media={}, assets={})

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
            for options in (flags.replace("--app ", ""), flags + " --framework", flags + " --token",
                            flags.replace("--feed", "--feed2")):
                outputs = ["(NEEDED) Shared library: [libc.so.6]", "cavetto 1", options, "verified"]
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

    def test_package_inspection_uses_one_copy_matching_the_build_receipt(self):
        for name in ("Cavetto-1.0.0-linux-x86_64.tar.gz", "cavetto_1.0.0_amd64.deb"):
            with self.subTest(name=name), tempfile.TemporaryDirectory() as temp:
                archive = self.file(name, b"built")
                checksum = desktop.digest_file(archive)
                snapshot = desktop._inspection_copy(archive, Path(temp), checksum)
                archive.write_bytes(b"replaced")
                self.assertEqual(snapshot.read_bytes(), b"built")
                with tempfile.TemporaryDirectory() as another:
                    with self.assertRaisesRegex(ValueError, "changed before inspection"):
                        desktop._inspection_copy(archive, Path(another), checksum)

    @unittest.skipUnless(shutil.which("dpkg-deb"), "Debian package parser required")
    def test_both_packages_remain_bound_to_the_initial_payload_until_publication(self):
        from contextlib import contextmanager

        binary = self.file("release/cavetto", b"desktop")
        self.file("crates/cavetto-dev-host/Cargo.toml", b'[package]\nversion = "1.0.0"\n')
        run, copy = desktop.run, desktop.copy
        archive, check = desktop.write_archive, desktop.check_archive
        lock = desktop.desktop_assets.output_lock

        def stage(root, *args, **kwargs):
            root.mkdir()
            for name in desktop.installer.PAYLOAD:
                (root / name).write_bytes(name.encode())
            with (root / "README.txt").open("ab") as output:
                for name, token in self.fixture_notices().items():
                    output.write(f"\n===== BEGIN {name} =====\n".encode() + token + f"\n===== END {name} =====\n".encode())
            (root / desktop.installer.SUMS).write_text(desktop.sums(root, desktop.installer.PAYLOAD))
            stripped = desktop.digest_file(root / "cavetto")
            if fault == "after strip":
                (root / "cavetto").write_bytes(b"replacement")
            return stripped

        def pack(root, destination, epoch):
            if fault == "portable":
                (root / "cavetto").write_bytes(b"replacement")
                (root / desktop.installer.SUMS).write_text(desktop.sums(root, desktop.installer.PAYLOAD))
            archive(root, destination, epoch)
            if fault.startswith("between "):
                path = root / fault.removeprefix("between ")
                path.write_bytes(b"replacement" + path.read_bytes())

        def inspect(path, *args, **kwargs):
            result = check(path, *args, **kwargs)
            if fault == "after check":
                path.write_bytes(b"changed archive")
            return result

        def launch(path, *_):
            kind = "deb" if path.parent.name == "bin" else "portable"
            if fault == "launch " + kind:
                path.write_bytes(b"changed by resource check")

        def copying(source, target, *args, **kwargs):
            copy(source, target, *args, **kwargs)
            if fault == "during copy" and target.name == "cavetto":
                target.write_bytes(b"unverified Debian binary")

        def dependencies(work, executable):
            if fault.startswith("staged "):
                member, = (work / "package").rglob(fault.removeprefix("staged "))
                member.write_bytes(b"changed after validation")
            return "libc6"

        @contextmanager
        def publishing(out):
            with lock(out):
                if fault.startswith("lock "):
                    staged, = (p for p in out.iterdir() if p.is_dir())
                    pending, = staged.glob(fault.removeprefix("lock "))
                    pending.write_bytes(b"changed while waiting")
                yield

        def command(*args, **kwargs):
            if args[0] == "desktop-file-validate":
                return ""
            if args[0] == "dpkg-deb" and "--build" in args:
                metadata = args[-2] / "DEBIAN"
                if fault == "control depends":
                    control = metadata / "control"
                    control.write_bytes(control.read_bytes().replace(b"Depends: libc6", b"Depends: libc6, zlib1g"))
                elif fault == "control script":
                    self.file(metadata / "postinst", b"#!/bin/sh\nexit 0\n").chmod(0o755)
            return run(*args, **kwargs)

        with (patch.object(desktop, "ROOT", self.root), patch.dict(os.environ, SOURCE_DATE_EPOCH="10"),
              patch.object(desktop, "media_sources", return_value={}), patch.object(desktop, "stage", stage),
              patch.object(desktop, "verify_inputs", return_value={}),
              patch.object(desktop, "verify_binary", launch), patch.object(desktop, "deb_dependencies", dependencies),
              patch.object(desktop, "run", command), patch.object(desktop, "copy", copying),
              patch.object(desktop, "write_archive", pack), patch.object(desktop, "check_archive", inspect),
              patch.object(desktop.desktop_assets, "output_lock", publishing)):
            for n, fault in enumerate(("none", "after strip", "portable", "during copy", "after check",
                                       "between cavetto", "between README.txt", "between cavetto.desktop.in",
                                       "staged bin/cavetto", "staged *.svg", "staged *.desktop",
                                       "staged README", "staged copyright", "staged FFmpeg.LICENSE.txt",
                                       "control depends", "control script", "launch portable", "launch deb",
                                       "lock *.deb", "lock *.tar.gz", "lock SHA256SUMS")):
                out = self.root / str(n)
                old = self.file(out / "old.deb", b"previous")
                if fault == "none":
                    desktop._assemble(out, True, None, "x86_64", binary, media={}, assets={})
                    self.assertEqual(len(packages.checksums(out)), 2)
                    continue
                with self.subTest(fault=fault):
                    with self.assertRaises(ValueError) as error:
                        desktop._assemble(out, fault not in ("portable", "after check", "lock *.tar.gz"),
                                          None, "x86_64", binary, media={}, assets={})
                    if fault.startswith("staged "):
                        self.assertIn("Debian package differs", str(error.exception))
                    if fault.startswith("between "):
                        self.assertIn("Changed Debian input", str(error.exception))
                    if fault.startswith("control "):
                        self.assertIn("Debian control", str(error.exception))
                    self.assertEqual(list(out.iterdir()), [old])
                    self.assertEqual(old.read_bytes(), b"previous")

    def test_interrupted_publication_restores_only_unchanged_members(self):
        assets = desktop.desktop_assets
        names = ("Cavetto-1.0.0-linux-x86_64.tar.gz", "cavetto_1.0.0+local1.ab_amd64.deb")
        receipt = desktop.installer.SUMS

        def populate(folder, version):
            for name in names:
                (folder / name).write_bytes(version + name.encode())
            files = {name: desktop.digest_file(folder / name) for name in names}
            (folder / receipt).write_text(assets.checksums(files), encoding="ascii")
            return files

        for update, edited in ((False, False), (True, False), (True, True)):
            for name in (*names, receipt):
                with self.subTest(update=update, interrupted=name, edited=edited):
                    out = self.root / f"out-{update}-{edited}-{name}"
                    out.mkdir()
                    (out / "other.deb").write_bytes(b"other release")
                    if update:
                        populate(out, b"old")
                    expected = {path: path.read_bytes() for path in out.iterdir()}
                    stage = self.root / f"stage-{update}-{edited}-{name}"
                    stage.mkdir()
                    files = populate(stage, b"new")
                    method = "replace" if update else "link"
                    move = getattr(os, method)

                    def interrupted(source, destination, *args, **kwargs):
                        move(source, destination, *args, **kwargs)
                        if source == stage / name and destination == out / name:
                            if edited:
                                # A second writer can change bytes without changing size or mtime.
                                before = destination.stat()
                                expected[destination] = b"!" + destination.read_bytes()[1:]
                                destination.write_bytes(expected[destination])
                                os.utime(destination, ns=(before.st_atime_ns, before.st_mtime_ns))
                            raise KeyboardInterrupt("after publication")

                    with (assets.output_lock(out), patch.object(os, method, interrupted),
                          self.assertRaisesRegex(KeyboardInterrupt, "after publication")):
                        assets.publish_update(out, stage, files, stage / receipt, r"[^/]+")
                    self.assertEqual({p: p.read_bytes() for p in out.iterdir()}, expected)

    def test_desktop_publication_keeps_older_builds_and_refuses_foreign_collisions(self):
        out = self.root / "packages"
        archive = "Cavetto-1.0.0-linux-x86_64.tar.gz"
        sums = out / desktop.installer.SUMS
        binary = self.file("release/cavetto", b"fixture")
        self.file("crates/cavetto-dev-host/Cargo.toml", b'[package]\nversion = "1.0.0"\n')

        def assemble(data, deb=False):
            def stage(root, *args, **kwargs):
                root.mkdir()
                (root / "cavetto").write_bytes(data)
                return desktop.digest_file(root / "cavetto")

            def deb_fixture(_, path, *args):
                path.write_bytes(b"deb")
                return desktop.digest_file(path)

            with (patch.object(desktop, "ROOT", self.root), patch.dict(os.environ, SOURCE_DATE_EPOCH="10"),
                  patch.object(desktop, "media_sources", return_value={}), patch.object(desktop, "stage", stage),
                  patch.object(desktop, "verify_inputs", return_value={}),
                  patch.object(desktop, "check_archive"),
                  patch.object(desktop, "write_deb", deb_fixture)):
                desktop._assemble(out, deb, None, "x86_64", binary, media={}, assets={})

        assemble(b"first", True)
        initial = packages.checksums(out)
        old_deb, = out.glob("*.deb")
        self.assertIn(old_deb.name, initial)
        assemble(b"second")
        self.assertEqual(old_deb.read_bytes(), b"deb")
        self.assertEqual(sums.read_text(), desktop.sums(out, [archive]))
        previous = (out / archive).read_bytes(), sums.read_bytes()
        rename = Path.replace

        def fail_manifest(path, destination):
            if destination == sums:
                raise OSError("manifest publication failed")
            return rename(path, destination)

        with patch.object(Path, "replace", fail_manifest), self.assertRaisesRegex(OSError, "publication failed"):
            assemble(b"third")
        self.assertEqual(((out / archive).read_bytes(), sums.read_bytes()), previous)
        def edit_then_fail(path, destination):
            if destination == sums:
                published = out / archive
                before = published.stat()
                with published.open("r+b") as stream:
                    stream.write(b"edit")
                os.utime(published, ns=(before.st_atime_ns, before.st_mtime_ns))
            return fail_manifest(path, destination)

        with patch.object(Path, "replace", edit_then_fail), self.assertRaisesRegex(OSError, "publication failed"):
            assemble(b"third")
        self.assertEqual((out / archive).read_bytes()[:4], b"edit")
        (out / archive).write_bytes(b"unrelated")
        with self.assertRaises(ValueError):
            assemble(b"fourth")
        self.assertEqual((out / archive).read_bytes(), b"unrelated")
        self.assertEqual(sums.read_bytes(), previous[1])
        sums.unlink()
        with self.assertRaises(ValueError):
            assemble(b"fifth")
        self.assertEqual((out / archive).read_bytes(), b"unrelated")
        self.assertFalse(sums.exists())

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

    @unittest.skipUnless(shutil.which("dpkg-query"), "dpkg metadata client required")
    def test_dpkg_inventory_supports_both_multiarched_and_legacy_lists(self):
        arch = desktop.ARCHITECTURES[packages.platform.machine()]
        status = ("Package: libc6\nStatus: install ok installed\nPriority: required\nSection: libs\n"
                  f"Architecture: {arch}\nVersion: 2.36\nMaintainer: Fixture\nDescription: test\n")
        for label, multi in (("multi", True), ("legacy", False)):
            with self.subTest(mode=label):
                src = self.root / label
                db = self.root / "private" / label
                info = src / "info"
                info.mkdir(parents=True)
                (src / "status").write_text(status + ("Multi-Arch: same\n" if multi else "") + "\n")
                name = f"libc6:{arch}" if multi else "libc6"
                (info / (name + ".list")).write_text("/usr/lib/libc.so.6\n")
                (info / (name + ".postinst")).write_text("not an inventory file")
                (src / "lock").touch()
                if multi:
                    (src / "arch-native").write_text(arch + "\n")
                    (info / "format").write_text("1\n")
                packages.copy_dpkg_inventory(src, db)
                self.assertEqual((db / "info/format").exists(), multi)
                self.assertEqual((db / "arch-native").exists(), multi)
                self.assertFalse((db / "lock").exists())
                self.assertFalse(any(db.rglob("*.postinst")))
                packages.verify_dpkg_inventory(db, {"PATH": "/usr/bin:/bin"})
                (db / "info" / (name + ".list")).unlink()
                with self.assertRaisesRegex(AssertionError, "Incomplete dpkg inventory"):
                    packages.verify_dpkg_inventory(db, {"PATH": "/usr/bin:/bin"})
                self.assertTrue((info / (name + ".list")).is_file())

    def test_inventory_rejects_redirected_metadata_and_partial_dpkg_searches(self):
        src = self.root / "host"
        info = src / "info"
        info.mkdir(parents=True)
        (src / "status").touch()
        (info / "format").symlink_to(src / "status")
        with self.assertRaisesRegex(AssertionError, "Invalid dpkg metadata"):
            packages.copy_dpkg_inventory(src, self.root / "private")
        for owners, warnings in [("libc6: /lib/libc.so.6", "missing list for another package"),
                                 ("other: /lib/libc.so.6", ""), ("libc6: /lib/libc.so.5", "")]:
            response = subprocess.CompletedProcess([], 0, stdout=owners, stderr=warnings)
            with self.subTest(owners=owners), patch.object(subprocess, "run", return_value=response):
                with self.assertRaisesRegex(AssertionError, "Incomplete dpkg inventory"):
                    packages.verify_dpkg_inventory(src, {})

    def test_private_desktop_filters_dev_auth_and_loader_environment(self):
        keys = ("HOME", "DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR",
                "XDG_SESSION_TYPE", "XDG_CURRENT_DESKTOP", "XDG_CONFIG_HOME", "XDG_DATA_HOME",
                "XDG_CACHE_HOME", "WINIT_X11_SCALE_FACTOR")
        isolated = packages.user_env(dict(dict.fromkeys(keys, "test"), PATH="/source/bin",
                                          CAVETTO_DEV_RUNTIME_TOKEN="private", LD_LIBRARY_PATH="/source"))
        self.assertEqual(isolated["PATH"], "/usr/bin:/bin")
        self.assertNotIn("LD_LIBRARY_PATH", isolated)
        self.assertNotIn("CAVETTO_DEV_RUNTIME_TOKEN", isolated)

    def test_launcher_reads_peer_buttons_instead_of_matching_the_board_description(self):
        for size, width, n, y, height in (((1024, 768), 207, 3, 117, 86),
                                           ((960, 680), 193, 3, 117, 86),
                                           ((960, 680), 92, 6, 105, 43)):
            image = Image.new("RGB", size, "#0B0B0D")
            draw = ImageDraw.Draw(image)
            draw.rounded_rectangle((710, 141, 948, 185), 6, fill="#202022")
            draw.text((715, 158), "Use Add to board in Reader. Files", fill="white")
            with patch.object(installed, "ocr", return_value="Reader") as recognize:
                self.assertIsNone(installed.button(image, "Reader", {}))
                recognize.assert_not_called()
            for i in range(n):
                x = 22 + i * (width + 8)
                draw.rounded_rectangle((x, y, x + width - 1, y + height - 1), 10, fill="#202022")
            for index, label in ((0, "Reader"), (2, "Files")):
                with (patch.object(installed, "ocr", side_effect=["Reader", "Board", "Files"]),
                      patch.object(installed, "button_text", wraps=installed.button_text) as crop):
                    point = installed.button(image, label, {})
                self.assertEqual(point, (22 + index * (width + 8) + width // 2, y + height // 2))
                self.assertEqual(crop.call_args.args[1][1], y + (height // 2 if n == 3 else 0))

    def test_installed_manager_requires_matching_build_releases_and_frames(self):
        target = "linux-manager-compact"
        versions = {"bin/cavetto-dev": "cli", "cavetto-sdk.tgz": "sdk"}
        summary = self.root / "summary.json"
        events = [dict(event="signed", version=v, sha256=f"signed-{v}") for v in (1, 2)]
        events.append(dict(event="verified", versions=[1], publisher_sha256="publisher",
                           desktop_environment="isolated-x11", rendering="default"))
        for labels in (("initial-application-saved", "initial-purge-cancel"), ("reinstall-application-opened",)):
            events.append(dict(event="trusted-fingerprint", version=1, sha256="publisher"))
            events.append(dict(event="opened-selection", id="org.example.notes", version=1, digest="signed-1"))
            for label in labels:
                image = self.file(label + ".png", label.encode())
                events.append(dict(event="frame", image=image.name, sha256=installed.sha256(image)))
        events.append(dict(event="complete", desktop_exit=0, app_removed=True, private_data_removed=True))

        def verify(**overrides):
            data = dict(target=target, versions=versions, desktop_sha256="installed",
                        events=[dict(item, target=target) for item in events])
            data.update(overrides)
            summary.write_text(json.dumps(data))
            return installed.manager_evidence(self.root, target, "installed", versions)

        self.assertEqual(verify()["summary_sha256"], installed.sha256(summary))
        for override in (dict(versions={"bin/cavetto-dev": "previous"}), dict(desktop_sha256="other"),
                         dict(target="linux-manager"), dict(events=[])):
            with self.assertRaises(AssertionError):
                verify(**override)
        for row, field, value in ((2, "rendering", "diagnostic"), (3, "sha256", "untrusted"),
                                  (4, "digest", "signed-2"), (-1, "private_data_removed", False),
                                  (-2, "image", str(image)), (-2, "image", "../outside.png")):
            with patch.dict(events[row], {field: value}), self.assertRaises(AssertionError):
                verify()
        image.write_bytes(b"changed")
        with self.assertRaisesRegex(AssertionError, "screenshot"):
            verify()

    def test_manager_binds_permission_changes_to_the_original_signed_app(self):
        target = "linux-manager"
        events = [dict(event="signed", version=v, sha256=f"signed-{v}") for v in (1, 2)]
        events.append(dict(event="verified", versions=[1, 2], publisher_sha256="publisher",
                           desktop_environment="isolated-x11", rendering="default"))

        def trust(version):
            events.append(dict(event="trusted-fingerprint", version=version, sha256="publisher"))

        def launch(version):
            events.append(dict(event="opened-selection", id="org.example.notes", version=version,
                               digest=f"signed-{version}"))
            return events[-1]

        def frame(label):
            image = self.file(label + ".png", label.encode())
            events.append(dict(event="frame", image=image.name, sha256=installed.sha256(image)))
            return events[-1]

        frame("wrong-key-rejected")
        frame("broken-copy-rejected")
        trust(1)
        launch(1)
        frame("first-saved")
        frame("storage-cancelled")
        frame("storage-blocked")
        blocked = launch(1)
        denial = frame("storage-denied")
        frame("storage-allowed")
        launch(1)
        restored = frame("storage-restored-opened")
        for version, label in ((2, "updated-saved"), (1, "rolled-back-opened"),
                               (2, "retained-opened"), (2, "empty-opened")):
            if version == 2:
                trust(version)
            launch(version)
            frame(label)
        events.append(dict(event="complete", desktop_exit=0, app_removed=True, private_data_removed=True))

        def verify(rows):
            data = dict(target=target, versions={}, desktop_sha256="installed",
                        events=[dict(item, target=target) for item in rows])
            (self.root / "summary.json").write_text(json.dumps(data))
            return installed.manager_evidence(self.root, target, "installed", {})

        self.assertEqual(verify(events)["frames"], 12)
        for item in (blocked, denial, restored):
            with self.subTest(item=item), self.assertRaisesRegex(AssertionError, "Missing"):
                verify([row for row in events if row is not item])
        for change in (dict(id="org.example.other"), dict(digest="signed-2"), dict(version=2, digest="signed-2")):
            with self.subTest(change=change), patch.dict(blocked, change), self.assertRaises(AssertionError):
                verify(events)
        swapped = [denial if row is restored else restored if row is denial else row for row in events]
        with self.assertRaisesRegex(AssertionError, "out-of-order"):
            verify(swapped)

    def test_manager_invocations_use_the_installed_binary_and_separate_evidence(self):
        tools = self.file("kit/bin/cavetto-dev", b"cli")
        sdk = self.file("kit/cavetto-sdk.tgz", b"SDK")
        binary = self.file("installed/bin/cavetto", b"ELF")
        options = SimpleNamespace(dev_home=tools.parents[1], sdk=sdk, portal_prefix=self.root, offline=True)
        report = {"elf_sha256": installed.sha256(binary)}
        with (patch.object(installed.subprocess, "run", return_value=SimpleNamespace(returncode=0)) as run,
              patch.object(installed, "manager_evidence", return_value={}) as evidence):
            installed.installed_managers(binary, self.root, self.root, report, options)
        self.assertEqual(run.call_count, 2)
        self.assertEqual(evidence.call_count, 2)
        for index, target in enumerate(("linux-manager", "linux-manager-compact")):
            args = run.call_args_list[index].args[0]
            self.assertEqual(args[args.index("--desktop") + 1], binary)
            self.assertEqual(args[args.index("--out") + 1], self.root / target)
            self.assertIn("--offline", args)
            self.assertEqual("--compact" in args, bool(index))
            self.assertEqual(report["managers"][target]["status"], "passed")
        with patch.object(installed.subprocess, "run", return_value=SimpleNamespace(returncode=1)):
            with self.assertRaisesRegex(AssertionError, "linux-manager failed"):
                installed.installed_managers(binary, self.root, self.root, report, options)
        self.assertEqual(report["managers"]["linux-manager"]["status"], "failed")

    def test_manager_options_require_both_a_cli_kit_and_an_sdk(self):
        for option in (["--sdk", "sdk.tgz"], ["--dev-home", "kit"], ["--offline"], ["--portal-prefix", "/usr"]):
            argv = ["desktop", "--packages", "release", "--out", "reports", *option]
            with (patch.object(sys, "argv", argv), patch.object(sys, "stderr", io.StringIO()) as err,
                  self.assertRaises(SystemExit)):
                installed.main()
            self.assertIn("--dev-home and --sdk", err.getvalue())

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
