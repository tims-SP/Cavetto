"""Verify Preview startup inputs and cold and warm interaction receipts."""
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


HAS_PLAYWRIGHT = importlib.util.find_spec("playwright") is not None
if HAS_PLAYWRIGHT:
    e2e = Path(__file__).resolve().parents[1] / "e2e"
    with patch.object(sys, "path", [str(e2e), *sys.path]):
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

    def test_report_identifies_runner_and_staged_assets_and_rejects_changed_bytes(self):
        self.build(self.default)
        for name in importlib.import_module("package_core").WEB_ASSETS:
            (self.kit / "platforms/web" / ("cavetto-" + name)).write_bytes(b"asset")
        pkg = self.kit / "pkg"
        for name in ("cavetto_rune_web_host.js", "Inter-Regular.ttf", "Inter-Medium.ttf", "Inter-SemiBold.ttf"):
            (pkg / name).write_bytes(b"asset")
        snippet = pkg / "snippets/rune-123/browser.js"
        snippet.parent.mkdir(parents=True)
        snippet.write_bytes(b"asset")
        args = SimpleNamespace(kit=self.kit, bundle=None, out=self.output, executable="mock")

        def observe(page, ready, cli, previous, report, deadline):
            report["overlapMs"] = 1
            if previous:
                snippet.write_bytes(b"updated")
            return "private-page"

        with patch.object(startup, "control_env", return_value={}), patch.object(startup, "running"), \
                patch.object(startup.suite, "await_descriptor", return_value={"web_url": "about:blank"}), \
                patch.object(startup, "sync_playwright") as driver, patch.object(startup, "measure", observe):
            driver.return_value.__enter__.return_value.chromium.launch.return_value.version = "fixture"
            with self.assertRaisesRegex(AssertionError, "inputs changed"):
                startup.check(args)
        raw = (self.output / "report.json").read_text()
        report = json.loads(raw)
        self.assertEqual(report["scripts"]["run-preview-startup.py"], startup.sha256(Path(startup.__file__)))
        for key in ("cavetto-web-runtime.html", "cavetto-spidermonkey-worker.js",
                    "cavetto_rune_web_host.js", "Inter-Regular.ttf", "pkg/snippets/rune-123/browser.js"):
            self.assertEqual(report["inputs"][key], hashlib.sha256(b"asset").hexdigest())
        self.assertNotIn(str(self.kit), raw)
        self.assertNotIn("private-page", raw)
        self.assertEqual(report["failure"]["stage"], "verify inputs")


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

    def test_interactive_frame_and_revision_must_be_integers_at_least_as_new_as_content(self):
        for frame, revision in ((3, 1), (3, 2.0), (3, True), (3, "2"), (1, 2), (2.0, 2)):
            page, report = Mock(), {}
            state = self.state(firstContentFrame={"frameSeq": 2, "revision": 2})
            page.evaluate.side_effect = [dict(state, frameSeq=frame, sceneRevision=revision), []]
            with self.subTest(frame=frame, revision=revision):
                with self.assertRaisesRegex(AssertionError, "interactive"):
                    startup.measure(page, None, None, None, report, float("inf"))
                self.assertEqual(report["stage"], "first interactive frame")
                page.evaluate.assert_called_once()

    def test_state_request_cannot_outlive_boot_deadline(self):
        clock = SimpleNamespace(now=119.5)
        page, report = Mock(), {}

        def stalled(*args):
            clock.now = 121
            return self.state()

        page.evaluate.side_effect = stalled
        with patch.object(startup.time, "monotonic", lambda: clock.now), \
                self.assertRaisesRegex(TimeoutError, "startup state"):
            startup.measure(page, None, None, None, report, 120)
        page.evaluate.assert_called_once()
        script, remaining = page.evaluate.call_args.args
        self.assertEqual(remaining, 500)
        self.assertIn("AbortSignal.timeout", script)
        self.assertEqual(report["stage"], "startup state")

    def test_state_failures_are_classified_without_recording_private_payloads(self):
        for state, error, reason in (
            ({"fetchFailure": "timeout"}, TimeoutError, "startup state"),
            ({"fetchFailure": "unavailable"}, RuntimeError, "unavailable"),
            ({"fetchFailure": "http", "status": 503}, RuntimeError, "unavailable"),
            ({**self.state("private-page"), "hostErrors": [{"message": "private-detail"}]},
             AssertionError, "Host error"),
        ):
            page, report = Mock(), {}
            page.evaluate.return_value = state
            with self.subTest(reason=reason):
                with self.assertRaisesRegex(error, reason) as raised:
                    startup.measure(page, None, None, None, report, float("inf"))
                self.assertNotIn("private", str(raised.exception) + json.dumps(report))
                page.evaluate.assert_called_once()
                if "status" in state:
                    self.assertEqual(report["httpStatus"], 503)
                if "hostErrors" in state:
                    self.assertEqual(report["hostErrorCount"], 1)

    def test_slider_and_panel_each_require_a_new_confirmed_frame_and_revision(self):
        assets = [dict(path=path, start=1, end=3, bytes=1) for path in (
            "/bridge/source", "/pkg/cavetto_rune_web_host_bg.wasm", "/pkg/cavetto_spidermonkey.wasm")]
        for index, stale in ((0, "frame"), (0, "reload"), (0, "revision"), (4, "frame"),
                             (4, "revision"), (2, "revision"), (4, "pending")):
            page, report = Mock(), {}
            offset = 24 if stale == "reload" else 0
            boot = self.state()
            boot["frameSeq"] += offset
            page.evaluate.side_effect = [boot, assets, self.state()]
            calls = [None]  # Acquire the controller before sending input.
            for i, name in enumerate(startup.INPUTS):
                pending = i == index and stale == "pending"
                frame = offset + i + 4 - int(i == index and stale in ("frame", "reload", "pending"))
                revision = i + 2 - int(i == index and stale == "revision")
                outcome = dict(route="host_input", eventDispatched=True, listenerInvoked=True,
                               routedPublicId=name, sceneRevision=revision, frameId=f"web-frame-{frame}",
                               frameChanged=not pending)
                receipt = dict(status="pending" if pending else "complete", scene_revision=revision,
                               frame_id=None if pending else outcome["frameId"])
                stages = dict(LayoutComplete=receipt, FrameComplete=receipt)
                calls.append(dict(data=dict(outcome=outcome, receipt=dict(stages=stages))))
                if pending:
                    calls.append(dict(data=dict(backend="rune", generation=1, revision=revision, drawn_frames=8)))
            with self.subTest(index=index, stale=stale), \
                    patch.object(startup.suite, "wait_bounds", return_value={"observedRevision": revision}), \
                    patch.object(startup.suite, "query_node", return_value={"value": 70}), \
                    patch.object(startup.suite, "run_cli", side_effect=calls) as cli:
                if index == 2 or stale == "pending":
                    self.assertEqual(startup.measure(page, None, None, None, report, float("inf")), "new")
                else:
                    with self.assertRaisesRegex(AssertionError, startup.INPUTS[index]):
                        startup.measure(page, None, None, None, report, float("inf"))
                    self.assertEqual(cli.call_count, index + 2)

    def test_warm_boot_and_five_actions_must_belong_to_one_page(self):
        assets = [dict(path=path, start=1, end=3, bytes=1) for path in (
            "/bridge/source", "/pkg/cavetto_rune_web_host_bg.wasm", "/pkg/cavetto_spidermonkey.wasm")]
        for last in ("new", "another"):
            page, suite, report = Mock(), Mock(), {}
            boot = self.state(spiderMonkeyBoot={"waitForPaintMs": 5, "identity": "private"})
            boot["browserReports"]["firstContentFrame"]["identity"] = "private"
            page.evaluate.side_effect = [self.state("old"), boot, assets, self.state(last)]
            suite.run_cli.side_effect = [None] + [
                dict(data=dict(outcome=dict(route="host_input", eventDispatched=True, listenerInvoked=True,
                                            routedPublicId=name, sceneRevision=i, frameId=f"web-frame-{i + 1}",
                                            frameChanged=True), receipt=dict(stages=[])))
                for i, name in enumerate(startup.INPUTS, 3)]
            suite.uikit_frame.side_effect = range(4, 9)
            suite.query_node.return_value = {"value": 70}
            suite.wait_bounds.return_value = {"observedRevision": 7}
            with self.subTest(last=last), patch.object(startup, "suite", suite):
                if last == "another":
                    with self.assertRaisesRegex(AssertionError, "startup"):
                        startup.measure(page, None, None, "old", report, float("inf"))
                else:
                    self.assertEqual(startup.measure(page, None, None, "old", report, float("inf")), "new")
                self.assertEqual(report["pageBootSha256"], hashlib.sha256(b"new").hexdigest())
                self.assertNotIn("pageBootId", report)
                self.assertNotIn("private", json.dumps(report))
                self.assertEqual([v["target"] for v in report["actions"]], list(startup.INPUTS))
                self.assertTrue(all(v["frameConfirmMs"] >= 0 for v in report["actions"]))
                self.assertEqual(suite.run_cli.call_count, 6)
