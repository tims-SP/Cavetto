"""Verify that the physical overlay checks reject false close receipts."""
import copy
import importlib
from unittest.mock import Mock, patch
import hashlib
import io
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
import zipfile

from PIL import Image, ImageDraw

from tools.e2e.uikit_anchors import PANELS, run_anchors, verify_press
from tools.verify_core_targets import check_uikit, verify_anchor_frames


def frame(kind, *, outside=False, open_panel=True):
    image = Image.new("RGB", (220, 180), "#272926")
    draw = ImageDraw.Draw(image)
    draw.rectangle((40, 70, 104, 100), fill="#444741")
    if open_panel:
        top = 30 if kind == "tooltip" else 104
        draw.rectangle((40, top, 159, top + 35), fill="#2f312e")
        draw.text((40 if outside else 52, top + 10), "Anchor content", fill="#f4f1ea")
    stream = io.BytesIO()
    image.save(stream, format="PNG")
    stream.seek(0)
    return stream


def proof(kind):
    return {
        "trigger": {"x": 40, "y": 70, "width": 64, "height": 30},
        "panel": {"x": 40, "y": 30 if kind == "tooltip" else 104, "width": 120, "height": 36},
        "gestures": [
            {"dismiss": name, "open_click": [72, 85], "close_click": point,
             "before": i, "opened": i + 1, "closed": i + 2}
            for i, name, point in ((2, "trigger", [72, 85]), (4, "outside", [106, 85]), (6, "Escape", None))
        ],
        "captures": {},
    }


class AnchorTest(unittest.TestCase):
    @staticmethod
    def observation(revision, *boxes, painted=True):
        return dict(sceneRevision=revision, renderedSceneRevision=revision if painted else revision - 1,
                    boundsConsistent=painted, totalMatches=len(boxes), matches=[dict(bounds=b) for b in boxes])

    def test_trigger_and_overlay_are_ordered_by_their_last_painted_reads(self):
        data = proof("tooltip")
        button, panel = data["trigger"], data["panel"]
        old_button = dict(button, x=80)
        observe = self.observation
        reads = [
            observe(2), observe(1, old_button), observe(31, old_button, button, painted=False),
            observe(5, button), observe(4, panel), observe(5, panel), observe(6, panel), observe(7),
            observe(4), observe(7), observe(7, button), observe(8, panel), observe(9),
            observe(9), observe(9, button), observe(10, panel), observe(11),
        ]
        window, query = Mock(), Mock(side_effect=reads)

        def capture(path):
            path.write_bytes(frame("tooltip", open_panel=path.name.endswith("-open.png")).read())
            return path.name

        with TemporaryDirectory() as folder, patch("tools.e2e.uikit_anchors.PANELS", ("tooltip",)), \
                patch("tools.e2e.uikit_anchors.time.sleep"):
            report = run_anchors(window, query, capture, Path(folder))["tooltip"]
        self.assertEqual([v["opened"] for v in report["gestures"]], [6, 8, 10])
        self.assertEqual(report["trigger"], button)
        self.assertEqual(query.call_count, len(reads))
        self.assertEqual(window.click.call_count, 5)
        window.key.assert_called_once_with("Escape")

    def test_each_open_checks_its_anchor_before_dismissal(self):
        observe = self.observation
        for kind in PANELS:
            data = proof(kind)
            button, panel = data["trigger"], data["panel"]

            def capture(path):
                path.write_bytes(frame(kind, open_panel=path.name.endswith("-open.png")).read())
                return path.name

            cases = ((button, dict(panel, width=0)), (button, dict(panel, x=panel["x"] + 35)),
                     (dict(button, y=button["y"] + 2), panel))
            for index, gesture in enumerate(data["gestures"]):
                for bad in cases:
                    with self.subTest(kind=kind, action=gesture["dismiss"], bad=bad), TemporaryDirectory() as folder, \
                            patch("tools.e2e.uikit_anchors.PANELS", (kind,)):
                        reads = []
                        for i, row in enumerate(data["gestures"]):
                            trigger, overlay = bad if i == index else (button, panel)
                            reads.extend([observe(row["before"]), observe(row["before"], trigger),
                                          observe(row["opened"], overlay), observe(row["closed"])])
                        window = Mock()
                        with self.assertRaisesRegex(AssertionError, "Collapsed|not anchored"):
                            run_anchors(window, Mock(side_effect=reads), capture, Path(folder))
                        self.assertEqual(window.click.call_count, 2 * index + 1)
                        window.key.assert_not_called()

    def test_painted_duplicate_trigger_fails_before_any_input(self):
        button = proof("tooltip")["trigger"]
        window = Mock()
        query = Mock(side_effect=[self.observation(7), self.observation(7, button, button),
                                  self.observation(8, button)])
        with TemporaryDirectory() as folder, self.assertRaisesRegex(AssertionError, "Duplicate painted"):
            run_anchors(window, query, Mock(), Path(folder))
        window.click.assert_not_called()
        self.assertEqual(query.call_count, 2)

    def test_archive_requires_original_controls_frames_reload_and_capture_identity(self):
        root = Path(__file__).resolve().parents[2] / "docs/evidence/rune-linux-2026-12-19/anchors/linux"
        prefix = "uikit-cli-screenshots/"
        files = {path.relative_to(root).as_posix(): path.read_bytes() for path in root.rglob("*") if path.is_file()}
        report_name = "uikit-cli-e2e-report.json"
        for case in ("control", "frame", "revision", "generation", "trace", "role", "session", "receipt",
                     "timeline", "point", "host", "engine", "reused_pixels", "source", "kind", "size"):
            report = json.loads(files[report_name])
            inputs = json.loads(files[prefix + "inputs.json"])
            hero = json.loads(files[prefix + "shared-hero.json"])
            actions = inputs["actions"]
            changes = {}
            if case == "control":
                actions[3].update(requestedTarget="showcase-checkbox", routedPublicId="showcase-checkbox")
            elif case == "frame":
                actions[3]["frameId"] = actions[2]["frameId"]
            elif case == "revision":
                actions[3]["sceneRevision"] = 0
            elif case == "generation":
                report["reload_generation"] = "gen-1"
            elif case == "trace":
                report["trace_event_count"] = 0
            elif case == "role":
                report["captures"]["hero_in_flight"] = report["captures"]["motion_lab"]
            elif case == "session":
                hero["sessionId"] = hero["data"]["artifact"]["session_id"] = "other"
            elif case == "receipt":
                other = json.loads(files[prefix + "05-motion-lab.json"])
                hero["operationId"] = hero["data"]["artifact"]["operation_id"] = other["operationId"]
            elif case == "timeline":
                for index, event in enumerate(actions, 1):
                    event.update(sceneRevision=index, frameId=f"frame-{index}")
            elif case == "point":
                actions[2]["resolvedPoint"] = [200, 4500]
            elif case == "host":
                report["host"] = "web"
            elif case == "source":
                hero["data"]["captureSource"] = "canvas_readback"
            elif case == "kind":
                hero["data"]["artifact"]["kind"] = "trace"
            elif case == "size":
                hero["data"]["width"] += 1
            elif case == "engine":
                matrix = json.loads(files[prefix + "matrix.json"])
                matrix["activeTarget"]["engine"] = "other"
                changes[prefix + "matrix.json"] = matrix
            elif case == "reused_pixels":
                raw = files[prefix + "05-motion-lab.png"]
                hero["data"]["artifact"].update(byte_size=len(raw), sha256=hashlib.sha256(raw).hexdigest())
                report["captures"]["hero_in_flight"]["bytes"] = len(raw)
                changes[prefix + "shared-hero.png"] = raw
            report["routed_inputs"] = actions
            changes.update({report_name: report, prefix + "inputs.json": inputs, prefix + "shared-hero.json": hero})
            with self.subTest(case=case), zipfile.ZipFile(io.BytesIO(), "w") as archive:
                for name, raw in files.items():
                    value = changes.get(name, raw)
                    archive.writestr(name, value if isinstance(value, bytes) else json.dumps(value))
                with self.assertRaises(ValueError):
                    check_uikit(archive, "linux", legacy=True)

    def test_close_needs_targeted_input_new_revision_and_visible_change(self):
        from tools.e2e.uikit_anchors import ink
        for kind in PANELS:
            data = proof(kind)
            with Image.open(frame(kind)) as active, Image.open(frame(kind, open_panel=False)) as closed:
                data["ink_columns"] = ink(kind, data["panel"], active, closed)
                verify_press(kind, data, active, closed)
                with self.assertRaisesRegex(AssertionError, "unchanged"):
                    verify_press(kind, data, active, active)
                with Image.open(frame(kind, outside=True)) as clipped:
                    with self.assertRaisesRegex(AssertionError, "edge"):
                        verify_press(kind, data, clipped, closed)
                for damage in ({"closed": 5}, {"close_click": [72, 85]}, {"dismiss": "trigger"}):
                    broken = copy.deepcopy(data)
                    broken["gestures"][1].update(damage)
                    with self.assertRaises(AssertionError):
                        verify_press(kind, broken, active, closed)
                data["panel"]["y"] = 70
                with self.assertRaisesRegex(AssertionError, "anchored"):
                    verify_press(kind, data, active, closed)

    def test_archive_requires_each_raw_capture_and_matching_descriptor(self):
        from tools.e2e.uikit_anchors import ink
        for damage in (False, True):
            with zipfile.ZipFile(io.BytesIO(), mode="w") as archive:
                result = {}
                for kind in PANELS:
                    data = proof(kind)
                    opened, closed = frame(kind), frame(kind, open_panel=False)
                    with Image.open(opened) as a, Image.open(closed) as b:
                        data["ink_columns"] = ink(kind, data["panel"], a, b)
                    for state, image in (("open", opened), ("closed", closed)):
                        raw = image.getvalue()
                        stem = f"03-{kind}-{state}"
                        digest = hashlib.sha256(raw).hexdigest()
                        data["captures"][state] = {"bytes": len(raw), "path": stem + ".png"}
                        if damage and stem == "03-popover-closed":
                            digest = "0" * 64
                        width, height = a.size
                        descriptor = {"kind": "frame_png", "sha256": digest, "byte_size": len(raw), "session_id": "test",
                                      "generation_id": "gen-1", "operation_id": stem}
                        receipt = {"sessionId": "test", "operationId": stem, "ok": True, "status": "completed",
                                   "data": {"artifact": descriptor, "savedPath": stem + ".png",
                                            "captureSource": "window_frame", "width": width, "height": height}}
                        archive.writestr(stem + ".json", json.dumps(receipt))
                        archive.writestr(stem + ".png", raw)
                    result[kind] = data
                archive.writestr("anchored-press.json", json.dumps(result))
                if damage:
                    with self.assertRaisesRegex(ValueError, "03-popover-closed"):
                        verify_anchor_frames(archive, "", result, set(), set(), "window_frame")
                else:
                    verify_anchor_frames(archive, "", result, set(), set(), "window_frame")

    def test_same_debug_app_on_linux_and_chromium(self):
        directory = Path(__file__).resolve().parents[2] / "docs/evidence/rune-linux-2026-12-19/anchors"
        observed = json.loads((directory / "observed.json").read_text())
        routes = {}
        for target in ("linux", "web"):
            with self.subTest(target=target):
                snapshot = observed[target]
                self.assertEqual(snapshot["inputs"]["dist/uikit-showcase.debug.js"], observed["bundle_sha256"])
                self.assertEqual(snapshot["inputs"]["dist/uikit-showcase.debug.js.manifest.json"],
                                 observed["source_manifest_sha256"])
                root = directory / target
                with zipfile.ZipFile(io.BytesIO(), "w") as archive:
                    for path in root.rglob("*"):
                        if path.is_file():
                            archive.writestr(path.relative_to(root).as_posix(), path.read_bytes())
                    with self.assertRaisesRegex(ValueError, "schema"):
                        check_uikit(archive, target)
                    self.assertEqual(check_uikit(archive, target, legacy=True), snapshot["result"])
                    routes[target] = [
                        step["routedPublicId"]
                        for step in json.loads(archive.read("uikit-cli-screenshots/inputs.json"))["actions"]
                    ]
        self.assertEqual(set(routes), {"linux", "web"})
        self.assertEqual(routes["linux"], routes["web"])

class PickerObservationTest(unittest.TestCase):
    def test_report_cannot_override_the_bundle_in_the_input_log(self):
        from tools.verify_core_targets import UIKIT_SCHEMA, check_uikit_actions
        report = {"schema": UIKIT_SCHEMA, "bundle_sha256": "a" * 64}
        for log in ({"actions": []}, {"actions": [], "bundle_sha256": "b" * 64}):
            with self.subTest(log=log), self.assertRaisesRegex(ValueError, "UI Kit bundle"):
                check_uikit_actions(report, log, "linux", {})

    def setUp(self):
        self.viewport = {"x": 5, "y": 5, "width": 90, "height": 90}
        bounds = {"x": 10, "y": 10, "width": 50, "height": 15}
        self.steps = {
            "before": {"name": "Option S1", "revision": 6, "bounds": bounds},
            "menu": {"name": "Option S2", "revision": 7, "bounds": dict(bounds, y=40)},
            "after": {"name": "Option S2", "revision": 8, "bounds": bounds},
            "closed": 8,
        }
        self.actions = [
            {"routedPublicId": "showcase-select-trigger", "sceneRevision": 7, "resolvedPoint": [35, 17]},
            {"routedPublicId": "showcase-select-option-s2", "sceneRevision": 8, "resolvedPoint": [35, 47]},
        ]
        self.images = {phase: Image.new("RGB", (200, 200)) for phase in ("before", "menu", "after")}
        ImageDraw.Draw(self.images["menu"]).rectangle((25, 85, 65, 98), fill="white")
        ImageDraw.Draw(self.images["after"]).rectangle((25, 25, 65, 38), fill="white")

    def check(self):
        from tools.e2e.uikit_viewport import verify_picker
        verify_picker("showcase-select", self.steps, self.actions, self.viewport, self.images)

    def test_picker_needs_updated_name_ordered_revisions_and_real_hit(self):
        self.check()
        for key, fields in (("after", {"name": "Option S1"}), ("menu", {"name": "Option S2 ⌄"}),
                            ("before", {"revision": 7}), ("menu", {"revision": 8}),
                            ("after", {"revision": 7})):
            with self.subTest(key=key, fields=fields), patch.dict(self.steps[key], fields), self.assertRaises(ValueError):
                self.check()
        with patch.dict(self.steps, closed=7), self.assertRaises(ValueError):
            self.check()
        with patch.dict(self.actions[1], resolvedPoint=[35, 17]), self.assertRaises(ValueError):
            self.check()
        with patch.dict(self.actions[1], routedPublicId="showcase-select-option-s1"), self.assertRaises(ValueError):
            self.check()

    def test_reversed_frames_noise_and_retained_menu_fail(self):
        before, after = self.images["before"], self.images["after"]
        with patch.dict(self.images, before=after, after=before), self.assertRaises(ValueError):
            self.check()
        noise = before.copy()
        noise.putpixel((46, 35), (255, 255, 255))
        with patch.dict(self.images, after=noise), self.assertRaises(ValueError):
            self.check()
        noise = before.copy()
        noise.putpixel((46, 90), (1, 1, 1))
        with patch.dict(self.images, menu=noise), self.assertRaises(ValueError):
            self.check()
        retained = after.copy()
        retained.paste(self.images["menu"].crop((20, 80, 120, 110)), (20, 80))
        retained.putpixel((46, 90), (254, 254, 254))
        with patch.dict(self.images, after=retained), self.assertRaises(ValueError):
            self.check()

    def test_background_changes_do_not_prove_a_menu_or_selection(self):
        for phase in ("menu", "after"):
            unrelated = self.images["before"].copy()
            ImageDraw.Draw(unrelated).rectangle((10, 160, 170, 190), fill="yellow")
            with self.subTest(phase=phase), patch.dict(self.images, {phase: unrelated}), self.assertRaises(ValueError):
                self.check()


class OverlayObservationTest(unittest.TestCase):
    def test_pending_observation_must_fit_between_adjacent_actions(self):
        from tools.verify_core_targets import check_uikit_actions
        root = Path(__file__).resolve().parents[2] / "docs/evidence/rune-linux-2026-12-19/anchors/linux"
        report = json.loads((root / "uikit-cli-e2e-report.json").read_text())
        log = json.loads((root / "uikit-cli-screenshots/inputs.json").read_text())
        draw = json.loads((root / "uikit-cli-screenshots/shared-draw.json").read_text())
        report["schema"] = "cavetto-uikit-cli-acceptance/v3"
        actions = report["routed_inputs"] = log["actions"]
        for event in actions:
            event.update(frameChanged=True, frameReceipt=dict(
                status="complete", scene_revision=event["sceneRevision"], frame_id=event["frameId"]))
        previous, current, following = actions[13:16]
        paint = dict(backend="rune", generation=1, revision=current["sceneRevision"],
                     drawn_frames=int(current["frameId"].split("-")[-1]))
        current.update(frameChanged=False, frameId=previous["frameId"], paint=paint,
                       frameReceipt=dict(status="pending", frame_id=None, scene_revision=current["sceneRevision"]))
        check_uikit_actions(report, log, "linux", draw)
        for change in (dict(frameId="frame-1"), dict(paint=dict(paint, revision=following["sceneRevision"] + 1))):
            with self.subTest(change=change), patch.dict(current, change), self.assertRaises(ValueError):
                check_uikit_actions(report, log, "linux", draw)

    def test_pending_frame_requires_new_rune_paint_of_committed_revision(self):
        from tools.verify_core_targets import uikit_frame
        suite = importlib.import_module("tools.e2e.run-uikit-cli-suite")
        event = dict(frameId="frame-78", frameChanged=False, sceneRevision=17)
        pending = dict(status="pending", scene_revision=17, frame_id=None)
        stages = {"FrameComplete": pending, "LayoutComplete": pending}
        painted = dict(backend="rune", revision=17, drawn_frames=79, generation=1)
        samples = [dict(painted, revision=16), dict(painted, drawn_frames=78), painted]
        with patch.object(suite, "run_cli", side_effect=[{"data": s} for s in samples]) as observe:
            suite.confirm_action_frame("cli", "ready", event, stages)
        self.assertEqual([call.args for call in observe.call_args_list], [("cli", "ready", "render", "stats")] * 3)
        self.assertEqual(event["frameId"], "frame-78")
        self.assertEqual(event["paint"], painted)
        self.assertEqual(uikit_frame(event, "frame-", legacy=False), 79)
        for wrong in (dict(painted, generation=2), dict(painted, drawn_frames=78), dict(painted, revision=16),
                      dict(painted, backend="null"), None):
            with self.assertRaises(ValueError):
                uikit_frame(dict(event, paint=wrong), "frame-", legacy=False)
        with self.assertRaises(ValueError):
            uikit_frame(event, "web-frame-", legacy=False)

    def test_complete_frame_uses_receipt_without_another_host_command(self):
        from tools.verify_core_targets import uikit_frame
        suite = importlib.import_module("tools.e2e.run-uikit-cli-suite")
        event = dict(frameId="web-frame-35", frameChanged=True, sceneRevision=12)
        done = dict(status="complete", scene_revision=12, frame_id="web-frame-35")
        with patch.object(suite, "run_cli") as observe:
            suite.confirm_action_frame("cli", "ready", event, {"LayoutComplete": done, "FrameComplete": done})
        observe.assert_not_called()
        self.assertEqual(uikit_frame(event, "web-frame-", legacy=False), 35)
        for change in (dict(frameId="web-frame-36"), dict(frameChanged=False), dict(sceneRevision=13)):
            with self.assertRaises(ValueError):
                uikit_frame(dict(event, **change), "web-frame-", legacy=False)

    def test_wait_absent_requires_a_matching_painted_revision(self):
        suite = importlib.import_module("tools.e2e.run-uikit-cli-suite")
        done = {"boundsConsistent": True, "sceneRevision": 9, "renderedSceneRevision": 9,
                "totalMatches": 0, "matches": []}
        replies = [dict(done, boundsConsistent=False), dict(done, renderedSceneRevision=8),
                   dict(done, totalMatches=1),
                   dict(done, sceneRevision=4, renderedSceneRevision=4), done]
        with patch.object(suite, "run_cli", side_effect=[{"data": d} for d in replies]) as calls:
            suite.wait_absent("cli", "ready", "dialog", after=8)
        self.assertEqual(calls.call_count, len(replies))

    def test_open_requires_a_unique_current_painted_node(self):
        suite = importlib.import_module("tools.e2e.run-uikit-cli-suite")
        done = {"boundsConsistent": True, "sceneRevision": 9, "renderedSceneRevision": 9,
                "totalMatches": 1, "matches": [{"bounds": {"width": 5, "height": 3}}]}
        replies = [{}, dict(done, boundsConsistent=False), dict(done, renderedSceneRevision=8),
                   dict(done, totalMatches=2), done]
        with patch.object(suite, "run_cli", side_effect=[{"data": d} for d in replies]) as calls:
            result = suite.wait_bounds("cli", "ready", "dialog")
        self.assertEqual(calls.call_count, len(replies))
        self.assertEqual(result["observedRevision"], 9)
