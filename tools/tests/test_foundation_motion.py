import unittest

from tools.e2e.foundation_motion import check_navigation


class ShellMotionReportTest(unittest.TestCase):
    """Validate the assertions only. Actual output is produced by run-foundation-cli."""

    def setUp(self):
        self.report = {"mode":"deterministic_test", "restored":"live_debug", "start_us":0,
                       "start_frame":0, "samples":[], "at_retarget":{"board":23, "reader":11},
                       "events":[]}
        now = 0
        for frame, (delta, width) in enumerate(((45, 13), (45, 23), (45, 14), (45, 7), (90, 0)), 1):
            now += delta * 1000
            bounds = {"board":width, "reader":34 - width}
            self.report["samples"].append({"frame":frame, "now_us":now, "bounds":bounds,
                                           "delta_ms":delta, "resolved":bounds.copy()})
        for name, value in self.report["at_retarget"].items():
            track = "indicator-" + name + "-width"
            for kind in ("track_interrupted", "track_started"):
                self.report["events"].append({"track_id":track, "frame_index":2, "kind":kind,
                                              "value":{"value":value}})
            self.report["events"].append({"track_id":track, "frame_index":5, "kind":"track_completed"})

    def test_checks_the_layout_and_the_track(self):
        check_navigation(self.report)
        self.report["samples"][2]["bounds"]["board"] = 23
        with self.assertRaisesRegex(ValueError, "layout"):
            check_navigation(self.report)

    def test_rejects_visual_jump(self):
        self.report["at_retarget"]["reader"] = 34
        with self.assertRaisesRegex(ValueError, "jump"):
            check_navigation(self.report)

    def test_rejects_reset_track_even_if_rounded_layout_matches(self):
        self.report["events"][1]["value"]["value"] = 0
        with self.assertRaisesRegex(ValueError, "retarget"):
            check_navigation(self.report)

    def test_rejects_missing_completion(self):
        self.report["events"].pop()
        with self.assertRaisesRegex(ValueError, "complete"):
            check_navigation(self.report)

    def test_rejects_stale_frame(self):
        self.report["samples"][1]["frame"] = 1
        with self.assertRaisesRegex(ValueError, "frame"):
            check_navigation(self.report)
