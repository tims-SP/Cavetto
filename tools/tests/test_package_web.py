"""Production Web packaging rejects partial, linked and development inputs."""
import hashlib
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from tools import package_web


class StaticWebTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name).resolve()
        self.apps = self.root / "apps"
        self.apps.mkdir()
        self.source = self.root / "shell.js"
        self.source.write_bytes(b"release")
        self.manifest = self.root / "shell.js.manifest.json"
        self.info = {"artifact_id":"shell:release", "artifact_format":"source_js",
                     "build_profile":"release", "artifact_digest":hashlib.sha256(b"release").hexdigest()}
        self.info.update(framework="shell", code_revision="rev-" + self.info["artifact_digest"][:12],
                         sourcemap_file=None, sourcemap_digest=None, modules=[{
                             "module_id":"src/main.tsx", "digest":self.info["artifact_digest"],
                             "hmr_accepted":False, "state_policy":"preserve",
                         }])
        self.manifest.write_text(json.dumps(self.info))

    def test_catalog_and_selection_are_never_release_assets(self):
        for route in ("v1/apps", "v1/apps/org.example.one/2"):
            with self.subTest(route=route):
                path = self.apps / route
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(b"private selection")
                with self.assertRaisesRegex(ValueError, "application catalog"):
                    package_web.write_offline_worker(self.apps)
                path.unlink()

    def test_exact_release_and_no_dev_entries(self):
        package_web.stage_application(self.root, self.apps, "shell")
        payload = json.loads((self.apps / "shell.js.json").read_bytes())
        self.assertEqual(payload, {"source":"release", "manifest":self.manifest.read_text()})
        self.assertNotIn("web-runtime", package_web.MODULES)
        self.assertNotIn("uikit-showcase", package_web.APPS)
        for update in [{"artifact_id":"books:release"}, {"build_profile":"debug"},
                       {"sourcemap_file":"shell.js.map"}, {"artifact_digest":"0" * 64}]:
            self.manifest.write_text(json.dumps({**self.info, **update}))
            with self.assertRaises(ValueError):
                package_web.stage_application(self.root, self.apps, "shell")

    def test_only_pinned_builtins_and_no_project_metadata(self):
        for name in ("notes", "org.example.notes", "shell/../shell", "../shell", "shell.js"):
            with self.assertRaises(ValueError):
                package_web.stage_application(self.root, self.apps, name)
        for extension in ({"projectTicket":"forbidden"}, {"rpc_url":"/rpc"}, {"code_revision":"rev-old"},
                          {"modules":[{**self.info["modules"][0],"projectTicket":"forbidden"}]}):
            self.manifest.write_text(json.dumps({**self.info, **extension}))
            with self.assertRaises(ValueError):
                package_web.stage_application(self.root, self.apps, "shell")
        self.manifest.write_text('{"build_profile":"debug",' + json.dumps(self.info)[1:])
        with self.assertRaisesRegex(ValueError, "Duplicate"):
            package_web.stage_application(self.root, self.apps, "shell")
        self.manifest.write_text(json.dumps(self.info))
        (self.apps / "pkg").mkdir()
        verifier = self.root / "web_verify_app.wasm"
        verifier.write_bytes(b"not wasm")
        with self.assertRaisesRegex(ValueError, "Core application verifier"):
            package_web.stage_applications(self.root, self.apps / "approved", verifier)
        verifier.write_bytes(b"\x00asm\x01\x00\x00\x00")
        with patch.object(package_web, "APPS", ("shell",)):
            package_web.stage_applications(self.root, self.apps / "approved", verifier)
        approved = self.apps / "approved"
        expected = package_web.integrity((approved / "shell.js.json").read_bytes())
        pins = (approved / "releases.js").read_text()
        self.assertIn('export default Object.freeze({"shell.js": "' + expected + '"});', pins)
        self.assertIn(package_web.integrity(verifier.read_bytes()), pins)
        self.assertEqual((self.apps / "pkg/cavetto_web_verify_app.wasm").read_bytes(), verifier.read_bytes())
        self.assertIn("export const reviewFont = ", pins)

    def test_signed_name_uses_only_the_pinned_subset_and_license_offline(self):
        export = package_web.stage_review_font(self.apps)
        pin = json.loads(export.removeprefix("export const reviewFont = Object.freeze(").removesuffix(");\n"))
        self.assertEqual(pin["url"], "/fonts/CavettoHan-Regular.otf")
        codes = {cp for first, last in pin["ranges"] for cp in range(first, last + 1)}
        self.assertEqual(codes, package_web.build_han.CHARS)
        self.assertEqual(len(codes), 21125)
        self.assertTrue(set(map(ord, "笔记，。〇ＡＺａｚ０９")) <= codes)
        self.assertTrue(codes.isdisjoint(range(128)))
        self.assertTrue(codes.isdisjoint(map(ord, "㐀é")))
        fonts = self.apps / "fonts"
        self.assertEqual({p.name for p in fonts.iterdir()}, {"CavettoHan-Regular.otf", "OFL.txt"})
        package_web.write_offline_worker(self.apps)
        worker = self.apps / "offline.js"
        generation, assets = worker.read_text().splitlines()[:2]
        assets = json.loads(assets.removeprefix("const ASSETS = ").removesuffix(";"))
        for path in fonts.iterdir():
            data = (package_web.ROOT / "assets/fonts" / path.name).read_bytes()
            self.assertEqual(path.read_bytes(), data)
            self.assertEqual(assets["/fonts/" + path.name], package_web.integrity(data))
        self.assertEqual(pin["integrity"], assets[pin["url"]])
        worker.unlink()
        (fonts / "OFL.txt").write_bytes(b"updated notice")
        package_web.write_offline_worker(self.apps)
        self.assertNotEqual(worker.read_text().splitlines()[0], generation)

    def test_changed_or_missing_review_assets_cannot_stage(self):
        asset = package_web.build_han.asset
        bad = self.root / "changed"
        for changed in ("CavettoHan-Regular.otf", "OFL.txt"):
            with self.subTest(changed=changed), patch.object(
                    package_web.build_han, "asset", lambda name: bad if name == changed else asset(name)):
                for data in (None, b"", b"different bytes"):
                    if data is None:
                        bad.unlink(missing_ok=True)
                    else:
                        bad.write_bytes(data)
                    with self.assertRaises(ValueError):
                        package_web.stage_review_font(self.apps)
                    self.assertFalse((self.apps / "fonts").exists())

    def test_stale_sources_and_links(self):
        self.source.write_text("stale")
        with self.assertRaises(ValueError):
            package_web.stage_application(self.root, self.apps, "shell")
        actual = self.root / "other.js"
        self.source.rename(actual)
        try:
            self.source.symlink_to(actual)
        except OSError:
            self.skipTest("links unavailable")
        with self.assertRaisesRegex(ValueError, "invalid Web resource"):
            package_web.stage_application(self.root, self.apps, "shell")

    def test_web_build_reads_the_exact_host_verifier_and_worker_targets(self):
        import shlex

        cargo = self.root / "cargo 'cache"
        try:
            cargo.symlink_to(self.root / "actual cargo", target_is_directory=True)
        except OSError:
            # Retain the command and path checks even on filesystems without links.
            cargo.mkdir()
        prior = str(self.root / "existing 'wrapper")
        # No actual compiler. Use distinct files at every possible target,
        # including a stale preview in the checkout root.
        for setting in (None, "", "custom build", str(self.root / "absolute")):
            with self.subTest(setting=setting), patch.dict(
                    os.environ, WASI_SDK_PATH="sdk", CARGO_BUILD_BUILD_DIR="shared",
                    CARGO_HOME=cargo.name if setting else "", RUSTUP_HOME="",
                    RUSTC_WRAPPER="" if setting == "" else prior,
                    CARGO_BUILD_RUSTC_WRAPPER="fallback", RUSTFLAGS="-C debuginfo=1"):
                if setting is None:
                    os.environ.pop("RUSTC_WRAPPER", None)
                    os.environ.pop("CARGO_TARGET_DIR", None)
                else:
                    os.environ["CARGO_TARGET_DIR"] = setting
                target = self.root / (setting or "target")
                preview = self.root / (setting or "crates/cavetto-spidermonkey/target")
                worker = target / "wasm32-wasip1" / "cavetto-static-worker"
                stage = self.root / "stage"
                stage.mkdir(exist_ok=True)
                pkg = stage / "pkg"
                pkg.mkdir(exist_ok=True)
                host = "wasm32-unknown-unknown/release/" + package_web.HOST + ".wasm"
                verifier = "wasm32-wasip1/release/examples/web_verify_app.wasm"
                engine = "wasm32-wasip1/debug/examples/web.wasm"
                for path, data in ((self.root / engine, b"stale debug"), (self.root / verifier, b"stale"),
                                   (target / verifier, b"old verifier"), (preview / engine, b"stale preview"),
                                   (worker / engine, b"old worker"), (target / host, b"old host")):
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_bytes(data)

                builds = []
                missing = None

                def finish(command, *, env, cwd, check):
                    current = Path(env["CARGO_TARGET_DIR"])
                    if command[0] in ("cargo", "bash"):
                        wrapper = Path(env["RUSTC_WRAPPER"])
                        self.assertEqual(wrapper, current / "rustc-wrapper")
                        self.assertEqual(wrapper.stat().st_mode & 0o777, 0o700)
                        script = wrapper.read_text()
                        self.assertTrue(script.startswith("#!/bin/sh\nexec "))
                        self.assertIn('"$@" ', script)
                        args = shlex.split(script.split("\n", 1)[1])
                        prefix = ["exec"] + (["fallback"] if setting is None else [prior] if setting else []) + ["$@"]
                        self.assertEqual(args[:len(prefix)], prefix)
                        flags = args[len(prefix):]
                        home = Path.home()
                        roots = {"home": home, "source": self.root, "target": target,
                                 "cargo": cargo if setting else home / ".cargo",
                                 "rustup": home / ".rustup", "wasi": self.root / "sdk",
                                 "build": current, "intermediates": worker / "intermediates-v2"}
                        for label, root in roots.items():
                            for path in (root, root.resolve()):
                                if path.parent != path:
                                    self.assertIn(f"--remap-path-prefix={path}=cavetto/{label}", flags)
                        self.assertEqual(env["RUSTFLAGS"], "-C debuginfo=1")
                    if command[0] == "cargo":
                        artifact = host if "cavetto-rune-web-host" in command else verifier
                        if artifact == host:
                            builds.append(current)
                            self.assertIn("static-web", command)
                        output = current / artifact
                        output.parent.mkdir(parents=True, exist_ok=True)
                        if missing != artifact:
                            output.write_bytes(b"static host" if artifact == host else b"verifier")
                        # Interleave a Preview build after Cargo releases its lock.
                        (target / host).write_bytes(b"preview host")
                    elif command[0] == "wasm-bindgen":
                        self.assertEqual(Path(command[-1]).read_bytes(), b"static host")
                        Path(command[command.index("--out-dir") + 1]).mkdir(exist_ok=True)
                    elif command[0] == "bash":
                        output = current / engine
                        output.parent.mkdir(parents=True, exist_ok=True)
                        if missing != engine:
                            output.write_bytes(b"worker")
                        (preview / engine).write_bytes(b"preview with devtools")
                        (worker / engine).write_bytes(b"concurrent debug worker")

                with patch.object(package_web, "ROOT", self.root), patch.object(package_web.subprocess, "run") as run:
                    run.side_effect = finish
                    package_web.build(pkg)
                    self.assertEqual((pkg / "cavetto_spidermonkey.wasm").read_bytes(), b"worker")
                    self.assertEqual((stage / "web_verify_app.wasm").read_bytes(), b"verifier")
                    private, = builds
                    self.assertEqual(private.parent, worker)
                    self.assertFalse(private.exists())
                    for call in run.call_args_list:
                        command, = call.args
                        env = call.kwargs["env"]
                        if command[0] in ("cargo", "bash"):
                            self.assertEqual(Path(env["CARGO_TARGET_DIR"]), private)
                            self.assertEqual(Path(env["CARGO_BUILD_BUILD_DIR"]), worker / "intermediates-v2")
                        if command[0] == "bash":
                            self.assertEqual(command[1:], ("tools/build-core-web.sh", "web", "--compile-only"))
                            self.assertEqual((env["CAVETTO_WEB_DEVTOOLS"], env["CAVETTO_NODE_WEB"]), ("0", "0"))
                            self.assertEqual((env["CARGO_PROFILE_DEV_OPT_LEVEL"], env["CARGO_PROFILE_DEV_DEBUG"]), ("2", "0"))
                        elif command[0] == "wasm-bindgen":
                            self.assertEqual(Path(command[-1]), private / host)
                    # A valid --out next to Cargo's targets can be named
                    # static-web. It must stay independent of all build caches.
                    site = target / "static-web"
                    self.assertFalse(site.exists())

                    def publish(pkg, dest, *, webdav, reader_feed, app_catalog):
                        self.assertFalse(reader_feed)
                        self.assertFalse(app_catalog)
                        (dest / "index.html").write_bytes((pkg / "cavetto_spidermonkey.wasm").read_bytes())

                    with patch.object(package_web, "stage", side_effect=publish):
                        package_web.package(site)
                    self.assertEqual([entry.name for entry in site.iterdir()], ["index.html"])
                    self.assertEqual((site / "index.html").read_bytes(), b"worker")
                    (site / "index.html").unlink()
                    site.rmdir()
                    for missing in (engine, verifier, host):
                        with self.subTest(missing=missing):
                            with self.assertRaises(FileNotFoundError) as failed:
                                package_web.package(site)
                            self.assertEqual(Path(failed.exception.filename), builds[-1] / missing)
                            self.assertFalse(site.exists())
                    self.assertEqual(len(builds), 5)
                    self.assertEqual(len(set(builds)), len(builds))
                    self.assertFalse(any(path.exists() for path in builds))

    def test_failed_build_and_existing_output_preserve_work(self):
        with patch.object(package_web, "build", side_effect=ValueError("Build stopped")) as build:
            with self.assertRaisesRegex(ValueError, "new output"):
                package_web.package(self.apps)
            build.assert_not_called()
            with self.assertRaisesRegex(ValueError, "Build stopped"):
                package_web.package(self.root / "new-site")
        self.assertFalse((self.root / "new-site").exists())
        self.assertFalse(list(self.root.glob(".cavetto-web-*")))
        self.assertEqual(self.source.read_bytes(), b"release")

    def test_cache_is_versioned_and_never_contains_site_configuration(self):
        (self.apps / "index.html").write_text("old")
        (self.apps / "_headers").write_text("headers")
        package_web.write_offline_worker(self.apps)
        worker = self.apps / "offline.js"
        previous = worker.read_text().splitlines()
        self.assertIn("sha256-", previous[1])
        self.assertNotIn("_headers", previous[1])
        worker.unlink()
        (self.apps / "index.html").write_text("new")
        package_web.write_offline_worker(self.apps)
        self.assertNotEqual(worker.read_text().splitlines()[0], previous[0])

    def test_offline_worker_entries_carry_their_own_imports_and_are_pinned(self):
        # WebKit may load an imported worker module directly from the network,
        # even when the service worker supplies the top-level script.
        site = self.apps
        entries = ("cavetto-spidermonkey-worker.js", "cavetto-video-worker.js",
                   "reader.js", "verify-app.js")
        dependency = site / "dependency.js"
        dependency.write_text('export const version = "offline-fixture-v1";')
        source = 'import {version} from "./dependency.js"; self.postMessage([version, "%s"]);'
        for name in entries:
            (site / name).write_text(source % name)
        package_web.bundle_workers(site)
        package_web.write_offline_worker(site)
        pins = (site / "offline.js").read_text().splitlines()[1]
        assets = json.loads(pins.removeprefix("const ASSETS = ").removesuffix(";"))
        for name in entries:
            with self.subTest(name=name):
                output = (site / name).read_bytes()
                self.assertIn(b"offline-fixture-v1", output)
                self.assertIn(name.encode(), output)
                self.assertNotIn(b'from "./dependency.js"', output)
                self.assertNotIn(str(self.root).encode(), output)
                self.assertEqual(assets["/" + name], package_web.integrity(output))
                self.assertNotEqual(assets["/" + name], package_web.integrity((source % name).encode()))

    def test_missing_worker_input_cannot_publish_partial_site(self):
        with self.assertRaisesRegex(ValueError, "invalid Web resource"):
            package_web.bundle_workers(self.apps)
        self.assertFalse((self.apps / "offline.js").exists())
