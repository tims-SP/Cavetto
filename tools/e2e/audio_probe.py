"""Observe a private Linux ALSA output without opening speakers or saving raw PCM.

Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
The caller must stop each child before exiting capture_audio. Its private
default PCM writes interleaved native f32 stereo into a bounded FIFO. The
null slave has no physical clock. Counts verify content, never latency.
"""
from contextlib import contextmanager
import math
import os
from pathlib import Path
import select
import struct
import sys
import tempfile
from threading import Event, Lock, Thread


_FRAME = struct.Struct("=ff")
_SILENCE = bytes(65536)


class AudioProbe:
    def __init__(self, env, directory, observer):
        # libasound parses double-quoted strings and expands % sequences in
        # filenames. Reject ambiguous paths instead of writing elsewhere.
        if any(c in str(directory) for c in ('"', "\\", "%", "\r", "\n", ":")):
            raise ValueError("Use a simple absolute temporary directory for ALSA")
        self.fifo = directory / "output.pcm"
        os.mkfifo(self.fifo, mode=0o600)
        config = directory / "alsa.conf"
        config.write_text('pcm.!default { type file slave.pcm "null" '
                          f'file "{self.fifo}" format "raw" }}\n'
                          'pcm.null { type null }\n', encoding="utf-8")
        pulse = directory / "pulse.conf"
        pulse.write_text("autospawn = no\n", encoding="ascii")
        self.overrides = {"ALSA_CONFIG_PATH": str(config), "PULSE_SERVER": "unix:/dev/null",
                          "PULSE_CLIENTCONFIG": str(pulse)}
        self.env = dict(env, **self.overrides)
        self.observer = observer
        self.stop = Event()
        self.lock = Lock()
        self.failure = None
        self.counts = dict(samples=0, nonzero_samples=0, invalid_samples=0, peak=0.0)

    def snapshot(self):
        """Return a coherent copy without waiting for a writer or callback."""
        with self.lock:
            if self.failure is not None:
                raise RuntimeError("Private audio monitor failed") from self.failure
            return self.counts.copy()

    def consume(self, block):
        peak = 0.0
        invalid = nonzero = 0
        # Most callbacks on a fast null PCM are underrun silence.
        if block != _SILENCE[:len(block)]:
            for left, right in _FRAME.iter_unpack(block):
                for sample in (left, right):
                    if not math.isfinite(sample) or abs(sample) > 1.0:
                        invalid += 1
                    elif sample:
                        nonzero += 1
                        peak = max(peak, abs(sample))
                if self.observer is not None and (left or right):
                    self.observer(left, right)
        with self.lock:
            self.counts["samples"] += len(block) // 4
            self.counts["nonzero_samples"] += nonzero
            self.counts["invalid_samples"] += invalid
            self.counts["peak"] = max(self.counts["peak"], peak)

    def pump(self, fd):
        carry = b""
        try:
            polls = select.poll()
            polls.register(fd, select.POLLIN)
            remaining = 1024 * 1024
            while True:
                if not self.stop.is_set():
                    if not polls.poll(50):
                        continue
                try:
                    data = os.read(fd, len(_SILENCE))
                except BlockingIOError:
                    if self.stop.is_set():
                        break
                    continue
                if self.stop.is_set():
                    remaining -= len(data)
                    if remaining < 0:
                        raise RuntimeError("Stop the application before the audio monitor")
                block = carry + data
                end = len(block) - len(block) % _FRAME.size
                carry = block[end:]
                if self.failure is None:
                    try:
                        self.consume(block[:end])
                    except Exception as error:
                        # Keep draining. A failed observer must never block a
                        # device thread inside the application's ALSA write.
                        with self.lock:
                            self.failure = error
            if carry:
                raise RuntimeError("Incomplete stereo frame")
        except Exception as error:
            with self.lock:
                self.failure = error


@contextmanager
def capture_audio(env, directory, *, observer=None):
    """Inject only into the test child using probe.env or probe.overrides.

    The optional observer receives every nonsilent stereo pair in FIFO order.
    Read probe.snapshot() again after exit for all samples written at close.
    """
    if sys.platform != "linux":
        raise RuntimeError("This audio monitor requires Linux ALSA")
    with tempfile.TemporaryDirectory(prefix="cv-audio-", dir=Path(directory).resolve()) as work:
        probe = AudioProbe(env, Path(work), observer)
        # The read/write handle keeps the FIFO available between seeks and
        # across app restarts. Only children given our private config write.
        fd = os.open(probe.fifo, os.O_NONBLOCK | os.O_RDWR | os.O_CLOEXEC)
        reader = Thread(target=probe.pump, args=(fd,), name="alsa-output", daemon=True)
        try:
            reader.start()
            try:
                yield probe
            finally:
                probe.stop.set()
                reader.join(timeout=5)
                if reader.is_alive():
                    raise RuntimeError("Audio observer did not stop")
            probe.snapshot()
        finally:
            os.close(fd)
