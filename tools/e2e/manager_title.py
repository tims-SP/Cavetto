"""Observe the signed 'Cavetto 笔记' review title before OCR can hide a missing font.

The managed test display has an 820 × 680 client at 1x. Sample the client
itself, starting before Verify, and keep the first observed green heading
independently of how the Chinese glyphs look. This is an X11 regression
check for the notes template, not an OCR engine or a GPU presentation clock.
"""
from contextlib import contextmanager
import ctypes as c
import json
from pathlib import Path
import select
import subprocess
import sys
import time

from PIL import Image, ImageChops


class XImage(c.Structure):
    """Read only the public Xlib fields through blue_mask."""
    _fields_ = [
        ("width", c.c_int), ("height", c.c_int), ("xoffset", c.c_int), ("format", c.c_int),
        ("data", c.c_void_p), ("byte_order", c.c_int), ("unit", c.c_int), ("order", c.c_int),
        ("pad", c.c_int), ("depth", c.c_int), ("stride", c.c_int), ("bits", c.c_int),
        ("red", c.c_ulong), ("green", c.c_ulong), ("blue", c.c_ulong),
    ]


@contextmanager
def samples(wid):
    # Opening a new ImageMagick process for each screenshot loses the initial
    # repaint. Keep the X11 connection open and transfer just the title region.
    x11 = c.CDLL("libX11.so.6")
    x11.XOpenDisplay.restype = c.c_void_p
    x11.XGetImage.argtypes = [c.c_void_p, c.c_ulong, c.c_int, c.c_int, c.c_uint, c.c_uint, c.c_ulong, c.c_int]
    x11.XGetImage.restype = c.POINTER(XImage)
    x11.XDestroyImage.argtypes = [c.POINTER(XImage)]
    display = c.c_void_p(x11.XOpenDisplay(None))
    if not display.value:
        raise RuntimeError("Cannot open the isolated X11 display")

    def frame():
        # x, y, width, height, AllPlanes, ZPixmap
        raw = x11.XGetImage(display, wid, 32, 80, 240, 64, -1, 2)
        if not raw:
            raise RuntimeError("Cannot read the manager title")
        try:
            im = raw.contents
            if (im.depth, im.bits, im.byte_order, im.red, im.green, im.blue) != (24, 32, 0, 0xff0000, 0xff00, 0xff):
                raise RuntimeError("Expected a 24-bit BGRX Xvfb client")
            data = c.string_at(im.data, im.stride * im.height)
            return Image.frombytes("RGB", (im.width, im.height), data, "raw", "BGRX", im.stride)
        finally:
            x11.XDestroyImage(raw)

    try:
        yield frame
    finally:
        x11.XCloseDisplay(display)


def visible(image):
    # The green signature heading identifies the page even if the title is missing.
    red, green, _ = image.crop((0, 8, image.width, 30)).split()
    return sum(ImageChops.subtract(green, red).histogram()[45:]) > 80


def glyph_masks(image):
    """Keep the visible strokes as well as the width of each title glyph."""
    mask = image.crop((87, 33, 134, 62)).convert("L").point(lambda px: 255 if px > 113 else 0)
    start = None
    for x, ink in enumerate(mask.getprojection()[0] + [0]):
        if ink and start is None:
            start = x
        if not ink and start is not None:
            glyph = mask.crop((start, 0, x, mask.height))
            bounds = glyph.getbbox()
            if bounds[3] - bounds[1] >= 13:
                yield glyph.crop(bounds)
            start = None


def glyphs(image):
    """Preserve measured widths in the receipt even for unreadable placeholders."""
    return [glyph.width for glyph in glyph_masks(image)]


def has_strokes(glyph):
    # The two fixed title characters 笔记 both have strokes and gaps in
    # their central half. A full-width hollow box can pass a width check.
    width, height = glyph.size
    if not 13 <= width <= 23:
        return False
    # Missing-glyph boxes can contain a diagonal, an X or a font code.
    # Neither 笔 nor 记 has a frame around all four edges of the glyph.
    edges = ((0, 0, width, 1), (0, height-1, width, height),
             (0, 0, 1, height), (width-1, 0, width, height))
    if all(glyph.crop(edge).getextrema() == (255, 255) for edge in edges):
        return False
    dx, dy = width // 4, height // 4
    center = glyph.crop((dx, dy, width - dx, height - dy))
    counts = center.histogram()
    return min(counts[0], counts[255]) >= min(center.size)


def readable(image):
    if not visible(image):
        return False
    letters = list(glyph_masks(image))
    return len(letters) == 2 and all(has_strokes(letter) for letter in letters)


def observe(sample):
    """Return the first, last and any failed observation after a fixed four seconds."""
    if visible(sample()):
        raise RuntimeError("Expected the file selection page before review")
    print("ready", flush=True)
    start = previous = time.monotonic()
    while True:
        first = sample()
        at = time.monotonic()
        if visible(first):
            break
        if at - start > 45:
            raise TimeoutError("Review heading not painted")
        previous = at
        time.sleep(.004)
    first_gap = at - previous
    last = first
    bad = None if readable(first) else first
    invalid_at_ms = None if bad is None else 0
    changed = []
    seen = 1
    previous = at
    gap = first_gap
    while previous - at < 4:
        time.sleep(.016)
        frame = sample()
        now = time.monotonic()
        gap = max(gap, now - previous)
        previous = now
        if frame != last:
            elapsed = round(1000 * (now - at))
            changed.append(elapsed)
            if bad is None and not readable(frame):
                bad = frame
                invalid_at_ms = elapsed
            last = frame
        seen += 1
    info = dict(frames=seen, changed_ms=changed, span_ms=round((previous - at) * 1000),
                first_gap_ms=round(first_gap * 1000), max_gap_ms=round(gap * 1000),
                first_widths=glyphs(first), last_widths=glyphs(last), invalid_at_ms=invalid_at_ms)
    return first, last, bad, info


def watch(window, directory, activate):
    # XOpenDisplay uses the calling process's XAUTHORITY. A dedicated sampler
    # keeps the private display credentials out of the parent environment.
    window.active()
    with subprocess.Popen([sys.executable, str(Path(__file__).resolve()), window.wid], cwd=directory,
                          env=window.env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE) as process:
        try:
            if not select.select([process.stdout], [], [], 30)[0] or process.stdout.readline() != b"ready\n":
                raise RuntimeError("Could not arm the private title monitor")
            activate()
            data, _ = process.communicate(timeout=60)
            if process.returncode != 0:
                raise RuntimeError("Cannot capture the review title")
            return json.loads(data)
        finally:
            if process.poll() is None:
                process.kill()


if __name__ == "__main__":
    with samples(int(sys.argv[1])) as capture:
        initial, final, failure, report = observe(capture)
    initial.save("first.png")
    final.save("last.png")
    if failure is not None:
        failure.save("invalid.png")
    print(json.dumps(report), flush=True)
