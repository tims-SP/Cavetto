"""A shared default-window movie probe for Web Preview and installed Linux.

Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
"""
import subprocess

from PIL import ImageChops


def make_clip(clip):
    subprocess.run(["ffmpeg", "-nostdin", "-loglevel", "error", "-filter_threads", "1",
                    "-f", "lavfi", "-i", "color=red:s=160x90:r=15",
                    "-f", "lavfi", "-i", "sine=frequency=440", "-t", "60",
                    "-vf", "drawbox=color=blue:t=fill:enable='gte(mod(t,4),2)'",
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
