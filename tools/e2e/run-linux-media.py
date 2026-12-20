#!/usr/bin/env python3
"""Exercise Linux Foundation media apps with XTEST on an isolated Xvfb desktop.

Run from a workspace containing the Foundation bundles and a native Rune Host.
The CLI locates painted controls and checks host.input.dispatched. Each
action is a single real X11 click, including while the playback clock updates.
FFmpeg generates a local test file before launch. Audio is routed to an isolated
ALSA null PCM. This check makes no claim about a loudspeaker or microphone.
"""
from contextlib import contextmanager, suppress
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
from unittest.mock import patch

from PIL import Image, ImageChops

from audio_probe import capture_audio
from foundation_x11 import FoundationWindow, run_linux_check
from media_scenario import check_preview, exercise_libraries, start_playlist, trim_playlist, verify_libraries
from project_sdk import require, sha256, until


WIDTH, HEIGHT = 160, 90
# Leave a full minute for the restart and pause checks, even after
# a high-load 48 s pause and a ten-second seek. Keep the old pause limits.
MARKERS = ("ff0000", "0000ff", "00ff00", "ffff00", "ff00ff", "00ffff",
           "ff8000", "0080ff", "80ff00", "8000ff", "ff0080", "00ff80")


def cue(segment):
    return f"Local subtitle {segment + 1} · 字幕"


def track():
    def timestamp(seconds):
        minutes, second = divmod(seconds, 60)
        return f"00:{minutes:02d}:{second:02d},000"

    return "\n\n".join(
        f"{i + 1}\n{timestamp(i * 10)} --> {timestamp((i + 1) * 10)}\n{cue(i)}"
        for i in range(len(MARKERS))
    ) + "\n"


def seed(home):
    """Supply only files a user could have put in Home."""
    home.mkdir(parents=True, exist_ok=True)
    small = Image.new("RGB", (3, 2))
    small.putdata([(255, 0, 0), (0, 255, 0), (0, 0, 255),
                   (128, 128, 128), (5, 125, 245), (255, 255, 255)])
    small.save(home / "a.jpg")
    small.save(home / "b.png")
    (home / "a.txt").write_text("Chapter 1\nAnother story", encoding="utf-8")
    (home / "b.txt").write_text("第1章\n江上有清风。\n第三段", encoding="utf-8")
    (home / "captions.srt").write_text(track(), encoding="utf-8")
    # Each ten-second segment has its own marker. A seek must change the
    # corresponding picture as well as the position label and the active cue.
    marker = ",".join(f"drawbox=x=0:y=0:w=40:h=24:color=0x{color}:t=fill:enable='gte(t,{i * 10})'"
                      for i, color in enumerate(MARKERS))
    subprocess.run(["ffmpeg", "-loglevel", "error", "-nostdin", "-filter_threads", "1", "-f", "lavfi", "-i",
                    f"testsrc2=s={WIDTH}x{HEIGHT}:r=15", "-f", "lavfi", "-i", "sine=frequency=440", "-t", str(len(MARKERS) * 10),
                    "-vf", marker, "-threads", "1", "-c:v", "mpeg4", "-c:a", "aac", home / "a.mp4"], check=True, timeout=90)
    shutil.copyfile(home / "a.mp4", home / "b.mp4")
    return {p.name: sha256(p) for p in home.iterdir() if p.is_file()}


class NativeMedia(FoundationWindow):
    def __init__(self, options, env, host, cli, storage, audio):
        super().__init__(options, env, host, cli)
        self.home = storage
        self.audio = audio
        self.report.update(player="inline", audioTarget="ALSA null + FIFO", audio={}, frames=[], videoSamples={},
                           dispatch=[])

    @contextmanager
    def session(self):
        with super().session():
            offset = len(self.report["clicks"])
            start = self.cli("status")["storeHealth"]["last_committed_store_sequence"]
            try:
                yield
            except Exception:
                # Keep the original failure even when the host itself stopped.
                with suppress(Exception):
                    self.check_dispatch(start, offset)
                raise
            self.check_dispatch(start, offset)

    def check_dispatch(self, start, offset):
        telemetry = self.cli("status")["telemetry"]
        counters = {field: telemetry[field] for field in ("failed_dispatches", "stale_dispatches", "failed_publishes")}
        events = []
        self.report["dispatch"].append({**counters, "events": events})
        rows = self.cli("trace", "--event", "host.input.dispatched", "--after-seq", str(start), "--limit", "128")
        for row in rows["events"]:
            event = row["envelope"]
            payload = event["payload"]
            if payload["input_kind"] == "click" and payload.get("target_element_id", "").startswith("video-"):
                require(payload["backend"] == "rune" and event["origin"]["actor"] == "user"
                        and event["origin"]["channel"] == "host_ui", "Unexpected video input source")
                events.append({**payload, "storeSequence": row["store_sequence"]})
        expected = [click for click in self.report["clicks"][offset:] if click["id"].startswith("video-")]
        require(not any(counters.values()), f"Rejected input or publication during playback: {counters}")
        require([e["target_element_id"] for e in events] == [click["id"] for click in expected],
                "Each physical video click must dispatch exactly once in the original order")
        require(len({e["host_event_id"] for e in events}) == len(events), "Repeated video event ID")
        for event, click in zip(events, expected):
            require(click["before"] <= event["scene_revision"] < click["committed"],
                    "Video event did not correspond to its observed click and resulting scene")

    def preview(self, name):
        x, y, width, height = self.bounds(self.node("image-preview")[0])
        with Image.open(self.snapshot(name)) as shot:
            check_preview(shot.crop((x, y, x + width, y + height)), name)

    def read_home(self, name):
        path = (self.home / name).resolve(strict=True)
        require(path.is_relative_to(self.home.resolve()) and path.is_file(), "Unexpected Home target")
        data = {"sha": sha256(path), "bytes": path.stat().st_size}
        if path.suffix == ".png":
            with path.open("rb") as raw:
                data["signature"] = list(raw.read(8))
            with Image.open(path) as image:
                data.update(size=list(image.size), pixels=list(image.convert("RGBA").tobytes()))
        elif path.suffix == ".md":
            data["text"] = path.read_text(encoding="utf-8")
        return data

    def absent(self, name):
        def gone():
            data = self.cli("query", "--id", name)
            return data["boundsConsistent"] and not data["matches"]
        until(gone, f"{name} removed from the active scene", timeout=20)

    def source_open(self):
        # The linked decoder reads an already authorized file. Check the
        # owner's actual handle, not just whether the UI stopped painting.
        expected = (self.home / "a.mp4").stat()
        for fd in Path(f"/proc/{self.pid}/fd").iterdir():
            try:
                if os.path.samestat(expected, fd.stat()):
                    return True
            except FileNotFoundError:
                continue  # A polling RPC can close its socket mid-enumeration.
        return False

    def released(self):
        self.absent("video-output")
        self.absent("video-caption-text")
        until(lambda: not self.source_open(), "release of the source file", timeout=20)

    def play(self, name, *, from_pause=False):
        if from_pause:
            self.node("video-output")
            require(self.source_open(), "Pausing unexpectedly closed the media source")
        else:
            self.released()
            self.node("video-device", "Leaving this page")
        baseline = self.audio.snapshot()
        active = self.click("video-play", "video-position", "Playing")
        if name == "resumed":
            # Sample the clock and cue in one painted scene before additional
            # audio and file checks can move playback into the next segment.
            details, revision = self.node("video-details")
            clock, = [item for item in details["children"] if item["id"] == "video-position"]
            caption, = [item for item in details["children"] if item["id"] == "video-caption-text"]
            segment = int(self.seconds(active) // 10)
            require("Playing" in clock["name"] and int(self.seconds(clock) // 10) == segment,
                    "Resume sample crossed a segment boundary")
            require(caption["name"] == cue(segment), "Resumed caption does not match the clock")
            self.report["resumedCaption"] = dict(revision=revision, position=self.seconds(clock),
                                                 text=caption["name"])
            self.frame("resumed", segment=segment)
        self.absent("video-device")
        self.absent("video-audio-unavailable")
        require(self.source_open(), "No video source held by the native host")

        def audible():
            current = self.audio.snapshot()
            require(not current["invalid_samples"], "Decoder emitted invalid PCM samples")
            return current["nonzero_samples"] - baseline["nonzero_samples"] >= 1024

        until(audible, "non-silent PCM from this playback", timeout=10)
        current = self.audio.snapshot()
        self.report["audio"][name] = {
            field: current[field] - baseline[field] for field in ("samples", "nonzero_samples", "invalid_samples")
        }
        return active

    def frame(self, name, *, different=None, segment=None):
        """Sample only the moving movie, excluding the title, clock and subtitles."""
        self.window.active()
        require(int(self.window.command("getwindowpid", self.window.wid)) == self.pid,
                "Capture must belong to the Foundation window")
        slot, _ = self.node("video-output")
        x, y, w, h = self.bounds(slot)
        factor = slot["bounds"]["scaleFactor"]
        # Width and height are rounded separately when converting the
        # logical 16:9 slot to X11 pixels. Only one pixel may be lost.
        expected = min(360 * factor, max(144 * factor, w * 9 / 16))
        require(factor == self.scale and w > 0 and abs(h - expected) <= 1,
                f"Unexpected video layout {w}×{h} at {factor}×, expected height {expected:g}")
        require(0 <= x <= self.client[0] - w and 0 <= y <= self.client[1] - h,
                "Video slot must be fully visible")
        scale = min(w / WIDTH, h / HEIGHT)
        left = x + (w - WIDTH * scale) / 2
        top = y + (h - HEIGHT * scale) / 2

        def sample():
            with Image.open(self.snapshot(name)) as shot:
                picture = shot.convert("RGB")
                require(picture.size == self.client, "Unexpected X11 client dimensions")
                box = (round(left), round(top), round(left + WIDTH * scale), round(top + HEIGHT * .65 * scale))
                rgb = picture.crop(box)
            red, green, blue = rgb.split()
            contrast = max(ImageChops.difference(red, ch).getextrema()[1] for ch in (green, blue))
            # A bright cue on an otherwise dark, undecoded video is insufficient.
            if contrast <= 150 or rgb.getcolors(maxcolors=500) is not None:
                return None
            marker = rgb.getpixel((round(16 * scale), round(12 * scale)))
            observed = next((i for i, color in enumerate(MARKERS)
                             if all(abs(a - b) < 50 for a, b in zip(marker, bytes.fromhex(color)))), None)
            if observed is None or (segment is not None and observed != segment):
                return None
            motion = rgb.crop((round(42 * scale), 0, rgb.width, rgb.height))
            digest = hashlib.sha256(motion.tobytes()).hexdigest()
            if digest == different:
                return None
            self.report["videoSamples"][name] = {
                "bounds": [x, y, w, h], "marker": marker, "segment": observed, "contrast": contrast, "motion": digest,
            }
            return digest

        return until(sample, f"decoded inline picture for {name}", timeout=20)

    def paused_picture(self, name, position):
        segment = int(position // 10)
        caption = self.node("video-caption-text", cue(segment))[0]
        x, y, width, height = self.bounds(caption)
        require(width > 0 and height > 0 and 0 <= x <= self.client[0] - width and 0 <= y <= self.client[1] - height,
                "Active subtitle must have a visible painted area")
        first = self.frame(name, segment=segment)
        before = self.audio.snapshot()["nonzero_samples"]
        # At 15 fps this interval spans at least six encoded frames.
        started = time.monotonic()
        until(lambda: time.monotonic() - started >= .4, "pause interval", timeout=5)
        again = self.frame(name + "-still", segment=segment)
        require(again == first, "Video continued to change after the pause acknowledgment")
        delta = self.audio.snapshot()["nonzero_samples"] - before
        self.report["audio"][name] = {"nonzero_samples": delta, "seconds": time.monotonic() - started}
        require(delta == 0, "Audio continued after the pause acknowledgment")
        require(self.position("Paused") == position, "Paused clock advanced")
        return (x, y, x + width, y + height)

    @staticmethod
    def seconds(node):
        return float(node["name"].split("s", 1)[0])

    def position(self, state):
        return self.seconds(self.node("video-position", state)[0])

    def verify_video(self):
        self.released()
        self.node("video-subtitle-target", "Subtitles for a.mp4")
        self.node("video-caption-file", "File to load · captions.srt")
        self.click("video-subtitle", "video-subtitle-state", "Subtitles loaded")
        self.click("video-clear-subtitle", "video-status", "Subtitles cleared")
        self.node("video-subtitle-state", "Load a subtitle file")
        self.click("video-subtitle", "video-subtitle-state", "Subtitles loaded")
        self.play("started")
        first = self.frame("frame-0")
        second = self.frame("frame-1", different=first)
        self.report["frames"] = [first, second]

        def progressing():
            position = self.position("Playing")
            require(position < 49, "Insufficient playback left to test a ten second seek")
            return 1 <= position % 10 < 5

        until(progressing, "clock progression away from a caption boundary", timeout=25)
        stopped = self.click("video-pause", "video-position", "Paused")
        position = self.seconds(stopped)
        require(0 < position < 50, "No seekable playback progress")
        self.report["paused"] = position
        caption_box = self.paused_picture("paused", position)
        with Image.open(self.options.out / "paused.png") as image:
            caption = image.convert("RGB").crop(caption_box)
        low, high = caption.convert("L").getextrema()
        require(high - low > 80, "Missing subtitle glyphs in the painted area")
        self.click("video-clear-subtitle", "video-status", "Subtitles cleared")
        self.absent("video-caption-text")
        with Image.open(self.snapshot("cleared")) as image:
            cleared = image.convert("RGB").crop(caption_box)
        changed = ImageChops.difference(caption, cleared).convert("L").histogram()
        self.report["changedCaptionPixels"] = sum(changed[40:])
        require(self.report["changedCaptionPixels"] >= 30, "Clearing the paused subtitle did not change pixels")
        self.click("video-subtitle", "video-caption-text", cue(int(position // 10)))
        expected = round(position + 10, 1)
        self.click("video-forward", "video-position", f"{expected:.1f}s · Paused")
        self.node("video-status", "Paused")
        self.paused_picture("seek", expected)
        self.report["seek"] = expected
        self.click("nav-books", "book-bookmark", "Remove bookmark")
        self.released()
        self.report["playerReleased"] = True
        self.click("nav-video", "video-position", "Paused")
        self.released()
        return expected

    def verify_resume(self, expected):
        restored = self.click("nav-video", "video-position", "Paused")
        position = self.seconds(restored)
        require(abs(position - expected) <= .2, "Restored checkpoint differs from seek")
        self.node("video-current", "a.mp4")
        self.node("video-subtitle-state", "Subtitles loaded")
        self.released()
        self.report["restored"] = position
        self.snapshot("restored-playlist")
        active = self.play("resumed")
        resumed = self.seconds(active)
        require(position - .2 <= resumed <= position + 4, "Playback did not resume from the saved position")
        self.report["resumed"] = resumed
        stopped = self.seconds(self.click("video-pause", "video-position", "Paused"))
        self.paused_picture("restored-pause", stopped)
        self.play("unpaused", from_pause=True)
        self.frame("unpaused", different=self.report["videoSamples"]["restored-pause"]["motion"])
        until(lambda: self.position("Playing") > stopped, "resumed clock after pause", timeout=10)
        self.click("nav-books", "book-bookmark", "Remove bookmark")
        self.released()
        self.report["releasedWhilePlaying"] = True


def main():
    view = None

    def drive(options, env, *, host, cli, storage, **_):
        nonlocal view
        view = NativeMedia(options, env, host, cli, storage, audio)
        originals = seed(storage)
        view.report["fixtures"] = originals
        with view.session():
            exports = exercise_libraries(view, view.read_home, view.preview)
            start_playlist(view)
            expected = view.verify_video()
            trim_playlist(view)
        with view.session():
            verify_libraries(view, view.read_home, view.preview, exports)
            view.verify_resume(expected)
        require(all(sha256(storage / name) == old for name, old in originals.items()), "Original file changed")

    try:
        with tempfile.TemporaryDirectory(prefix="cavetto-audio-") as temp, capture_audio(os.environ, Path(temp)) as audio:
            with patch.dict(os.environ, audio.overrides):
                run_linux_check(drive, __doc__, 1152, 1050)
        # Both X11 processes have exited and the bounded PCM reader drained.
        view.report["audio"]["total"] = audio.snapshot()
        require(not view.report["audio"]["total"]["invalid_samples"], "Invalid PCM in playback output")
        require(view.report["audio"]["total"]["peak"] > .001, "Expected the test tone on the audio output")
    except Exception:
        if view:
            (view.options.out / "failure.json").write_text(json.dumps(view.report, indent=2) + "\n")
        raise
    (view.options.out / "report.json").write_text(json.dumps(view.report, indent=2) + "\n")
    print("LINUX_MEDIA_PASS", len(view.report["clicks"]))


if __name__ == "__main__":
    main()
