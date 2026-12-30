"""Exercise staging with fixture files. Executable Host runs are separate tests."""
import hashlib
import json
from pathlib import Path
import tempfile
import unittest

from tools.package_interactive import APPS, WEB_ASSETS, stage


def wasm_fixture(*, video=False, worker=False, wrong_kind=False):
    """Structural WASM only. Staging inspects imports and exports without running code."""
    def field(data):
        n = len(data)
        size = bytes([n]) if n < 128 else bytes([128 | (n & 127), n >> 7])
        return size + data

    names = ("_initialize cv_open cv_close cv_duration_us cv_has_audio cv_seek cv_next "
             "cv_pts_us cv_data cv_len cv_width cv_height") if video else (
             "cavetto_web_test cavettocaptions_new cavettocaptions_text_at __wbg_cavettocaptions_free")
    if worker:
        names = "_start"
    module = b"\0asm\1\0\0\0\1" + field(b"\1\x60\0\0")
    if video:
        module += b"\2" + field(b"\1" + field(b"cavetto_media") + field(b"read_at") + b"\0\0")
    module += b"\3" + field(b"\1\0") + b"\5" + field(b"\1\0\1")
    exports = [field(b"memory") + b"\2\0"]
    for name in names.split():
        address = b"\2\0" if wrong_kind and name == "cavettocaptions_text_at" else bytes([0, int(video)])
        exports.append(field(name.encode()) + address)
    module += b"\7" + field(bytes([len(exports)]) + b"".join(exports))
    return module + b"\x0a" + field(b"\1\2\0\x0b")


class InteractivePackageTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name) / "build directory"
        for directory in ("dist", "pkg", "platforms/web", "target/release"):
            (self.root / directory).mkdir(parents=True)
        for app in APPS:
            js = self.root / "dist" / f"{app}.debug.js"
            js.write_text(f'console.log("{app}")')
            source_map = js.with_suffix(".js.map")
            source_map.write_text('{"version":3}')
            js.with_suffix(".js.manifest.json").write_text(json.dumps({
                "artifact_id": f"{app}:debug", "build_profile": "debug",
                "framework": app.removeprefix("settings-"), "artifact_format": "source_js",
                "artifact_digest": hashlib.sha256(js.read_bytes()).hexdigest(),
                "sourcemap_file": source_map.name,
                "sourcemap_digest": hashlib.sha256(source_map.read_bytes()).hexdigest(),
            }))
        for name in ("cavetto-dev-host", "cavetto-dev", "cavetto-dev-host.exe", "cavetto-dev.exe", "cavetto-web-bridge"):
            binary = self.root / "target/release" / name
            binary.write_text(name)
            if not name.endswith(".exe"):
                binary.chmod(0o755)
        for name in WEB_ASSETS:
            (self.root / "platforms/web" / ("cavetto-" + name)).write_text(name)
        pkg = self.root / "pkg"
        for name in ("Inter-Regular.ttf", "Inter-Medium.ttf", "Inter-SemiBold.ttf", "Inter-LICENSE.txt"):
            (pkg / name).write_text(name)
        (self.root / "platforms/web/cavetto-web-runtime.js").write_text(
            "import init, { cavetto_web_test } from '/pkg/cavetto_rune_web_host.js';")
        (pkg / "cavetto_spidermonkey.wasm").write_bytes(wasm_fixture(worker=True))
        (pkg / "cavetto_rune_web_host_bg.wasm").write_bytes(wasm_fixture())
        (pkg / "cavetto_video.wasm").write_bytes(wasm_fixture(video=True))
        for notice in ("LICENSE", "RELINK"):
            (pkg / f"cavetto_video.{notice}.txt").write_text(notice)
        self.binding = pkg / "cavetto_rune_web_host.js"
        self.binding.write_text("import * as a from './snippets/rune-web-01234567/inline0.js';\n"
                                "export default async function init() {}\n"
                                "export function cavetto_web_test() {}\n"
                                "export class CavettoCaptions {\n  constructor() {}\n  text_at() {}\n  free() {}\n}\n")
        self.snippet = pkg / "snippets" / "rune-web-01234567" / "inline0.js"
        self.snippet.parent.mkdir(parents=True)
        self.snippet.write_text("import './nested/util.js';")
        (self.snippet.parent / "nested").mkdir()
        (self.snippet.parent / "nested/util.js").write_text("export const ready = true;")

    def test_windows_unicode_package_and_missing_host(self):
        out = self.root / "安装 空格 !"
        stage("windows", out, self.root)
        script = (out / "run-interactive.bat").read_bytes()
        self.assertIn(b"setlocal DisableDelayedExpansion\r\n", script)
        self.assertIn(b'"%~dp0cavetto-dev-host.exe"', script)
        self.assertIn(b'"%~dp0dist\\%bundle%.debug.js"', script)
        self.assertTrue(script.endswith(b"exit /b %errorlevel%\r\n"))
        (self.root / "target/release/cavetto-dev-host.exe").unlink()
        failed = self.root / "缺失 host"
        with self.assertRaisesRegex(FileNotFoundError, "cavetto-dev-host.exe"):
            stage("windows", failed, self.root)
        self.assertFalse(failed.exists())

    def test_all_launchers_have_their_runtime_and_verified_sources(self):
        for target, launcher, host in (
                ("linux", "run-interactive.sh", "cavetto-dev-host"),
                ("macos", "run-interactive.command", "cavetto-dev-host"),
                ("windows", "run-interactive.bat", "cavetto-dev-host.exe"),
                ("web", "serve-web.py", "cavetto-web-bridge")):
            with self.subTest(target=target):
                out = self.root / ("package " + target)
                stage(target, out, self.root)
                self.assertEqual((out / host).read_text(), host)
                script = (out / launcher).read_text()
                self.assertIn(host, script)
                for app in ("settings-solid", "settings-redux", "uikit-showcase"):
                    for suffix in (".debug.js", ".debug.js.manifest.json", ".debug.js.map"):
                        path = Path("dist") / (app + suffix)
                        self.assertEqual((out / path).read_bytes(), (self.root / path).read_bytes())
                if target == "web":
                    self.assertIn("127.0.0.1", script)
                    compile(script, launcher, "exec")
                    for subdir in ("pkg", "platforms/web"):
                        for path in (self.root / subdir).rglob("*"):
                            if path.is_file():
                                self.assertEqual((out / path.relative_to(self.root)).read_bytes(), path.read_bytes())

    def test_web_instructions_follow_the_staged_bridge(self):
        bridge = self.root / "target/release/cavetto-web-bridge"
        for machine, platform in ((183, "Linux aarch64"), (62, "Linux x86_64"), (0, "Linux")):
            with self.subTest(platform=platform):
                # Staging reads the platform hint only. It never executes this fixture.
                bridge.write_bytes(b"\x7fELF\x02\x01" + bytes(12) + machine.to_bytes(2, "little"))
                out = self.root / f"Web Preview {machine}"
                stage("web", out, self.root)
                self.assertEqual((out / bridge.name).read_bytes(), bridge.read_bytes())
                readme = (out / "README.txt").read_text(encoding="utf-8")
                self.assertIn(f"Web Preview for {platform}.", readme)
                self.assertIn("python3 serve-web.py", readme)
                launcher = (out / "serve-web.py").read_text(encoding="utf-8")
                self.assertIn(f"Run the {platform} Web Preview bridge on loopback.", launcher)
                self.assertIn("127.0.0.1", launcher)
                compile(launcher, "serve-web.py", "exec")

    def test_web_preview_includes_foundation_and_file_drop_imports(self):
        # Independent of WEB_ASSETS. Check both initial imports and the lazy
        # module used by bindRuntimeFileDrop after the first frame.
        web = Path("platforms/web")
        names = ("cavetto-board-item-intake.js", "cavetto-builtin-access.js", "cavetto-file-drop.js")
        for name in names:
            (self.root / web / name).write_text(name, encoding="utf-8")
        out = self.root / "Web preview"
        stage("web", out, self.root)
        for name in names:
            with self.subTest(module=name):
                self.assertTrue((out / web / name).is_file(), name)
                self.assertEqual((out / web / name).read_bytes(), name.encode())
                missing = self.root / web / name
                missing.unlink()
                partial = self.root / "incomplete"
                with self.assertRaisesRegex(ValueError, name):
                    stage("web", partial, self.root)
                self.assertFalse(partial.exists())
                missing.write_text(name, encoding="utf-8")

    def test_launchers_reject_a_bundle_that_requires_node_selection(self):
        path = self.root / "dist/settings-solid.debug.js.manifest.json"
        manifest = json.loads(path.read_bytes())
        path.write_text(json.dumps({**manifest, "node_compat": True}))
        for target in ("linux", "web"):
            out = self.root / target
            with self.subTest(target=target):
                with self.assertRaisesRegex(ValueError, "settings-solid"):
                    stage(target, out, self.root)
                self.assertFalse(out.exists())

    def test_debug_map_must_be_nonempty_even_if_its_digest_matches(self):
        path = self.root / "dist/settings-solid.debug.js.manifest.json"
        manifest = json.loads(path.read_bytes())
        (path.parent / manifest["sourcemap_file"]).write_bytes(b"")
        manifest["sourcemap_digest"] = hashlib.sha256(b"").hexdigest()
        path.write_text(json.dumps(manifest))
        out = self.root / "empty-map"
        with self.assertRaisesRegex(ValueError, "settings-solid"):
            stage("linux", out, self.root)
        self.assertFalse(out.exists())

    def test_debug_bundle_must_declare_its_framework_and_format(self):
        path = self.root / "dist/settings-solid.debug.js.manifest.json"
        manifest = json.loads(path.read_bytes())
        for key in ("framework", "artifact_format"):
            path.write_text(json.dumps({k: v for k, v in manifest.items() if k != key}))
            out = self.root / key
            with self.subTest(key=key):
                with self.assertRaisesRegex(ValueError, "standalone debug bundle for settings-solid"):
                    stage("web", out, self.root)
                self.assertFalse(out.exists())

    def test_checked_bytes_are_the_staged_script_manifest_and_map(self):
        import shutil
        from unittest.mock import patch

        copy = shutil.copy2
        for suffix in ("", ".manifest.json", ".map"):
            filename = "settings-redux.debug.js" + suffix
            out = self.root / ("package" + suffix)

            def changed_copy(source, dest):
                saved = Path(copy(source, dest))
                if saved.name == filename:
                    saved.write_bytes(b"?" * saved.stat().st_size)
                return saved

            with self.subTest(filename=filename), patch.object(shutil, "copy2", changed_copy):
                with self.assertRaisesRegex(ValueError, "settings-redux"):
                    stage("linux", out, self.root)
                self.assertFalse(out.exists())

    def test_missing_manifest_or_corrupt_assets_never_publish_a_partial_package(self):
        dest = self.root / "package"
        for suffix in (".manifest.json", "", ".map"):
            path = self.root / "dist" / ("uikit-showcase.debug.js" + suffix)
            with self.subTest(suffix=suffix):
                old = path.read_bytes()
                if suffix == ".manifest.json":
                    path.unlink()
                else:
                    path.write_bytes(old + b"changed")
                with self.assertRaisesRegex(ValueError, "uikit-showcase"):
                    stage("linux", dest, self.root)
                self.assertFalse(dest.exists())
                path.write_bytes(old)

    def test_web_staging_refuses_incomplete_imports_fonts_and_invalid_wasm(self):
        dest = self.root / "preview"
        for path in (self.snippet, self.root / "pkg/Inter-Regular.ttf", self.root / "pkg/Inter-LICENSE.txt",
                     self.root / "pkg/cavetto_rune_web_host_bg.wasm"):
            with self.subTest(asset=path):
                original = path.read_bytes()
                if path.suffix == ".wasm":
                    path.write_bytes(b"invalid")
                else:
                    path.unlink()
                with self.assertRaisesRegex(ValueError, path.name):
                    stage("web", dest, self.root)
                self.assertFalse(dest.exists())
                path.write_bytes(original)

    def test_web_refuses_incomplete_or_mismatched_worker_before_publish(self):
        worker = self.root / "pkg/cavetto_spidermonkey.wasm"
        original = worker.read_bytes()
        for name, data in (("empty", original[:8]), ("truncated", original[:-1]), ("reactor", wasm_fixture(video=True))):
            with self.subTest(name=name):
                worker.write_bytes(data)
                dest = self.root / name
                with self.assertRaisesRegex(ValueError, "SpiderMonkey Worker"):
                    stage("web", dest, self.root)
                self.assertFalse(dest.exists())

    def test_web_refuses_missing_video_and_stale_abi_before_publish(self):
        dest = self.root / "preview"
        for asset, broken, reason in (
            ("platforms/web/cavetto-video-static.js", b"", "Web runtime asset"),
            ("pkg/cavetto_video.RELINK.txt", b" ", "video notice"),
            ("pkg/cavetto_rune_web_host.js", self.binding.read_bytes().replace(b"export default", b""),
             "Missing Web JS binding default initializer"),
            ("pkg/cavetto_rune_web_host.js", b"// stale binding", "Missing Web JS binding"),
            ("pkg/cavetto_video.wasm", wasm_fixture(), "Unsupported Web video decoder ABI"),
            ("pkg/cavetto_rune_web_host_bg.wasm", wasm_fixture(video=True), "Missing subtitle timeline ABI"),
            ("pkg/cavetto_rune_web_host_bg.wasm", wasm_fixture(wrong_kind=True),
             "Missing subtitle timeline ABI cavettocaptions_text_at"),
            ("platforms/web/cavetto-web-runtime.js",
             b"import init, {cavetto_web_test} from './cavetto_rune_web_host.js'", "wrong host URL"),
            ("platforms/web/cavetto-web-runtime.js",
             b"import init, {cavetto_web_test, CavettoOldCaptions} from '/pkg/cavetto_rune_web_host.js'",
             "missing from host: CavettoOldCaptions"),
            ("platforms/web/cavetto-web-runtime.js",
             b"import init, {cavetto_web_new} from '/pkg/cavetto_rune_web_host.js'", "ABI drift"),
        ):
            with self.subTest(asset=asset):
                path = self.root / asset
                original = path.read_bytes()
                path.write_bytes(broken)
                with self.assertRaisesRegex(ValueError, reason):
                    stage("web", dest, self.root)
                self.assertFalse(dest.exists())
                path.write_bytes(original)
        for asset in (self.root / "pkg").glob("cavetto_video.*"):
            asset.unlink()
        with self.assertRaisesRegex(ValueError, "Missing Web video reactor"):
            stage("web", dest, self.root)
        self.assertFalse(dest.exists())
        stage("linux", dest, self.root)
        self.assertFalse((dest / "pkg").exists())

    def test_web_staging_only_copies_referenced_modules(self):
        stale = self.snippet.with_name("unused.js")
        stale.write_text("stale")
        with self.binding.open("a") as module:
            module.write("// import './snippets/rune-web-01234567/unused.js';\n")
            module.write("const text = \"import('./snippets/rune-web-01234567/unused.js')\";\n")
        dest = self.root / "preview"
        stage("web", dest, self.root)
        self.assertFalse((dest / stale.relative_to(self.root)).exists())
        for path in ("./snippets/../outside.js", "../outside.js", "./loose.js"):
            self.binding.write_text(f"import '{path}';")
            with self.subTest(path=path), self.assertRaisesRegex(ValueError, "Unexpected generated import"):
                stage("web", self.root / "invalid", self.root)

    def test_web_staging_refuses_redirected_imports(self):
        self.snippet.unlink()
        try:
            self.snippet.symlink_to(self.binding)
        except OSError as exc:
            self.skipTest(f"no symlink support on this runner: {exc}")
        with self.assertRaisesRegex(ValueError, "Symbolic link"):
            stage("web", self.root / "preview", self.root)

    def test_static_web_assets_alone_are_insufficient(self):
        (self.root / "target/release/cavetto-web-bridge").unlink()
        dest = self.root / "preview"
        with self.assertRaisesRegex(FileNotFoundError, "cavetto-web-bridge"):
            stage("web", dest, self.root)
        self.assertFalse(dest.exists())

    def test_rejects_empty_host_and_bridge(self):
        cases = (
            ("linux", "cavetto-dev-host"),
            ("macos", "cavetto-dev-host"),
            ("windows", "cavetto-dev-host.exe"),
            ("web", "cavetto-web-bridge"),
        )
        for target, binary in cases:
            with self.subTest(target=target, binary=binary):
                path = self.root / "target/release" / binary
                original = path.read_bytes()
                try:
                    path.write_bytes(b"")
                    out = self.root / ("empty " + target)
                    with self.assertRaises(ValueError):
                        stage(target, out, self.root)
                    self.assertFalse(out.exists())
                finally:
                    path.write_bytes(original)

    def test_launcher_owner_needs_execute_permission(self):
        import os
        if os.name == "nt":
            self.skipTest("chmod is not meaningful on Windows")
        binary = self.root / "target/release/cavetto-dev-host"
        binary.chmod(0o655)  # Group and other permissions do not apply to the owner.
        out = self.root / "owner"
        with self.assertRaisesRegex(ValueError, "executable"):
            stage("linux", out, self.root)
        self.assertFalse(out.exists())

    def test_rejects_non_executable_cli_and_bridge(self):
        import os
        if os.name == "nt":
            self.skipTest("chmod is not meaningful on Windows")
        cases = (
            ("linux", "cavetto-dev"),
            ("macos", "cavetto-dev"),
            ("web", "cavetto-web-bridge"),
        )
        for target, binary in cases:
            with self.subTest(target=target, binary=binary):
                path = self.root / "target/release" / binary
                original_mode = path.stat().st_mode & 0o7777
                try:
                    path.chmod(original_mode & ~0o111)
                    out = self.root / ("non-executable " + target)
                    with self.assertRaises(ValueError):
                        stage(target, out, self.root)
                    self.assertFalse(out.exists())
                finally:
                    path.chmod(original_mode)
