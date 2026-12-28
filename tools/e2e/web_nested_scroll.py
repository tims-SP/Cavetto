"""Follow the same nested UI Kit scroll viewport across independent Web Preview boots."""

from importlib import import_module
import math
import time

from preview_startup_state import read_startup_state
from project_sdk import require, until

suite = import_module("run-uikit-cli-suite")
INNER = "showcase-scrollarea"

# Read the painted offsets and the clipped rows from ONE host snapshot. Row three
# is partly visible at the top of the list and fully visible at its other end.
POSITION = """async name => {
    const api = await import('/pkg/cavetto_rune_web_host.js');
    const s = JSON.parse(api.cavetto_web_snapshot(true));
    const one = list => list.length === 1 ? list[0] : null;
    const viewport = id => one(s.scrollViewports.filter(v => v.publicId === id));
    const inner = viewport(name), outer = viewport("showcase-scroll-body");
    if (!inner || !outer) return null;
    const tree = [s.gcp.root];
    for (const node of tree) tree.push(...node.children);
    const byId = id => one(tree.filter(node => node.id === id));
    const rows = one(byId(name)?.children ?? [])?.children;
    const anchor = byId("showcase-command-trigger")?.bounds;
    if (!anchor || rows?.length !== 4 || !rows[2].bounds) return null;
    return {origin:performance.timeOrigin, frame:s.frameSeq, revision:s.sceneRevision, generation:s.generation,
        node:inner.node, bounds:s.boundsByNode[inner.node], x:inner.offset[0], y:inner.offset[1],
        rowY:rows[2].bounds.y, firstVisible:!!rows[0].bounds, lastVisible:!!rows[3].bounds,
        outer:{node:outer.node, bounds:s.boundsByNode[outer.node], offset:outer.offset, anchorY:anchor.y}};
}"""


def measure_nested(page, ready, cli, report, read_frame, sequence):
    """Wait for each new page's own interactive state before reading its WASM bindings."""
    boots, origins = set(), set()
    previous_end = 0
    pages = report["pages"] = []
    for index in range(3):
        current = {"page": index}
        pages.append(current)
        deadline = time.monotonic() + 120
        if index:
            page.reload(wait_until="domcontentloaded", timeout=120000)
        origin = page.evaluate("() => performance.timeOrigin")
        require(type(origin) in (int, float) and math.isfinite(origin) and origin > 0 and origin not in origins,
                "Expected an independent document after reload")
        origins.add(origin)

        def interactive():
            state = read_startup_state(page, deadline, current)
            data = state.get("browserReports") or {}
            boot = data.get("pageBootId")
            if (data.get("workerBooted") is True and data.get("firstInteractiveMs") and state.get("nodeCount")
                    and isinstance(boot, str) and boot.strip() and boot not in boots):
                return boot

        boot = until(interactive, "new interactive page", timeout=deadline - time.monotonic())
        boots.add(boot)
        initial = until(lambda: read_frame(page), "new page draw", timeout=deadline - time.monotonic())
        offset = current["pageFrameOffset"] = initial["pageFrameOffset"]
        require(type(offset) is int and offset >= previous_end, "Missing or regressed bridge offset")
        suite.run_cli(cli, ready, "acquire")
        suite.wait_bounds(cli, ready, "tab-collections-btn", timeout=20)
        suite.run_cli(cli, ready, "act", "tab-collections-btn")

        def position():
            view = page.evaluate(POSITION, INNER)
            if not view:
                return None
            require(view.pop("origin") == origin, "Nested wheel crossed a page reload")
            outer = view["outer"]
            require(outer["offset"] == [0, 0] and view["x"] == 0 and view["node"] != outer["node"]
                    and outer == current.setdefault("outer", outer), "Nested wheel moved its parent")
            require(view["firstVisible"] is (view["y"] == 0) and view["lastVisible"] is (view["y"] > 0),
                    "Nested wheel did not reveal the expected rows")
            return view

        sequence(page, ready, cli, current, INNER, offset, position, marker="rowY", limit=5)
        down = current["wheel"]["down"]
        require(down["y"] == current["wheel"]["browser"]["y"], "Pointer and CLI reached different endpoints")
        latest = read_frame(page)
        require(latest and latest["pageFrameOffset"] == offset, "Nested wheel changed the page offset")
        state = read_startup_state(page, time.monotonic() + 10, current)
        require(state["browserReports"]["pageBootId"] == boot and state["frameSeq"] >= offset + down["frame"],
                "Nested wheel lost its page or last paint")
        previous_end = state["frameSeq"]
    report["result"] = "nested_scroll_verified"
