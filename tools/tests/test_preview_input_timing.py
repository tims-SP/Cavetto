"""Synthetic Preview input evidence. No browser or host is launched."""
import json
import math
import unittest
from unittest.mock import patch

from tools.e2e.preview_input_timing import input_timings, page_offset
from tools.e2e.uikit_viewport import uikit_frame


class PreviewTimingTests(unittest.TestCase):
    def setUp(self):
        boot = {"pageBootId": "private-page", "workerBooted": True, "firstInteractiveMs": 40}
        self.start = dict(browserReports=boot, generation=1, sceneRevision=1, frameSeq=10, inputMarks=[1])
        # The first draw preceded the Worker acknowledgement. A subsequent
        # animation frame was reported by the CLI. Only the first draw counts.
        self.sample = dict(pageBootId="private-page", generation=1, beforeFrame=11, beforeRevision=1,
                           received=50, dispatch=51, dispatched=79, revision=2, observedFrame=13, frame=14,
                           commit=dict(revision=2, start=55, end=62, draw=70, frame=12))
        self.finish = dict(browserReports=boot.copy(), generation=1, sceneRevision=2, frameSeq=15,
                           inputMarks=[1, self.sample])
        self.sample["acknowledgedFrame"] = 13
        for state in (self.start, self.finish):
            page_frame = state["frameSeq"]
            state["browserReports"].update(scrollMeasurement=dict(version=1, frame=page_frame),
                                           framesPainted=page_frame)
        self.event = dict(frameChanged=True, frameId="web-frame-14", sceneRevision=2,
                          frameReceipt=dict(status="complete", scene_revision=2, frame_id="web-frame-14"))

    def read(self):
        return input_timings(self.start, self.finish, [self.event])

    def test_overlapping_intervals_are_measured_on_the_first_draw(self):
        self.sample["private"] = "private article"
        value, = self.read()
        self.assertEqual(value, {"generation": 1, "firstDrawnFrame": 12, "dispatchAndWaitMs": 28,
                                 "pageFrameOffset": 0, "acknowledgedPageFrame": 13, "returnedPageFrame": 14,
                                 "commitCallMs": 7, "commitToDrawMs": 8, "inputToDrawMs": 20})
        self.assertNotIn("private", json.dumps(value))
        self.sample["dispatched"] = 68
        self.assertEqual(self.read()[0]["inputToDrawMs"], 20)

    def test_reload_race_uses_the_acknowledged_frame_and_exact_bridge_maximum(self):
        # The page returned frame 18 while the bridge had acknowledged page frame 17.
        # The first visible draw and the command receipt use different counters.
        self.sample.update(beforeFrame=15, observedFrame=17, acknowledgedFrame=17, frame=18)
        self.sample["commit"]["frame"] = 17
        self.finish["browserReports"].update(scrollMeasurement=dict(version=1, frame=30), framesPainted=30)
        for offset, ack, returned, expected in ((18, 17, 18, 35), (18, 18, 19, 36),
                                                 (1, 17, 18, 18), (1, 17, 20, 20), (0, 17, 18, 18)):
            self.sample.update(acknowledgedFrame=ack, frame=returned)
            self.start["frameSeq"] = 10 + offset
            self.finish["frameSeq"] = 30 + offset
            for receipt in {17, 18, 19, 34, 35, 36, 37, expected}:
                self.event["frameId"] = self.event["frameReceipt"]["frame_id"] = f"web-frame-{receipt}"
                with self.subTest(offset=offset, receipt=receipt):
                    if receipt == expected:
                        value, = self.read()
                        self.assertEqual(value["firstDrawnFrame"], 17)
                        self.assertEqual(value["pageFrameOffset"], offset)
                        self.assertEqual(value["acknowledgedPageFrame"], ack)
                        self.assertEqual(value["returnedPageFrame"], returned)
                    else:
                        with self.assertRaises(AssertionError):
                            self.read()

    def test_acknowledgement_must_fit_between_observation_and_command_result(self):
        for value in (None, False, 12, 15, 13.5, math.nan, math.inf):
            with self.subTest(value=value), patch.dict(self.sample, acknowledgedFrame=value), self.assertRaises(AssertionError):
                self.read()
        del self.sample["acknowledgedFrame"]
        with self.assertRaises(AssertionError):
            self.read()

    def reload_race(self, returned=18):
        self.start["frameSeq"] += 24
        self.finish["frameSeq"] = 24 + 34
        self.finish["browserReports"].update(scrollMeasurement=dict(version=1, frame=34), framesPainted=34)
        self.sample.update(beforeFrame=15, observedFrame=17, acknowledgedFrame=17, frame=returned)
        self.sample["commit"]["frame"] = 17
        self.event["frameId"] = self.event["frameReceipt"]["frame_id"] = "web-frame-42"
        return dict(forInput=1, pageBootId="private-page", generation=1, revision=2, frame=18)

    def test_exact_ack_of_an_in_flight_packet_can_explain_the_reload_receipt(self):
        later = self.reload_race()
        with self.assertRaisesRegex(AssertionError, "bridge frame"):
            self.read()
        self.finish["inputMarks"].append(later)
        for frame in (41, 42):
            self.event["frameId"] = self.event["frameReceipt"]["frame_id"] = f"web-frame-{frame}"
            value, = self.read()
            self.assertEqual(value["acknowledgedPageFrame"], 17)
            self.assertEqual(value["inFlightPageFrames"], [18])
            self.assertEqual(value["firstDrawnFrame"], 17)
            self.assertEqual(value["inputToDrawMs"], 20)
            self.assertNotIn("private", json.dumps(value))

    def test_no_interpolation_between_separate_packets(self):
        later = self.reload_race(returned=20)
        self.finish["inputMarks"].extend([later, dict(later, frame=20)])
        for frame in range(40, 46):
            self.event["frameId"] = self.event["frameReceipt"]["frame_id"] = f"web-frame-{frame}"
            with self.subTest(frame=frame):
                if frame in (41, 42, 44):
                    self.assertEqual(self.read()[0]["inFlightPageFrames"], [18, 20])
                else:
                    with self.assertRaisesRegex(AssertionError, "bridge frame"):
                        self.read()

    def test_in_flight_ack_must_be_ordered_and_belong_to_the_same_input_and_page(self):
        later = self.reload_race(returned=30)
        for wrong in (dict(forInput=True), dict(forInput=2), dict(pageBootId="old"), dict(generation=2),
                      dict(revision=3), dict(frame=17), dict(frame=31), dict(frame=math.nan), dict(frame=False)):
            with self.subTest(wrong=wrong), patch.dict(self.finish, inputMarks=[1, self.sample, dict(later, **wrong)]):
                with self.assertRaises(AssertionError):
                    self.read()
        for key in later:
            broken = later.copy()
            del broken[key]
            with self.subTest(key=key), patch.dict(self.finish, inputMarks=[1, self.sample, broken]):
                with self.assertRaises(AssertionError):
                    self.read()
        for entries in ([later, self.sample], [self.sample, later, later],
                        [self.sample, dict(later, frame=19), later],
                        [self.sample, *(dict(later, frame=i) for i in range(18, 27))]):
            with self.subTest(count=len(entries)), patch.dict(self.finish, inputMarks=[1, *entries]):
                with self.assertRaises(AssertionError):
                    self.read()

    def test_late_ack_cannot_be_attached_to_the_next_input(self):
        later = self.reload_race()
        next_sample = dict(self.sample, beforeFrame=18, beforeRevision=2, revision=3, observedFrame=19,
                           acknowledgedFrame=19, frame=20, received=80, dispatch=81, dispatched=90,
                           commit=dict(revision=3, frame=19, start=82, end=85, draw=92))
        next_event = dict(frameChanged=True, frameId="web-frame-44", sceneRevision=3,
                          frameReceipt=dict(status="complete", scene_revision=3, frame_id="web-frame-44"))
        final_ack = dict(later, revision=3, frame=20, forInput=2)
        self.finish.update(sceneRevision=3, inputMarks=[1, self.sample, later, next_sample, final_ack])
        actions = [self.event, next_event]
        self.assertEqual([t["firstDrawnFrame"] for t in input_timings(self.start, self.finish, actions)], [17, 19])
        final_ack["forInput"] = 1
        with self.assertRaises(AssertionError):
            input_timings(self.start, self.finish, actions)

    def test_only_eight_inputs_with_eight_extra_frames_each_fit_the_sampling_window(self):
        actions, marks = [], [1]
        for index in range(1, 10):
            base, received, revision = 10 * index, 50 * index, index + 1
            identity = f"web-frame-{base + 10}"
            actions.append(dict(frameChanged=True, frameId=identity, sceneRevision=revision,
                                frameReceipt=dict(status="complete", scene_revision=revision, frame_id=identity)))
            marks.append(dict(self.sample, beforeFrame=base, beforeRevision=index, revision=revision,
                              observedFrame=base + 2, acknowledgedFrame=base + 2, frame=base + 10,
                              received=received, dispatch=received + 1, dispatched=received + 9,
                              commit=dict(revision=revision, frame=base + 1, start=received + 2,
                                          end=received + 4, draw=received + 7)))
            marks.extend(dict(forInput=index, pageBootId="private-page", generation=1, revision=revision, frame=f)
                         for f in range(base + 3, base + 11))
            self.finish.update(sceneRevision=revision, frameSeq=base + 10, inputMarks=marks)
            self.finish["browserReports"].update(scrollMeasurement=dict(version=1, frame=base + 10),
                                                 framesPainted=base + 10)
            if index == 8:
                readings = input_timings(self.start, self.finish, actions)
                self.assertEqual([len(row["inFlightPageFrames"]) for row in readings], [8] * 8)
        with self.assertRaises(AssertionError):
            input_timings(self.start, self.finish, actions)
        self.finish["inputMarks"] = [item for item in marks if item == 1 or "forInput" not in item]
        with self.assertRaises(AssertionError):
            input_timings(self.start, self.finish, actions)

    def test_next_input_must_follow_the_returned_page_frame_even_when_ack_lags(self):
        self.start["frameSeq"] += 18
        self.finish["frameSeq"] += 18
        self.event["frameId"] = self.event["frameReceipt"]["frame_id"] = "web-frame-31"
        next_sample = dict(self.sample, beforeFrame=14, beforeRevision=2, revision=3, observedFrame=15,
                           acknowledgedFrame=15, frame=15, received=80, dispatch=81, dispatched=90,
                           commit=dict(revision=3, frame=15, start=82, end=85, draw=92))
        self.finish.update(sceneRevision=3, inputMarks=[1, self.sample, next_sample])
        next_event = dict(frameChanged=True, frameId="web-frame-33", sceneRevision=3,
                          frameReceipt=dict(status="complete", scene_revision=3, frame_id="web-frame-33"))
        actions = [self.event, next_event]
        self.assertEqual(len(input_timings(self.start, self.finish, actions)), 2)
        next_sample["beforeFrame"] = 13
        with self.assertRaises(AssertionError):
            input_timings(self.start, self.finish, actions)

    def test_both_snapshots_require_consistent_page_counters_and_the_same_offset(self):
        for state in (self.start, self.finish):
            reports = state["browserReports"]
            for fields in (
                dict(scrollMeasurement=None), dict(scrollMeasurement={"version": 2, "frame": state["frameSeq"]}),
                dict(scrollMeasurement={"version": True, "frame": state["frameSeq"]}),
                dict(scrollMeasurement={"version": 1, "frame": False}),
                dict(framesPainted=state["frameSeq"] + 1), dict(framesPainted=math.nan),
            ):
                with self.subTest(fields=fields), patch.dict(reports, fields), self.assertRaises(AssertionError):
                    self.read()
            for field in ("scrollMeasurement", "framesPainted"):
                with self.subTest(missing=field), patch.dict(reports), self.assertRaises(AssertionError):
                    del reports[field]
                    self.read()
            with patch.dict(state, frameSeq=state["frameSeq"] + 1), self.assertRaises(AssertionError):
                self.read()
        with patch.dict(self.start, frameSeq=9), patch.dict(self.finish, frameSeq=14), self.assertRaises(AssertionError):
            self.read()

    def test_old_kit_has_no_measurements_but_new_kit_cannot_lose_them(self):
        with patch.dict(self.start, inputMarks=[]), patch.dict(self.finish, inputMarks=[]):
            self.assertIsNone(self.read())
        for marks in (None, [], [1], [2, self.sample], [1, self.sample, self.sample]):
            with self.subTest(count=len(marks) if marks else 0), patch.dict(self.finish, inputMarks=marks):
                with self.assertRaises(AssertionError):
                    self.read()

    def test_stale_or_missing_evidence_cannot_be_used_for_a_different_action(self):
        for item, fields in (
            (self.finish["browserReports"], {"pageBootId": "other", "workerBooted": False}),
            (self.finish, {"generation": 2, "sceneRevision": 3, "frameSeq": 13}),
            (self.sample, {"pageBootId": "other", "generation": True, "beforeRevision": 2,
                           "beforeFrame": 9, "revision": 3, "frame": 15, "observedFrame": 11,
                           "received": 39, "dispatch": 60, "dispatched": 61, "commit": None}),
            (self.sample["commit"], {"start": 50, "end": 54, "draw": 61, "revision": 1, "frame": 14}),
            (self.event["frameReceipt"], {"status": "pending", "scene_revision": 1, "frame_id": "web-frame-15"}),
        ):
            for key, bad in fields.items():
                with self.subTest(key=key), patch.dict(item, {key: bad}), self.assertRaises(AssertionError):
                    self.read()
                with self.subTest(missing=key), patch.dict(item), self.assertRaises(AssertionError):
                    del item[key]
                    self.read()

    def test_unknown_or_nonfinite_times_never_turn_into_zero(self):
        for item, keys in ((self.sample, ("received", "dispatch", "dispatched")),
                           (self.sample["commit"], ("start", "end", "draw"))):
            for key in keys:
                for bad in (None, True, "1", -1, math.nan, math.inf, -math.inf):
                    with self.subTest(key=key, value=bad), patch.dict(item, {key: bad}), self.assertRaises(AssertionError):
                        self.read()

    def test_pending_receipt_never_borrows_a_later_draw_time(self):
        self.event.update(frameChanged=False, frameId="web-frame-11",
                          paint=dict(backend="rune", generation=1, revision=2, drawn_frames=15))
        self.event["frameReceipt"].update(status="pending", frame_id=None)
        self.sample.update(frame=11, observedFrame=11, acknowledgedFrame=11)
        self.sample["commit"].pop("draw")
        self.sample["commit"].pop("frame")
        self.assertEqual(self.read(), [None])
        with patch.dict(self.start, generation=2), patch.dict(self.finish, generation=2), \
                patch.dict(self.sample, generation=2), self.assertRaises(AssertionError):
            self.read()
        del self.event["paint"]
        with self.assertRaises(AssertionError):
            self.read()

    def test_reload_pending_paint_keeps_the_page_frame_until_the_next_input(self):
        self.reload_race(returned=17)
        self.event.update(frameChanged=False, frameId="web-frame-41",
                          paint=dict(backend="rune", generation=1, revision=2, drawn_frames=18))
        self.event["frameReceipt"].update(status="pending", frame_id=None)
        self.sample.update(beforeFrame=17, commit=dict(start=80, end=85, revision=2))
        self.assertEqual(self.read(), [None])
        self.assertEqual(page_offset(self.start), 24)
        with patch.dict(self.sample, frame=19), self.assertRaises(AssertionError):
            self.read()
        with patch.dict(self.event["frameReceipt"], scene_revision=2.0), self.assertRaises(ValueError):
            uikit_frame(self.event, "web-frame-", legacy=False, web_offset=24)
        for update in (dict(drawn_frames=17), dict(drawn_frames=35), dict(drawn_frames=True),
                       dict(generation=2), dict(generation=True), dict(revision=1), dict(revision=3), dict(backend="other")):
            with self.subTest(update=update), patch.dict(self.event["paint"], update), self.assertRaises(AssertionError):
                self.read()
        next_sample = dict(self.sample, beforeFrame=18, beforeRevision=2, revision=3, observedFrame=19,
                           acknowledgedFrame=19, frame=19, received=90, dispatch=91, dispatched=99,
                           commit=dict(revision=3, frame=19, start=92, end=95, draw=100))
        next_event = dict(frameChanged=True, frameId="web-frame-43", sceneRevision=3,
                          frameReceipt=dict(status="complete", scene_revision=3, frame_id="web-frame-43"))
        self.finish.update(sceneRevision=3, inputMarks=[1, self.sample, next_sample])
        actions = [self.event, next_event]
        pending, confirmed = input_timings(self.start, self.finish, actions)
        self.assertIsNone(pending)
        self.assertEqual(confirmed["firstDrawnFrame"], 19)
        with patch.dict(self.event["paint"], revision=3), self.assertRaises(AssertionError):
            input_timings(self.start, self.finish, actions)
        next_sample["beforeFrame"] = 17
        with self.assertRaises(AssertionError):
            input_timings(self.start, self.finish, actions)

    def test_unverified_paint_cannot_supply_its_own_page_offset_or_shift_native_frames(self):
        self.reload_race(returned=17)
        event = dict(frameChanged=False, frameId="web-frame-41", sceneRevision=2,
                     frameReceipt=dict(status="pending", scene_revision=2, frame_id=None),
                     paint=dict(backend="rune", generation=1, revision=2, drawn_frames=18, pageFrameOffset=24))
        with patch.dict(self.start, inputMarks=[]):
            self.assertEqual(page_offset(self.start), 0)
        with self.assertRaises(ValueError):
            uikit_frame(event, "web-frame-", legacy=False)
        for bad in (-1, 23, 24.0, False, 41, None):
            with self.subTest(offset=bad), self.assertRaises(ValueError):
                uikit_frame(event, "web-frame-", legacy=False, web_offset=bad)
        self.assertEqual(uikit_frame(event, "web-frame-", legacy=False, web_offset=24), 42)
        with patch.dict(event["paint"], revision=3):
            self.assertEqual(uikit_frame(event, "web-frame-", legacy=False, web_offset=24), 42)
        with self.assertRaises(ValueError):
            uikit_frame(dict(event, frameId="frame-41"), "frame-", legacy=False, web_offset=24)

    def test_animation_without_a_scene_change_has_no_commit_measurement(self):
        self.event["sceneRevision"] = self.event["frameReceipt"]["scene_revision"] = 1
        self.sample["revision"] = self.finish["sceneRevision"] = 1
        del self.sample["commit"]
        self.assertEqual(self.read(), [None])
