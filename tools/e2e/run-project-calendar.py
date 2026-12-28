#!/usr/bin/env python3
"""Drive the packaged reading plan on Linux and Web and check the actual Chart pixels.

Requires the Linux X11 and Chromium prerequisites of run-project-sources.py.
"""

from PIL import Image

from project_sdk import require, run_guide, sha256, until


def chart_bars(project, image, total):
    """Check each bar across its interior, plus the gaps between adjacent bars."""
    box = project.node("daily-pages")["bounds"]
    x, y = box["x"], box["y"]
    if project.target == "web":
        canvas = project.page.locator("canvas[data-rune-canvas]").bounding_box()
        require(canvas is not None, "Missing visible canvas")
        x += canvas["x"]
        y += canvas["y"]
    require(box["height"] == 160 and box["width"] >= 190, "Incomplete Chart bounds")
    with Image.open(image) as frame:
        pixels = frame.convert("RGB")
    x, y = round(x), round(y)
    require(x >= 0 and y >= 0 and x + 190 <= pixels.width and y + 160 <= pixels.height,
            "Chart is not completely visible")

    def column(offset):
        rows = []
        for row in range(160):
            rgb = pixels.getpixel((x + offset, y + row))
            if all(abs(actual - expected) <= 2 for actual, expected in zip(rgb, (130, 157, 137))):
                rows.append(row)
        return rows

    heights = []
    for bar in range(5):
        center = 25 + 38 * bar
        expected = round(total * (bar + 1) / 5)
        for offset in (center - 7, center, center + 7):
            ink = column(offset)
            if (not ink or ink != list(range(ink[0], ink[-1] + 1))
                    or abs(ink[-1] - 129) > 1 or abs(len(ink) - expected) > 1):
                return None
            if offset == center:
                heights.append(len(ink))
        if bar < 4 and column(center + 19):
            return None
    return heights


def point_selected(project, index, value):
    """The Chart's point buttons are separate from the painted canvas."""
    point = project.query(f"daily-pages-point-{index}") or {}
    states = point.get("states", {})
    expected = f"Point {index}: {value}"
    return (states.get("selected") is True and states.get("checked") is True
            and point.get("name") == expected
            and (project.query("daily-pages-selection") or {}).get("name") == expected)


def exercise(project, click, key, capture):
    # NativeNotes.start checks the boot control during startup.
    if project.target == "web":
        project.check_map("daily-pages", reverse=True)
    for name in ("choose-date", "reading-month"):
        project.check_map(name, reverse=True)

    def focus(name):
        project.expect_state(name, "focused", True)

    def date(name, expected):
        until(lambda: expected in ((project.query(name) or {}).get("name") or ""),
              f"{name} should display {expected}")

    def point(index, value, *, activate=False):
        if activate:
            control = f"daily-pages-point-{index}"
            project.expect_state(control, "selected", False)
            click(control)
        until(lambda: point_selected(project, index, value), f"Chart point {index} should show {value}")
        project.record("chart-point", index=index, value=value, clicked=activate)

    def bars(total, stage=None):
        image = project.output / f"{project.target}-{stage or total}.png"

        def updated():
            capture(image)
            return chart_bars(project, image, total)

        heights = until(updated, f"Chart for {total} pages", timeout=30)
        project.record("chart", total=total, heights=heights, capture=image.name, pixels_sha256=sha256(image))

    def arrow(direction):
        key(direction if project.target == "native" else "Arrow" + direction)

    project.expect_state("reading-month-day-27", "enabled", False)
    date("choose-date", "2024-02-26")
    date("reading-month-day-29", "2024-02-29")
    bars(104)
    click("reading-month-day-27")
    project.expect_state("reading-month-day-26", "selected", True)
    date("choose-date", "2024-02-26")
    click("choose-date")
    focus("choose-date-calendar-day-26")
    key("Escape")
    focus("choose-date")
    for name in ("reading-month-prev", "reading-month-next", "reading-month-day-26"):
        key("Tab")
        focus(name)
    for direction, day in (("Right", 28), ("Up", 21), ("Down", 28)):
        arrow(direction)
        focus(f"reading-month-day-{day}")
    key("End")
    focus("reading-month-day-29")
    date("choose-date", "2024-02-26")
    key("Return" if project.target == "native" else "Enter")
    project.expect_state("reading-month-day-29", "selected", True)
    focus("reading-month-day-29")
    date("choose-date", "2024-02-29")
    bars(116)
    project.record("leap-day", skipped_disabled=True, keyboard=True)
    point(1, 23, activate=True)
    point(3, 70, activate=True)
    project.expect_state("daily-pages-point-1", "selected", False)
    click("choose-date")
    focus("choose-date-calendar-day-29")
    click("choose-date-calendar-next")
    date("choose-date-calendar-day-1", "2024-03-01")
    click("choose-date-cancel")
    focus("choose-date")
    date("choose-date", "2024-02-29")
    bars(116, "cancel")
    point(3, 70)
    click("choose-date")
    focus("choose-date-calendar-day-29")
    click("choose-date-calendar-next")
    date("choose-date-calendar-day-1", "2024-03-01")
    capture(project.output / f"{project.target}-picker.png")
    click("choose-date-calendar-day-1")
    focus("choose-date")
    date("choose-date", "2024-03-01")
    project.expect_state("reading-month-day-1", "selected", True)
    bars(4)
    point(3, 2)
    for first in ("2024-02-01", "2024-01-01", "2023-12-01"):
        click("reading-month-prev")
        date("reading-month-day-1", first)
    date("choose-date", "2024-03-01")
    bars(4, "december")
    point(3, 2)
    project.record("dates-passed", cancellation=True, focus_restored=True, year_boundary=True)


if __name__ == "__main__":
    run_guide(__doc__, "daily-pages", exercise)
