"""Web Preview input provenance and device-scale acceptance."""
import hashlib
import importlib
import importlib.util
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from PIL import Image


HAS_PLAYWRIGHT = importlib.util.find_spec("playwright") is not None
if HAS_PLAYWRIGHT:
    e2e = Path(__file__).resolve().parents[1] / "e2e"
    with patch.object(sys, "path", [str(e2e), *sys.path]):
        runner = importlib.import_module("run-web-rendering")
        startup = importlib.import_module("run-preview-startup")


@unittest.skipUnless(HAS_PLAYWRIGHT, "Web acceptance requires Playwright")
class StartupInputsTests(unittest.TestCase):
    def setUp(self):
        home = TemporaryDirectory()
        self.addCleanup(home.cleanup)
        root = Path(home.name)
        self.kit = root / "development kit"
        self.default = self.kit / "dist/uikit-showcase.debug.js"
        self.external = root / "本地示例/ui.debug.js"
        self.output = root / "results"
        for name in ("bin/cavetto-dev", "bin/cavetto-web-bridge", "platforms/web/cavetto-web-runtime.js",
                     "pkg/cavetto_rune_web_host_bg.wasm", "pkg/cavetto_spidermonkey.wasm"):
            path = self.kit / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"kit")

    @staticmethod
    def build(path, content=b"showcase"):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content)
        manifest = path.with_name(path.name + ".manifest.json")
        manifest.write_text(json.dumps({"framework": "uikit-showcase", "build_profile": "debug",
                                        "artifact_digest": hashlib.sha256(content).hexdigest()}))
        return manifest

    def test_default_and_explicit_sources_are_distinct(self):
        self.build(self.external)
        inputs = startup.startup_inputs(self.kit, self.external)
        self.assertIn(self.external, inputs)
        self.assertFalse(self.default.parent.exists(), "must not stage a demo into the kit")
        self.build(self.default, b"previous version")
        self.assertIn(self.default, startup.startup_inputs(self.kit))
        self.assertNotIn(self.default, startup.startup_inputs(self.kit, self.external))

    def test_external_preview_serves_only_the_verified_demo_from_its_dist(self):
        self.build(self.default, b"previous version")
        manifest = self.build(self.external)
        source_map = self.external.with_name(self.external.name + ".map")
        source_map.write_bytes(b"linked")
        data = json.loads(manifest.read_text())
        data.update(sourcemap_file=source_map.name, sourcemap_digest=hashlib.sha256(b"linked").hexdigest())
        manifest.write_text(json.dumps(data))
        scratch = self.kit.parent / "scratch"
        with patch.object(startup, "stage_web_assets", side_effect=lambda kit, web: web.mkdir(parents=True)) as stage:
            web, inputs = startup.preview_root(self.kit, self.external, scratch)
            stage.assert_called_once_with(self.kit, web)
            self.assertTrue(web.is_relative_to(scratch))
            self.assertEqual(set((web / "dist").iterdir()), set(inputs))
            for source, copy in zip((self.external, manifest, source_map), inputs, strict=True):
                self.assertEqual(copy, web / "dist" / source.name)
                self.assertEqual(copy.read_bytes(), source.read_bytes())
            self.assertEqual(self.default.read_bytes(), b"previous version")
            self.assertEqual(startup.preview_root(self.kit, None, scratch)[0], self.kit)
            self.assertEqual(stage.call_count, 1)

    def test_wrong_target_or_release_profile_cannot_claim_debug_startup(self):
        for field, value in (("framework", "settings-solid"), ("build_profile", "release")):
            manifest = self.build(self.external)
            data = json.loads(manifest.read_text())
            data[field] = value
            manifest.write_text(json.dumps(data))
            with self.subTest(field=field), self.assertRaisesRegex(ValueError, "UI Kit"):
                startup.startup_inputs(self.kit, self.external)

    def test_invalid_explicit_artifacts_never_fall_back_or_consume_the_output_directory(self):
        self.build(self.default)
        args = SimpleNamespace(kit=self.kit, bundle=self.external, out=self.output)
        for cause in ("missing", "manifest", "empty", "stale", "map"):
            with self.subTest(cause=cause):
                if cause != "missing":
                    manifest = self.build(self.external)
                    if cause == "manifest":
                        manifest.unlink()
                    elif cause == "map":
                        data = json.loads(manifest.read_text())
                        data["sourcemap_file"] = self.external.name + ".map"
                        manifest.write_text(json.dumps(data))
                    else:
                        self.external.write_bytes(b"" if cause == "empty" else b"new")
                with self.assertRaises(ValueError):
                    startup.check(args)
                self.assertFalse(self.output.exists())


@unittest.skipUnless(HAS_PLAYWRIGHT, "Web acceptance requires Playwright")
class StartupEvidenceTests(unittest.TestCase):
    @staticmethod
    def state(boot="new", **values):
        browser = {
            "pageBootId": boot, "workerBooted": True, "renderer": "cpu", "backend": "rune",
            "firstContentFrame": {"frameSeq": 2, "revision": 1},
            "spiderMonkeyProof": {"engine": "JavaScript-C-test", "instances": 1, "nodes": 8},
            "spiderMonkeyBoot": {"waitForPaintMs": 5}, "firstFrameMs": 14.5, "firstInteractiveMs": 15,
            **values,
        }
        return dict(browserReports=browser, hostErrors=[], frameSeq=3, sceneRevision=1, nodeCount=8)

    def test_malformed_or_reversed_clock_and_empty_boot_id_stop_before_input(self):
        for bad in (dict(boot=None), dict(boot=""), dict(boot=" "), dict(boot=1),
                    dict(firstFrameMs=-0.5), dict(firstFrameMs=16), dict(firstFrameMs=False),
                    dict(firstFrameMs=0), dict(workerBooted=1), dict(workerBooted="true"),
                    dict(firstInteractiveMs=float("inf")), dict(firstInteractiveMs=float("nan"))):
            page = Mock()
            page.evaluate.side_effect = [self.state(**bad)]
            with self.subTest(bad=bad):
                with self.assertRaisesRegex(AssertionError, "startup"):
                    startup.measure(page, None, None, "old", {}, float("inf"))
                page.evaluate.assert_called_once()

    def test_warm_boot_and_five_actions_must_belong_to_one_page(self):
        assets = [dict(path=path, start=1, end=3, bytes=1) for path in (
            "/bridge/source", "/pkg/cavetto_rune_web_host_bg.wasm", "/pkg/cavetto_spidermonkey.wasm")]
        for last in ("new", "another"):
            page, suite, report = Mock(), Mock(), {}
            page.evaluate.side_effect = [self.state("old"), self.state(), assets, self.state(last)]
            suite.run_cli.side_effect = [None] + [
                dict(data=dict(outcome=dict(route="host_input", eventDispatched=True, listenerInvoked=True,
                                            routedPublicId=name, sceneRevision=i, frameId=f"web-frame-{i}",
                                            frameChanged=True), receipt=dict(stages=[])))
                for i, name in enumerate(startup.INPUTS, 3)]
            suite.uikit_frame.side_effect = range(3, 8)
            suite.query_node.return_value = {"value": 70}
            suite.wait_bounds.return_value = {"observedRevision": 7}
            with self.subTest(last=last), patch.object(startup, "suite", suite):
                if last == "another":
                    with self.assertRaisesRegex(AssertionError, "startup"):
                        startup.measure(page, None, None, "old", report, float("inf"))
                else:
                    self.assertEqual(startup.measure(page, None, None, "old", report, float("inf")), "new")
                self.assertEqual(report["pageBootId"], "new")
                self.assertEqual([v["target"] for v in report["actions"]], list(startup.INPUTS))
                self.assertTrue(all(v["frameConfirmMs"] >= 0 for v in report["actions"]))
                self.assertEqual(suite.run_cli.call_count, 6)


@unittest.skipUnless(HAS_PLAYWRIGHT, "Web acceptance requires Playwright")
class BlurNoticeTests(unittest.TestCase):
    def test_only_a_visible_skip_notice_is_evidence_and_restoration_clears_it(self):
        skipped = "WebGPU is unavailable. Content blur was skipped on 1 layer."
        fallback = "WebGPU is unavailable."
        for step, text, visible, valid in (
            ("omitted", skipped, True, True), ("omitted", skipped, False, False),
            ("omitted", "Content blur was skipped on 2 layers.", True, False),
            ("restored", "Frame details are unavailable.", True, False),
            ("omitted", fallback, True, False), ("restored", fallback, True, True),
            ("restored", "", False, True), ("restored", skipped, False, False),
        ):
            with self.subTest(step=step, text=text, visible=visible):
                page = Mock()
                note = page.locator.return_value
                note.inner_text.side_effect = ["gen-2", "8"]
                note.text_content.return_value = text
                note.is_visible.return_value = visible
                stats = {"generation": 2, "revision": 8}
                if valid:
                    self.assertEqual(runner.blur_notice(page, Path("results"), step, stats), text)
                    page.screenshot.assert_called_once_with(path=Path(f"results/blur-{step}-hud.png"))
                    page.keyboard.press.assert_called_once_with("Escape")
                else:
                    with self.assertRaisesRegex(AssertionError, "blur notice"):
                        runner.blur_notice(page, Path("results"), step, stats)

    def test_hud_must_belong_to_the_measured_scene(self):
        for shown in (["gen-1", "8"], ["gen-2", "7"]):
            page = Mock()
            page.locator.return_value.inner_text.side_effect = shown
            page.locator.return_value.text_content.return_value = "Content blur was skipped on 1 layer."
            with self.subTest(shown=shown), self.assertRaisesRegex(AssertionError, "generation or revision"):
                runner.blur_notice(page, Path("results"), "omitted", {"generation": 2, "revision": 8})


@unittest.skipUnless(HAS_PLAYWRIGHT, "Web acceptance requires Playwright")
class PreviewScaleTests(unittest.TestCase):
    def test_only_firefox_with_explicit_scale_gets_a_profile_preference(self):
        for engine in ("chromium", "firefox", "webkit"):
            for scale in (None, 1, 2):
                with self.subTest(engine=engine, scale=scale):
                    args = SimpleNamespace(browser=engine, hud_targets=scale, executable="/test/browser")
                    pw = Mock()
                    runner.launch_browser(pw, args)
                    expected = {"executable_path": args.executable}
                    if engine == "firefox" and scale:
                        expected["firefox_user_prefs"] = {"layout.css.devPixelsPerPx": f"{scale}.0"}
                    getattr(pw, engine).launch.assert_called_once_with(**expected)

    def sample(self, ratio, pixels, contrast=5):
        page = Mock()
        page.evaluate.return_value = ratio
        target = page.get_by_label.return_value
        target.bounding_box.return_value = {"width": 136.25, "height": 23.5}
        target.screenshot.side_effect = lambda *, path, scale: Image.new("RGB", pixels).save(path)
        with TemporaryDirectory() as root, patch.object(runner, "field_contrast", return_value=contrast):
            args = SimpleNamespace(out=Path(root), hud_targets=2)
            return runner.target_sample(page, args, {}, "initial")

    def test_css_capture_cannot_replace_device_pixels_even_if_ratio_is_correct(self):
        for ratio, size in ((1, (136, 23)), (2, (136, 47)), (2, (273, 23)), (2, (136, 23))):
            with self.subTest(size=size), self.assertRaises(AssertionError):
                self.sample(ratio, size)

    def test_fractional_edges_are_rounded_without_waiving_contrast(self):
        self.assertEqual(self.sample(2, (273, 47))["pixels"], [273, 47])
        with self.assertRaisesRegex(AssertionError, "contrast"):
            self.sample(2, (273, 47), contrast=4.49)
