"""Verify that the physical overlay checks reject false close receipts."""
import copy
import hashlib
import io
import json
import unittest
import zipfile

from PIL import Image, ImageDraw

from tools.e2e.uikit_anchors import PANELS, verify_press
from tools.verify_core_targets import verify_anchor_frames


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
                        data["captures"][state] = {"bytes": len(raw)}
                        if damage and stem == "03-popover-closed":
                            digest = "0" * 64
                        descriptor = {"sha256": digest, "byte_size": len(raw)}
                        archive.writestr(stem + ".json", json.dumps({"data": {"artifact": descriptor}}))
                        archive.writestr(stem + ".png", raw)
                    result[kind] = data
                archive.writestr("anchored-press.json", json.dumps(result))
                if damage:
                    with self.assertRaisesRegex(ValueError, "03-popover-closed"):
                        verify_anchor_frames(archive, "", result)
                else:
                    verify_anchor_frames(archive, "", result)
