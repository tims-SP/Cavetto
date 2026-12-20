#!/usr/bin/env python3
"""Generate identical local inputs for the native and WASI decoder tests.

Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
"""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess

FORMATS = {
    "part2.mp4": "-c:v mpeg4 -c:a aac",
    "avc.mp4": "-c:v libx264 -pix_fmt yuv420p -bf 3 -c:a aac -movflags +faststart",
    "vp9.webm": "-c:v libvpx-vp9 -cpu-used 6 -c:a libopus",
    "vp8.mkv": "-c:v libvpx -cpu-used 4 -c:a libvorbis",
    "avc-video.mp4": "-c:v libx264 -an",
    "low-fps.mp4": "-c:v libx264 -r 2 -an",
}


def probe(path: Path):
    result = subprocess.check_output(["ffprobe", "-v", "error", "-select_streams", "v:0",
                                      "-show_streams", "-of", "json", path])
    return json.loads(result)["streams"][0]


def make_clips(out: Path) -> list[Path]:
    out = out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    if any(out.iterdir()):
        raise ValueError("Use an empty fixture directory")
    cmd = ["ffmpeg", "-nostdin", "-v", "error", "-n"]
    sources = ["-f", "lavfi", "-i", "testsrc2=s=320x180:r=15", "-f", "lavfi", "-i",
               "sine=frequency=440:sample_rate=44100", "-t", "4", "-threads", "1",
               "-metadata", "title=Cavetto local clip"]
    for name, options in FORMATS.items():
        subprocess.run([*cmd, *sources, *options.split(), out / name], check=True)

    # display_rotation is an input option. Older FFmpeg writes the display
    # matrix from a stream metadata tag instead.
    low = out / "low-fps.mp4"
    rotated, wide = out / "rotated.mp4", out / "wide.mp4"
    help_text = subprocess.check_output(["ffmpeg", "-hide_banner", "-h", "full"])
    modern = b"-display_rotation" in help_text
    before = ["-display_rotation", "90"] if modern else []
    after = [] if modern else ["-metadata:s:v:0", "rotate=90"]
    subprocess.run([*cmd, *before, "-i", low, "-c", "copy", *after, rotated], check=True)
    subprocess.run([*cmd, "-i", low, "-c", "copy", "-aspect", "32:9", wide], check=True)
    if not any(s.get("rotation") == 90 for s in probe(rotated).get("side_data_list", [])):
        raise ValueError("Missing 90 degree display matrix")
    if probe(wide).get("display_aspect_ratio") != "32:9":
        raise ValueError("Missing 32:9 display aspect ratio")
    return [*(out / name for name in FORMATS), rotated, wide]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    for clip in make_clips(parser.parse_args().out):
        print(hashlib.sha256(clip.read_bytes()).hexdigest(), clip.name)
