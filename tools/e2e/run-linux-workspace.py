#!/usr/bin/env python3
"""Verify Home, keyboard search, all five pages and app history through a Linux window.

Use --width 320 --height 568 for the wrapped canvas, --scale 1.5 for X11
display scaling and --feed tests/fixtures/foundation.xml for mixed Han/Latin text.
"""
import json
from xml.etree import ElementTree

from PIL import Image, ImageStat

from foundation_pixels import reader_pixels
from foundation_x11 import FoundationWindow, run_linux_check
from project_sdk import require, until


def navigation(view):
    slots = {}
    for section in ("home", "apps", "activity", "control", "settings"):
        button = view.node("nav-" + section, section.title())[0]
        x, y, width, height = view.bounds(button)
        require(x >= 0 and y >= 0 and width > 0 and height >= 39 * view.scale
                and x + width <= view.client[0] + 1, f"Incomplete {section} at {button['bounds']}")
        for left, top, w, h in slots.values():
            require(x >= left + w or y >= top + h, f"Overlapping navigation at {section}")
        slots[section] = [x, y, width, height]
    view.report["navigation"] = slots


def scroll_to_session(view):
    """Wheel over the first provider. The second must be reachable on the same canvas."""
    width, height = view.client
    control = "home-control"
    before = view.cli("query", "--id", control)
    # The CLI also lists semantic nodes beyond the clip. Only a visible
    # layout rectangle can be a target for physical input.
    require(before["boundsConsistent"] and len(before["matches"]) == 1, "Missing runtime shortcut")
    first = before["matches"][0].get("bounds")
    if view.options.width <= 480 and view.options.height <= 640:
        require(not first, "Expected the session below the fold")
    if not first or first["height"] < 25:
        view.window.active()
        point = [width // 3, height // 2]
        view.window.command("mousemove", "--window", view.window.wid, *point,
                            "click", "--repeat", 16, "--delay", 90, 5)
        view.report["scroll"] = {"point": point, "direction": "down"}
    for name in ("home-runtime", "home-running", "board-empty", control):
        text = "running" if name == "home-running" else ""
        until(lambda: view.node(name, text)[0].get("bounds"), f"visible {name}", timeout=30)
    button = view.node(control)[0]
    require(view.bounds(button)[3] >= 25 * view.scale, "Partially clipped runtime shortcut")
    view.snapshot("session")
    view.click(control, "workspace-control")


def window_shortcut(view):
    """Use a real focus target, preserve an edit, cancel, then visit a result."""
    _, before = view.node("home-brand")

    def focused(name):
        item, _ = view.node(name)
        return item.get("bounds") and item["states"].get("focused")

    view.window.key("Tab")
    until(lambda: focused("nav-home"), "first keyboard focus on Home", timeout=25)
    view.window.key("ctrl+k")
    field, opened = view.node("find-input", minimum=before + 1)
    require(field.get("bounds"), "Window search was not visible")

    def typed(value):
        item, revision = view.node("find-input", minimum=opened)
        if item.get("value") == value and item["states"].get("focused"):
            return revision
        return None

    view.window.type("sett", delay=100)
    first = until(lambda: typed("sett"), "window search auto-focus")
    view.window.key("ctrl+k")
    view.window.type("ings", delay=100)
    filtered = until(lambda: typed("settings"), "uninterrupted search after the repeated shortcut")
    require(filtered > first, "No fresh editor publication")
    view.node("find-settings", "Settings", filtered)
    require(not view.cli("query", "--id", "find-board")["matches"], "Search was reset")
    view.snapshot("shortcut")
    view.window.key("Escape")
    until(lambda: not view.cli("query", "--id", "find-input")["matches"], "closed shortcut search")
    _, dismissed = view.node("home-brand", minimum=filtered + 1)
    until(lambda: focused("nav-home"), "focus restored to Home", timeout=25)
    view.snapshot("shortcut-return")
    view.report["shortcut"] = {
        "keys": ["Tab", "Ctrl+k", "sett", "Ctrl+k", "ings", "Escape"],
        "before": before, "opened": opened, "first": first, "filtered": filtered, "dismissed": dismissed,
        "restored": "nav-home", "visits": [],
    }
    for term, destination in (("settings", "workspace-settings"), ("home", "home-brand")):
        view.window.key("ctrl+k")
        _, opened = view.node("find-input", minimum=dismissed + 1)
        view.window.type(term, delay=100)
        filtered = until(lambda: typed(term), f"shortcut filter for {term}")
        view.window.key("Tab")
        until(lambda: focused("find-" + term), f"focus on {term} result", timeout=25)
        view.window.key("Return")
        page, dismissed = view.node(destination, minimum=filtered + 1)
        require(page.get("bounds") and not view.cli("query", "--id", "find-input")["matches"],
                f"Shortcut failed to open {term}")
        view.report["shortcut"]["visits"].append({
            "keys": ["Ctrl+k", term, "Tab", "Return"], "target": destination,
            "opened": opened, "filtered": filtered, "committed": dismissed,
        })
        view.snapshot("shortcut-" + term)


def search(view, title):
    view.click("workspace-find", "find-input")
    view.window.type("reader", delay=120)
    until(lambda: not view.cli("query", "--id", "find-board")["matches"], "filtered app search")
    view.node("find-reader", "Reader")
    view.window.key("Tab")
    view.snapshot("search")
    view.window.key("Return")
    view.node("article-title", title)
    view.click("workspace-find", "find-input")
    view.window.key("Escape")
    until(lambda: not view.cli("query", "--id", "find-input")["matches"], "dismissed search")
    view.node("article-title", title)
    view.report["keys"] = ["reader", "Tab", "Return", "Escape"]


def review_settings(view):
    """All secondary entries must lead to a view or back to the list."""
    def reveal(name):
        def fully_visible():
            bounds = view.node(name)[0].get("bounds")
            return bounds and bounds["height"] >= 25
        if not fully_visible():
            width, height = view.client
            view.window.active()
            view.window.command("mousemove", "--window", view.window.wid, width // 2, height // 2,
                                "click", "--repeat", 12, "--delay", 80, 5)
            until(fully_visible, f"settings shortcut {name}", timeout=30)

    for section in ("runtime", "services", "about", "privacy"):
        entry = "settings-open-" + section
        reveal(entry)
        view.click(entry, "settings-view-" + section)
        if section == "privacy":
            reveal("settings-privacy-apps")
            view.snapshot("privacy")
            view.click("settings-privacy-apps", "workspace-apps")
            # Navigating out of a scrolled Settings page should land on the
            # same connections as entering Apps from the top navigation.
            status = view.node("provider-collect-status")[0]
            require(status.get("bounds"), "Apps inherited an off-screen Settings position")
            require(view.bounds(status) == view.report["connections"],
                    "Review apps did not return to the start of App connections")
            view.snapshot("review-apps")
            return
        if section == "services":
            view.node("settings-control-status", "Developer control")
        if section == "about":
            view.node("settings-platform", "Cavetto · Linux")
        reveal("settings-back")
        view.snapshot("settings-" + section)
        view.click("settings-back", entry)


def reader(view, name, mixed):
    if mixed:
        view.node("article-body", "测试文章。")
    def settled():
        marker = view.node("indicator-reader")[0].get("bounds")
        return marker if marker and abs(marker["width"] - 34) < 0.1 else None

    # Input can commit while the 180 ms indicator is still growing. A
    # mid-animation width cannot register the final screenshot geometry.
    bounds = {"indicator-reader": until(settled, "full Reader indicator", timeout=30)}
    for node in ("article-title", "article-body"):
        bounds[node] = view.node(node)[0]["bounds"]
    path = view.snapshot(name)
    pixels = reader_pixels(path, bounds, check_cjk=mixed)
    require(abs(pixels["scale"] - view.scale) <= 0.125, "Reader indicator has the wrong scale")
    require(all(abs(v) < 3 for v in pixels["offset"]), "Reader marker moved outside the expected client")
    view.report[name] = {"layout": bounds, **pixels}


def surface(view, name, *, light):
    with Image.open(view.snapshot(name)) as image:
        require(image.size == view.client, "Captured a different window size")
        luminance = ImageStat.Stat(image.convert("L")).median[0]
        require((luminance > 190) if light else (luminance < 65),
                f"Unexpected {name} brightness {luminance}")
        view.report.setdefault("appearance", {})[name] = luminance


def drive(options, env, *, host, cli, **_):
    view = FoundationWindow(options, env, host, cli)
    first = ElementTree.parse(options.feed).find("./channel/item")
    require(first is not None and first.findtext("title"), "No first RSS article")
    title = first.findtext("title")
    mixed = "测试文章。" in first.findtext("description", "")
    view.report["mixedScript"] = mixed
    try:
        with view.session():
            navigation(view)
            view.node("home-brand")
            view.node("nav-reader")
            surface(view, "home", light=False)
            window_shortcut(view)
            scroll_to_session(view)
            view.snapshot("control")
            generation = view.node("control-identity-reader", "Generation ")[0]["name"]
            view.click("control-open-reader", "article-title", title)
            observed = view.click("nav-control", "control-identity-reader")
            require(observed["name"] == generation, "Navigation restarted Reader")
            view.click("nav-apps", "workspace-apps")
            view.report["connections"] = view.bounds(view.node("provider-collect-status")[0])
            view.snapshot("apps")
            view.click("nav-activity", "workspace-activity")
            view.snapshot("activity")
            view.click("nav-settings", "workspace-settings")
            view.snapshot("settings")
            review_settings(view)
            view.click("nav-home", "nav-reader")
            search(view, title)
            reader(view, "reader-dark", mixed)
            view.click("nav-settings", "workspace-settings")
            view.click("theme-light", "appearance-summary", "Light theme")
            view.click("nav-home", "home-recent-reader")
            surface(view, "recent", light=True)
            view.click("home-recent-reader", "article-title", title)
            reader(view, "reader-light", mixed)
        with view.session():
            view.node("nav-reader")
            require(not cli("query", "--id", "home-recent-reader")["matches"], "Old session history leaked")
            surface(view, "restarted", light=True)
    except Exception:
        (options.out / "failure.json").write_text(json.dumps(view.report, indent=2) + "\n")
        raise
    (options.out / "report.json").write_text(json.dumps(view.report, indent=2) + "\n")
    print("LINUX_WORKSPACE_PASS", len(view.report["clicks"]), "controls", view.client, view.scale)


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 960, 680, resize=True, scaling=True)
