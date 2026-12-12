"""Verify that an actual Reader screenshot contains visible title and body ink."""
import re

from PIL import Image, ImageChops


def color_mask(image, color, tolerance):
    result = None
    for channel, reference in zip(image.split(), color):
        mask = channel.point([255 if abs(i - reference) <= tolerance else 0 for i in range(256)])
        result = mask if result is None else ImageChops.darker(result, mask)
    return result


def check_article_suffix(patch, scale):
    # The mixed-script fixture ends with four different Han characters and a
    # full stop. Missing glyphs previously drew five adjacent hollow rectangles.
    # Look for their repeated vertical edges, including touching boxes.
    gray = patch.convert("L").point(lambda v: 0 if v < 197 else 255)
    hollow = re.compile(rb"(?:\x00{1,6}\xff{1,28}){4}\x00{1,6}\xff*$")
    pixels = gray.tobytes()
    previous = None
    repeated = 0
    for y in range(gray.height):
        row = pixels[y * gray.width:(y + 1) * gray.width]
        match = hollow.search(row)
        suffix = match.group() if match else None
        repeated = repeated + 1 if suffix and suffix == previous else 1
        previous = suffix
        if repeated >= round(5 * scale):
            raise ValueError("Missing CJK glyphs at the end of the article")


def reader_pixels(path, bounds, *, check_cjk=False):
    # A desktop capture may include window chrome, the Dock or a terminal.
    # Locate the settled 34 x 3 logical indicator to register window positions
    # to screenshot pixels, including simulator backing scale and safe areas.
    with Image.open(path) as shot:
        image = shot.convert("RGB")
    marker = bounds["indicator-reader"]
    mask = color_mask(image, (39, 132, 118), 5)
    candidates = []
    # Keep actual horizontal spans so an unrelated desktop pixel cannot move
    # the anchor to the edge of the monitor.
    line = re.compile(b"\xff{30,}")
    data = mask.tobytes()
    for y in range(image.height // 2):
        for span in line.finditer(data[y * image.width:(y + 1) * image.width]):
            candidates.append((span.end() - span.start(), span.start(), y))
    if not candidates:
        raise ValueError("No rendered Reader indicator")
    length, left, y = max(candidates)
    scale = round(length / marker["width"] * 8) / 8
    # The rounded ends can consume one or two pixels on a HiDPI capture.
    if abs(scale - round(scale)) <= 0.125:
        scale = round(scale)
    if not 0.75 <= scale <= 5:
        raise ValueError("Unexpected Reader scale")
    offset_x = left + length / 2 - (marker["x"] + marker["width"] / 2) * scale
    offset_y = y + 1 - (marker["y"] + marker["height"]) * scale
    evidence = {"scale":scale, "offset":[offset_x, offset_y]}
    for key, color in (("article-title", (23, 60, 53)), ("article-body", (39, 62, 57))):
        rect = bounds[key]
        x, y = rect["x"] * scale + offset_x, rect["y"] * scale + offset_y
        area = (round(x), round(y), round(x + rect["width"] * scale),
                round(y + rect["height"] * scale))
        patch = image.crop(area)
        if key == "article-body" and check_cjk:
            check_article_suffix(patch, scale)
        dark = color_mask(patch, color, 18)
        ink = dark.histogram()[255]
        box = dark.getbbox()
        if not box or box[3] - box[1] < 3 * scale or ink < 4 * scale:
            raise ValueError(f"{key} lacks visible text in {path.name}, pixels={ink}, area={area}")
        evidence[key] = {"area":list(area), "ink":ink}
    return evidence
