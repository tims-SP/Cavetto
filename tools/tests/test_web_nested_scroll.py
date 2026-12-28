"""Exercise the nested wheel driver across document, bridge and viewport changes."""
from importlib import import_module
from importlib.util import find_spec
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, patch


@unittest.skipUnless(find_spec("playwright"), "Preview acceptance requires Playwright")
class NestedWheelTests(unittest.TestCase):
    def setUp(self):
        with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1] / "e2e"), *sys.path]):
            self.runner = import_module("run-web-rendering")
            self.driver = import_module("web_nested_scroll")
        self.ready = Path(self.enterContext(TemporaryDirectory())) / "ready.json"

    def action(self, frame, requested):
        identity = f"web-frame-{self.offset + frame}"
        stage = dict(status="complete", scene_revision=9, frame_id=identity)
        stages = dict(LayoutComplete=stage.copy(), FrameComplete=stage.copy())
        outcome = dict(route="host_input", requestedTarget=requested, routedPublicId=self.body,
                       routedNodeId=7, resolvedPoint=[201, 488.5], listenerInvoked=False, eventDispatched=True,
                       sceneRevision=9, frameChanged=True, frameId=identity)
        return dict(frameId=identity, sceneRevision=9, outcome=outcome, receipt=dict(overall_ok=True, stages=stages))

    def nested(self, *, fault=None):
        nested = self.driver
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
                views.append(dict(origin=origin, frame=frame, node=7, generation=3, revision=9, x=0, y=offset,
                                  bounds=dict(x=200, y=460.5, width=1050, height=56, scaleFactor=1),
                                  rowY=507.5 - offset, firstVisible=not offset, lastVisible=bool(offset),
                                  outer=dict(node=1, offset=[0, 0], anchorY=416.25)))
            denied = dict(ok=False, method="host.input", error=dict(code='HOST_ACTION_FAILED', message='NODE_NOT_ACTIONABLE'))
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
            "row stationary": lambda v, s, f, r: v[2].update(rowY=507.5),
            "wrong endpoint": lambda v, s, f, r: v[-1].update(y=31, rowY=476.5),
            "wrong routing": lambda v, s, f, r: r[2]["data"]["outcome"].update(routedPublicId="showcase-scroll-body"),
        }.items():
            with self.subTest(name), self.assertRaises(AssertionError):
                self.nested(fault=fault)

    def test_nested_wheel_rejects_a_late_observation(self):
        with patch.object(self.runner, "time") as clock:
            clock.monotonic.side_effect = [10, 15.0001]
            with self.assertRaisesRegex(AssertionError, "exceeded 5 seconds"):
                self.nested()
