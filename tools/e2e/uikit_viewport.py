"""Check UI Kit controls on rendered frames, including clipped Rune scroll content."""
import math
import re
import time
from datetime import date

PICKERS = {
    "showcase-select": ("s2", "Option S1", "Option S2"),
    "showcase-combobox-select": ("c2", "Combo One", "Combo Two"),
}
PICKER_PHASES = ("before", "menu", "after")

BASE_CONTROLS = (
    "showcase-shell-titlebar", "showcase-avatar-img", "showcase-avatar-fallback",
    "showcase-badge-default", "showcase-marker", "showcase-kbd", "showcase-spinner",
    "showcase-skeleton", "showcase-btn-primary", "showcase-aspect", "showcase-breadcrumb",
    "showcase-alert", "showcase-progress", "showcase-separator", "showcase-item",
    "showcase-empty", "showcase-questionnaire", "showcase-field", "showcase-input",
    "showcase-textarea", "showcase-checkbox", "showcase-switch", "showcase-toggle",
    "showcase-slider", "showcase-otp", "showcase-radio", "showcase-native-select",
)
DATA_CONTROLS = (
    "showcase-menubar", "showcase-navmenu", "showcase-sidebar", "showcase-collapsible",
    "showcase-accordion", "showcase-tabs", "showcase-select", "showcase-combobox",
    "showcase-command-trigger", "showcase-scrollarea", "showcase-carousel", "showcase-resizable",
    "showcase-table", "showcase-datatable-vlist", "showcase-calendar", "showcase-datepicker",
    "showcase-pagination", "showcase-chart", "showcase-message", "showcase-bubble",
    "showcase-codeblock", "showcase-trace", "showcase-msgscroller", "showcase-attachment",
)
DEVICE_CONTROLS = (
    "showcase-toolbar", "showcase-splitpane", "showcase-treeview",
    "showcase-safearea", "showcase-topbar", "showcase-bottomtabbar", "showcase-statusbar",
)


def pending_paint(event, paint, web_offset):
    """Compare in Host coordinates while keeping Rune's raw page counter."""
    identity = event["frameId"]
    frame = int(identity.rsplit("-", 1)[1])
    if (type(web_offset) is not int or not 0 <= web_offset < frame
            or (web_offset and not identity.startswith("web-frame-"))):
        raise ValueError("Invalid UI Kit page frame offset")
    if not (isinstance(paint, dict) and paint.get("backend") == "rune"
            and type(paint.get("generation")) is int and paint["generation"] == 1
            and type(paint.get("revision")) is int and type(paint.get("drawn_frames")) is int):
        raise ValueError("Invalid UI Kit Rune paint or generation")
    total = paint["drawn_frames"] + web_offset
    if total > frame and paint["revision"] >= event["sceneRevision"]:
        return total
    return None


def uikit_frame(event, prefix, *, legacy, previous=0, web_offset=0):
    """Keep the immediate Host frame distinct from a later observed paint."""
    identity = event["frameId"]
    match = isinstance(identity, str) and re.fullmatch(prefix + r"([1-9][0-9]*)", identity)
    if not match:
        raise ValueError("Invalid UI Kit host frame")
    frame = int(match[1])
    if frame < previous:
        raise ValueError("UI Kit input predates the previous confirmed frame")
    if legacy:
        return frame
    changed = event.get("frameChanged")
    revision = event["sceneRevision"]
    expected = dict(status="complete" if changed else "pending", scene_revision=revision,
                    frame_id=identity if changed else None)
    receipt = event.get("frameReceipt")
    if (type(changed) is not bool or type(revision) is not int or receipt != expected
            or type(receipt["scene_revision"]) is not int):
        raise ValueError("UI Kit frame does not match the input receipt")
    if changed:
        if "paint" in event:
            raise ValueError("Unexpected replacement of a completed frame")
        return frame
    observed = pending_paint(event, event.get("paint"), web_offset)
    if observed is None:
        raise ValueError("Missing matching Rune paint after pending input")
    return observed


def calendar_day(before):
    """A click on the selected date need not commit or paint a new frame."""
    return 7 if date.fromisoformat(before).day == 8 else 8


def verify_selections(actions, calendar, tabs):
    """Require input, calendar and sheet results from the same ordered run."""
    ids = [item["routedPublicId"] for item in actions]
    first, second = calendar
    start = date.fromisoformat(first["day"])
    # Older v2 recordings always targeted day 8 and omitted the prior date.
    expected = 8
    if "before" in first:
        expected = calendar_day(first["before"])
        if date.fromisoformat(first["before"]).replace(day=expected) != start:
            raise AssertionError("Calendar did not change day within the displayed month")
    for sequence in (
        [f"showcase-calendar-day-{expected}", "showcase-datepicker", "showcase-datepicker-calendar-next",
         "showcase-datepicker-calendar-day-9"],
        ["showcase-bottomtabbar-feed", "showcase-topbar-back", "showcase-open-actionsheet-btn",
         "showcase-actionsheet-profile", "showcase-open-bottomsheet-btn", "showcase-bottomsheet-close"],
    ):
        if ids.count(sequence[0]) != 1 or ids[ids.index(sequence[0]):][:len(sequence)] != sequence:
            raise AssertionError("Unexpected selection action sequence")
    if tabs != ["feed", "home", "profile"]:
        raise AssertionError("Tab bar, Back and action sheet did not navigate")
    target = date(start.year + (start.month == 12), start.month % 12 + 1, 9)
    if start.day != expected or second["day"] != target.isoformat():
        raise AssertionError("DatePicker did not change the selected month")
    for event in calendar:
        if event["selected"] is not True or event["trigger"] != "Pick a date " + event["day"]:
            raise AssertionError("Calendar and DatePicker disagree")
    return expected


def scroll_to_reveal(viewport, bounds):
    """Return a logical wheel delta placing a clipped input at the viewport center."""
    x = bounds["x"] + bounds["width"] / 2
    y = bounds["y"] + bounds["height"] / 2
    if not viewport["x"] <= x < viewport["x"] + viewport["width"]:
        raise AssertionError(f"Outside horizontal viewport: {bounds} vs {viewport}")
    # The hit test can clip the last pixel at the status bar. Reveal the
    # entire button, including targets whose center is just inside the clip.
    if (viewport["y"] <= bounds["y"] and
            bounds["y"] + bounds["height"] <= viewport["y"] + viewport["height"]):
        return 0
    return viewport["y"] + viewport["height"] / 2 - y


def restore_panel_scroll(panel, original_y, bounds, scroll, *, distance=0):
    """Restore a panel using its content position, even when a wheel delta was clamped."""
    current = bounds(panel)
    offset = max(distance, original_y - current["y"]) if current else distance
    if offset > 1:
        current = scroll(offset + 1, panel, current)
    if not current or abs(current["y"] - original_y) > 1:
        raise AssertionError(f"Failed to restore the initial position of {panel}")


def visible_bounds(tree):
    """A mounted control outside the visible clip has no public hit rectangle."""
    result = {}
    pending = [tree]
    while pending:
        item = pending.pop()
        pending.extend(item.get("children", ()))
        name = item["id"]
        if name in result:
            raise AssertionError(f"Ambiguous UI Kit control {name!r}")
        result[name] = item.get("bounds")
    return result


def changed_control(previous, current, dy):
    """Find a uniquely named row displaced in the wheel direction, or newly revealed."""
    shifted, revealed = [], []
    for name, after in current.items():
        if not after or name.startswith("node-") or name not in previous:
            continue
        before = previous[name]
        if not before:
            revealed.append(name)
        elif (after["y"] - before["y"]) * dy > 0:
            shifted.append(name)
    return next(iter(shifted or revealed), None)


class Body:
    """Use the outer gutter to avoid nested lists consuming the wheel event."""

    def __init__(self, viewport, read_tree, wheel):
        self.viewport = viewport
        self.read_tree = read_tree
        self.wheel = wheel
        self.point = [viewport["x"] + 1, viewport["y"] + viewport["height"] / 2]
        self.scrolls = []
        self.coverage = {}
        self.original = None
        self.distance = 0

    def turn(self, before, dy):
        self.wheel(self.point, dy)
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            after = self.read_tree()
            name = changed_control(before, after, dy)
            if name:
                self.scrolls.append({"id": name, "point": self.point, "dy": dy,
                                     "before": before[name], "after": after[name]})
                return after
            time.sleep(.06)
        raise AssertionError(f"No visible content moved after wheel delta {dy}")

    def restore(self):
        if not self.distance:
            return
        # A final wheel can be clamped. Return far enough to restore the
        # original top row and prove it really returned to its starting y.
        current = self.read_tree()
        name, initial_y = self.original
        restore_panel_scroll(name, initial_y, current.get,
                             lambda amount, key, _: self.turn(current, amount).get(key),
                             distance=self.distance)
        self.distance = 0
        self.original = None

    def reveal(self, name, height):
        """Find a complete canvas, including its bottom edge, before sampling pixels."""
        self.restore()
        current = self.read_tree()
        if name not in current or height > self.viewport["height"]:
            raise AssertionError(f"Cannot reveal {name} with expected height {height}")
        for _ in range(12):
            rect = current[name]
            if rect:
                check_bounds(name, rect)
                if rect["height"] == height and not scroll_to_reveal(self.viewport, rect):
                    self.coverage[name] = rect
                    return rect
            if not self.distance:
                anchor = self.anchor(current)
                self.original = (anchor, current[anchor]["y"])
            # Make small enough steps to avoid skipping past a complete
            # canvas, even if the Host reports a partially clipped bound.
            amount = max(1, round((self.viewport["height"] - height) * .8))
            current = self.turn(current, -amount)
            self.distance += amount
        raise AssertionError(f"Never saw an unclipped {name}")

    def anchor(self, current):
        top = self.viewport["y"]
        bottom = top + self.viewport["height"]
        anchor = next((name for name, rect in current.items() if rect and name.startswith("showcase-")
                       and top + 2 < rect["y"] < bottom), None)
        if not anchor:
            raise AssertionError("No visible body control for scroll restoration")
        return anchor

    def inspect(self, names, *, action=False):
        """Only count mounted IDs after observing a positive rectangle on a drawn page."""
        remaining = set(names)
        if not remaining or len(remaining) != len(names) or (action and len(remaining) != 1):
            raise AssertionError("Expected unique UI Kit names or exactly one action target")
        current = self.read_tree()
        if action and self.distance and not all(current.get(n) for n in remaining):
            self.restore()
            current = self.read_tree()
        for _ in range(12):
            missing = remaining.difference(current)
            if missing:
                raise AssertionError(f"Missing UI Kit controls: {sorted(missing)}")
            for name in tuple(remaining):
                rect = current[name]
                if not rect:
                    continue
                check_bounds(name, rect)
                if action and scroll_to_reveal(self.viewport, rect):
                    raise AssertionError(f"Action target outside the clipped viewport: {name}")
                if name not in ("showcase-shell-titlebar", "showcase-statusbar") and not intersects(self.viewport, rect):
                    continue
                remaining.remove(name)
                self.coverage[name] = rect
            if not remaining:
                return
            if not self.distance:
                # Each group starts with a stable named control in the body.
                anchor = next((n for n in names if current[n]
                               and current[n]["y"] > self.viewport["y"] + 1), None)
                if not anchor:
                    anchor = self.anchor(current)
                self.original = (anchor, current[anchor]["y"])
            amount = round(.6 * self.viewport["height"])
            current = self.turn(current, -amount)
            self.distance += amount
        raise AssertionError(f"Controls never visible after scrolling: {sorted(remaining)}")


def intersects(viewport, rect):
    return all(viewport[pos] < rect[pos] + rect[size] and rect[pos] < viewport[pos] + viewport[size]
               for pos, size in (("x", "width"), ("y", "height")))


def verify_controls(coverage, viewport, scrolls, *, legacy=False, window=None):
    check_bounds("showcase-scroll-body", viewport)
    expected = {*BASE_CONTROLS, *DATA_CONTROLS, *DEVICE_CONTROLS, "p0-vector-canvas"}
    command = {"showcase-command", "showcase-command-input", "showcase-command-list"}
    if legacy:
        expected.remove("showcase-command-trigger")
        expected.add("showcase-command")
    elif window is not None:
        check_bounds("window", window)
        expected.update(command)
    missing = expected.difference(coverage)
    if missing:
        raise AssertionError(f"Unobserved UI Kit controls: {sorted(missing)}")
    for name, rect in coverage.items():
        check_bounds(name, rect)
        # Sheet is attached to the window, outside the scroll body's clip.
        clip = window if window is not None and not legacy and name in command else viewport
        if name not in ("showcase-shell-titlebar", "showcase-statusbar") and not intersects(clip, rect):
            raise AssertionError(f"Control outside the viewport: {name}")
    point = [viewport["x"] + 1, viewport["y"] + viewport["height"] / 2]
    for event in scrolls:
        name, dy = event["id"], event["dy"]
        before, after = event["before"], event["after"]
        check_bounds(name, after)
        if before is not None:
            check_bounds(name, before)
        if (event["point"] != point or not dy or not math.isfinite(dy)
                or not changed_control({name: before}, {name: after}, dy)):
            raise AssertionError("Missing actual scroll displacement")


def check_bounds(name, rect):
    if (not isinstance(rect, dict)
            or not all(type(rect.get(key)) in (float, int) and math.isfinite(rect[key])
                       for key in ("x", "y", "width", "height"))
            or min(rect["height"], rect["width"]) <= 0):
        raise AssertionError(f"Collapsed or invalid UI Kit control {name}: {rect}")


def picker_targets(component):
    return component + "-trigger", component + "-option-" + PICKERS[component][0]


def verify_picker(component, steps, actions, viewport, images):
    """Bind both hits to the drawn controls, then check their local pixels."""
    _, first, second = PICKERS[component]
    before, menu, after = (steps[key] for key in PICKER_PHASES)
    opened, selected = actions
    if (tuple(a["routedPublicId"] for a in actions) != picker_targets(component)
            or (before["name"], menu["name"], after["name"]) != (first, second, second)):
        raise ValueError(f"{component}: wrong option or accessible name")
    revisions = [before["revision"], opened["sceneRevision"], menu["revision"],
                 selected["sceneRevision"], steps["closed"], after["revision"]]
    if (not all(type(r) is int and r > 0 for r in revisions)
            or not revisions[0] < revisions[1] <= revisions[2] < revisions[3] <= revisions[4] <= revisions[5]):
        raise ValueError(f"{component}: stale menu or selection")

    size = images["before"].size
    scale = size[0] / (viewport["width"] + 2 * viewport["x"])
    if not 0.5 <= scale <= 8 or any(images[key].size != size for key in PICKER_PHASES):
        raise ValueError(f"{component}: inconsistent captures")
    for step, action in ((before, opened), (menu, selected), (after, None)):
        rect = step["bounds"]
        check_bounds(component, rect)
        x, y = rect["x"], rect["y"]
        right, bottom = x + rect["width"], y + rect["height"]
        if action:
            px, py = action["resolvedPoint"]
            if not (x <= px < right and y <= py < bottom):
                raise ValueError(f"{component}: input missed the observed control")
        box = tuple(round(v * scale) for v in (x, y, right, bottom))
        if not (0 <= box[0] < box[2] <= size[0] and 0 <= box[1] < box[3] <= size[1]):
            raise ValueError(f"{component}: clipped control")

    # Measure ink in the control interior, away from its border and caret.
    # Opening should preserve the old label. Closing should restore the area
    # behind the menu. Allow subpixel motion when the selected text resizes.
    from PIL import ImageChops

    def check_change(rect, changed, stable, right_inset):
        x, y = rect["x"], rect["y"]
        box = tuple(round(v * scale) for v in (
            x + 4, y + 4, x + rect["width"] - right_inset, y + rect["height"] - 4))
        if box[2] <= box[0] or box[3] <= box[1]:
            raise ValueError(f"{component}: missing text area")
        crops = {key: images[key].crop(box).convert("L") for key in PICKER_PHASES}

        def distance(a, b):
            delta = ImageChops.difference(crops[a], crops[b])
            return sum(delta.histogram()[24:])

        signal = min(distance(changed, phase) for phase in stable)
        if signal < max(4, round(8 * scale ** 2)) or signal <= distance(*stable):
            raise ValueError(f"{component}: no distinct {changed} pixels")

    check_change(before["bounds"], "after", ("before", "menu"), 18)
    check_change(menu["bounds"], "menu", ("before", "after"), 4)


def separator_pixels(image, viewport, rect):
    """Match the one-point painted rule against the public logical hit rectangle."""
    check_bounds("showcase-scroll-body", viewport)
    check_bounds("showcase-separator", rect)
    if (rect["height"] != 1 or abs(viewport["width"] - rect["width"] - 32) > 1
            or abs(rect["x"] - viewport["x"] - 16) > 1 or scroll_to_reveal(viewport, rect)):
        raise AssertionError("Unexpected separator layout")
    # A capture may use logical dimensions or a Retina backing store.
    scale = image.width / (viewport["width"] + 2 * viewport["x"])
    if not 0.5 <= scale <= 8:
        raise AssertionError("Invalid screenshot scale")
    x = round(rect["x"] * scale)
    end = round((rect["x"] + rect["width"]) * scale)
    top = math.floor(rect["y"] * scale)
    expected = max(1, round(scale))
    if not (0 < x < end - 4 < image.width - 4 and top >= 2 and top + expected + 3 < image.height):
        raise AssertionError("Separator outside the screenshot")
    rgb = image.convert("RGB")
    color = (0x44, 0x47, 0x41)

    def on_rule(col, row):
        return all(abs(value - wanted) <= 1 for value, wanted in zip(rgb.getpixel((col, row)), color))

    rows = []
    for row in range(top - 2, top + expected + 3):
        if not on_rule((x + end) // 2, row):
            continue
        if any(not on_rule(col, row) for col in range(x + 1, end - 1)):
            raise AssertionError("Missing or interrupted separator")
        if on_rule(x - 1, row) or on_rule(end, row):
            raise AssertionError("Separator paint exceeds its horizontal bounds")
        rows.append(row)
    if len(rows) != expected or rows[0] not in (top, top + 1) or rows[-1] - rows[0] + 1 != expected:
        raise AssertionError("Missing separator ink or wrong thickness")
    return {"x": x, "y": rows[0], "width": end - x, "height": len(rows), "color": list(color)}


def _surface(image, viewport, rect):
    check_bounds("showcase-scroll-body", viewport)
    check_bounds("paintCommands", rect)
    if scroll_to_reveal(viewport, rect):
        raise AssertionError("Canvas extends outside visible page")
    scale = image.width / (viewport["width"] + 2 * viewport["x"])
    if not .5 <= scale <= 8:
        raise AssertionError("Invalid canvas screenshot scale")
    rgb = image.convert("RGB")
    x, y = rect["x"], rect["y"]

    def sample(dx, dy):
        px, py = math.floor((x + dx) * scale), math.floor((y + dy) * scale)
        if not (0 <= px < image.width and 0 <= py < image.height):
            raise AssertionError("Canvas sample falls outside the image")
        return rgb.getpixel((px, py))
    return sample


def _same(pixel, target):
    return all(abs(a - b) <= 1 for a, b in zip(pixel, target))


def chart_pixels(image, viewport, rect):
    """Check all five bars, rounded corner cutouts, gaps and shared baseline."""
    pixel = _surface(image, viewport, rect)
    if rect["height"] != 160 or abs(viewport["width"] - rect["width"] - 32) > 1:
        raise AssertionError("Unexpected Chart layout")
    color = (0x82, 0x9D, 0x89)
    bars = []
    for index, value in enumerate((28, 64, 48, 88, 72)):
        x, top = 12 + index * 38, 130 - value
        ink = [row for row in range(160) if _same(pixel(x + 13, row), color)]
        if (not ink or abs(ink[0] - top) > 1 or abs(ink[-1] - 129) > 1
                or ink != list(range(ink[0], ink[-1] + 1))):
            raise AssertionError(f"Incorrect Chart column {index}: {ink}")
        if not all(_same(pixel(col, top + 12), color) for col in range(x + 2, x + 24)):
            raise AssertionError("Unexpected Chart bar width")
        if (_same(pixel(x + 30, top + 12), color) or _same(pixel(x, top), color)
                or _same(pixel(x - 3, top + 12), color)):
            raise AssertionError("Missing Chart gap or rounded corner")
        bars.append([ink[0], ink[-1]])
    return {"color": list(color), "bars": bars}


def vector_pixels(image, viewport, rect):
    """Validate fill, line, two quadratic segments, endpoint and shaped text."""
    pixel = _surface(image, viewport, rect)
    if rect["width"] != 360 or rect["height"] != 90:
        raise AssertionError("Unexpected vector canvas layout")
    if (not _same(pixel(206, 60), (27, 28, 26))
            or not all(_same(pixel(x, 68), (68, 71, 65)) for x in range(24, 331, 10))):
        raise AssertionError("Missing vector background or line")
    # Sample each section in the curve's local coordinate system. Allow
    # antialiasing at a fractional y. The caption must fit below the curve.
    curve = [(48, 40), (230, 50), (260, 52), (298, 37), (332, 24)]
    for x, y in curve:
        if not any(_same(pixel(x + dx, y + dy), (130, 157, 137))
                   for dx in (-1, 0, 1) for dy in (-2, -1, 0, 1, 2)):
            raise AssertionError(f"Missing vector curve at {x}, {y}")
    if any(min(pixel(x, y)) >= 158 for y in range(8, 38) for x in range(22, 206)):
        raise AssertionError("Unexpected text over the curve")
    columns = sum(any(min(pixel(x, y)) >= 158 for y in range(44, 64)) for x in range(66, 178))
    if columns < 45:
        raise AssertionError("Missing shaped canvas text")
    return {"curve_samples": len(curve), "text_columns": columns}
