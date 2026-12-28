"""Golden diff must distinguish the live Rune capture from its annotated counterpart."""
import hashlib
from importlib import import_module
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
with patch.object(sys, "path", [str(ROOT / "tools/e2e"), *sys.path]):
    harness = import_module("verify-devtools-convergence")


class OverlayDiffTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.visual = Path(tmp.name)
        # Stand-ins for opaque CLI files. Decoding is exercised against the real Host.
        self.captures = []
        for name in ("offscreen", "annotated", "diff"):
            path = self.visual / (name + ".png")
            path.write_bytes(b"\x89PNG\r\n\x1a\n" + name.encode())
            self.captures.append({
                "captureSource": "offscreen_scene", "width": 320, "height": 160,
                "artifact": {"sha256": hashlib.sha256(path.read_bytes()).hexdigest()},
            })
        self.scene, self.overlay, diff = self.captures
        self.overlay.update(captureClass="annotated_debug_overlay", boundsCount=1, goldenModified=False)
        self.outcome = dict(matched=False, total_pixels=51200, mismatched_pixels=2,
                            mismatch_ratio=2 / 51200, max_channel_delta=1,
                            max_channel_diff_allowed=0, max_mismatch_ratio_allowed=0.0,
                            width=320, height=160, expected_width=320, expected_height=160)
        self.result = dict(captureSource="provided_png", outcome=self.outcome,
                           diffArtifact=dict(kind="golden_diff_png", **diff["artifact"]))

    def verify(self):
        harness.verify_overlay_diff(self.visual, self.scene, self.overlay, self.result)

    def test_real_difference_required(self):
        self.verify()
        for record, key, value in [
            (self.scene, "captureSource", "window_frame"), (self.overlay, "captureSource", "provided_png"),
            (self.overlay, "goldenModified", True), (self.overlay, "boundsCount", 0),
            (self.overlay, "captureClass", "unknown"), (self.result, "captureSource", "offscreen_scene"),
            (self.outcome, "matched", True), (self.outcome, "matched", 0),
            (self.outcome, "mismatched_pixels", 0), (self.outcome, "mismatched_pixels", True),
            (self.outcome, "mismatched_pixels", 51201), (self.outcome, "max_channel_delta", 0),
            (self.outcome, "expected_height", 159), (self.outcome, "width", 319),
            (self.outcome, "mismatch_ratio", 0.0), (self.outcome, "mismatch_ratio", float("nan")),
            (self.outcome, "total_pixels", 42),
            (self.outcome, "max_channel_diff_allowed", 2), (self.outcome, "max_mismatch_ratio_allowed", 1),
            (self.result["diffArtifact"], "kind", "capture_png"),
        ]:
            with self.subTest(key=key, value=value), patch.dict(record, {key: value}):
                with self.assertRaises(ValueError):
                    self.verify()

    def test_substituting_scene_for_overlay_rejected(self):
        scene = (self.visual / "offscreen.png").read_bytes()
        (self.visual / "annotated.png").write_bytes(scene)
        self.overlay["artifact"] = self.scene["artifact"]
        with self.assertRaises(ValueError):
            self.verify()

    def test_mismatched_files_rejected(self):
        for name in ("offscreen", "annotated", "diff"):
            with self.subTest(name=name):
                path = self.visual / (name + ".png")
                old = path.read_bytes()
                path.write_bytes(old + b"changed")
                with self.assertRaises(ValueError):
                    self.verify()
                path.write_bytes(old)
