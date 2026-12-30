"""MotionGroup scroll, clipped X11 trigger and live ownership in the same window."""
import copy
from importlib import import_module
from io import StringIO
from unittest import TestCase
from unittest.mock import Mock, patch

from tools.e2e.uikit_anchors import press_point
from tools.e2e.uikit_remount import BOX, ENDPOINTS, GROUP
from tools.e2e.uikit_remount_sources import SourceChecks, check_live_bounds
from tools.e2e.uikit_viewport import Body


class RemountOffsetTest(TestCase):
    def fixture(self, top=131.5, *, stale=False):
        def rect(x, y, width, height):
            return dict(x=x, y=y, width=width, height=height, coordinateSpace="window-logical", scaleFactor=1)

        y = top + 81.75
        viewport = rect(14, top, 1252, 388 - top)
        trigger = "showcase-shared-toggle-btn"
        tree = {GROUP: rect(26, y, 1228, 48), BOX: rect(26, y, 240, 28),
                ENDPOINTS[0]: rect(382, y, 110, 32), ENDPOINTS[1]: rect(502, y, 220, 48),
                trigger: rect(700, top + 37.5, 154, 36.25), "showcase-scroll-body": viewport}
        shifted = {key: dict(box, y=box["y"] - 56) for key, box in tree.items()}
        shifted["showcase-scroll-body"] = viewport
        # Both 1x hosts expose the first whole visible row, at 132 or 172.
        shifted[trigger] = dict(tree[trigger], y=top + .5, height=17.25)
        wheel = Mock()
        body = Body(viewport, Mock(side_effect=[tree, shifted, shifted, tree]), wheel)
        checks = SourceChecks.__new__(SourceChecks)
        def parent(bounds):
            return dict(sceneNodes=[dict(nodeId=i, publicId=key, bounds=bounds[key])
                                    for i, key in enumerate((GROUP, BOX, *ENDPOINTS), 10)])
        checks.group = Mock(side_effect=[parent(tree), parent(tree if stale else shifted)])
        return checks, body, tree, shifted

    def test_compact_window_shifts_the_whole_group_then_restores_it(self):
        for top in (131.5, 171.5):
            with self.subTest(viewport=top):
                checks, body, tree, shifted = self.fixture(top)
                receipt = checks.offset(body)
                body.wheel.assert_called_once_with(body.point, -56)
                members = {k: dict(v, bounds=shifted[k]) for k, v in receipt["before"].items()}
                point = press_point(receipt["visible"], "trigger")
                checks.check_offset(receipt, members, point)
                self.assertLess(point[1], receipt["trigger"]["y"])
                active = dict(source_element_id=ENDPOINTS[0], target_element_id=ENDPOINTS[1], progress=.25,
                              proxy_bounds=dict(x=412, y=shifted[GROUP]["y"], width=137.5, height=36))
                check_live_bounds(members, active)
                active["proxy_bounds"]["y"] = tree[GROUP]["y"]
                with self.assertRaises(AssertionError):
                    check_live_bounds(members, active)
                body.restore()
                body.wheel.assert_called_with(body.point, 57)
                self.assertEqual(body.distance, 0)

    def test_a_stale_source_or_an_unclipped_hit_cannot_drive_the_button(self):
        for dy, dh in ((-.5, .5), (1, -1), (0, 1)):
            checks, body, _, shifted = self.fixture()
            button = shifted["showcase-shared-toggle-btn"]
            button["y"] += dy
            button["height"] += dh
            with self.subTest(dy=dy, dh=dh), self.assertRaises(AssertionError):
                checks.offset(body)
        checks, body, _, _ = self.fixture(stale=True)
        with self.assertRaises(AssertionError):
            checks.offset(body)
        checks, body, _, shifted = self.fixture()
        shifted["showcase-shared-toggle-btn"]["y"] -= 5
        with self.assertRaises(AssertionError):
            checks.offset(body)

    def test_replaced_owner_stale_endpoint_and_outside_click_are_rejected(self):
        checks, body, tree, shifted = self.fixture()
        proof = checks.offset(body)
        members = {k: dict(v, bounds=shifted[k]) for k, v in proof["before"].items()}
        point = press_point(proof["visible"], "trigger")
        for name in (GROUP, BOX, *ENDPOINTS):
            for change in (dict(node=999), dict(bounds=tree[name]), dict(bounds=dict(shifted[name], width=0))):
                with self.subTest(name=name, change=change), self.assertRaises(AssertionError):
                    changed = copy.deepcopy(members)
                    changed[name].update(change)
                    checks.check_offset(proof, changed, point)
        for change in (dict(scaleFactor=2), dict(coordinateSpace="screen"), dict(x=-90)):
            with self.subTest(change=change), self.assertRaises(AssertionError):
                changed = dict(proof, viewport=dict(proof["viewport"], **change))
                checks.check_offset(changed, members, point)
        for bad in ([point[0], 130], press_point(proof["trigger"], "trigger")):
            with self.assertRaises(AssertionError):
                checks.check_offset(proof, members, bad)

    def test_cli_requires_remount_sources_and_owns_its_compact_height(self):
        driver = import_module("tools.e2e.run-uikit-cli-suite")
        with patch.object(driver, "run_suite") as run, patch("sys.stderr"):
            for flags in ([], ["--remount-cycles", "2"],
                          ["--remount-cycles", "2", "--remount-sources", "--native-height", "800"]):
                with patch("sys.argv", ["suite", "--remount-offset", *flags]), self.assertRaises(SystemExit):
                    driver.main()
            run.assert_not_called()
            with patch("sys.platform", "linux"), patch("sys.argv", [
                    "suite", "--remount-cycles", "3", "--remount-sources", "--remount-offset"]):
                if not __debug__:
                    with patch("sys.stderr", new_callable=StringIO) as error, self.assertRaises(SystemExit) as stop:
                        driver.main()
                    self.assertEqual(stop.exception.code, 2)
                    self.assertIn("requires Python assertions", error.getvalue())
                    run.assert_not_called()
                    return
                run.side_effect = RuntimeError("stop before startup")
                with self.assertRaisesRegex(RuntimeError, "stop before startup"):
                    driver.main()
            self.assertTrue(run.call_args.args[0].remount_offset)
