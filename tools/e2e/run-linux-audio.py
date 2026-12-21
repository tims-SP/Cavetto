#!/usr/bin/env python3
"""Check stereo output and seek on the exact archive used by the desktop.

Requires Linux, cc and the ALSA runtime with file and null PCM support.
The private software output verifies bytes. It does not exercise speakers.
Optionally build the Player probe with
    cargo build --locked -p cavetto-host-video --example audio_probe
and pass --player target/debug/examples/audio_probe. This additionally
requires ffmpeg to generate a temporary local video for the test.
"""
import argparse
import hashlib
import json
from pathlib import Path
import platform
import subprocess
import tempfile
from threading import Event
import time

from audio_probe import capture_audio
from player_probe import check_player


HERE = Path(__file__).resolve().parent
NATIVE = HERE.parents[1] / "crates" / "cavetto-host-video" / "native"
FIRST = (0.125, -0.375)
AFTER = (-0.25, 0.5)


def digest(path):
    with path.open("rb") as source:
        result = hashlib.sha256()
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            result.update(chunk)
        return result.hexdigest()


class Sequence:
    def __init__(self):
        self.frames = 0
        self.first = Event()
        self.after = Event()

    def observe(self, left, right):
        expected = FIRST if self.frames < 4800 else AFTER
        if (left, right) != expected or self.frames >= 7200:
            raise AssertionError("Unexpected left or right sample, ordering or stale seek data")
        self.frames += 1
        if self.frames == 4800:
            self.first.set()
        elif self.frames == 7200:
            self.after.set()


def play(binary, root):
    sequence = Sequence()
    with capture_audio({"HOME": str(root), "XDG_RUNTIME_DIR": str(root),
                        "CAVETTO_PRIVATE_ALSA_PROBE": "1"}, root,
                       observer=sequence.observe) as output:
        with subprocess.Popen([binary], cwd=root, env=output.env, stdin=subprocess.PIPE,
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as player:
            try:
                for ready, receipt in ((sequence.first, b"A"), (sequence.after, b"B")):
                    deadline = time.monotonic() + 10
                    while not ready.wait(0.05):
                        output.snapshot()
                        if player.poll() is not None:
                            raise RuntimeError("Private PCM failed to open or terminated early")
                        if time.monotonic() > deadline:
                            raise RuntimeError("Timed out waiting for stereo output")
                    player.stdin.write(receipt)
                    player.stdin.flush()
                if player.wait(timeout=10) != 0:
                    raise RuntimeError("Native output could not complete playback")
            finally:
                if player.poll() is None:
                    player.kill()
                    player.wait()
    counts = output.snapshot()
    if (sequence.frames != 7200 or counts["nonzero_samples"] != 14400 or
            counts["invalid_samples"] or counts["peak"] != 0.5):
        raise AssertionError("Incomplete or invalid samples received")
    return counts


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archive", required=True, type=Path, help="Cargo-built libcavetto_media.a")
    parser.add_argument("--player", type=Path, help="Cargo-built audio_probe example for clock and output loss")
    parser.add_argument("--out", required=True, type=Path, help="New report directory")
    args = parser.parse_args()
    if platform.system() != "Linux":
        parser.error("This test requires Linux ALSA")
    archive = args.archive.resolve(strict=True)
    source = HERE / "audio_probe.c"
    before = digest(archive)
    args.out.mkdir(mode=0o700, parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix="cv-pcm-") as temp:
        root = Path(temp)
        binary = root / "probe"
        subprocess.run(["cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-I", NATIVE,
                        source, archive, "-ldl", "-lpthread", "-lm", "-o", binary],
                       check=True, timeout=120)
        if digest(archive) != before:
            raise RuntimeError("The media archive changed during linking")
        counts = play(binary, root)
        report = {"system": platform.system(), "arch": platform.machine(), "kernel": platform.release(),
                  "compiler": subprocess.check_output(["cc", "--version"], text=True).splitlines()[0],
                  "output": "ALSA file PCM with private FIFO and null slave",
                  "format": "interleaved stereo f32", "rate": 48000,
                  "archive_sha256": before, "probe_sha256": digest(binary),
                  "source_sha256": {p.name: digest(p) for p in
                                    (source, NATIVE / "audio.h", HERE / "audio_probe.py", Path(__file__))},
                  "before_seek": {"frame": FIRST, "count": 4800},
                  "discarded": {"frame": [0.75, -0.75], "count": 2048},
                  "after_seek": {"frame": AFTER, "count": 2400},
                  "observed": counts, "exact_sequence": True}
        if args.player:
            example = args.player.resolve(strict=True)
            original = digest(example)
            player = check_player(example, root / "player")
            if digest(example) != original:
                raise RuntimeError("Player example changed during testing")
            report["player"] = dict(player, executable_sha256=original)
            for p in (HERE / "player_probe.py", NATIVE.parent / "examples" / "audio_probe.rs"):
                report["source_sha256"][p.name] = digest(p)
    (args.out / "summary.json").write_text(json.dumps(report, indent=2) + "\n")
    print("Verified stereo samples before and after seek on a private ALSA software device.")
    if args.player:
        print("Verified Player output at both speeds and moving pictures after device loss.")


if __name__ == "__main__":
    main()
