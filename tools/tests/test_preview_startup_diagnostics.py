"""Only fixed CLI action categories belong in Preview startup evidence."""
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from tools.e2e.dev_credentials import control_failure
from tools.tests import test_preview_startup as preview


def rejection(code, message):
    payload = {"error": {"code": code, "message": message}, "detail": "private body"}
    return subprocess.CompletedProcess(["private-cli"], 2, json.dumps(payload), "private stderr")


class ActionDiagnosticsTests(unittest.TestCase):
    def test_action_classification_excludes_untrusted_codes_messages_and_partial_reasons(self):
        failed = {"code": "HOST_ACTION_FAILED"}
        timeout = {**failed, "category": "Rune paint timeout"}
        prefix = "Timed out waiting for Rune to paint revision 47 ("
        for code, message, expected in (
            ("HOST_ACTION_FAILED", prefix + "older snapshot, budget 1200ms)", {**timeout, "paintReason": "older snapshot"}),
            ("HOST_ACTION_FAILED", prefix + "older snapshot-private, budget 1200ms)", timeout),
            ("HOST_ACTION_FAILED", "Stale Web input geometry private", {**failed, "category": "stale Web coordinates"}),
            ("HOST_ACTION_FAILED", "private", failed),
            ("HOST_ACTION_EXPIRED", "private", {"code": "HOST_ACTION_EXPIRED"}),
            ("HOST_ACTION_RESULT_UNKNOWN", "private", {"code": "HOST_ACTION_RESULT_UNKNOWN"}),
            ("PRIVATE_BUSINESS_CODE", prefix + "no new frame, budget 1200ms)", {}),
            (["HOST_ACTION_FAILED"], "private", {}),
        ):
            with self.subTest(code=code, message=message):
                error = control_failure("act", rejection(code, message))
                self.assertEqual(error.action_details, expected)
        other = control_failure("query", rejection("HOST_ACTION_FAILED", "Stale Web input geometry"))
        self.assertFalse(hasattr(other, "action_details"))


@unittest.skipUnless(preview.HAS_PLAYWRIGHT, "Web acceptance requires Playwright")
class StartupReportTests(unittest.TestCase):
    def test_act_failure_records_safe_reason_and_duration_once_without_confirming_or_replaying(self):
        startup = preview.startup
        failure = rejection("HOST_ACTION_FAILED", "Timed out waiting for Rune to paint revision 47 "
                            "(frame late by 219ms, budget 1200ms, last painted 46) /private/project")
        accepted = subprocess.CompletedProcess([], 0, "{}", "")
        assets = [dict(path=path, start=1, end=3, bytes=1) for path in (
            "/bridge/source", "/pkg/cavetto_rune_web_host_bg.wasm", "/pkg/cavetto_spidermonkey.wasm")]
        with TemporaryDirectory() as home, patch.object(startup, "running"), \
                patch.object(startup, "preview_root", return_value=(Path(home), [Path(home) / "demo.js"])), \
                patch.object(startup, "provenance", return_value={}), \
                patch.object(startup.suite, "await_descriptor", return_value={"web_url": "about:blank"}), \
                patch.object(startup.suite, "wait_bounds"), patch.object(startup, "sync_playwright") as driver, \
                patch.object(subprocess, "run", side_effect=[accepted, failure]) as run:
            browser = driver.return_value.__enter__.return_value.chromium.launch.return_value
            browser.version = "fixture"
            page = browser.new_page.return_value
            page.evaluate.side_effect = [preview.StartupEvidenceTests.state("private-page"), assets]
            args = SimpleNamespace(kit=Path(home), bundle=None, out=Path(home) / "report", executable="mock")
            with self.assertRaisesRegex(RuntimeError, "Rune paint timeout, late frame"):
                startup.check(args)
            self.assertEqual([call.args[0][3] for call in run.call_args_list], ["acquire", "act"])
            page.reload.assert_not_called()
            raw = (args.out / "report.json").read_text()
            self.assertNotIn("private", raw)
            self.assertNotIn(home, raw)
            report = json.loads(raw)
        self.assertEqual(report["cold"]["actions"], [])
        failure = report["failure"]
        self.assertGreaterEqual(failure.pop("cliMs"), 0)
        self.assertEqual(failure, {"phase": "cold", "stage": "showcase-slider-inc", "type": "RuntimeError",
                                   "command": "act", "code": "HOST_ACTION_FAILED",
                                   "category": "Rune paint timeout", "paintReason": "late frame"})

    def test_first_draw_timing_requires_the_same_page_for_each_of_the_five_commands(self):
        self.check_five_commands(0, [3, 4, 5, 6, 7], [4, 5, 6, 7, 8])

    def test_reloaded_page_matches_all_five_bridge_receipts_at_a_nonzero_offset(self):
        self.check_five_commands(27, [13, 20, 23, 25, 27], [15, 23, 25, 27, 29])

    def test_reloaded_page_can_confirm_a_second_packet_without_replacing_its_first_draw(self):
        self.check_five_commands(24, [15, 25, 28, 30, 32], [17, 28, 30, 32, 34], in_flight=18)

    def test_invalid_stage_revision_cannot_be_hidden_by_an_equal_numeric_value(self):
        suite = preview.startup.suite
        for changed in (True, False):
            event = dict(frameId="web-frame-41", frameChanged=changed, sceneRevision=6)
            proof = dict(status="complete" if changed else "pending", scene_revision=6,
                         frame_id=event["frameId"] if changed else None)
            for bad in ("LayoutComplete", "FrameComplete"):
                stages = dict(LayoutComplete=proof, FrameComplete=proof)
                stages[bad] = dict(proof, scene_revision=6.0)
                with self.subTest(changed=changed, bad=bad), patch.object(suite, "run_cli") as cli:
                    with self.assertRaises(ValueError):
                        suite.confirm_action_frame("cli", "ready", event.copy(), stages, web_offset=24)
                    cli.assert_not_called()

    def test_reloaded_page_confirms_a_pending_collection_without_replaying_input(self):
        startup = preview.startup
        initial = dict(preview.StartupEvidenceTests.state(scrollMeasurement=dict(version=1, frame=3), framesPainted=3),
                       inputMarks=[1], generation=1, frameSeq=27)
        final = dict(initial, inputMarks=[1], frameSeq=42, sceneRevision=6,
                     browserReports=dict(initial["browserReports"], scrollMeasurement=dict(version=1, frame=18),
                                         framesPainted=18))
        assets = [dict(path=path, start=1, end=3, bytes=1) for path in (
            "/bridge/source", "/pkg/cavetto_rune_web_host_bg.wasm", "/pkg/cavetto_spidermonkey.wasm")]
        calls = [None]  # Acquire the controller once.
        for i, name in enumerate(startup.INPUTS):
            pending = name == "tab-collections-btn"
            local, revision, stamp = min(14 + i, 17), i + 2, 100 * (i + 1)
            final["inputMarks"].append(dict(
                pageBootId="new", generation=1, beforeFrame=13 + i, beforeRevision=i + 1,
                received=stamp, dispatch=stamp + 1, dispatched=stamp + 9,
                commit=None if pending else dict(start=stamp + 2, end=stamp + 6, draw=stamp + 7,
                                                 revision=revision, frame=local),
                revision=revision, observedFrame=local, acknowledgedFrame=local, frame=local,
            ))
            outcome = dict(route="host_input", eventDispatched=True, listenerInvoked=True, routedPublicId=name,
                           sceneRevision=revision, frameId=f"web-frame-{local + 24}", frameChanged=not pending)
            proof = dict(status="pending" if pending else "complete", scene_revision=revision,
                         frame_id=None if pending else outcome["frameId"])
            calls.append(dict(data=dict(outcome=outcome, receipt=dict(stages=dict(
                LayoutComplete=proof, FrameComplete=proof)))))
        paint = dict(backend="rune", generation=1, revision=6, drawn_frames=18)
        calls.extend(dict(data=value) for value in (dict(paint, drawn_frames=17), dict(paint, revision=5), paint))
        page, report = unittest.mock.Mock(), {}
        page.evaluate.side_effect = [initial, assets, final]
        with patch.object(startup.suite, "run_cli", side_effect=calls) as cli, \
                patch.object(startup.suite, "wait_bounds", return_value={"observedRevision": 6}), \
                patch.object(startup.suite, "query_node", return_value={"value": 70}):
            startup.measure(page, None, None, "old", report, float("inf"))
        self.assertEqual([c.args[2] for c in cli.call_args_list], ["acquire"] + ["act"] * 5 + ["render"] * 3)
        self.assertEqual([c.args[2:] for c in cli.call_args_list[-3:]], [("render", "stats")] * 3)
        self.assertEqual(page.evaluate.call_count, 3)
        last = report["actions"][-1]
        self.assertEqual(last["frameId"], "web-frame-41")
        self.assertEqual(last["frameReceipt"], dict(status="pending", scene_revision=6, frame_id=None))
        self.assertEqual(last["paint"], paint)
        self.assertIsNone(last["browserTiming"])
        self.assertEqual([a["browserTiming"]["pageFrameOffset"] for a in report["actions"][:-1]], [24] * 4)

    def command_series(self, offset, before, frames, *, in_flight=None, start=1):
        startup = preview.startup
        initial = dict(preview.StartupEvidenceTests.state(scrollMeasurement=dict(version=1, frame=3), framesPainted=3),
                       inputMarks=[1], generation=1, frameSeq=offset + 3, sceneRevision=start)
        assets = [dict(path=path, start=1, end=3, bytes=1) for path in (
            "/bridge/source", "/pkg/cavetto_rune_web_host_bg.wasm", "/pkg/cavetto_spidermonkey.wasm")]
        final = dict(initial, inputMarks=[1], frameSeq=offset + frames[-1], sceneRevision=start + 5,
                     browserReports=dict(initial["browserReports"], scrollMeasurement=dict(version=1, frame=frames[-1]),
                                         framesPainted=frames[-1]))
        replies = [None]
        for i, name in enumerate(startup.INPUTS):
            stamp = 100 * (i + 1)
            revision = start + i + 1
            final["inputMarks"].append(dict(
                pageBootId="new", generation=1, beforeFrame=before[i], beforeRevision=revision - 1,
                received=stamp, dispatch=stamp + 1, dispatched=stamp + 9,
                commit=dict(start=stamp + 2, end=stamp + 6, draw=stamp + 17, revision=revision, frame=frames[i]),
                revision=revision, observedFrame=frames[i], acknowledgedFrame=frames[i], frame=frames[i],
            ))
            receipt_frame = frames[i]
            if i == 0 and in_flight is not None:
                receipt_frame = final["inputMarks"][-1]["frame"] = in_flight
                final["inputMarks"].append(dict(forInput=1, pageBootId="new", generation=1, revision=revision, frame=in_flight))
            outcome = dict(route="host_input", eventDispatched=True, listenerInvoked=True, routedPublicId=name,
                           sceneRevision=revision, frameId=f"web-frame-{offset + receipt_frame}", frameChanged=True)
            proof = dict(status="complete", scene_revision=revision, frame_id=outcome["frameId"])
            replies.append(dict(data=dict(outcome=outcome, receipt=dict(stages=dict(
                LayoutComplete=proof, FrameComplete=proof)))))
        return initial, assets, final, replies

    def test_slider_must_advance_beyond_the_interactive_scene(self):
        for timed, pending in ((False, False), (True, False), (True, True)):
            for stale in (True, False):
                with self.subTest(timed=timed, pending=pending, stale=stale):
                    self.check_slider(timed, pending, stale)

    def check_slider(self, timed, pending, stale):
        startup = preview.startup
        initial, assets, final, replies = self.command_series(
            24, [3, 5, 6, 7, 8], [4, 6, 7, 8, 9], start=1 if stale else 2)
        # The first content was revision 1. By the time input is possible it is 2.
        initial["sceneRevision"] = 2
        sample = final["inputMarks"][1]
        sample["beforeRevision"] = 2
        if stale or pending:
            del sample["commit"]
        if pending:
            sample.update(observedFrame=3, acknowledgedFrame=3, frame=3)
            action = replies[1]["data"]
            action["outcome"].update(frameChanged=False, frameId="web-frame-27")
            for stage in action["receipt"]["stages"].values():
                stage.update(status="pending", frame_id=None)
            paint = dict(backend="rune", generation=1, revision=sample["revision"], drawn_frames=5)
            replies.insert(2, dict(data=paint))
        if not timed:
            for state in (initial, final):
                state["inputMarks"] = []
                del state["browserReports"]["scrollMeasurement"]
        page, report = unittest.mock.Mock(), {}
        page.evaluate.side_effect = [initial, assets, final]
        panel = {"observedRevision": final["sceneRevision"]}
        with patch.object(startup.suite, "run_cli", side_effect=replies) as cli, \
                patch.object(startup.suite, "wait_bounds", return_value=panel), \
                patch.object(startup.suite, "query_node", return_value={"value": 70}):
            if stale:
                with self.assertRaisesRegex(AssertionError, "showcase-slider-inc"):
                    startup.measure(page, None, None, "old", report, float("inf"))
                self.assertEqual(report["stage"], "showcase-slider-inc")
                self.assertEqual(len(report["actions"]), 1)
                self.assertEqual(cli.call_count, 3 if pending else 2)
            else:
                startup.measure(page, None, None, "old", report, float("inf"))
                self.assertEqual(len(report["actions"]), 5)
                self.assertEqual("browserTiming" in report["actions"][0], timed)
        event = report["actions"][0]
        self.assertEqual(event["frameReceipt"]["scene_revision"], sample["revision"])
        if pending:
            self.assertEqual(event["frameReceipt"]["status"], "pending")
            self.assertEqual(event["paint"], paint)

    def check_five_commands(self, offset, before, frames, *, in_flight=None):
        startup = preview.startup
        initial, assets, final, replies = self.command_series(offset, before, frames, in_flight=in_flight)
        for old in (True, False):
            final["inputMarks"][-1]["pageBootId"] = "private-old-page" if old else "new"
            page, report = unittest.mock.Mock(), {}
            page.evaluate.side_effect = [initial, assets, final]
            with self.subTest(stale=old), patch.object(startup.suite, "run_cli", side_effect=replies) as cli, \
                    patch.object(startup.suite, "wait_bounds", return_value={"observedRevision": 6}), \
                    patch.object(startup.suite, "query_node", return_value={"value": 70}):
                if old:
                    with self.assertRaisesRegex(AssertionError, "timing"):
                        startup.measure(page, None, None, None, report, float("inf"))
                    self.assertNotIn("private", json.dumps(report))
                else:
                    startup.measure(page, None, None, None, report, float("inf"))
                    self.assertEqual([e["browserTiming"]["inputToDrawMs"] for e in report["actions"]], [17] * 5)
                    self.assertEqual([e["browserTiming"]["firstDrawnFrame"] for e in report["actions"]], frames)
                    self.assertEqual([e["browserTiming"]["pageFrameOffset"] for e in report["actions"]], [offset] * 5)
                    if in_flight is not None:
                        self.assertEqual(report["actions"][0]["browserTiming"]["inFlightPageFrames"], [in_flight])
                        self.assertEqual(report["actions"][0]["frameId"], "web-frame-42")
                self.assertEqual(cli.call_count, 6)
                self.assertEqual(page.evaluate.call_count, 3)
