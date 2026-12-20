#!/usr/bin/env python3
"""Distinguish normal and context actions on the SDK's reading-size button.

Uses the same X11 and Chromium prerequisites as run-project-sources.py.
"""

from project_sdk import require, run_guide, sha256, until


def right_click(project, *, cancel=False):
    box = project.node("font-toggle")["bounds"]
    x = box["x"] + box["width"] / 2
    y = box["y"] + box["height"] / 2
    if project.target == "native":
        window = project.window
        window.active()
        window.command("mousemove", "--window", window.wid, round(x), round(y), "mousedown", "3")
        try:
            if cancel:
                window.command("mousemove", "--window", window.wid, 3, 3)
        finally:
            window.command("mouseup", "3")
        return
    canvas = project.page.locator("canvas[data-rune-canvas]").bounding_box()
    require(canvas is not None, "missing visible canvas")
    mouse = project.page.mouse
    mouse.move(canvas["x"] + x, canvas["y"] + y)
    mouse.down(button="right")
    try:
        if cancel:
            mouse.move(canvas["x"] + 3, canvas["y"] + 3, steps=10)
    finally:
        mouse.up(button="right")


def exercise(project, click, key, capture):
    web = project.target == "web"
    if web:
        project.check_map("font-toggle", reverse=True)
    for control in ("font-more", "reading-size"):
        project.check_map(control, reverse=True)

    def size(value):
        def measured():
            item = project.query("reading-size")
            if item and item["name"] == f"山后升起了月亮。({value})":
                return item["bounds"]["height"]
        return until(measured, f"visible font size {value}", timeout=25)

    def opened(method, value):
        require(project.node("font-menu")["role"] == "menu", "expected an open context menu")
        project.node("small")
        project.check_map("font-menu", reverse=True)
        size(value)
        project.record("menu-opened", method=method, size=value)

    def closed(anchor, value):
        project.expect_state(anchor, "focused", True)
        result = project.control("query", "--id", "font-menu")
        require(result.get("boundsConsistent") and not result["matches"], "menu did not close")
        return size(value)

    initial = size(16)
    click("font-toggle")
    large = size(20)
    require(large > initial, "primary action failed to grow the actual label")
    right_click(project, cancel=True)
    closed("font-toggle", 20)
    right_click(project)
    opened("secondary", 20)
    image = project.output / f"{project.target}-context.png"
    capture(image)
    project.record("image", pixels_sha256=sha256(image))
    key("Escape")
    closed("font-toggle", 20)
    if not web:
        key("Menu")
        opened("menu-key", 20)
        key("Escape")
        closed("font-toggle", 20)
    key("Shift+F10" if web else "shift+F10")
    opened("shift-f10", 20)
    click("small")
    small = closed("font-toggle", 14)
    require(small < initial, "context action failed to shrink the actual label")
    click("font-more")
    opened("explicit", 14)
    project.expect_state("font-more", "expanded", True)
    click("normal")
    normal = closed("font-more", 16)
    project.expect_state("font-more", "expanded", False)
    require(initial == normal, "explicit action should restore the initial label size")
    project.record("context-passed", heights=[initial, large, small, normal], cancelled=True,
                   primary_retained=True, focus_restored=True)


if __name__ == "__main__":
    run_guide(__doc__, "font-toggle", exercise)
