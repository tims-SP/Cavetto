"""Real X11 press and release on non-modal Rune triggers, plus offline checks."""
import json
import math
import time

from PIL import Image, ImageChops

if __package__:
    from .browser_metrics import canvas_origin
    from .uikit_viewport import check_bounds
else:
    from browser_metrics import canvas_origin
    from uikit_viewport import check_bounds


PANELS = ("tooltip", "popover")
DISMISSALS = ("trigger", "outside", "Escape")


def press_point(button, action):
    """Use the two-point gap beyond the trigger for an actual outside press."""
    check_bounds("anchor button", button)
    if action == "Escape":
        return None
    x = button["x"] + (button["width"] + 2 if action == "outside" else button["width"] / 2)
    return [round(x), round(button["y"] + button["height"] / 2)]


def ink(kind, panel, opened, closed):
    """Compare the panel text against the same pixels after the closing press."""
    check_bounds(kind, panel)
    x, y, w, h = (panel[key] for key in ("x", "y", "width", "height"))
    box = (math.floor(x), math.floor(y), math.ceil(x + w), math.ceil(y + h))
    if (opened.size != closed.size or opened.format != "PNG" or closed.format != "PNG"
            or min(x, y) < 0 or box[2] > opened.width or box[3] > opened.height):
        raise AssertionError(f"Invalid or clipped {kind} capture")
    before = opened.crop(box).convert("L")
    delta = ImageChops.subtract(before, closed.crop(box).convert("L"))
    cols = set()
    inset = 4 if kind == "tooltip" else 8
    for col in range(delta.width):
        for row in range(delta.height):
            if before.getpixel((col, row)) >= 150 and delta.getpixel((col, row)) >= 80:
                if min(col, row, delta.width - col - 1, delta.height - row - 1) < inset:
                    raise AssertionError(f"{kind} text reaches the panel edge")
                cols.add(col)
    if len(cols) < 28:
        raise AssertionError(f"Missing or unchanged {kind} text")
    return len(cols)


def _check_anchor(kind, button, panel):
    check_bounds(kind, panel)
    check_bounds("trigger", button)
    gap = (button["y"] - panel["y"] - panel["height"] if kind == "tooltip"
           else panel["y"] - button["y"] - button["height"])
    if abs(gap - 4) > 1 or abs(button["x"] - panel["x"]) > 1:
        raise AssertionError(f"{kind} is not anchored to the observed button")


def verify_press(kind, proof, opened, closed):
    """Reject stale revisions, wrong or overlapping hit boxes and unchanged frames."""
    button, panel = proof["trigger"], proof["panel"]
    _check_anchor(kind, button, panel)
    rows = proof["gestures"]
    if tuple(row["dismiss"] for row in rows) != DISMISSALS:
        raise AssertionError(f"Missing physical {kind} dismissal")
    prior = 0
    for row in rows:
        revisions = row["before"], row["opened"], row["closed"]
        if (not all(type(rev) is int and rev > 0 for rev in revisions)
                or not prior <= revisions[0] < revisions[1] < revisions[2]
                or row["open_click"] != press_point(button, "trigger")
                or row["close_click"] != press_point(button, row["dismiss"])):
            raise AssertionError(f"Invalid {kind} action or revision")
        prior = revisions[2]
    if ink(kind, panel, opened, closed) != proof["ink_columns"]:
        raise AssertionError(f"Inconsistent {kind} pixels")


def click_at(window, point, browser):
    """Send the logical canvas point to the visible X11 client."""
    if browser is None:
        window.click(*point)
        return
    window.active()
    left, top = canvas_origin(browser)
    window.command("mousemove", round(left + point[0]), round(top + point[1]), "click", "1")


def run_anchors(window, query, capture, directory, *, browser=None):
    """Send only real input. Public CLI reads observe each resulting rendered revision."""
    latest = 0

    def observe(name, present, after=0):
        nonlocal latest
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            data = query(name)
            rev = data["sceneRevision"]
            if (data["boundsConsistent"] is True and type(rev) is int and rev >= latest
                    and rev == data["renderedSceneRevision"] and rev > after):
                if data["totalMatches"] > 1 or len(data["matches"]) > 1:
                    raise AssertionError(f"Duplicate painted {name} at revision {rev}")
                if data["totalMatches"] == len(data["matches"]) == int(present):
                    bounds = data["matches"][0].get("bounds") if present else None
                    if not present or bounds:
                        latest = rev
                        return rev, bounds
            time.sleep(.08)
        raise AssertionError(f"Missing painted {name} present={present} after revision {after}")

    result = {}
    for kind in PANELS:
        trigger = f"showcase-open-{kind}-btn"
        overlay = f"showcase-{kind}"
        gestures = []
        paths = {stage: directory / f"03-{kind}-{stage}.png" for stage in ("open", "closed")}
        entry = {"gestures": gestures, "captures": {}}
        for action in DISMISSALS:
            before, _ = observe(overlay, False)
            trigger_revision, button = observe(trigger, True)
            point = press_point(button, "trigger")
            click_at(window, point, browser)
            active, panel = observe(overlay, True, trigger_revision)
            if action == "trigger":
                entry.update(trigger=button, panel=panel)
                entry["captures"]["open"] = capture(paths["open"])
            _check_anchor(kind, button, panel)
            release = press_point(button, action)
            if release is None:
                window.key("Escape")
            else:
                click_at(window, release, browser)
            after, _ = observe(overlay, False, active)
            if action == "trigger":
                entry["captures"]["closed"] = capture(paths["closed"])
            gestures.append({"dismiss": action, "open_click": point, "close_click": release,
                             "before": before, "opened": active, "closed": after})
        with Image.open(paths["open"]) as opened, Image.open(paths["closed"]) as closed:
            entry["ink_columns"] = ink(kind, entry["panel"], opened, closed)
            verify_press(kind, entry, opened, closed)
        result[kind] = entry
        (directory / "anchored-press.json").write_text(json.dumps(result, indent=2) + "\n")
    return result
