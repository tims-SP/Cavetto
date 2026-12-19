"""Exercise staging with fixture files. Executable Host runs are separate tests."""
import hashlib
import json
from pathlib import Path
import tempfile
import unittest

from tools.package_interactive import APPS, WEB_ASSETS, stage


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
                "artifact_digest": hashlib.sha256(js.read_bytes()).hexdigest(),
                "sourcemap_file": source_map.name,
                "sourcemap_digest": hashlib.sha256(source_map.read_bytes()).hexdigest(),
            }))
        for name in ("cavetto-dev-host", "cavetto-dev", "cavetto-dev-host.exe", "cavetto-dev.exe", "cavetto-web-bridge"):
            (self.root / "target/release" / name).write_text(name)
        for name in WEB_ASSETS:
            (self.root / "platforms/web" / ("cavetto-" + name)).write_text(name)
        pkg = self.root / "pkg"
        for name in ("Inter-Regular.ttf", "Inter-Medium.ttf", "Inter-SemiBold.ttf", "Inter-LICENSE.txt"):
            (pkg / name).write_text(name)
        for name in ("cavetto_rune_web_host_bg.wasm", "cavetto_spidermonkey.wasm"):
            (pkg / name).write_bytes(b"\x00asm\x01\x00\x00\x00")
        self.binding = pkg / "cavetto_rune_web_host.js"
        self.binding.write_text("import * as a from './snippets/rune-web-01234567/inline0.js';")
        self.snippet = pkg / "snippets" / "rune-web-01234567" / "inline0.js"
        self.snippet.parent.mkdir(parents=True)
        self.snippet.write_text("import './nested/util.js';")
        (self.snippet.parent / "nested").mkdir()
        (self.snippet.parent / "nested/util.js").write_text("export const ready = true;")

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

    def test_web_staging_only_copies_referenced_modules(self):
        stale = self.snippet.with_name("unused.js")
        stale.write_text("stale")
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
