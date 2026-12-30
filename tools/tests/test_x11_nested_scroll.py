"""Offline controls for the opt-in X11 nested wheel test. No real Host is started."""
from contextlib import redirect_stderr
from copy import deepcopy
from importlib import import_module
from io import StringIO
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1] / "e2e"), *sys.path]):
    driver = import_module("run-xvfb-e2e")

INNER = "showcase-scrollarea"


def snapshot(frame=15, bottom=False):
    def box(y, height=16):
        return dict(coordinateSpace="window-logical", scaleFactor=1, x=20, y=y, width=300, height=height)
    rows = [{"id": str(i), "children": []} for i in range(4)]
    for i, y in enumerate((200, 223.5, 247, 270.5)):
        if (i != 0 or not bottom) and (i != 3 or bottom):
            rows[i]["bounds"] = box(y - (32 if bottom else 0), 17.5)
    area = dict(id=INNER, instanceId="scene:33:rev:2", bounds=box(200, 56),
                children=[dict(id="column", children=rows)])
    anchor = dict(id="showcase-command-trigger", bounds=box(170), children=[])
    root = dict(id="showcase-scroll-body", instanceId="scene:6:rev:2", bounds=box(120, 400),
                children=[anchor, area])
    meta = dict(generation_id="gen-1", frame_seq=frame, frame_id=f"frame-{frame}", truncated=False,
                bounds_consistent=True, logical_scene_revision=2, rendered_scene_revision=2)
    return dict(observation=meta, gcp=dict(root=root), frameId=meta["frame_id"], boundsConsistent=True,
                sceneRevision=2, renderedSceneRevision=2, logicalSceneRevision=2)


def receipt(target=None):
    outcome = dict(route="host_input", requestedTarget=target, resolvedPoint=[21, 228],
                   routedNodeId=33, routedPublicId=INNER, eventDispatched=True, listenerInvoked=False,
                   sceneRevision=2, frameId="frame-16", frameChanged=True)
    stages = {key: dict(scene_revision=2, frame_id="frame-16", status="complete")
              for key in ("LayoutComplete", "FrameComplete")}
    return dict(sceneRevision=2, frameId="frame-16", outcome=outcome, receipt=dict(overall_ok=True, stages=stages))


class Nested(unittest.TestCase):
    def test_opt_in_only(self):
        with TemporaryDirectory() as out, patch.object(driver, "run_single") as run:
            args = ["xvfb", "--framework", "uikit", "--out-dir", out]
            with patch.object(sys, "argv", args):
                driver.main()
            self.assertEqual(run.call_args.args[4], "full")
            with patch.object(sys, "argv", args + ["--mode", "nested-scroll"]):
                driver.main()
            self.assertEqual(run.call_args.args[4], "nested-scroll")
            with redirect_stderr(StringIO()):
                for extra in (["--all"], ["--framework", "solid"], ["--framework", "redux"]):
                    with self.assertRaises(SystemExit), patch.object(sys, "argv", args + ["--mode", "nested-scroll", *extra]):
                        driver.main()
            self.assertEqual(run.call_count, 2)

    def test_painted_generation_and_stable_routing(self):
        from x11_nested_scroll import position, confirm
        top, bottom = position(snapshot(), 1), position(snapshot(17, True), 1)
        self.assertEqual(confirm("down", top, bottom, receipt()), "frame-16")
        self.assertEqual(confirm("up", dict(bottom, frame=15), dict(top, frame=17), receipt(INNER)), "frame-16")
        for bad in [dict(bottom, frame=15), dict(bottom, generation=2), dict(bottom, revision=3),
                    dict(bottom, rowY=245), dict(bottom, node=6), dict(bottom, firstVisible=True),
                    dict(bottom, lastVisible=False), dict(bottom, outer=dict(bottom["outer"], anchorY=169))]:
            with self.assertRaises(AssertionError):
                confirm("down", top, bad, receipt())
        for field, value in (("requestedTarget", INNER), ("routedNodeId", 6), ("routedPublicId", "other"),
                             ("resolvedPoint", [22, 228]), ("listenerInvoked", True), ("frameChanged", False)):
            data = receipt()
            data["outcome"][field] = value
            with self.assertRaises(AssertionError):
                confirm("down", top, bottom, data)
        for name in ("LayoutComplete", "FrameComplete"):
            bad = receipt()
            bad["receipt"]["stages"][name]["status"] = "pending"
            with self.assertRaises((ValueError, AssertionError)):
                confirm("down", top, bottom, bad)
        for before, after in [(16, 17), (14, 15)]:
            with self.assertRaises(AssertionError):
                confirm("down", dict(top, frame=before), dict(bottom, frame=after), receipt())

    def test_half_pixel_clip_and_transient_last_row(self):
        from x11_nested_scroll import at_end, position
        start = position(snapshot(), 1)
        end = position(snapshot(20, True), 1)
        start["bounds"]["y"] = 420.5
        start["first"].update(y=421.0, height=17.0)
        start["second"].update(y=444.0, height=17.5)
        start["rowY"] = 467.5
        end["rowY"] = 435.5
        end["last"].update(y=459.0, height=17.5)
        partial = dict(end, rowY=448.578125, last=dict(end["last"], y=472.078125, height=4.921875))
        self.assertFalse(at_end(start, partial))
        self.assertTrue(at_end(start, end))
        self.assertFalse(at_end(start, dict(end, rowY=435.75)))
        self.assertFalse(at_end(start, dict(end, last=dict(end["last"], height=17.0))))
        with self.assertRaises(AssertionError):
            at_end(dict(start, first=dict(start["first"], height=16.5)), end)

    def test_incoherent_or_truncated_scene(self):
        from x11_nested_scroll import position
        for item in (dict(generation_id="gen-2"), dict(frame_seq=14), dict(frame_id="frame-14"),
                     dict(bounds_consistent=False), dict(rendered_scene_revision=1), dict(truncated=True)):
            bad = snapshot()
            bad["observation"].update(item)
            with self.assertRaises(AssertionError):
                position(bad, 1)
        bad = snapshot()
        nodes = bad["gcp"]["root"]["children"]
        nodes.append(deepcopy(nodes[-1]))
        with self.assertRaises((AssertionError, ValueError)):
            position(bad, 1)

    def test_top_edge_needs_exact_refusal_and_unchanged_view(self):
        from x11_nested_scroll import position, confirm
        top = position(snapshot(), 1)
        error = dict(code="HOST_ACTION_FAILED", message="NODE_NOT_ACTIONABLE: scroll would not move the viewport")
        denied = dict(ok=False, error=error)
        self.assertEqual(confirm("edge", top, top, denied), "NODE_NOT_ACTIONABLE")
        for other in (dict(ok=True), dict(error=dict(error, code="HOST_ACTION_RESULT_UNKNOWN")),
                      dict(error=dict(error, message="NODE_NOT_ACTIONABLE: no matching scroll viewport"))):
            with self.assertRaises(AssertionError):
                confirm("edge", top, top, dict(denied, **other))
        for changed in (dict(top, rowY=243), dict(top, frame=14), dict(top, lastVisible=True)):
            with self.assertRaises(AssertionError):
                confirm("edge", top, changed, denied)

    def exercise(self, fault=None):
        from PIL import Image, ImageDraw
        from unittest.mock import Mock
        import json
        import x11_nested_scroll as nested
        work = Path(self.enterContext(TemporaryDirectory()))
        window = Mock(wid="client")
        ticks = 0
        after_wheel = []
        generation = 1
        pending = iter([(15, False), (16, "moving"), (17, True), (18, False), (18, False), (19, True)] * 3)

        def cli(*args, **options):
            nonlocal generation
            if args[0] == "reload":
                generation += 1
                return dict(old_generation=f"gen-{generation - 1}", new_generation=f"gen-{generation}")
            if args[0] == "render":
                return dict(backend="rune", render_path=dict(renderer="cpu", tier="SoftwareCpu"),
                            revision=2, drawn_frames=15, generation=generation)
            if args[0] == "observe":
                self.assertEqual(args, ("observe", "--root-id", "showcase-scroll-body"))
                frame, state = next(pending)
                data = snapshot(frame, state)
                if state == "moving":
                    # In a real X11 draw row three had moved 18.515625 of 32 px.
                    rows = data["gcp"]["root"]["children"][1]["children"][0]["children"]
                    rows[2]["bounds"]["y"] = 247 - 18.515625
                    rows[3]["bounds"].update(y=251.984375, height=4.015625)
                gen = 1 if fault == "old page" else generation
                data["observation"]["generation_id"] = f"gen-{gen}"
                return data
            if args[0] == "act" and args[1] != "tab-collections-btn":
                self.assertLessEqual(options["timeout"], 5)
                if options["edge"]:
                    return dict(ok=False, error=dict(code="HOST_ACTION_FAILED",
                                message="NODE_NOT_ACTIONABLE: scroll would not move the viewport"))
                up = args[1] == INNER
                data = receipt(INNER if up else None)
                frame = "frame-18" if up else "frame-19"
                data["outcome"]["frameId"] = data["frameId"] = frame
                for stage in data["receipt"]["stages"].values():
                    stage["frame_id"] = frame
                return data

        def draw(path):
            nonlocal ticks
            image = Image.new("RGB", (360, 320), "white")
            lower = path.stem.endswith(("wheel", "down")) and fault != "stale pixels"
            y = 215 if lower else 247
            ImageDraw.Draw(image).line((26, y, 70, y), fill="black", width=2)
            image.save(path)
            if fault == "slow wheel" and path.stem.endswith("wheel"):
                ticks += 5.001
            if fault == "clock boundary" and path.stem.endswith("wheel"):
                after_wheel.append(ticks + 4.999)
                ticks += 5.001

        window.screenshot.side_effect = draw
        command = Mock(side_effect=cli)
        with patch.object(nested, "time") as clock:
            clock.monotonic.side_effect = lambda: after_wheel.pop() if after_wheel else ticks
            if fault and fault != "clock boundary":
                with self.assertRaises((TimeoutError, AssertionError)):
                    nested.measure_nested(window, command, "cpu", work)
            else:
                nested.measure_nested(window, command, "cpu", work)
        self.wheels = sum(c.args == ("click", "5") for c in window.command.call_args_list)
        self.gestures = [c.args for c in command.call_args_list if "--action" in c.args]
        return json.loads((work / "nested-scroll.json").read_text())

    def test_one_wheel_and_three_actions_per_generation(self):
        doc = self.exercise()
        self.assertEqual(doc["result"], "nested_scroll_verified")
        self.assertEqual(self.wheels, 3)
        for page in doc["pages"]:
            self.assertEqual(page["views"]["wheel"]["frame"], 17)
            self.assertEqual(page["views"]["wheel"]["rowY"], 215)
        self.assertEqual([p["generation"] for p in doc["pages"]], [1, 2, 3])
        self.assertEqual(self.gestures, [
            ("act", INNER, "--anchor", "left", "--action", "scroll", "--value=1000"),
            ("act", "--point", "21,228.0", "--action", "scroll", "--value=[0,195]"),
            ("act", "--point", "21,228.0", "--action", "scroll", "--value=[0,-195]")] * 3)

    def test_first_failure_is_preserved_without_replay(self):
        for fault in ("old page", "slow wheel", "stale pixels"):
            with self.subTest(fault=fault):
                doc = self.exercise(fault)
                self.assertEqual(doc["result"], "incomplete")
                self.assertEqual(self.wheels, 1)
                self.assertEqual(len(self.gestures), 3 if fault == "old page" else 0)
                self.assertEqual(doc["pages"][-1]["step"], "prepare" if fault == "old page" else "wheel")
                if fault == "slow wheel":
                    self.assertGreater(doc["pages"][0]["wheelMs"]["wheel"], 5000)

    def test_elapsed_and_deadline_use_the_same_end_instant(self):
        report = self.exercise("clock boundary")
        self.assertEqual(report["result"], "nested_scroll_verified")
        for page in report["pages"]:
            self.assertEqual(page["wheelMs"]["wheel"], 4999.0)

    def test_subprocess_diagnostics_do_not_expose_invocation(self):
        from contextlib import nullcontext
        import subprocess
        import traceback
        marker = "private-" + "test-endpoint"
        for mode in ("nested-scroll", "full", "bench"):
            for failure in (subprocess.TimeoutExpired([marker], 5), subprocess.CalledProcessError(1, [marker])):
                with self.subTest(mode=mode, kind=type(failure).__name__), \
                        patch.object(driver, "desktop", return_value=nullcontext({})), \
                        patch.object(driver, "control_env", return_value={}), \
                        patch.object(driver, "run_on_display", side_effect=failure):
                    expected = type(failure)
                    if mode == "nested-scroll":
                        expected = TimeoutError if isinstance(failure, subprocess.TimeoutExpired) else RuntimeError
                    try:
                        driver.run_single("", "", "", "uikit", mode, "debug", False, False, 0, 0, Path("."))
                    except expected:
                        if mode == "nested-scroll":
                            self.assertNotIn(marker, traceback.format_exc())
                    else:
                        self.fail("Process error was swallowed")
