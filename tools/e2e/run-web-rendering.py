#!/usr/bin/env python3
"""Inspect the Web Preview HUD and verify Rune effects against a real Chromium frame.

Run from a Web Preview kit with a built UI Kit showcase. Skipped content blur
produces a diagnostic report and a nonzero exit code, even with an accurate HUD.
"""

import argparse
from contextlib import ExitStack
import importlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
from urllib.parse import urlsplit

from playwright.sync_api import sync_playwright

from dev_credentials import control_env
from effect_pixels import EffectSamples, check_effect_pixels
from project_sdk import require, sha256, until

suite = importlib.import_module("run-uikit-cli-suite")
running = importlib.import_module("run-foundation-cli").running

EFFECTS = ("crisp-sibling", "content-blur-auto", "backdrop-stage", "opacity-group", "transform-stage")


def frame(page):
    return page.evaluate("""async () => {
        const s = await (await fetch('/bridge/state')).json();
        if (s.hostErrors.length) {
            const detail = s.hostErrors[0]?.message || "";
            const category = detail.match(/SpiderMonkey execution deadline exceeded|Timed out waiting for Rune to paint revision [0-9]+|[a-zA-Z]*[Tt]imeout|INVALID_MANIFEST|UNSUPPORTED_CAPABILITY/);
            throw Error("Web Host error: " + (category?.[0] || "check preview diagnostics"));
        }
        const {workerBooted, renderer, gpuFallback, firstFrameMs, firstInteractiveMs} = s.browserReports ?? {};
        if (!workerBooted || !firstFrameMs || !firstInteractiveMs || !s.nodeCount) return null;
        const api = await import('/pkg/cavetto_rune_web_host.js');
        const stats = JSON.parse(api.cavetto_web_render_stats());
        if (!stats.ok || stats.backend !== 'rune' || !stats.drawn_frames || !stats.revision) return null;
        return {renderer, gpuFallback: Boolean(gpuFallback), firstFrameMs, firstInteractiveMs, stats};
    }""")


def measure_wheel(page, ready, cli, report):
    """Compare a browser wheel, a directed CLI scroll, a point and an inert edge."""
    body = "showcase-scroll-body"

    def position():
        return page.evaluate("""async name => {
            const api = await import('/pkg/cavetto_rune_web_host.js');
            const s = JSON.parse(api.cavetto_web_snapshot(false));
            const v = s.scrollViewports?.filter(item => item.publicId === name);
            if (!v) throw Error('Web host cannot measure scroll offsets');
            if (v.length !== 1) return null;
            return {node:v[0].node, y:v[0].offset[1], frame:s.frameSeq, generation:s.generation,
                    bounds:s.boundsByNode[v[0].node]};
        }""", body)

    suite.run_cli(cli, ready, "acquire")
    initial = until(position, "drawn showcase viewport", timeout=20)
    require(initial["y"] == 0, "Initial showcase scroll was not at the top")
    b = initial["bounds"]
    x, y = b["x"] + 1, b["y"] + b["height"] / 2
    page.mouse.move(x, y)
    page.mouse.wheel(0, 195)
    moved = until(lambda: (p if (p := position()) and p["y"] > 0 else None),
                  "browser wheel displacement", timeout=10)
    require(moved["node"] == initial["node"] and moved["frame"] > initial["frame"],
            "Wheel did not draw a newer frame")
    readings = report["wheel"] = {"initial": initial, "browser": moved}
    # A real pointer over the HUD must not redirect the following CLI gesture.
    page.mouse.move(2, 2)

    def act(name, before, delta, *target):
        data = suite.run_cli(cli, ready, "act", *target, "--action", "scroll", "--value=" + delta)["data"]
        receipt = data["outcome"]
        require(receipt["route"] == "host_input" and receipt["routedNodeId"] == initial["node"]
                and receipt["routedPublicId"] == body and receipt["eventDispatched"]
                and receipt["frameChanged"] and not receipt["listenerInvoked"],
                "Incorrect wheel routing or synthetic listener")
        after = position()
        require(after and after["node"] == initial["node"] and after["generation"] == initial["generation"]
                and after["frame"] > before["frame"], "Stale wheel receipt")
        readings[name] = {**after, "routed": receipt["routedPublicId"], "frameId": receipt["frameId"]}
        return after

    restored = act("up", moved, "1000", body, "--anchor", "left")
    require(restored["y"] == 0, "Directed CLI scroll missed the top edge")
    # The batch envelope succeeds independently of each enclosed action.
    command = ready.parent / "wheel-limit.json"
    params = {"action": "scroll", "point": [x, y], "scrollDelta": [0, 195]}
    command.write_text(json.dumps({"steps": [{"method": "host.input", "params": params}]}))
    data = suite.run_cli(cli, ready, "batch", "--file", str(command), "--stop-on-error")["data"]
    denied = data["receipts"][0]
    require(data["allOk"] is False and denied["ok"] is False and denied["method"] == "host.input"
            and "NODE_NOT_ACTIONABLE" in denied["error"]["message"] and position()["y"] == 0,
            "A clamped wheel was reported as a successful scroll")
    readings["edge"] = "NODE_NOT_ACTIONABLE"
    down = act("down", restored, "[0,-195]", "--point", f"{x},{y}")
    require(down["y"] > 0, "Negative Rune delta did not reveal later rows")


def measure(page, ready, args, report):
    def bounds(name):
        return suite.wait_bounds(str(args.cli), ready, name, timeout=25)["bounds"]

    def click(name):
        box = bounds(name)
        x, y = box["x"] + box["width"] / 2, box["y"] + box["height"] / 2
        require(0 < x < 1280 and 40 < y < 1000, f"Target outside the canvas: {name}")
        page.mouse.click(x, y)
        report.setdefault("clicks", []).append({"target": name, "point": [x, y]})

    initial = report["initial"] = until(lambda: frame(page), "first interactive Worker frame", timeout=120)
    click("tab-compositor-btn")
    boxes = report["bounds"] = {name: bounds("compositor-" + name) for name in EFFECTS}
    sample = report["compositor"] = frame(page)
    require(sample, "Compositor frame missing")
    stats = sample["stats"]
    path = stats["render_path"]
    require(stats["drawn_frames"] > initial["stats"]["drawn_frames"]
            and stats["revision"] > initial["stats"]["revision"], "Stale compositor frame")
    # Only the half-opacity parent and its two children have reduced effective
    # group opacity. A CPU blur's internal isolation must not affect this count.
    require(stats["drawn_backdrop_blur_nodes"] == 1 and stats["drawn_group_opacity_nodes"] == 3,
            "Unexpected effective group opacity or backdrop blur count")
    image = args.out / "compositor.png"
    page.screenshot(path=image)
    pill = page.locator("#cavetto-hud-pill")
    note = page.locator("#cavetto-hud-render-info")
    panel = page.locator("#cavetto-hud-panel")
    pill.click()
    panel.wait_for(state="visible")
    hud = page.locator("#cavetto-hud-renderer").inner_text()
    info = note.text_content()
    require(sample["renderer"] in ("cpu", "webgpu")
            and path["renderer"] == ("cpu" if sample["renderer"] == "cpu" else "gpu")
            and hud == ("Rune · CPU" if sample["renderer"] == "cpu" else "Rune · WebGPU"),
            "Renderer label differs from the actual backend")
    if sample["renderer"] == "cpu" and sample["gpuFallback"]:
        require(note.is_visible() and "WebGPU is unavailable" in info, "Missing fallback notice")
    report["hud"] = {"renderer": hud, "note": info}
    page.screenshot(path=args.out / "hud.png")
    if path["omitted_content_blurs"]:
        require(sample["renderer"] == path["renderer"] == "cpu"
                and not stats["drawn_content_blur_nodes"], "Inconsistent content blur reporting")
        require(note.is_visible() and "Content blur was skipped" in info, "Missing skipped blur notice")
        pixels = EffectSamples(image, boxes)
        sharp = report["reference_edge"] = pixels.contrast("crisp-sibling", 3)
        edge = report["unfiltered_edge"] = pixels.contrast("content-blur-auto", 3)
        require(sharp >= 160 and edge >= .95 * sharp, "Skipped blur differs from sharp reference")
        result = "content_blur_unavailable"
    else:
        require(stats["drawn_content_blur_nodes"] > 0 and "Content blur was skipped" not in info,
                "Missing content blur or incorrect HUD")
        if path["renderer"] == "cpu":
            require(path.get("cpu_content_blurs") == stats["drawn_content_blur_nodes"] == 1,
                    "Expected exactly one visible CPU content filter")
        report["samples"] = check_effect_pixels(image, boxes)
        result = "effects_verified"

    page.keyboard.press("Escape")
    panel.wait_for(state="hidden")
    click("tab-base-btn")
    bounds("showcase-btn-primary")
    pill.click()
    panel.wait_for(state="visible")
    require("Content blur was skipped" not in note.text_content(), "Stale skipped blur notice")
    page.keyboard.press("Escape")
    panel.wait_for(state="hidden")
    measure_wheel(page, ready, str(args.cli), report)
    report["result"] = result


def check(args):
    args.out.mkdir(exist_ok=False, parents=True)
    files = [args.web_bridge, args.cli, args.bundle, Path(str(args.bundle) + ".manifest.json"),
             *sorted(Path("platforms/web").glob("cavetto-*.*")), *sorted(Path("pkg").glob("*.wasm")),
             Path("pkg/cavetto_rune_web_host.js"), *sorted(Path("pkg").glob("Inter-*.ttf")),
             *sorted(Path("pkg/snippets").rglob("*.js"))]
    report = {"requested": "default", "inputs": {
        str(f) if "snippets" in f.parts else f.name: sha256(f) for f in files}}
    with tempfile.TemporaryDirectory(prefix="cavetto-web-effects-") as home, ExitStack() as stack:
        root = Path(home)
        ready = root / "web-runtime-ready.json"
        log = root / "startup"
        env = dict(control_env(), XDG_RUNTIME_DIR=home, XDG_STATE_HOME=str(root / "state"))
        proc = stack.enter_context(running(
            [args.web_bridge.resolve(), "--framework", "uikit", "--bundle", args.bundle.resolve(),
             "--web-root", Path.cwd(), "--data-dir", root / "data",
             "--listen", "127.0.0.1:0", "--ready-file", ready],
            env=env, stdout=stack.enter_context(log.open("w")), stderr=subprocess.STDOUT))
        info = suite.await_descriptor(proc, log, "CAVETTO_WEB_BRIDGE_READY:", ready)
        url = info["web_url"]
        parsed = urlsplit(url)
        require(parsed.scheme == "http" and parsed.hostname == "127.0.0.1" and parsed.port
                and url == f"http://127.0.0.1:{parsed.port}/", "Unexpected preview URL")
        pw = stack.enter_context(sync_playwright())
        browser = pw.chromium.launch(executable_path=args.executable)
        stack.callback(browser.close)
        report["browser"] = browser.version
        page = browser.new_page(viewport={"width": 1280, "height": 1000}, device_scale_factor=1)
        page.goto(url, wait_until="domcontentloaded", timeout=90000)
        try:
            measure(page, ready, args, report)
        finally:
            report.setdefault("result", "verification_failed")
            report["captures"] = {p.name: sha256(p) for p in sorted(args.out.glob("*.png"))}
            (args.out / "report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    return report["result"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--web-bridge", type=Path, required=True)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--bundle", type=Path, default=Path("dist/uikit-showcase.debug.js"))
    parser.add_argument("--executable", default=shutil.which("chromium"))
    parser.add_argument("--out", type=Path, required=True, help="A fresh output directory")
    if not __debug__:
        parser.error("Python optimizations disable the pixel assertions")
    outcome = check(parser.parse_args())
    print(outcome)
    raise SystemExit(0 if outcome == "effects_verified" else 1)
