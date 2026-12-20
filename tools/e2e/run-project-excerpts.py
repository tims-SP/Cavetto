#!/usr/bin/env python3
"""Use the packaged SDK's Chinese excerpt reader in X11 and Chromium.

Requires the Linux X11 and Chromium prerequisites of run-project-sources.py,
plus xclip. Only the private test desktop and a new headless browser are used.
"""

from project_sdk import require, run_guide, sha256, until


def copy_excerpt(project, key, text):
    """Select across text fragments by pointer, then use the platform shortcut."""
    box = project.node("excerpt")["bounds"]
    require(12 <= box["height"] < 30, "expected a single line of interpolated text")
    y = box["y"] + box["height"] / 2
    start = box["x"] + 0.5
    end = box["x"] + min(260, box["width"] - 1)
    if project.target == "native":
        project.window.drag(start, y, end, y)
        project.copy(text)
    else:
        page = project.page
        canvas = page.locator("canvas[data-rune-canvas]").bounding_box()
        require(canvas is not None, "missing Rune canvas")
        # The test origin can compare the result in a private browser context.
        # The SDK app receives no clipboard permission and only sees Ctrl+V.
        page.context.grant_permissions(["clipboard-read", "clipboard-write"], origin=project.url)
        page.evaluate("navigator.clipboard.writeText('clipboard sentinel')")
        page.mouse.move(canvas["x"] + start, canvas["y"] + y)
        page.mouse.down()
        page.mouse.move(canvas["x"] + end, canvas["y"] + y, steps=10)
        page.mouse.up()
        key("Control+c")
        until(lambda: page.evaluate("async text => (await navigator.clipboard.readText()) === text", text),
              "exact Chromium clipboard text", timeout=15)
    project.record("copied", text=text, height=box["height"])


def exercise(project, click, key, capture):
    web = project.target == "web"
    if web:
        project.check_map("excerpt", reverse=True)
    for name in ("books", "pages", "clip", "read-more", "reading-guide", "guide-copy"):
        project.check_map(name, reverse=True)

    def title(index):
        public_id = f"title-{index}"
        project.node(public_id)
        previous = f"title-{1 - index}"
        project.check_map(public_id, reverse=True, declaration='id={"title-" + i}', hidden=(previous,))
        project.record("visible-title", mounted=public_id, excluded=previous)

    title(0)

    def excerpt(text):
        until(lambda: (project.query("excerpt") or {}).get("name") == text, "excerpt " + text, timeout=20)

    def note(text):
        until(lambda: (project.query("clip") or {}).get("value") == text, "excerpt editor", timeout=20)

    def screenshot(step):
        path = project.output / f"{project.target}-{step}.png"
        capture(path)
        project.record("image", file=path.name, pixels_sha256=sha256(path))

    def measured(control):
        result = project.control("query", "--id", control)
        require(result.get("boundsConsistent") and len(result["matches"]) <= 1,
                f"ambiguous or stale bounds for {control}")
        return next(iter(result["matches"]), None)

    def guide_position(control, container):
        item = measured(control)
        box = item.get("bounds") if item else None
        if box and container["y"] - 1 <= box["y"] < container["y"] + container["height"] - 1:
            return box["y"]

    def check_navigation(previous, following):
        if not web:
            return
        # Query the browser's semantic document. The logical Scene role by
        # itself cannot establish that the landmark reached assistive tools.
        document = project.page.locator('[role="document"]')
        region = document.get_by_role("navigation", name="选择片段", exact=True)
        back = region.get_by_role("button", name="上一页", exact=True)
        forward = region.get_by_role("button", name="下一页", exact=True)
        until(lambda: region.count() == back.count() == forward.count() == 1
              and back.is_enabled() == previous and forward.is_enabled() == following,
              "browser pagination landmark and enabled states", timeout=10)
        project.record("page-navigation", previous=previous, following=following)

    require(project.node("read-more")["role"] == "link", "full text must have link semantics")
    require(project.node("pages")["role"] == "navigation", "missing page navigation")
    project.expect_state("clear", "enabled", False)
    project.expect_state("books-prev", "enabled", False)
    project.expect_state("pages-prev", "enabled", False)
    check_navigation(False, True)
    click("pages-prev")
    excerpt("1. 雨停在窗沿。")
    click("pages-next")
    text = "2. 水滴落进茶杯。"
    excerpt(text)
    project.expect_state("pages-prev", "enabled", True)
    check_navigation(True, True)
    copy_excerpt(project, key, text)
    click("clip")
    project.expect_state("clip", "focused", True)
    key("Control+v" if web else "ctrl+v")
    note(text)
    project.expect_state("clear", "enabled", True)
    screenshot("pasted")

    click("pages-next")
    excerpt("3. 屋檐下又响起脚步。")
    project.expect_state("pages-next", "enabled", False)
    check_navigation(True, False)
    click("books-next")
    excerpt("1. 木门轻响。")
    title(1)
    project.expect_state("books-next", "enabled", False)
    project.expect_state("pages-prev", "enabled", False)
    note(text)

    click("read-more")
    project.node("back")
    key("Escape")
    project.expect_state("read-more", "focused", True)
    viewport = project.node("reading-guide")["bounds"]
    before = guide_position("guide-copy", viewport)
    require(guide_position("guide-last", viewport) is None, "the last line should be below the fold")
    require(before is not None, "missing guide text")
    key("Space" if web else "space")
    after = until(lambda: guide_position("guide-last", viewport),
                  "Space should reveal the last line of the guide", timeout=20)
    require(guide_position("guide-copy", viewport) is None, "the first line did not scroll out of view")
    require(not measured("full-text"), "Space must not activate a link")
    screenshot("guide")
    key("Shift+Space" if web else "shift+space")
    until(lambda: (y := guide_position("guide-copy", viewport)) is not None and abs(y - before) <= 1,
          "Shift+Space should restore the scroll position", timeout=20)
    key("Enter" if web else "Return")
    project.node("back")
    screenshot("dialog")
    click("back")
    project.expect_state("read-more", "focused", True)
    project.record("link", first_y=before, last_y=after, reverse=True, focus_restored=True)

    click("books-prev")
    title(0)
    excerpt("1. 雨停在窗沿。")
    note(text)
    click("clear")
    note("")
    project.expect_state("clear", "enabled", False)
    project.record("excerpts-passed", page_boundaries=True, remounted=True, cleared=True)


if __name__ == "__main__":
    run_guide(__doc__, "excerpt", exercise)
