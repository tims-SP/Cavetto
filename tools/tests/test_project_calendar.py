"""Check the reading guide's Chart controls independently of canvas hit testing."""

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
