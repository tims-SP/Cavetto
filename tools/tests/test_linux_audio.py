"""Private ALSA monitor and stereo content assertions."""
import importlib
import os
from pathlib import Path
import struct
import sys
import tempfile
import unittest
from unittest.mock import patch


DRIVERS = Path(__file__).resolve().parents[1] / "e2e"
with patch.object(sys, "path", [str(DRIVERS), *sys.path]):
    import audio_probe
    probe = importlib.import_module("run-linux-audio")


@unittest.skipUnless(sys.platform == "linux", "Linux ALSA output monitor")
class AudioMonitorTest(unittest.TestCase):
    def test_partial_writes_silence_and_invalid_data(self):
        with tempfile.TemporaryDirectory(prefix="test audio ") as root:
            env = {"HOME": "/unused"}
            with audio_probe.capture_audio(env, root) as audio:
                self.assertEqual(env, {"HOME": "/unused"})
                config = Path(audio.env["ALSA_CONFIG_PATH"])
                self.assertIn(str(audio.fifo), config.read_text())
                self.assertEqual(audio.snapshot()["samples"], 0)
                block = struct.pack("=8f", 0, 0, 0.5, -0.25, float("nan"), float("inf"), -2, 0)
                for start, end in ((0, 3), (3, 29), (29, 32)):
                    with audio.fifo.open("wb") as writer:
                        writer.write(block[start:end])
            self.assertEqual(audio.snapshot(), dict(samples=8, nonzero_samples=2, invalid_samples=3, peak=0.5))
            self.assertFalse(config.exists())

    def test_observer_errors_cannot_block_writer(self):
        def fail(left, right):
            raise AssertionError("invalid pair")
        with tempfile.TemporaryDirectory() as root:
            with self.assertRaisesRegex(RuntimeError, "monitor failed"):
                with audio_probe.capture_audio({}, root, observer=fail) as audio:
                    with audio.fifo.open("wb") as writer:
                        writer.write(struct.pack("=ff", 1, 1) * 65536)
            self.assertFalse(audio.fifo.exists())

    def test_rejects_partial_frame_at_eof(self):
        with tempfile.TemporaryDirectory() as root:
            with self.assertRaisesRegex(RuntimeError, "monitor failed"):
                with audio_probe.capture_audio({}, root) as audio:
                    audio.fifo.write_bytes(b"x")

    def test_rejects_ambiguous_alsa_paths(self):
        for marker in ('"', "\\", "%s", ":", "\n"):
            with tempfile.TemporaryDirectory(prefix=marker) as root:
                with self.assertRaises(ValueError):
                    with audio_probe.capture_audio({}, root):
                        self.fail("Unescaped configuration path")

    def test_rejects_stale_seek_samples_swapped_channels_and_duplicates(self):
        for frames, frame in ((0, tuple(reversed(probe.FIRST))), (4800, probe.FIRST),
                              (4800, (0.75, -0.75)), (7200, probe.AFTER)):
            seq = probe.Sequence()
            seq.frames = frames
            with self.assertRaises(AssertionError):
                seq.observe(*frame)

    def test_observed_sequence_releases_each_acknowledgement_in_order(self):
        seq = probe.Sequence()
        for _ in range(4799):
            seq.observe(*probe.FIRST)
        self.assertFalse(seq.first.is_set())
        seq.observe(*probe.FIRST)
        self.assertTrue(seq.first.is_set())
        self.assertFalse(seq.after.is_set())
        for _ in range(2400):
            seq.observe(*probe.AFTER)
        self.assertTrue(seq.after.is_set())
        self.assertEqual(seq.frames, 7200)
