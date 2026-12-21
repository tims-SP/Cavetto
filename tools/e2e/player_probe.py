"""Check the Linux Player clock and output on two isolated ALSA devices.

Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
Only the generated test pattern is decoded. No microphone, speakers or system
configuration are involved. FFmpeg is a test fixture generator.
"""
from contextlib import contextmanager
import hashlib
import math
import os
from pathlib import Path
import select
import subprocess
import sys
import time

from audio_probe import capture_audio


def _replace(path, contents):
    # ALSA checks timestamps on open. Some releases compare whole seconds.
    stamp = path.stat().st_mtime + 5
    temporary = path.with_suffix(".next")
    with temporary.open("xb") as stream:
        stream.write(contents)
    os.utime(temporary, (stamp, stamp))
    temporary.replace(path)


@contextmanager
def disconnected(path):
    """Make the next open fail for a private PCM already closed by pause."""
    original = path.read_bytes()
    _replace(path, b"# No default PCM is available during this phase.\n")
    try:
        yield
    finally:
        _replace(path, original)


def _read(child, stage, command=None):
    if command:
        child.stdin.write(command)
    if not select.select([child.stdout], [], [], 25)[0]:
        raise RuntimeError(f"Player timed out at {stage}")
    line = child.stdout.readline(256).decode("ascii").split()
    if not line or line[0] != stage:
        raise RuntimeError(f"Unexpected Player response at {stage}")
    return line[1:]


def _count(monitor):
    snapshot = monitor.snapshot()
    if snapshot["invalid_samples"]:
        raise AssertionError("Invalid samples in the private output")
    return snapshot["nonzero_samples"]


def measured(stage, values, normal, fast):
    """Cross-check picture time against independent negotiated output streams."""
    start, end, frames, changed, double, missing, elapsed = values
    start, end, elapsed = float(start), float(end), float(elapsed)
    if double != str(stage == "double").lower() or missing != str(stage == "lost").lower():
        raise AssertionError("Reported playback state disagrees with the requested change")
    if not all(map(math.isfinite, (start, end, elapsed))) or min(start, elapsed) < 0:
        raise AssertionError("Invalid playback clock")
    if end - start < 1.59 or int(changed) < 3 or int(frames) < int(changed):
        raise AssertionError("Video did not advance through distinct decoded pictures")
    # A 1.6 s media interval spans 28+ frames at 18 fps. Allow at most
    # 250 ms of scheduling and frame-boundary error, well below the 800 ms
    # difference between the expected 1x and 2x elapsed times.
    speed = 2 if stage == "double" else 1
    if abs((end - start) / speed - elapsed) > .25:
        raise AssertionError(f"Wrong presentation rate or excessive load in {stage}")
    if stage == "lost":
        if normal or fast:
            raise AssertionError("A disconnected PCM received audio")
    elif stage == "double":
        if normal or fast < 1024:
            raise AssertionError("Expected output exclusively at 96 kHz")
    elif fast or normal < 1024:
        raise AssertionError("Expected output exclusively at 48 kHz")
    return {"mode": stage, "start": start, "end": end, "elapsed": elapsed, "speed": speed,
            "accepted_frames": int(frames), "changed_frames": int(changed),
            "audio_missing": missing == "true", "nonzero_48000": normal, "nonzero_96000": fast}


def _interval(child, monitors, stage, command=None):
    if _read(child, "ready", command) != [stage]:
        raise AssertionError("Unexpected transport mode")
    before = [_count(m) for m in monitors]
    values = _read(child, stage, b"M")
    return measured(stage, values, *(_count(m) - n for m, n in zip(monitors, before)))


def _play(child, monitors, config):
    intervals = [_interval(child, monitors, mode, command) for mode, command in
                 (("normal", None), ("double", b"D"), ("restored", b"N"))]
    position, frames = _read(child, "paused", b"P")
    with disconnected(config):
        before = [_count(m) for m in monitors]
        time.sleep(.4)
        intervals.append(_interval(child, monitors, "lost", b"R"))
        end, received = _read(child, "complete")
        if before != [_count(m) for m in monitors]:
            raise AssertionError("Samples after device loss")
        if float(end) <= float(position) or int(received) <= int(frames):
            raise AssertionError("The picture stopped with the audio device")
        if child.wait(timeout=12) != 0:
            raise RuntimeError("Player failed on shutdown")
    return {"intervals": intervals, "paused_at": float(position), "stopped_at": float(end),
            "accepted_frames": int(received)}


def check_player(binary, directory):
    """Run the Cargo example with no inherited user device configuration."""
    root = Path(directory).resolve()
    root.mkdir(mode=0o700)
    media = root / "sequence.mp4"
    subprocess.run(["ffmpeg", "-nostdin", "-loglevel", "error", "-filter_threads", "1", "-f", "lavfi",
                    "-i", "testsrc2=duration=25:size=96x54:rate=18", "-f", "lavfi", "-i",
                    "sine=frequency=440:sample_rate=48000:duration=25", "-ac", "2", "-c:v", "mpeg4",
                    "-g", "18", "-threads", "1", "-q:v", "6", "-c:a", "aac", "-b:a", "96k",
                    "-shortest", media], check=True, timeout=120)
    env = {"HOME": str(root), "XDG_RUNTIME_DIR": str(root), "CAVETTO_PRIVATE_ALSA_PROBE": "1"}
    with capture_audio(env, root) as normal, capture_audio(env, root) as fast:
        # ALSA substitutes the negotiated rate, channels and actual PCM format.
        # Only the two expected formats have a destination, each a separate FIFO.
        fmt = "FLOAT_LE" if sys.byteorder == "little" else "FLOAT_BE"
        for rate, monitor in ((48000, normal), (96000, fast)):
            destination = root / f"{rate}-2-{fmt}"
            destination.mkdir()
            os.link(monitor.fifo, destination / "output.pcm")
        config = root / "private.conf"
        config.write_text('pcm.!default { type file slave.pcm "null" '
                          f'file "{root}/%r-%c-%f/output.pcm" format "raw" }}\n'
                          'pcm.null { type null }\n', encoding="utf-8")
        with subprocess.Popen([binary], cwd=root, env=dict(normal.env, ALSA_CONFIG_PATH=str(config)),
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              stderr=subprocess.DEVNULL, bufsize=0) as child:
            try:
                report = _play(child, (normal, fast), config)
            finally:
                if child.poll() is None:
                    child.kill()
                    child.wait()
    report.update(fixture_sha256=hashlib.sha256(media.read_bytes()).hexdigest(),
                  total_nonzero_48000=_count(normal), total_nonzero_96000=_count(fast))
    return report
