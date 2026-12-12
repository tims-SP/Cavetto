"""Verify that an actual Reader screenshot contains visible title and body ink."""
import re

from PIL import Image, ImageChops


def color_mask(image, color, tolerance):
    result = None
    for channel, reference in zip(image.split(), color):
        mask = channel.point([255 if abs(i - reference) <= tolerance else 0 for i in range(256)])
        result = mask if result is None else ImageChops.darker(result, mask)
    return result


def reader_pixels(path, bounds):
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
        dark = color_mask(patch, color, 18)
        ink = dark.histogram()[255]
        box = dark.getbbox()
        if not box or box[3] - box[1] < 3 * scale or ink < 4 * scale:
            raise ValueError(f"{key} lacks visible text in {path.name}, pixels={ink}, area={area}")
        evidence[key] = {"area":list(area), "ink":ink}
    return evidence
