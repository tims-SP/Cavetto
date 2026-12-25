#!/usr/bin/env python3
"""Check the controlled UI Kit Carousel through real Chromium input on a local Web Preview."""

import argparse
import json
import time
from pathlib import Path
from urllib.parse import urlsplit

from playwright.sync_api import sync_playwright

CAROUSEL = "showcase-carousel"
CONTENT = CAROUSEL + "-content"
SNAPSHOT = """({snapshot, id}) => {
    const state = JSON.parse(snapshot(true));
    if (!state.gcp?.root) return null;
    const nodes = [state.gcp.root];
    for (const node of nodes) nodes.push(...(node.children ?? []));
    const target = nodes.find(node => node.id === id);
    if (!target?.bounds) return null;
    const slides = [...(target.children ?? [])];
    const paintedSlides = [];
    for (const node of slides) {
        if (node.bounds && /^Slide [12]$/.test(node.name)) {
            paintedSlides.push({name: node.name, bounds: node.bounds});
        } else {
            slides.push(...(node.children ?? []));
        }
    }
    return {frame: state.frameSeq, generation: state.generation, revision: state.sceneRevision,
            name: target.name, bounds: target.bounds, focused: target.states?.focused ?? false,
            enabled: target.states?.enabled ?? false,
            slides: paintedSlides};
}"""


def center(bounds, fraction=0.5):
    return bounds["x"] + bounds["width"] * fraction, bounds["y"] + bounds["height"] / 2


def selected(state, index):
    return bool(state and state["name"] == f"Slide {index} / 2"
                and [slide["name"] for slide in state["slides"]] == [f"Slide {index}"]
                and state["slides"][0]["bounds"])


def exercise(page, context, record):
    snapshot = page.evaluate_handle(
        "async () => (await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot"
    )
    canvas = page.locator("canvas[data-rune-canvas]")
    canvas.wait_for(state="visible", timeout=70000)

    def wait(control, predicate):
        expression = """({snapshot, id}) => {
            const state = (""" + SNAPSHOT + """)({snapshot, id});
            if (!state) return false;
            return (""" + predicate + """)(state) ? state : false;
        }"""
        handle = page.wait_for_function(expression, arg={"snapshot": snapshot, "id": control},
                                        timeout=12000)
        try:
            return handle.json_value()
        finally:
            handle.dispose()

    def observe(control=CONTENT):
        return page.evaluate(SNAPSHOT, {"snapshot": snapshot, "id": control})

    def screen(point):
        box = canvas.bounding_box()
        assert box, "Missing painted Rune canvas"
        xy = [box["x"] + point[0], box["y"] + point[1]]
        assert page.evaluate(
            "([x,y]) => document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')", xy
        ), f"Input target lies outside the Rune canvas: {xy}"
        return xy

    def readback(index, prior=None):
        predicate = f"""s => s.name === 'Slide {index} / 2'
            && s.slides.length === 1 && s.slides[0].name === 'Slide {index}'
            && s.slides[0].bounds !== null"""
        if prior:
            predicate += f" && s.frame > {prior['frame']} && s.revision > {prior['revision']}"
        state = wait(CONTENT, predicate)
        if prior:
            assert state["generation"] == prior["generation"], "Carousel remounted across generations"
        return state

    def advance_input():
        # Permit browser input and the next presentation turn even when an
        # inert action correctly produces no new Rune frame or Scene revision.
        page.evaluate("() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)))")

    def mouse_drag(bounds, start, end):
        page.mouse.move(*screen(center(bounds, start)))
        page.mouse.down()
        page.mouse.move(*screen(center(bounds, end)), steps=8)

    def touch(cdp, event, point=None):
        event_points = []
        if point is not None:
            x, y = screen(point)
            event_points.append({"x": x, "y": y, "id": 0})
        cdp.send("Input.dispatchTouchEvent", {"type": event, "touchPoints": event_points})

    record("open-data", wait("tab-collections-btn", "s => true"))
    page.mouse.click(*screen(center(observe("tab-collections-btn")["bounds"])))
    before = readback(1)
    base_tab = wait("tab-base-btn", "s => true")
    x, y = center(base_tab["bounds"])
    page.mouse.move(*screen((x, y)))
    page.mouse.down()
    try:
        page.mouse.move(*screen((x + base_tab["bounds"]["width"], y)), steps=8)
    finally:
        page.mouse.up()
    advance_input()
    assert selected(observe(), 1), "Dragging off a regular button changed the Carousel or its section"
    record("ordinary-button-drag", observe())
    page.mouse.click(*screen((x, y)))
    record("ordinary-button-click", wait("showcase-base-panel", "s => true"))
    page.mouse.click(*screen(center(observe("tab-collections-btn")["bounds"])))
    before = readback(1)
    assert not observe(CAROUSEL + "-prev")["enabled"], "Previous is enabled at the first slide"

    page.mouse.click(*screen(center(observe(CAROUSEL + "-next")["bounds"])))
    second = readback(2, before)
    record("button-baseline", second)
    assert not observe(CAROUSEL + "-next")["enabled"], "Next is enabled at the last slide"

    bounds = second["bounds"]
    record("mouse-down-and-drag", second)
    mouse_drag(bounds, 0.15, 0.55)
    try:
        initial_x = second["slides"][0]["bounds"]["x"]
        preview = wait(CONTENT, f"""s => s.frame > {second['frame']}
            && s.name === 'Slide 2 / 2' && s.slides.length === 1
            && s.slides[0].bounds?.x > {initial_x + 2}""")
        assert selected(preview, 2), "Drag preview changed the selected slide before release"
        record("drawn-drag-preview", preview)
        page.mouse.move(*screen(center(bounds, 0.85)), steps=4)
    finally:
        page.mouse.up()
    first = readback(1, second)
    assert abs(first["slides"][0]["bounds"]["x"] - before["slides"][0]["bounds"]["x"]) <= 1, (
        "Released slide did not snap to its resting position"
    )
    record("mouse-release", first)

    def at_rest(prior):
        x = prior["slides"][0]["bounds"]["x"]
        position = json.dumps(prior["name"])
        return wait(CONTENT, f"""s => s.name === {position}
            && Math.abs(s.slides[0]?.bounds?.x - {x}) <= 1""")

    bounds = first["bounds"]
    mouse_drag(bounds, 0.15, 0.85)
    page.mouse.up()
    advance_input()
    record("first-edge", at_rest(first))

    mouse_drag(bounds, 0.85, 0.15)
    page.mouse.up()
    other = readback(2, first)
    record("opposite-mouse-release", other)
    page.mouse.click(*screen(center(observe(CAROUSEL + "-prev")["bounds"])))
    first = readback(1, other)

    cdp = context.new_cdp_session(page)
    touch(cdp, "touchStart", center(bounds, 0.85))
    try:
        for fraction in (0.7, 0.5, 0.3, 0.15):
            touch(cdp, "touchMove", center(bounds, fraction))
        advance_input()
        held = observe()
        record("touch-held", held)
        assert held and held["name"] == first["name"], "Touch changed selection before release"
    finally:
        touch(cdp, "touchCancel")
    advance_input()
    record("touch-cancelled", at_rest(first))

    touch(cdp, "touchStart", center(bounds, 0.85))
    try:
        for fraction in (0.7, 0.5, 0.3, 0.15):
            touch(cdp, "touchMove", center(bounds, fraction))
    except Exception:
        touch(cdp, "touchCancel")
        raise
    touch(cdp, "touchEnd")
    second = readback(2, first)
    record("touch-release", second)

    previous_button = CAROUSEL + "-prev"
    for _ in range(60):
        node = observe(previous_button)
        if node and node["focused"]:
            break
        page.keyboard.press("Tab")
        advance_input()
    else:
        raise AssertionError("Tab could not reach the enabled Previous slide button")
    record("previous-focused", observe(previous_button))
    page.keyboard.press("Enter")
    record("keyboard-release", readback(1, second))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--url", required=True, help="Already running UI Kit Showcase Web Preview")
    parser.add_argument("--candidate", required=True, help="Commit SHA of the running Preview bundle")
    parser.add_argument("--out", type=Path, required=True, help="Fresh directory for local evidence")
    parser.add_argument("--chromium", default="/usr/bin/chromium")
    args = parser.parse_args()
    url = urlsplit(args.url)
    if url.scheme not in ("http", "https") or url.hostname not in ("localhost", "127.0.0.1", "::1"):
        parser.error("--url must point to an isolated loopback UI Kit Showcase")
    args.out.mkdir(parents=True, mode=0o700)
    report = {"candidate": args.candidate, "scope": "UI Kit Showcase Web Preview", "steps": []}

    def record(step, state):
        report["steps"].append({"step": step, "state": state, "monotonic": time.monotonic()})

    try:
        with sync_playwright() as playwright:
            browser = playwright.chromium.launch(executable_path=args.chromium)
            report["chromium"] = browser.version
            context = browser.new_context(viewport={"width": 1280, "height": 1200}, has_touch=True)
            page = context.new_page()
            try:
                page.goto(args.url, timeout=70000)
                exercise(page, context, record)
            except Exception:
                try:
                    page.screenshot(path=args.out / "first-failure.png", timeout=5000)
                except Exception as capture_error:
                    report["captureError"] = str(capture_error)
                raise
            report["passed"] = True
    except Exception as error:
        report["passed"] = False
        report["error"] = str(error)
        raise
    finally:
        (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
