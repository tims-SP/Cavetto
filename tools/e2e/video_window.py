"""A shared default-window movie probe for Web Preview and installed Linux.

Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
"""
import argparse
import json
from pathlib import Path
import subprocess

from PIL import Image, ImageChops

from project_sdk import require, sha256


def make_clip(clip, *, checkpoint=False):
    # The restart probe can see blue and hear the tone only in the saved segment.
    blue = "between(t,10,20)" if checkpoint else "gte(mod(t,4),2)"
    audio = ["-af", f"volume=0:enable='not({blue})'"] if checkpoint else []
    subprocess.run(["ffmpeg", "-nostdin", "-loglevel", "error", "-filter_threads", "1",
                    "-f", "lavfi", "-i", "color=red:s=160x90:r=15",
                    "-f", "lavfi", "-i", "sine=frequency=440", "-t", "60",
                    "-vf", f"drawbox=color=blue:t=fill:enable='{blue}'", *audio,
                    "-threads", "1", "-c:v", "mpeg4", "-c:a", "aac", clip], check=True, timeout=90)


def surface(image, color):
    """Look for a large, solid 16:9 area, excluding icons and transport controls."""
    if image.size != (960, 680):
        raise AssertionError(f"Unexpected application size {image.size}")
    red, green, blue = image.convert("RGB").split()
    primary, other = (red, blue) if color == "red" else (blue, red)
    mask = ImageChops.subtract(primary, ImageChops.lighter(green, other)).point(lambda p: 255 if p > 195 else 0)
    bounds = mask.getbbox()
    if bounds:
        x, y, end, edge = bounds
        width, height = end - x, edge - y
        # At 1× the shared 360px height cap fits a 640px-wide movie.
        if (abs(width - 640) <= 1 and abs(height - 360) <= 1
                and mask.histogram()[255] > width * height * 0.96):
            return bounds


def check_clock(paused, held, held_seconds, first, first_elapsed, advanced):
    """Fail on a restart, including a late first observation that could hide one."""
    require(held_seconds >= 2.1 and held == paused > 0, "paused clock did not hold")
    require(0 <= first_elapsed and first_elapsed + .2 < first,
            "first playing sample cannot exclude a restart")
    require(paused - .2 <= first <= paused + first_elapsed + .2 and advanced > max(first, paused),
            "playing clock did not continue from pause")


def check_still(folder, bounds):
    with Image.open(folder / "paused.png") as first, Image.open(folder / "resume.png") as second:
        require(first.size == second.size == (960, 680), "unexpected pause capture size")
        a, b = (image.crop(bounds).convert("RGB") for image in (first, second))
        require(ImageChops.difference(a, b).getbbox() is None, "movie changed while paused")


def compare(preview, linux, video_sha256):
    """Check both captured sessions offline against the same release bundle."""
    web = json.loads((preview / "report.json").read_bytes())
    native = json.loads((linux / "report.json").read_bytes())
    require(native["status"] == "passed" and native["exit_status"] == 0, "incomplete desktop session")
    require(web["profile"] == "release" and web["inputs"]["video.js"] == video_sha256,
            "Web Preview ran another application bundle")
    require(native["clip_sha256"] == web["clip_sha256"], "different video fixtures")
    require(0 <= native["pause_seconds"] < 10, "late pause acknowledgment")
    require(web.get("canvas") == dict(x=0, y=0, width=960, height=720)
            and web.get("toolbar") == dict(x=0, y=0, width=960, height=40)
            and web.get("content") == dict(x=0, y=40, width=960, height=680),
            "unexpected Preview viewport")
    require([c["id"] for c in web["clicks"]] == [
        "nav-files", "files-import", "nav-video", "video-import", "video-play", "video-pause", "video-play",
    ] and all(c["committed"] > c["before"] for c in web["clicks"]), "missing Preview transport sequence")
    check_clock(**{k: web[k] for k in ("paused", "held", "held_seconds", "first", "first_elapsed", "advanced")})
    frames = native["frames"]
    actions = [c for c in frames if "click" in c]
    require([c["click"] for c in actions] == ["Video", "Add video", "Play", "Pause", "Play"]
            and native["paused_samples"] == 0 and native["audio"]["nonzero_samples"] >= 9600
            and native["audio"]["invalid_samples"] == 0, "missing Linux transport or audio evidence")
    for web_click, action in zip(web["clicks"][-4:], actions[-4:]):
        x, y = web_click["point"]
        a, b = action["point"]
        require(abs(x - a) <= 1 and abs(y - 40 - b) <= 1, "different button positions")

    common = ["ready", "red", "blue", "paused", "resume", "resumed"]
    expected = ["home", "candidate", *common[:3], "playing", *common[3:]]
    require([c["image"] for c in frames] == [name + ".png" for name in expected],
            "missing or duplicate Linux frame")
    require(set(web["captures"]) == set(common), "unexpected Preview captures")
    native_hashes = {c["image"][:-4]: c["sha256"] for c in frames}
    for directory, captures in ((preview, web["captures"]), (linux, native_hashes)):
        for name, digest in captures.items():
            path = directory / (name + ".png")
            require(not path.is_symlink() and sha256(path) == digest, "changed " + path.name)

        def picture(name):
            with Image.open(directory / (name + ".png")) as image:
                for color in ("red", "blue"):
                    if surface(image, color) == tuple(web["bounds"]):
                        return color
            raise AssertionError(f"{directory.name}: missing or clipped {name} picture")

        require(picture("red") == "red" and picture("blue") == "blue", "missing movie transition")
        paused = picture("paused")
        check_still(directory, tuple(web["bounds"]))
        require(picture("resumed") != paused, "no new picture after resume")
    return native["desktop_sha256"]


def main():
    from linux_packages import desktop

    parser = argparse.ArgumentParser(description="Match the installed ELF to the Web Preview video test")
    for name in ("desktop", "preview", "linux"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    video = Path("dist/video.js")
    expected = compare(args.preview, args.linux, sha256(video))
    require(sha256(args.desktop) == expected, "installed executable differs from the tested package")
    desktop.verify_embedded(args.desktop, [video])
    print("VIDEO_WINDOW_PAIR_PASS", expected, sha256(video))


if __name__ == "__main__":
    main()
