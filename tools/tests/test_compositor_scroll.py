"""Exercise the boundary where the blur leaves and both blend modes enter the viewport."""
from copy import deepcopy
from importlib import import_module
from importlib.util import find_spec
from io import BytesIO
import hashlib
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, patch

from PIL import Image, ImageDraw

with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1] / "e2e"), *sys.path]):
    x11 = import_module("run-xvfb-e2e")


def box(x, y, width=112, height=48):
    return dict(x=x, y=y, width=width, height=height, coordinateSpace="window-logical", scaleFactor=1)


def stats(frame, content):
    return dict(backend="rune", revision=5, generation=1, drawn_frames=frame,
                drawn_content_blur_nodes=content, drawn_backdrop_blur_nodes=1, drawn_group_opacity_nodes=3,
                render_path=dict(renderer="gpu", tier="software_gpu", omitted_content_blurs=0, cpu_content_blurs=0))


class RecordedScroll(unittest.TestCase):
    def test_software_gpu_roundtrip(self):
        root = Path(__file__).resolve().parents[2] / "docs/evidence/rune-linux-2026-12-28/scroll"
        report = json.loads((root / "trials.json").read_text(encoding="utf-8"))
        sample = report["sample"]
        hashes = report["pngSha256"]["gpu"]
        initial = root / "initial.png"
        self.assertEqual(hashlib.sha256(initial.read_bytes()).hexdigest(), hashes["compositor.png"])
        self.assertEqual(hashes["returned.png"], hashes["compositor.png"])
        previous = sample["stats"]
        self.assertEqual(len(sample["legs"]), 2)
        for leg, image, returning in zip(sample["legs"], (root / "scrolled.png", initial), (False, True)):
            expected = "returned.png" if returning else "scrolled.png"
            self.assertEqual(hashlib.sha256(image.read_bytes()).hexdigest(), hashes[expected])
            self.assertEqual(leg["stats"]["render_path"]["tier"], "SoftwareGpu")
            proof = x11.check_scroll_frame(sample["view"], leg["view"], previous, leg["stats"],
                                           "gpu", image, returning=returning)
            self.assertIs(proof["gpu_blur_culled"], not returning)
            self.assertEqual(proof["translation_y"], 0 if returning else -115)
            self.assertEqual(json.loads(json.dumps(proof["samples"])), leg["samples"])
            previous = leg["stats"]


class ScrollFrame(unittest.TestCase):
    def setUp(self):
        self.start = dict(viewport=box(14, 131.5, 932, 496.5), **{
            "content-blur-auto": box(158, 198.5), "crisp-sibling": box(30, 198.5),
            "opacity-group": box(158, 277.5), "backdrop-stage": box(30, 277.5),
            "transform-stage": box(30, 459, 240, 136), "blend-stage": None})
        self.end = deepcopy(self.start)
        for name in ("transform-stage", "opacity-group", "backdrop-stage"):
            self.end[name]["y"] -= 115
        self.end.update({"content-blur-auto": None, "crisp-sibling": None, "blend-stage": box(30, 550, 220, 62)})
        self.image = Image.new("RGB", (960, 680))
        draw = ImageDraw.Draw(self.image)
        draw.rectangle((30, 550, 139, 611), "#80ff00")
        draw.rectangle((140, 550, 249, 611), "#800080")
        draw.rectangle((44, 558, 125, 603), (64, 128, 0))
        draw.rectangle((154, 558, 235, 603), (192, 128, 128))

    def leg(self, before=None, after=None, *, returning=False, requested="gpu"):
        capture = BytesIO()
        self.image.save(capture, "PNG")
        return x11.check_scroll_frame(self.start, self.end, before or stats(15, 3), after or stats(17, 0),
                                      requested, capture, returning=returning)

    def test_exact_boundary_needs_proof_and_does_not_relax_initial_frame(self):
        for request in ("gpu", "auto"):
            with self.assertRaises(AssertionError):
                x11.verify_compositor(stats(17, 0), request)
            proof = self.leg(requested=request)
            self.assertTrue(proof["gpu_blur_culled"])
            self.assertEqual(proof["translation_y"], -115)
            self.assertEqual(proof["samples"]["multiply"], (64, 128, 0))
            self.assertEqual(proof["samples"]["screen"], (192, 128, 128))
        with self.assertRaises(AssertionError):
            self.leg(requested="cpu")
        with self.assertRaises(AssertionError):
            self.leg(returning=True)

    def test_a_half_pixel_visible_or_missing_geometry_is_not_clipped(self):
        for name, key, value in (("content-blur-auto", "y", 199), ("crisp-sibling", "height", 48.5),
                                 ("viewport", "y", 132), ("transform-stage", "x", 31),
                                 ("backdrop-stage", "y", 163), ("opacity-group", "height", 47),
                                 ("blend-stage", "y", 600), ("blend-stage", "height", 20)):
            with self.subTest(name=name, key=key), self.assertRaises(AssertionError):
                with patch.dict((self.start if name in ("content-blur-auto", "crisp-sibling") else self.end)[name],
                                {key: value}):
                    self.leg()
        for name in self.end:
            with self.subTest(name=name), self.assertRaises(AssertionError):
                with patch.dict(self.end, {name: self.start[name] if self.end[name] is None else None}):
                    self.leg()

    def test_missing_blend_bounds_require_a_fully_clipped_start(self):
        # After a 115px scroll the blend stage is at y=550. Its original
        # top therefore touches a viewport ending at y=665.
        for view in (self.start, self.end):
            view["viewport"]["height"] = 533.5
        self.assertEqual(self.leg()["translation_y"], -115)
        # Only the viewport changes. All final bounds and pixels still fit,
        # but half a logical pixel of the initial layer is now visible.
        for view in (self.start, self.end):
            view["viewport"]["height"] += 0.5
        with self.assertRaises(AssertionError):
            self.leg()

    def test_rejects_stale_frames_renderer_mismatch_and_dropped_effects(self):
        baseline = stats(17, 0)
        for field, value in (("revision", 6), ("generation", 2), ("drawn_frames", 15),
                             ("drawn_backdrop_blur_nodes", 0), ("drawn_group_opacity_nodes", 0),
                             ("drawn_content_blur_nodes", False), ("drawn_content_blur_nodes", -1)):
            with self.subTest(field=field), self.assertRaises(AssertionError):
                self.leg(after={**baseline, field: value})
        for item in (dict(omitted_content_blurs=1), dict(cpu_content_blurs=1), dict(renderer="cpu")):
            with self.subTest(path=item), self.assertRaises(AssertionError):
                self.leg(after=dict(baseline, render_path={**baseline["render_path"], **item}))

    def test_plain_fills_in_either_blended_area_fail(self):
        for left in (44, 154):
            original = self.image.copy()
            ImageDraw.Draw(self.image).rectangle((left, 558, left + 81, 603), "#808080")
            with self.subTest(left=left), self.assertRaises(AssertionError):
                self.leg()
            self.image = original

    def test_a_return_needs_the_actual_effects_and_a_fresh_frame(self):
        root = Path(__file__).resolve().parents[2] / "docs/evidence/rune-linux-2026-12-19/effects"
        outbound = self.end["blend-stage"]
        self.start.update(json.loads((root / "gpu.json").read_text())["boxes"])
        self.end = deepcopy(self.start)
        with self.assertRaises(AssertionError):
            self.leg(stats(17, 0), stats(19, 3), returning=True)
        with Image.open(root / "gpu-after.png") as frame:
            self.image = frame.copy()
        self.assertFalse(self.leg(stats(17, 0), stats(19, 3), returning=True)["gpu_blur_culled"])
        for invalid in (stats(17, 3), stats(19, 0)):
            with self.assertRaises(AssertionError):
                self.leg(stats(17, 0), invalid, returning=True)
        # The sibling effects alone cannot prove the last card left the viewport.
        self.end["blend-stage"] = outbound
        with self.assertRaises(AssertionError):
            self.leg(stats(17, 0), stats(19, 3), returning=True)

    def test_receipt_must_name_the_viewport_and_a_new_frame_confirmed_by_both_stages(self):
        outcome = dict(frameId="frame-16", sceneRevision=5, frameChanged=True, eventDispatched=True,
                       requestedTarget="showcase-scroll-body", routedPublicId="showcase-scroll-body")
        stage = dict(status="complete", scene_revision=5, frame_id="frame-16")
        stages = dict(LayoutComplete=stage.copy(), FrameComplete=stage.copy())
        receipt = dict(overall_ok=True, stages=stages)
        data = dict(frameId="frame-16", sceneRevision=5, outcome=outcome, receipt=receipt)

        def confirm():
            return x11.check_scroll_receipt(data, stats(15, 3), stats(17, 0))

        self.assertEqual(confirm(), "frame-16")
        for target, changes in (
            (receipt, dict(overall_ok=False)), (outcome, dict(eventDispatched=False)),
            (outcome, dict(routedPublicId="other")), (outcome, dict(requestedTarget="other")),
            (outcome, dict(frameChanged=False)), (outcome, dict(sceneRevision=4)),
            (data, dict(frameId="frame-18")), (data, dict(sceneRevision=4)),
            (stages["FrameComplete"], dict(status="pending")),
            (stages["LayoutComplete"], dict(frame_id="frame-17")),
        ):
            with self.subTest(changes=changes), self.assertRaises((AssertionError, ValueError)):
                with patch.dict(target, changes):
                    confirm()
        for frame in ("frame-15", "frame-18", "web-frame-16"):
            with self.subTest(frame=frame), self.assertRaises((AssertionError, ValueError)):
                data["frameId"] = outcome["frameId"] = frame
                for value in stages.values():
                    value["frame_id"] = frame
                confirm()

    def test_no_bounds_is_distinct_from_an_absent_or_stale_match(self):
        def query(name, **extra):
            key = "viewport" if name == "showcase-scroll-body" else name.removeprefix("compositor-")
            row = {"id": name}
            if self.end[key] is not None:
                row["bounds"] = self.end[key]
            return dict(dict(matches=[row], totalMatches=1, sceneRevision=5, renderedSceneRevision=5,
                             boundsConsistent=True, truncated=False), **extra)
        self.assertEqual(x11.read_scroll_view(query, 5), self.end)
        for bad in (dict(matches=[]), dict(matches=[dict(id="other")]), dict(totalMatches=2),
                    dict(boundsConsistent=False), dict(sceneRevision=4), dict(renderedSceneRevision=4),
                    dict(truncated=True)):
            with self.subTest(bad=bad), self.assertRaises(AssertionError):
                x11.read_scroll_view(lambda name: query(name, **bad), 5)
        for key, value in (("width", 0), ("height", True), ("x", float("nan")),
                           ("y", float("inf")), ("scaleFactor", 2), ("coordinateSpace", "physical")):
            with self.subTest(key=key), self.assertRaises(AssertionError):
                with patch.dict(self.end["viewport"], {key: value}):
                    x11.read_scroll_view(query, 5)


@unittest.skipUnless(find_spec("playwright"), "Preview acceptance requires Playwright")
class PreviewWheelTests(unittest.TestCase):
    """Drive the real measure_wheel verifier with isolated public CLI replies."""

    def setUp(self):
        e2e = str(Path(__file__).resolve().parents[1] / "e2e")
        with patch.object(sys, "path", [e2e, *sys.path]):
            self.runner = import_module("run-web-rendering")
        self.ready = Path(self.enterContext(TemporaryDirectory())) / "ready.json"
        self.body = "showcase-scroll-body"
        self.bounds = box(12, 120, 1220, 800)
        self.offset = 24
        self.original = self.view(8, 0)
        self.browser = self.view(11, 195)
        self.restored = self.view(14, 0)
        self.edge = self.view(17, 0)
        self.down = self.view(20, 150)
        self.up_action = self.action(13, self.body)
        self.down_action = self.action(19, None)
        self.error = dict(code="HOST_ACTION_FAILED", message="NODE_NOT_ACTIONABLE: wheel did not move")

    def view(self, frame, y):
        return dict(frame=frame, node=7, generation=3, revision=9, origin=1000,
                    y=y, buttonY=390 - y, bounds=self.bounds.copy())

    def action(self, frame, requested):
        identity = f"web-frame-{self.offset + frame}"
        stage = dict(status="complete", scene_revision=9, frame_id=identity)
        stages = dict(LayoutComplete=stage.copy(), FrameComplete=stage.copy())
        outcome = dict(route="host_input", requestedTarget=requested, routedPublicId=self.body,
                       routedNodeId=7, resolvedPoint=[13, 520], listenerInvoked=False, eventDispatched=True,
                       sceneRevision=9, frameChanged=True, frameId=identity)
        return dict(frameId=identity, sceneRevision=9, outcome=outcome, receipt=dict(overall_ok=True, stages=stages))

    def measure(self):
        page = Mock()
        page.evaluate.side_effect = deepcopy([self.original, self.browser, self.restored, self.edge, self.down])
        rejected = dict(ok=False, method="host.input", error=self.error)
        batch = dict(allOk=False, executedSteps=1, receipts=[rejected])
        replies = [{}, {"data": self.up_action}, {"data": batch}, {"data": self.down_action}]
        report = dict(initial=dict(pageFrameOffset=self.offset), compositor=dict(pageFrameOffset=self.offset))
        with patch.object(self.runner.suite, "run_cli", side_effect=replies) as cli:
            self.runner.measure_wheel(page, self.ready, "cli", report)
        self.assertEqual(cli.call_count, 4)
        page.mouse.wheel.assert_called_once_with(0, 195)
        return report["wheel"]

    def test_clamped_movement_and_stationary_edge_with_and_without_a_new_frame(self):
        for frame in (14, 17):
            with self.subTest(frame=frame), patch.dict(self.edge, frame=frame):
                result = self.measure()
                self.assertEqual(result["up"]["frameId"], "web-frame-37")
                self.assertEqual(result["edge"], "NODE_NOT_ACTIONABLE")
                self.assertEqual(result["down"]["y"], 150)
                self.assertNotIn("origin", result["initial"])

    def test_the_edge_read_is_the_baseline_for_the_next_command(self):
        for frame in (16, 17, 21):
            self.down_action = self.action(frame, None)
            with self.subTest(frame=frame), self.assertRaises((AssertionError, ValueError)):
                self.measure()

    def test_edge_cannot_change_page_scene_viewport_or_content(self):
        for changes in (dict(frame=13), dict(node=9), dict(generation=4), dict(origin=2000),
                        dict(revision=10), dict(buttonY=395), dict(bounds=dict(self.bounds, x=13))):
            with self.subTest(changes=changes), patch.dict(self.edge, changes), self.assertRaises(AssertionError):
                self.measure()

    def test_scroll_receipts_must_prove_the_routed_point_and_both_completed_stages(self):
        receipt = self.up_action["receipt"]
        outcome = self.up_action["outcome"]
        for part, changes in (
            (self.up_action, dict(frameId="web-frame-36")), (receipt, dict(overall_ok=False)),
            (receipt["stages"]["LayoutComplete"], dict(frame_id="web-frame-35")),
            (receipt["stages"]["FrameComplete"], dict(status="pending")),
            (outcome, dict(resolvedPoint=[2, 2])), (outcome, dict(routedNodeId=9)),
            (self.down_action["outcome"], dict(requestedTarget=self.body)),
            (outcome, dict(listenerInvoked=True)), (self.down, dict(revision=10)),
            (self.error, dict(code="HOST_ACTION_EXPIRED")), (self.error, dict(code="HOST_ACTION_RESULT_UNKNOWN")),
        ):
            with self.subTest(changes=changes), patch.dict(part, changes), self.assertRaises((AssertionError, ValueError)):
                self.measure()

    def test_missing_or_inconsistent_offsets_stop_before_input(self):
        for first, later in ((None, None), (-1, -1), (True, True), (0, False), (0, 24)):
            report = dict(initial=dict(pageFrameOffset=first), compositor=dict(pageFrameOffset=later))
            with self.subTest(first=first, later=later), patch.object(self.runner.suite, "run_cli") as cli:
                with self.assertRaisesRegex(AssertionError, "frame offset"):
                    self.runner.measure_wheel(Mock(), self.ready, "cli", report)
                cli.assert_not_called()

    def test_first_page_wheel_and_one_physical_pixel_tolerance(self):
        self.offset = 0
        self.up_action = self.action(13, self.body)
        self.down_action = self.action(19, None)
        for view in (self.original, self.browser, self.restored, self.edge, self.down):
            view["bounds"]["scaleFactor"] = 2
        self.down["buttonY"] += .5
        self.assertEqual(self.measure()["down"]["frameId"], "web-frame-19")
        self.down["buttonY"] += .01
        with self.assertRaisesRegex(AssertionError, "offset and content"):
            self.measure()

    def nested(self, *, fault=None):
        with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1] / "e2e"), *sys.path]):
            nested = import_module("web_nested_scroll")
        page = Mock()
        self.body = nested.INNER
        views, replies, states, frames = [], [], [], []
        for index in range(3):
            origin = 1000 + index
            views.append(origin)
            self.offset = 22 * index
            boot = dict(workerBooted=True, firstInteractiveMs=1000, pageBootId=f"private-{index}")
            # On reload the bridge may return the preceding page while WASM initializes.
            if index:
                states.append(states[-1])
            states.extend([dict(browserReports=boot, nodeCount=44),
                           dict(browserReports=boot.copy(), frameSeq=self.offset + 22)])
            frames.extend([dict(pageFrameOffset=self.offset), dict(pageFrameOffset=self.offset)])
            for frame, offset in ((8, 0), (11, 32), (14, 0), (17, 0), (20, 32)):
                view = self.view(frame, offset)
                view.update(origin=origin, x=0, rowY=view.pop("buttonY"), firstVisible=not offset,
                            lastVisible=bool(offset), outer=dict(node=1, offset=[0, 0], anchorY=144))
                views.append(view)
            denied = dict(ok=False, method="host.input", error=self.error)
            replies.extend([{}, {}, dict(data=self.action(13, self.body)),
                            dict(data=dict(allOk=False, receipts=[denied])),
                            dict(data=self.action(19, None))])
        if fault:
            fault(views, states, frames, replies)
        report = {}
        page.evaluate.side_effect = views
        with (patch.object(self.runner.suite, "run_cli", side_effect=replies),
              patch.object(self.runner.suite, "wait_bounds"),
              patch.object(nested, "read_startup_state", side_effect=states) as reads):
            nested.measure_nested(page, self.ready, "cli", report, Mock(side_effect=frames),
                                  self.runner.wheel_sequence)
        self.assertEqual(page.reload.call_count, 2)
        self.assertEqual(reads.call_count, 8)
        self.assertEqual(page.mouse.wheel.call_count, 3)
        return report

    def test_nested_wheel_uses_each_new_page_and_same_parent(self):
        report = self.nested()
        self.assertEqual(report["result"], "nested_scroll_verified")
        self.assertEqual([p["wheel"]["down"]["frameId"] for p in report["pages"]],
                         ["web-frame-19", "web-frame-41", "web-frame-63"])
        self.assertNotIn("private-", json.dumps(report))
        self.assertNotIn("origin", json.dumps(report))

    def test_nested_wheel_rejects_stale_pages_and_wrong_viewports(self):
        for name, fault in {
            "repeated document": lambda v, s, f, r: v.__setitem__(12, v[0]),
            "mid-gesture reload": lambda v, s, f, r: v[-2].update(origin=1000),
            "old final boot": lambda v, s, f, r: s[-1]["browserReports"].update(pageBootId="private-0"),
            "old bridge": lambda v, s, f, r: f[2].update(pageFrameOffset=21),
            "drift": lambda v, s, f, r: f[-1].update(pageFrameOffset=45),
            "stale final paint": lambda v, s, f, r: s[-1].update(frameSeq=63),
            "outer offset": lambda v, s, f, r: v[2]["outer"].update(offset=[0, 1]),
            "outer content moved": lambda v, s, f, r: v[2]["outer"].update(anchorY=143),
            "last row absent": lambda v, s, f, r: v[2].update(lastVisible=False),
            "row stationary": lambda v, s, f, r: v[2].update(rowY=390),
            "wrong endpoint": lambda v, s, f, r: v[-1].update(y=31, rowY=359),
            "wrong routing": lambda v, s, f, r: r[2]["data"]["outcome"].update(routedPublicId="showcase-scroll-body"),
        }.items():
            with self.subTest(name), self.assertRaises(AssertionError):
                self.nested(fault=fault)

    def test_nested_wheel_rejects_a_late_observation(self):
        with patch.object(self.runner, "time") as clock:
            clock.monotonic.side_effect = [10, 15.0001]
            with self.assertRaisesRegex(AssertionError, "exceeded 5 seconds"):
                self.nested()

    def test_missing_layout_and_old_binding_do_not_prove_scroll(self):
        del self.up_action["receipt"]["stages"]["LayoutComplete"]
        with self.assertRaisesRegex(AssertionError, "LayoutComplete"):
            self.measure()
        code = "UNSUPPORTED_CAPABILITY"
        error = dict(code=code, message=f"{code}: old binding")
        denied = dict(ok=False, method="host.input", error=error)
        reply = dict(data=dict(allOk=False, receipts=[denied]))
        with patch.object(self.runner.suite, "run_cli", return_value=reply):
            self.runner.rejected_wheel("cli", self.ready, {}, code)
            error["code"] = "HOST_ACTION_FAILED"
            with self.assertRaisesRegex(AssertionError, "rejected wheel"):
                self.runner.rejected_wheel("cli", self.ready, {}, code)
