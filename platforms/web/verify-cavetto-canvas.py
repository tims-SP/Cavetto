#!/usr/bin/env python3
"""Check visible row text in the terminal create_1k Rune Web benchmark frame."""

import argparse
from pathlib import Path
from PIL import Image


def verify(file):
    with Image.open(file) as image:
        width, height = image.size
        if width < 850 or height < 650:
            raise ValueError("Browser viewport is unexpectedly small")
        # Measure both dark and light palettes. The list starts below the
        # header. A flat fill, card border or page-wide stripe has too few
        # within-row foreground/background transitions to count as text.
        labels = image.crop((20, 120, 200, min(height - 35, 920))).convert("L")
    strokes = []
    for y in range(labels.height):
        row = labels.crop((0, y, labels.width, y + 1)).tobytes()
        strokes.append(sum(abs(a - b) >= 50 for a, b in zip(row, row[1:])) >= 12)
    bands = sum(sum(strokes[start:start + 16]) >= 3 for start in range(0, len(strokes), 16))
    if bands < 30:
        raise ValueError(f"Not enough Rune list text in the screenshot ({bands} contrast bands)")
    return f"CAVETTO_WEB_CANVAS_TEXT_ROWS_VERIFIED:{file.name} {width}x{height} bands={bands}"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("screenshot", type=Path)
    try:
        print(verify(parser.parse_args().screenshot))
    except ValueError as error:
        raise SystemExit(str(error)) from error
