"""Check blur, transform and opacity against a real captured frame at 1x."""

from pathlib import Path
from typing import BinaryIO

from PIL import Image, ImageStat


def validate_effect_stats(stats: dict, renderer: str):
    """Require the chosen compositor to have executed all visible layers."""
    path = stats["render_path"]
    if renderer not in ("cpu", "gpu") or stats["backend"] != "rune" or path["renderer"] != renderer:
        raise AssertionError("Unexpected compositor backend")
    counts = (stats["drawn_frames"], stats["drawn_content_blur_nodes"],
              stats["drawn_backdrop_blur_nodes"], stats["drawn_group_opacity_nodes"])
    if any(type(count) is not int or count <= 0 for count in counts):
        raise AssertionError("Missing compositor frame or visible effect")
    required = stats["drawn_content_blur_nodes"] if renderer == "cpu" else 0
    for name, count in (("omitted_content_blurs", 0), ("cpu_content_blurs", required)):
        if type(path[name]) is not int or path[name] != count:
            raise AssertionError(f"Unexpected {name} on {renderer}")


class EffectSamples:
    def __init__(self, path: Path | BinaryIO, bounds: dict):
        with Image.open(path) as image:
            self.frame = image.convert("RGB")
        self.bounds = bounds

    def sample(self, name: str, dx: float) -> tuple[float, float, float]:
        frame = self.frame
        box = self.bounds[name]
        x = round(box["x"] + box["width"] / 2 + dx)
        y = round(box["y"] + box["height"] / 2)
        assert 1 <= x < frame.width - 1 and 2 <= y < frame.height - 2, (name, box, frame.size)
        patch = frame.crop((x - 1, y - 2, x + 2, y + 3))
        return tuple(round(v, 2) for v in ImageStat.Stat(patch).mean)

    def contrast(self, name: str, distance: int) -> float:
        left, right = self.sample(name, -distance), self.sample(name, distance)
        return round(sum(b - a for a, b in zip(left, right)) / 3, 2)


def check_effect_pixels(path: Path | BinaryIO, bounds: dict) -> dict:
    """Compare a sharp edge with its filtered copies from this same frame."""
    pixels = EffectSamples(path, bounds)
    frame = pixels.frame
    sample = pixels.sample
    contrast = pixels.contrast

    # A 6px blur smooths the center seam but preserves the large fields
    # around it. A blank, clipped, or flat-tinted sample fails the far check.
    sharp = contrast("crisp-sibling", 3)
    assert sharp >= 160, f"missing sharp reference edge ({sharp})"
    edges = {}
    for name in ("content-blur-auto", "backdrop-stage"):
        near, far = contrast(name, 3), contrast(name, 28)
        assert 0 < near < sharp * 0.8 and far >= sharp * 0.7, (name, near, far, sharp)
        # Both panels repeat the same grayscale split. Contrast alone
        # averages away a channel swap and can hide a dimmed outer field.
        for side in (-1, 1):
            seam = sample(name, side * 3)
            assert max(seam) - min(seam) <= 5, (name, "seam chroma", side, seam)
            field = sample(name, side * 28)
            reference = sample("crisp-sibling", side * 28)
            assert max(abs(a - b) for a, b in zip(field, reference)) <= 12, (name, "field", side, field, reference)
        edges[name] = {"near": near, "far": far}

    # The overlap of a correctly isolated group shows the same blue as the
    # blue-only region. Per-child opacity would leak red into the overlap.
    red, overlap, blue = [sample("opacity-group", dx) for dx in (-36, 0, 36)]
    assert 60 < red[0] - red[2] < 220 and 60 < blue[2] - blue[0] < 220, (red, blue)
    assert max(abs(a - b) for a, b in zip(overlap, blue)) <= 5, (overlap, blue)
    # A CPU fallback can paint the original rectangle even when the picker
    # already uses the rotated one. Check both regions independently.
    stage = bounds["transform-stage"]
    def area(left, top, width, height):
        x, y = round(stage["x"] + left), round(stage["y"] + top)
        assert 0 <= x < x + width <= frame.width and 0 <= y < y + height <= frame.height
        return tuple(round(v, 2) for v in ImageStat.Stat(frame.crop((x, y, x+width, y+height))).median)

    background = area(8, 70, 14, 14)
    decoy = area(28, 18, 56, 12)
    transformed = area(119, 37, 24, 78)
    assert max(abs(a-b) for a,b in zip(background, decoy)) <= 5, (background, decoy)
    assert min(a-b for a,b in zip(transformed, background)) > 65, (transformed, background)
    return {"reference_edge": sharp, "filtered_edges": edges,
            "rotation": {"background": background, "original": decoy, "transformed": transformed},
            "group_opacity": {"red": red, "overlap": overlap, "blue": blue}}
