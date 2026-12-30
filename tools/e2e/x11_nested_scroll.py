"""Single X11 wheel, directed return, rejected edge and coordinate wheel across UI Kit reloads."""
import hashlib
import json
import math
import re
import time

from PIL import Image

from compositor_scroll import check_viewport_receipt
from project_sdk import until
from uikit_viewport import check_bounds

INNER, OUTER = "showcase-scrollarea", "showcase-scroll-body"
LIMIT = 5


def position(data, generation):
    """Read row three, the clipped ends and the parent anchor from one painted ui.observe."""
    meta = data["observation"]
    assert data["boundsConsistent"] is meta["bounds_consistent"] is True and meta["truncated"] is False
    assert meta["generation_id"] == f"gen-{generation}"
    revision, frame = data["sceneRevision"], meta["frame_seq"]
    assert type(frame) is int and frame > 0 and data["frameId"] == meta["frame_id"] == f"frame-{frame}"
    assert type(revision) is int and revision > 0
    for value in (data["logicalSceneRevision"], data["renderedSceneRevision"],
                  meta["logical_scene_revision"], meta["rendered_scene_revision"]):
        assert type(value) is int and value == revision

    def bounds(node):
        box = node["bounds"]
        check_bounds(node["id"], box)
        assert box["coordinateSpace"] == "window-logical" and box["scaleFactor"] == 1
        return box

    def identity(node):
        match = re.fullmatch(rf"scene:([1-9][0-9]*):rev:{revision}", node["instanceId"])
        assert match, "Viewport belongs to another scene"
        return int(match[1])

    outer = data["gcp"]["root"]
    assert outer["id"] == OUTER
    nodes = [outer]
    for node in nodes:
        nodes.extend(node["children"])
    inner, = [node for node in nodes if node["id"] == INNER]
    anchor, = [node for node in nodes if node["id"] == "showcase-command-trigger"]
    column, = inner["children"]
    first, second, third, last = column["children"]
    assert identity(outer) != identity(inner)
    return dict(generation=generation, revision=revision, frame=frame, node=identity(inner),
                bounds=bounds(inner), rowY=bounds(third)["y"], firstVisible=bool(first.get("bounds")),
                lastVisible=bool(last.get("bounds")), first=first.get("bounds"), second=second.get("bounds"),
                last=last.get("bounds"),
                outer=dict(node=identity(outer), bounds=bounds(outer), anchorY=bounds(anchor)["y"]))


def at_end(before, after):
    """A smooth X11 wheel can reveal the last row well before it reaches the bottom."""
    area, first, second = before["bounds"], before["first"], before["second"]
    check_bounds("first", first)
    check_bounds("second", second)
    # Only the first row's top is clipped to the rounded viewport edge.
    # Its bottom and the next two leading edges are still in logical units.
    stride = before["rowY"] - second["y"]
    assert stride >= second["height"] and second["y"] - stride == area["y"]
    assert first["y"] == math.floor(area["y"] + 0.5)
    assert first["y"] + first["height"] == area["y"] + second["height"]
    if not after["lastVisible"] or after["firstVisible"]:
        return False
    last = after["last"]
    check_bounds("last", last)
    return (last["height"] == second["height"] and last["y"] + last["height"] == area["y"] + area["height"]
            and after["rowY"] + stride == last["y"])


def confirm(name, before, after, reply):
    for key in ("generation", "revision", "node", "bounds", "outer"):
        assert before[key] == after[key], f"Nested wheel changed {key}"
    later = name in ("wheel", "down")
    assert after["firstVisible"] is not later and after["lastVisible"] is later
    if name == "edge":
        assert reply["ok"] is False and reply["error"]["code"] == "HOST_ACTION_FAILED"
        assert reply["error"]["message"] == "NODE_NOT_ACTIONABLE: scroll would not move the viewport"
        assert after["frame"] >= before["frame"] and after["rowY"] == before["rowY"]
        return "NODE_NOT_ACTIONABLE"
    assert after["frame"] > before["frame"]
    if later:
        assert after["rowY"] < before["rowY"] and at_end(before, after)
    else:
        assert after["rowY"] > before["rowY"]
    if name != "wheel":
        requested = INNER if name == "up" else None
        return check_viewport_receipt(reply, before, after, requested, INNER, "frame-")


def capture(window, path, view):
    """Compare only the row text lane. Exclude the transient scrollbar and the pointer."""
    window.screenshot(path)
    b = view["bounds"]
    x, y = round(b["x"]) + 3, round(b["y"])
    with Image.open(path) as image:
        right, bottom = x + 128, y + int(b["height"])
        assert 0 <= x < right < min(image.width, b["x"] + b["width"])
        assert 0 <= y < bottom <= image.height
        lane = image.convert("RGB").crop((x, y, right, bottom))
        assert any(high - low > 1 for low, high in lane.getextrema()), "Blank scroll area"
        view.update(file=path.name, rowPixels=hashlib.sha256(lane.tobytes()).hexdigest())


def run_page(window, command, renderer, out, page):
    generation = page["generation"]
    if generation > 1:
        change = command("reload")
        assert change["old_generation"] == f"gen-{generation-1}"
        assert change["new_generation"] == f"gen-{generation}"
    command("wait", "--id", "tab-collections-btn", "--ready", "--timeout-ms", "30000")
    command("act", "tab-collections-btn")
    command("wait", "--id", INNER, "--ready", "--timeout-ms", "30000")
    stats = command("render", "stats")
    assert stats["backend"] == "rune" and stats["render_path"]["renderer"] == renderer
    assert stats["generation"] == generation
    page["tier"] = stats["render_path"]["tier"]

    def read(timeout):
        return position(command("observe", "--root-id", OUTER, timeout=timeout), generation)

    first = read(25)
    assert first["revision"] == stats["revision"] and first["frame"] >= stats["drawn_frames"] > 0
    assert first["firstVisible"] and not first["lastVisible"]
    b = first["bounds"]
    point = page["point"] = [b["x"] + 1, b["y"] + b["height"] / 2]
    window.active()
    window.command("mousemove", "--window", window.wid, *map(round, point))
    views = page["views"] = {"initial": first}
    capture(window, out / f"gen-{generation}-initial.png", first)
    previous = first
    for name in ("wheel", "up", "edge", "down"):
        page["step"] = name
        start = time.monotonic()

        def remaining():
            budget = LIMIT - (time.monotonic() - start)
            if budget <= 0:
                raise TimeoutError(f"Nested wheel {name} exceeded {LIMIT} seconds")
            return budget

        try:
            if name == "wheel":
                window.active()
                window.command("click", "5")
                reply = None

                def moved():
                    current = read(remaining())
                    views[name] = current
                    return current if at_end(previous, current) else None

                view = until(moved, "painted X11 wheel", timeout=remaining())
            else:
                target = [INNER, "--anchor", "left"] if name == "up" else ["--point", f"{point[0]},{point[1]}"]
                delta = {"up": "1000", "edge": "[0,195]", "down": "[0,-195]"}[name]
                reply = command("act", *target, "--action", "scroll", "--value=" + delta,
                                edge=name == "edge", timeout=remaining())
                view = read(remaining())
            views[name] = view
            result = confirm(name, previous, view, reply)
            if result:
                view["receipt"] = result
            capture(window, out / f"gen-{generation}-{name}.png", view)
        finally:
            elapsed = time.monotonic() - start
            page.setdefault("wheelMs", {})[name] = round(elapsed * 1000, 3)
        if elapsed >= LIMIT:
            raise TimeoutError(f"Nested wheel {name} reached the {LIMIT} second deadline")
        if name == "wheel":
            assert view["rowPixels"] != first["rowPixels"], "X11 wheel did not change row pixels"
            window.command("mousemove", "--window", window.wid, 2, 2)
        else:
            reference = views["wheel"] if name == "down" else first
            assert view["rowY"] == reference["rowY"] and view["rowPixels"] == reference["rowPixels"], name
        previous = view
    page["step"] = "complete"


def measure_nested(window, command, renderer, out):
    if not __debug__:
        raise RuntimeError("Python optimizations disable nested wheel assertions")
    report = {"result": "incomplete", "renderer": renderer, "pages": []}
    try:
        for generation in range(1, 4):
            page = {"generation": generation, "step": "prepare"}
            report["pages"].append(page)
            run_page(window, command, renderer, out, page)
        report["result"] = "nested_scroll_verified"
        return report
    finally:
        (out / "nested-scroll.json").write_text(json.dumps(report, indent=2) + "\n")
