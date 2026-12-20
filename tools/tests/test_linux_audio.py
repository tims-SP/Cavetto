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
    import player_probe
    probe = importlib.import_module("run-linux-audio")


@unittest.skipUnless(sys.platform == "linux", "Linux ALSA output monitor")
class AudioMonitorTest(unittest.TestCase):
    def test_private_output_restored_even_on_interrupted_disconnect(self):
        with tempfile.TemporaryDirectory() as root, audio_probe.capture_audio({}, root) as audio:
            config = Path(audio.env["ALSA_CONFIG_PATH"])
            original = config.read_bytes()
            stamp = config.stat().st_mtime
            with self.assertRaisesRegex(RuntimeError, "failure"):
                with player_probe.disconnected(config):
                    self.assertNotIn(b"pcm.!default", config.read_bytes())
                    self.assertGreater(config.stat().st_mtime, stamp)
                    raise RuntimeError("failure")
            self.assertEqual(config.read_bytes(), original)
            self.assertFalse(config.with_suffix(".next").exists())

    def test_output_rate_and_clock_must_both_change(self):
        mode = "1.2 2.8 17 5 true false 0.80".split()
        result = player_probe.measured("double", mode, 0, 55000)
        self.assertEqual(result["speed"], 2)
        for normal, fast in ((10000, 0), (8, 5000), (0, 0)):
            with self.assertRaisesRegex(AssertionError, "96 kHz"):
                player_probe.measured("double", mode, normal, fast)
        for value in ("1.6", "nan", "inf", "0"):
            with self.assertRaises(AssertionError):
                player_probe.measured("double", [*mode[:-1], value], 0, 55000)
        restored = "6.1 7.8 60 12 false false 1.71".split()
        self.assertEqual(player_probe.measured("restored", restored, 55000, 0)["speed"], 1)
        with self.assertRaisesRegex(AssertionError, "48 kHz"):
            player_probe.measured("restored", restored, 55000, 7000)

    def test_lost_output_requires_video_progress_warning_and_no_pcm(self):
        mode = "7 8.6 55 13 false true 1.60".split()
        self.assertTrue(player_probe.measured("lost", mode, 0, 0)["audio_missing"])
        for index, value in ((1, "7"), (3, "0"), (5, "false")):
            changed = mode.copy()
            changed[index] = value
            with self.assertRaises(AssertionError):
                player_probe.measured("lost", changed, 0, 0)
        with self.assertRaisesRegex(AssertionError, "disconnected PCM"):
            player_probe.measured("lost", mode, 2, 0)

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
