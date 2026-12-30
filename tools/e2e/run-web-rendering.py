#!/usr/bin/env python3
"""Inspect the Web Preview HUD and compare Rune effects and controls to browser pixels.

Run from a Web Preview kit with a built UI Kit showcase. Skipping a supported
blur fails even with an accurate HUD. The CPU limit is exercised separately.
"""

import argparse
from contextlib import ExitStack
import importlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
from urllib.parse import parse_qs, urlsplit

from PIL import Image
from playwright.sync_api import sync_playwright

from compositor_scroll import check_web_position, check_web_scroll_receipt
from dev_credentials import control_env
from effect_pixels import EffectSamples, check_effect_pixels, measure_blur_cycle, measure_blur_degradation
from project_sdk import require, sha256, until

suite = importlib.import_module("run-uikit-cli-suite")
running = importlib.import_module("run-foundation-cli").running
field_contrast = importlib.import_module("run-native-project").field_contrast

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
        const m = s.browserReports.scrollMeasurement;
        const pageFrameOffset = m?.version === 1 && Number.isSafeInteger(m.frame) && m.frame > 0 &&
            m.frame === s.browserReports.framesPainted && Number.isSafeInteger(s.frameSeq) ? s.frameSeq - m.frame : null;
        return {renderer, gpuFallback: Boolean(gpuFallback), firstFrameMs, firstInteractiveMs, stats, pageFrameOffset};
    }""")


def rejected_wheel(cli, ready, params, expected, *, timeout=30):
    # A successful batch call can contain an unsuccessful action.
    command = ready.parent / "wheel-limit.json"
    command.write_text(json.dumps({"steps": [{"method": "host.input", "params": params}]}))
    data = suite.run_cli(cli, ready, "batch", "--file", str(command), "--stop-on-error", timeout=timeout)["data"]
    require(len(data["receipts"]) == 1 and data["allOk"] is False, "Expected a single failed action")
    denied = data["receipts"][0]
    code = "HOST_ACTION_FAILED" if expected == "NODE_NOT_ACTIONABLE" else expected
    require(denied["ok"] is False and denied["method"] == "host.input" and denied["error"]["code"] == code
            and expected in denied["error"]["message"], f"Expected a rejected wheel with {expected}")


def measure_legacy_wheel(ready, cli, report):
    """A binding or page without measurement support must leave other input working."""
    before = suite.wait_bounds(cli, ready, "showcase-btn-primary")["bounds"]
    suite.run_cli(cli, ready, "acquire")
    rejected_wheel(cli, ready, {
        "action": "scroll", "targetId": "showcase-scroll-body", "anchor": "left", "scrollDelta": [0, -195],
    }, "UNSUPPORTED_CAPABILITY")
    require(suite.wait_bounds(cli, ready, "showcase-btn-primary")["bounds"] == before,
            "An unmeasurable wheel moved the visible button")
    click = suite.run_cli(cli, ready, "act", "tab-compositor-btn")["data"]["outcome"]
    require(click["routedPublicId"] == "tab-compositor-btn" and click["listenerInvoked"]
            and suite.wait_bounds(cli, ready, "compositor-crisp-sibling")["bounds"]["width"] > 0,
            "Wheel capability detection interrupted normal clicks")
    report["wheel"] = {"scrollRejection": "UNSUPPORTED_CAPABILITY", "unmoved": True,
                       "subsequentActivation": click["routedPublicId"]}


def measure_wheel(page, ready, cli, report):
    """Compare a browser wheel, a directed CLI scroll, a point and an inert edge."""
    body = "showcase-scroll-body"

    offset = report["initial"]["pageFrameOffset"]
    later = report["compositor"]["pageFrameOffset"]
    require(type(offset) is type(later) is int and offset == later >= 0, "Missing or changed page frame offset")
    origin = None

    def position():
        nonlocal origin
        view = page.evaluate("""async name => {
            const api = await import('/pkg/cavetto_rune_web_host.js');
            const s = JSON.parse(api.cavetto_web_snapshot(true));
            const v = s.scrollViewports?.filter(item => item.publicId === name);
            if (!v) throw Error('Web host cannot measure scroll offsets');
            const nodes = [s.gcp.root];
            for (const item of nodes) nodes.push(...item.children);
            const button = nodes.filter(item => item.id === "showcase-btn-primary");
            if (v.length !== 1 || button.length !== 1 || !button[0].bounds) return null;
            return {node:v[0].node, y:v[0].offset[1], frame:s.frameSeq, generation:s.generation,
                    origin:performance.timeOrigin, revision:s.sceneRevision,
                    buttonY:button[0].bounds.y, bounds:s.boundsByNode[v[0].node]};
        }""", body)
        if view:
            opened = view.pop("origin")
            if origin is None:
                origin = opened
            require(opened == origin, "Wheel crossed a page reload")
        return view

    suite.run_cli(cli, ready, "acquire")
    wheel_sequence(page, ready, cli, report, body, offset, position)


def wheel_sequence(page, ready, cli, report, body, offset, position, *, marker="buttonY", limit=None):
    """Run identical pointer, directed, rejected and coordinate gestures on either viewport."""
    def elapsed(name, start):
        if limit is not None:
            duration = time.monotonic() - start
            report.setdefault("wheelMs", {})[name] = round(duration * 1000, 3)
            require(duration <= limit, f"Wheel {name} exceeded {limit} seconds")

    initial = until(position, "drawn showcase viewport", timeout=20)
    require(initial["y"] == 0, "Initial showcase scroll was not at the top")
    b = initial["bounds"]
    x, y = b["x"] + 1, b["y"] + b["height"] / 2
    page.mouse.move(x, y)
    start = time.monotonic()
    page.mouse.wheel(0, 195)
    moved = until(lambda: (p if (p := position()) and p["y"] > 0 else None),
                  "browser wheel displacement", timeout=limit or 10)
    elapsed("browser", start)
    check_web_position(initial, moved, marker=marker)
    readings = report["wheel"] = {"initial": initial, "browser": moved}
    # A real pointer over the HUD must not redirect the following CLI gesture.
    page.mouse.move(2, 2)

    def act(name, before, delta, *target):
        start = time.monotonic()
        data = suite.run_cli(cli, ready, "act", *target, "--action", "scroll", "--value=" + delta,
                             timeout=limit or 30)["data"]
        after = position()
        elapsed(name, start)
        frame_id = check_web_scroll_receipt(data, before, after, offset, body if name == "up" else None,
                                            viewport=body, marker=marker)
        readings[name] = {**after, "routed": data["outcome"]["routedPublicId"], "frameId": frame_id}
        return after

    restored = act("up", moved, "1000", body, "--anchor", "left")
    require(restored["y"] == 0, "Directed CLI scroll missed the top edge")
    params = {"action": "scroll", "point": [x, y], "scrollDelta": [0, 195]}
    start = time.monotonic()
    rejected_wheel(cli, ready, params, "NODE_NOT_ACTIONABLE", timeout=limit or 30)
    edge = position()
    elapsed("edge", start)
    check_web_position(restored, edge, edge=True, marker=marker)
    readings["edgeView"] = edge
    readings["edge"] = "NODE_NOT_ACTIONABLE"
    down = act("down", edge, "[0,-195]", "--point", f"{x},{y}")
    require(down["y"] > 0, "Negative Rune delta did not reveal later rows")


def measure_slider(page, ready, args, report):
    """A completed Rune paint can still leave the previous frame on screen."""
    cli = str(args.cli)
    key = "showcase-slider"
    button = key + "-inc"
    track = suite.wait_bounds(cli, ready, key)["bounds"]
    plus = suite.wait_bounds(cli, ready, button)["bounds"]
    # Include the numeric label beside the track, excluding the hoverable button.
    box = tuple(round(v) for v in (track["x"], track["y"], plus["x"], track["y"] + track["height"]))
    left, top, right, bottom = box
    split = round(track["x"] + track["width"])
    require(0 <= left < split < right <= page.viewport_size["width"]
            and 0 <= top < bottom <= page.viewport_size["height"],
            "Slider outside the viewport")
    slider = report["slider"] = {"box": box, "labelStart": split}

    def visible(value):
        require(float(suite.query_node(cli, ready, key)["value"]) == value, "Unexpected slider value")
        raw = args.out / f"slider-{value}-rune.png"
        screen = args.out / f"slider-{value}-page.png"
        # Sample the displayed frame first. Requesting a Rune readback can
        # wake an idle renderer and mask a missed presentation.
        page.screenshot(path=screen)
        suite.capture_and_verify_png(cli, ready, raw)
        with Image.open(raw) as rune, Image.open(screen) as browser:
            require(rune.size == browser.size, "Rune and page sizes differ")
            expected = rune.crop(box).convert("RGB")
            matches = browser.crop(box).convert("RGB").tobytes() == expected.tobytes()
        slider[str(value)] = {"visible": matches}
        require(matches, f"Browser did not display Rune slider value {value}")
        return expected

    before = visible(65)
    result = suite.run_cli(cli, ready, "act", button, "--action", "click")["data"]
    action = result["outcome"]
    require(action["route"] == "host_input" and action["routedPublicId"] == button
            and action["eventDispatched"] and action["listenerInvoked"] and action["frameChanged"],
            "Slider activation did not change the frame")
    event = slider["action"] = {k: action[k] for k in ("routedPublicId", "frameId", "sceneRevision")}
    suite.confirm_action_frame(cli, ready, event, result["receipt"]["stages"])
    after = visible(70)
    for name, x1, x2 in (("track", left, split), ("label", split, right)):
        region = (x1 - left, 0, x2 - left, bottom - top)
        require(before.crop(region).tobytes() != after.crop(region).tobytes(), f"Slider {name} did not change")


def target_sample(page, args, report, step):
    target = page.get_by_label("Target", exact=True)
    selected = target.locator("option:checked")
    selected.wait_for(state="attached")
    path = args.out / f"target-{step}.png"
    box = target.bounding_box()
    require(box is not None, f"{step} Target is not visible")
    target.screenshot(path=path, scale="device")
    scale = page.evaluate("devicePixelRatio")
    with Image.open(path) as image:
        width, height = image.size
    # Reuse the glyph sampler's 6x4 inset and 20-pixel noise floor. Keep the
    # native arrow out even on WebKit, where it alone can give a false pass.
    bounds = (0, 0, width - 20 * scale, height)
    contrast = field_contrast(path, bounds)
    sample = {"bundle": target.input_value(), "label": selected.text_content(),
              "contrast": contrast, "scale": scale, "pixels": [width, height],
              "css_size": [box["width"], box["height"]]}
    report.setdefault("targets", {})[step] = sample
    require(scale == (args.hud_targets or 1), f"{step} expected {args.hud_targets or 1}x, got {scale}x")
    # Locator screenshots may round both fractional CSS edges outwards.
    require(all(abs(size - css * scale) < 2 * scale
                for size, css in zip(sample["pixels"], sample["css_size"], strict=True)),
            f"{step} Target capture does not match device scale")
    require(contrast >= 4.5, f"{step} Target text contrast {contrast:.2f}:1 below 4.5:1")
    return sample


def measure_targets(page, ready, args, report):
    showcase = "/dist/uikit-showcase.debug.js"
    settings = "/dist/settings-solid.debug.js"
    target = page.get_by_label("Target", exact=True)

    def observe(step, bundle, root):
        # During navigation the bridge can still describe the previous page.
        page.locator("#cavetto-preview-hud:not([inert])").wait_for(timeout=120000)
        until(lambda: frame(page), "interactive Worker frame", timeout=120)
        node = suite.wait_bounds(str(args.cli), ready, root, timeout=25)
        if not page.locator("#cavetto-hud-panel").is_visible():
            page.locator("#cavetto-hud-pill").click()
        sample = target_sample(page, args, report, step)
        sample.update(root=root, revision=node["observedRevision"],
                      generation=page.locator("#cavetto-hud-gen").inner_text())
        label = "UIKit Showcase" if bundle == showcase else "Settings Solid"
        require(sample["bundle"] == bundle and sample["label"].startswith(label),
                f"{step} Target does not match the rendered app")
        return sample["generation"]

    def switch(key, bundle):
        target.press(key)
        page.wait_for_url(lambda url: parse_qs(urlsplit(url).query).get("bundle") == [bundle],
                          wait_until="domcontentloaded")

    observe("initial", showcase, "uikit-showcase-root")
    switch("ArrowDown", settings)
    before = observe("switched", settings, "settings-app")
    opened = page.evaluate("performance.timeOrigin")
    with page.expect_response("**/bridge/reload", timeout=40000) as reload_response:
        page.locator("#cavetto-hud-reload").click()
    require(reload_response.value.json()["ok"], "HUD hot reload rejected")
    after = observe("reloaded", settings, "settings-app")
    require(page.evaluate("performance.timeOrigin") == opened, "Hot reload replaced the page")
    require(after == f"gen-{int(before.removeprefix('gen-')) + 1}", "Expected next generation")
    switch("ArrowUp", showcase)
    observe("returned", showcase, "uikit-showcase-root")
    report["result"] = "hud_targets_verified"


def blur_notice(page, out, step, stats):
    """Check the visible limitation and its removal while still on the sample."""
    panel = page.locator("#cavetto-hud-panel")
    note = page.locator("#cavetto-hud-render-info")
    page.locator("#cavetto-hud-pill").click(delay=150)
    panel.wait_for(state="visible")
    text = note.text_content()
    page.screenshot(path=out / f"blur-{step}-hud.png")
    # Moving the pointer to the HUD may repaint the same scene.
    require(page.locator("#cavetto-hud-gen").inner_text() == f"gen-{stats['generation']}"
            and page.locator("#cavetto-hud-rev").inner_text() == str(stats["revision"]),
            "Stale blur notice generation or revision")
    require("Frame details are unavailable" not in text, "Missing frame details for blur notice")
    if step == "omitted":
        require("Content blur was skipped on 1 layer." in text and note.is_visible(),
                "Missing or incorrect skipped blur notice")
    else:
        require("Content blur was skipped" not in text, "Stale skipped blur notice")
    page.keyboard.press("Escape")
    panel.wait_for(state="hidden")
    return text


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
    # Keep the pointer down across a potential frame counter update.
    pill.click(delay=150)
    panel.wait_for(state="visible")
    require(pill.get_attribute("aria-expanded") == "true", "HUD button did not report the open panel")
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
    target_sample(page, args, report, "compositor")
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
    require(pill.get_attribute("aria-expanded") == "false", "HUD button did not report the closed panel")
    if result == "effects_verified" and path["renderer"] == "cpu" and not args.verify_legacy_wheel_rejection:
        def capture_blur(target, label, step):
            click(target)
            suite.run_cli(str(args.cli), ready, "wait", "--id", "compositor-blur-state",
                          "--text", label, "--ready")
            state = suite.wait_bounds(str(args.cli), ready, "compositor-blur-state")
            painted = frame(page)
            require(painted and painted["stats"]["revision"] == state["observedRevision"],
                    "Blur state does not match the displayed revision")
            shot = args.out / f"blur-{step}.png"
            page.screenshot(path=shot)
            return shot, painted["stats"]

        report["blur_cycle"] = measure_blur_cycle(image, boxes, stats, capture_blur)

        def capture_limit(target, label, step):
            shot, painted = capture_blur(target, label, step)
            report.setdefault("blur_hud", {})[step] = blur_notice(page, args.out, step, painted)
            return shot, painted

        last = report["blur_cycle"][-1]
        report["blur_degradation"] = measure_blur_degradation(
            args.out / last["file"], boxes, last["stats"], capture_limit)
    click("tab-base-btn")
    bounds("showcase-btn-primary")
    pill.click()
    panel.wait_for(state="visible")
    require("Content blur was skipped" not in note.text_content(), "Stale skipped blur notice")
    page.keyboard.press("Escape")
    panel.wait_for(state="hidden")
    if args.verify_legacy_wheel_rejection:
        measure_legacy_wheel(ready, str(args.cli), report)
        if result == "effects_verified":
            result = "legacy_wheel_rejection_verified"
    else:
        measure_wheel(page, ready, str(args.cli), report)
        measure_slider(page, ready, args, report)
    report["result"] = result


def launch_browser(pw, args):
    options = {"executable_path": args.executable}
    if args.browser == "firefox" and args.hud_targets:
        # Entering the isolated preview can switch Firefox content processes.
        # The new process also needs the requested ratio in its temporary profile.
        options["firefox_user_prefs"] = {"layout.css.devPixelsPerPx": f"{args.hud_targets}.0"}
    return getattr(pw, args.browser).launch(**options)


def check(args):
    args.out.mkdir(exist_ok=False, parents=True)
    files = [args.web_bridge, args.cli, args.bundle, Path(str(args.bundle) + ".manifest.json"),
             *sorted(Path("platforms/web").glob("cavetto-*.*")), *sorted(Path("pkg").glob("*.wasm")),
             Path("pkg/cavetto_rune_web_host.js"), *sorted(Path("pkg").glob("Inter-*.ttf")),
             *sorted(Path("pkg/snippets").rglob("*.js"))]
    mode = "legacy_wheel_rejection" if args.verify_legacy_wheel_rejection else "default"
    if args.verify_nested_scroll:
        mode = "nested_scroll"
    if args.hud_targets:
        mode = "hud_targets"
        files.extend([Path("dist/settings-solid.debug.js"), Path("dist/settings-solid.debug.js.manifest.json")])
    report = {"requested": mode, "inputs": {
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
        browser = launch_browser(pw, args)
        stack.callback(browser.close)
        report["engine"] = args.browser
        report["browser"] = browser.version
        page = browser.new_page(viewport={"width": 1280, "height": 1000}, device_scale_factor=args.hud_targets or 1)
        page.goto(url, wait_until="domcontentloaded", timeout=90000)
        try:
            if args.hud_targets:
                measure_targets(page, ready, args, report)
            elif args.verify_nested_scroll:
                from web_nested_scroll import measure_nested
                measure_nested(page, ready, str(args.cli), report, frame, wheel_sequence)
            else:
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
    parser.add_argument("--browser", choices=("chromium", "firefox", "webkit"), default="chromium")
    parser.add_argument("--executable")
    parser.add_argument("--out", type=Path, required=True, help="A fresh output directory")
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--verify-nested-scroll", action="store_true",
                       help="Check inner and outer positions across a fresh page and two reloads.")
    modes.add_argument("--hud-targets", type=int, choices=(1, 2),
                       help="Check keyboard switching and hot reload at this DPR "
                            "with UI Kit and Settings Solid debug bundles")
    modes.add_argument("--verify-legacy-wheel-rejection", action="store_true",
                       help="Use only with a legacy page or binding. Require explicit wheel rejection, consistent effects and working clicks.")
    if not __debug__:
        parser.error("Python optimizations disable the pixel assertions")
    args = parser.parse_args()
    if args.browser == "chromium" and not args.executable:
        args.executable = shutil.which("chromium")
    outcome = check(args)
    print(outcome)
    expected = "legacy_wheel_rejection_verified" if args.verify_legacy_wheel_rejection else "effects_verified"
    if args.hud_targets:
        expected = "hud_targets_verified"
    elif args.verify_nested_scroll:
        expected = "nested_scroll_verified"
    raise SystemExit(0 if outcome == expected else 1)
