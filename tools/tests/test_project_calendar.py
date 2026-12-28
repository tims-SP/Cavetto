"""Check both the reading guide's point controls and its direct canvas input."""

import importlib
from pathlib import Path
import sys
import unittest
from unittest.mock import Mock, patch


with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1] / "e2e"), *sys.path]):
    guide = importlib.import_module("run-project-calendar")


class CalendarChartTest(unittest.TestCase):
    def test_selection_follows_the_point_and_its_current_value(self):
        current = {"name": "Point 3: 2", "states": {"checked": True, "selected": True}}
        status = {"name": "Point 3: 2"}
        stale = "Point 3: 20"
        for point, label, expected in (
            (current, status, True),
            (None, status, False),
            (current, None, False),
            (dict(current, name=stale), status, False),
            (current, {"name": stale}, False),
            (dict(current, name="Point 2: 2"), {"name": "Point 2: 2"}, False),
            (dict(current, states={"checked": False, "selected": True}), status, False),
            (dict(current, states={"checked": True, "selected": False}), status, False),
        ):
            with self.subTest(point=point, label=label):
                project = Mock()
                project.query.side_effect = {"daily-pages-point-3": point, "daily-pages-selection": label}.get
                self.assertIs(guide.point_selected(project, 3, 2), expected)

    def test_chart_click_requires_a_real_toggle_and_correct_screen_coordinates(self):
        for target in ("native", "web"):
            with self.subTest(target=target):
                project = Mock(target=target)
                project.node.return_value = {"bounds": dict(x=35, y=22, width=202, height=160,
                                                            coordinateSpace="window-logical", scaleFactor=1)}
                project.page.locator.return_value.bounding_box.return_value = dict(x=7, y=40, width=500, height=500)
                project.page.evaluate.return_value = True
                shown = False

                def state(control, field, expected):
                    self.assertEqual((control, field), ("toggle-rhythm", "expanded"))
                    self.assertIs(shown, expected)

                project.expect_state.side_effect = state
                pointer = project.window if target == "native" else project.page.mouse
                with self.assertRaises(AssertionError):
                    guide.chart_hit(project, 25, 120, expanded=True)
                expected = (60, 142) if target == "native" else (67, 182)
                pointer.click.assert_called_once_with(*expected)
                pointer.click.reset_mock()

                def toggle(x, y):
                    nonlocal shown
                    shown = not shown

                pointer.click.side_effect = toggle
                self.assertEqual(guide.chart_hit(project, 177, 48, expanded=True),
                                 [212, 70] if target == "native" else [219, 110])
                self.assertTrue(shown)
                pointer.click.assert_called_once()
                guide.chart_hit(project, 25, 120, expanded=False)
                self.assertFalse(shown)

    def test_web_chart_cannot_click_through_a_cover(self):
        project = Mock(target="web")
        project.node.return_value = {"bounds": dict(x=35, y=22, width=202, height=160)}
        project.page.locator.return_value.bounding_box.return_value = dict(x=7, y=40, width=500, height=500)
        project.page.evaluate.return_value = False
        with self.assertRaises(AssertionError):
            guide.chart_hit(project, 25, 120, expanded=True)
        project.page.mouse.click.assert_not_called()

    def test_rejects_partial_web_canvas_and_non_unit_native_scale(self):
        for target in ("native", "web"):
            with self.subTest(target=target):
                project = Mock(target=target)
                project.node.return_value = {"bounds": dict(x=35, y=22, width=202, height=160,
                                                            coordinateSpace="window-logical", scaleFactor=2)}
                project.page.locator.return_value.bounding_box.return_value = dict(x=0, y=40, width=236, height=500)
                with self.assertRaises(AssertionError):
                    guide.chart_hit(project, 25, 120, expanded=True)
                project.window.click.assert_not_called()
                project.page.mouse.click.assert_not_called()
