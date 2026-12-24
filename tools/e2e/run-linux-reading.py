#!/usr/bin/env python3
"""Check Reader and Board filtering in Linux Foundation using real X11 input.

Run from a workspace containing the nine Foundation bundles. The default RSS
fixture has two distinct titles and the second contains "reading".
"""
import hashlib
import json
from xml.etree import ElementTree

from PIL import Image

from foundation_x11 import FoundationWindow, run_linux_check
from project_sdk import require


def inside(view, panel, *controls):
    """Fail if the next tap would fall outside the visible provider."""
    surface = view.bounds(view.node(panel)[0])
    left, top, width, height = surface
    area = {"surface": surface}
    for control in controls:
        item = view.node(control)[0]
        require(item.get("bounds"), f"{control} exists but is outside the visible {panel}")
        bounds = view.bounds(item)
        x, y, w, h = bounds
        require(w > 0 and h > 0 and left <= x and top <= y
                and x + w <= left + width + 1 and y + h <= top + height + 1,
                f"Clipped {control} at {bounds} in {surface}")
        area[control] = bounds
    return area


def filter_titles(view, group, selected, match, *, pick, counter):
    """Type through the focused editor. Confirm the active item stays put."""
    search = group + "-search"
    title = group + "-title"
    target = view.click(group + "-titles", search)
    x, y, w, h = view.bounds(target)
    point = [x + w // 2, y + h // 2]
    view.window.click(*point)
    query = "reading"
    view.window.type(query)
    view.report.setdefault("edits", []).append(
        {"id": search, "focusClick": point, "characters": len(query)})
    view.node(counter, "Matches · 1")
    view.node(title, selected)
    view.node(pick, match)
    # The initial theme is dark. A dark-on-dark input once matched correctly
    # but the typed text stayed invisible. Exclude borders and a lone caret.
    with Image.open(view.snapshot(group + "-filtered")) as image:
        crop = image.crop((x + 4, y + 4, x + w - 4, y + h - 4)).convert("L")
        columns = sum(max(crop.getpixel((u, v)) for v in range(crop.height)) > 190
                      for u in range(crop.width))
        require(columns >= 8, f"No visible text in {search}")
        view.report[group + "TextColumns"] = columns
    view.click(pick, title, match)
    view.click(group + "-titles", group + "-titles", "Titles")
    view.node(title, match)
    require(not view.cli("query", "--id", search)["matches"], "Dismissed search still mounted")


def drive(options, env, *, host, cli, **_):
    view = FoundationWindow(options, env, host, cli)
    items = ElementTree.parse(options.feed).findall("./channel/item")
    titles = [item.findtext("title") for item in items]
    require(len(titles) == 2 and "reading" not in titles[0].lower()
            and "reading" in titles[1].lower(), "Use apps/foundation/welcome.xml")
    first, second = titles
    require(not items[1].findtext("link"), "Use the plain welcome feed")
    second_copy = f"{second}\n\n{items[1].findtext('description')}\n".encode()
    board_pick = "board-pick-" + hashlib.sha256(second_copy).hexdigest()
    reader_controls = ("article-prev", "article-next", "article-titles", "article-page", "collect")
    try:
        with view.session():
            view.click("nav-reader", "article-title", first)
            view.report["initial"] = inside(view, "app-surface", *reader_controls, "article-title")
            view.node("article-body", "Select Add to board")
            view.snapshot("initial")
            filter_titles(view, "article", first, second, pick="article-pick-1", counter="article-matches")
            view.click("collect", "board-title", second)
            view.click("nav-reader", "article-title", second)
            view.click("article-prev", "article-title", first)
            view.click("collect", "board-title", first)
            view.node("board-count", "2")
            filter_titles(view, "board", first, second, pick=board_pick, counter="board-list-count")
            view.report["board"] = inside(view, "app-surface", "board-prev", "board-next",
                                          "board-titles", "save-as")
            view.snapshot("board")
            view.click("skin-switch", "skin-switch", "Top tabs")
            view.click("nav-reader", "article-title", first)
            view.report["sidebar"] = inside(view, "app-surface", *reader_controls)
            view.click("article-next", "article-title", second)
            view.snapshot("sidebar")
            view.click("skin-switch", "skin-switch", "Sidebar")
            view.click("skin-deck", "skin-switch", "Standard Shell")
            view.click("article-prev", "article-title", first)
            # The title can remain in the semantic tree even when a wrapped
            # toolbar pushes all of its text below the split-pane clip.
            view.report["deckFirst"] = inside(view, "app-surface", "article-prev", "article-next", "article-title")
            view.click("article-next", "article-title", second)
            view.report["deckSecond"] = inside(view, "app-surface", "article-prev", "article-next", "article-title")
            view.report["deckBoard"] = inside(view, "aux-surface", "board-prev", "board-next", "board-title")
            for key, title in (("deckFirst", "article-title"), ("deckSecond", "article-title"),
                               ("deckBoard", "board-title")):
                require(view.report[key][title][3] >= 27 * view.scale,
                        f"{key} needs one complete line of title text")
            if view.client == (320, 568) and second == "Bring your own reading list":
                # The bundled two-line title needs both full text rows. The
                # last descenders used to be clipped even with a visible node.
                for key, title in (("deckSecond", "article-title"), ("deckBoard", "board-title")):
                    require(view.report[key][title][3] >= 59, f"{key} clipped the second title line")
            view.snapshot("deck")
    except Exception:
        (options.out / "failure.json").write_text(json.dumps(view.report, indent=2) + "\n")
        raise
    (options.out / "report.json").write_text(json.dumps(view.report, indent=2) + "\n")
    print("LINUX_READING_PASS", len(view.report["clicks"]), "controls,", len(view.report["edits"]), "edits")


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 320, 568, resize=True)
