#!/usr/bin/env python3
"""Measure a fresh Chromium Preview and its reload with the same five UI Kit inputs."""
import argparse
from contextlib import ExitStack
import hashlib
import importlib
import json
import math
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

from playwright.sync_api import sync_playwright

from dev_credentials import control_env
from preview_input_timing import input_timings, page_offset
from project_sdk import require, sha256, until

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from package_core import WEB_ASSETS, stage_web_assets, verified_bundle
from rune_web_assets import FONTS, HOST

suite = importlib.import_module("run-uikit-cli-suite")
running = importlib.import_module("run-foundation-cli").running
INPUTS = ("showcase-slider-inc", "showcase-input", "showcase-checkbox", "showcase-switch", "tab-collections-btn")
STATE_TIMEOUT = 10  # Same request limit as Preview's own initial /bridge/state read.
BOOT_TIMES = ("connectMs", "modulesMs", "hostAndAppsMs", "storageCheckMs", "workerBootMs", "waitForPaintMs")


def measure(page, ready, cli, previous, report, deadline):
    def snapshot(end):
        # The polling loop cannot interrupt a pending fetch or a stalled response body.
        now = time.monotonic()
        cutoff = min(end, now + STATE_TIMEOUT)
        if now >= cutoff:
            raise TimeoutError("Timed out reading startup state")
        state = page.evaluate("""async timeoutMs => {
          const signal = AbortSignal.timeout(timeoutMs);
          try {
            const response = await fetch('/bridge/state', {cache:'no-store', signal});
            if (!response.ok) return {fetchFailure:"http", status:response.status};
            const state = await response.json();
            if (state?.browserReports) {
              state.inputMarks = performance.getEntriesByName("cavetto.preview.input", "mark").map(m => m.detail);
            }
            return state;
          } catch {
            return {fetchFailure:signal.aborted ? "timeout" : "unavailable"};
          }
        }""", math.ceil((cutoff - now) * 1000))
        if time.monotonic() >= cutoff or (isinstance(state, dict) and state.get("fetchFailure") == "timeout"):
            raise TimeoutError("Timed out reading startup state")
        require(isinstance(state, dict), "Malformed startup state")
        if state.get("fetchFailure"):
            if type(state.get("status")) is int:
                report["httpStatus"] = state["status"]
            raise RuntimeError("Preview startup state unavailable")
        if state["hostErrors"]:
            report["hostErrorCount"] = len(state["hostErrors"])
            raise AssertionError("Host error during startup")
        return state

    def started():
        report["stage"] = "startup state"
        state = snapshot(deadline)
        data = state.get("browserReports") or {}
        worker = data.get("workerBooted")
        if worker is None or worker is False:
            report["stage"] = "worker ready"
            return
        require(worker is True, "Invalid startup Worker state")
        boot = data.get("pageBootId")
        require(isinstance(boot, str) and boot.strip(), "Missing startup page identity")
        if boot == previous:
            report["stage"] = "new page"
            return
        report["stage"] = "first interactive frame"
        if state["nodeCount"] and state["frameSeq"] and state["sceneRevision"] and data.get("firstInteractiveMs") is not None:
            return state

    report["stage"] = "startup deadline"
    initial = until(started, "first interactive Rune content", timeout=deadline - time.monotonic())
    data = initial["browserReports"]
    times = data.get("firstFrameMs"), data.get("firstInteractiveMs")
    require(all(type(ms) in (int, float) and math.isfinite(ms) for ms in times)
            and 0 < times[0] <= times[1], "Invalid startup clock or interactive frame before paint")
    first = data["firstContentFrame"]
    proof = data["spiderMonkeyProof"]
    require(all(type(first[k]) is int and first[k] > 0 for k in ("frameSeq", "revision"))
            and data["backend"] == "rune"
            and proof["engine"].startswith("JavaScript-C") and proof["nodes"] > 0
            and proof["instances"] == 1 and data["renderer"] in ("cpu", "webgpu"),
            "Missing first content or Worker proof")
    report["pageBootSha256"] = hashlib.sha256(data["pageBootId"].encode()).hexdigest()
    report.update({k: data[k] for k in ("renderer", "firstFrameMs", "firstInteractiveMs")})
    report["firstContentFrame"] = {k: first[k] for k in ("frameSeq", "revision")}
    if first.get("renderer") in ("cpu", "webgpu"):
        report["firstContentFrame"]["renderer"] = first["renderer"]
    timings = {k: v for k, v in data["spiderMonkeyBoot"].items() if k in BOOT_TIMES}
    require(all(type(ms) in (int, float) and math.isfinite(ms) and ms >= 0 for ms in timings.values()),
            "Invalid Worker startup timing")
    report["spiderMonkeyBoot"] = timings
    report["stage"] = "startup resources"
    # Fetch and streaming compilation overlap. Do not add the two durations.
    assets = page.evaluate("""() => performance.getEntriesByType("resource")
      .filter(e => e.name.endsWith(".wasm") || new URL(e.name).pathname === "/bridge/source")
      .map(e => ({path:new URL(e.name).pathname, start:e.startTime, end:e.responseEnd, bytes:e.transferSize}))""")
    sources = [e for e in assets if e["path"] == "/bridge/source"]
    engines = [e for e in assets if e["path"].endswith(".wasm")]
    require(len(sources) == 1 and sources[0]["bytes"] and len(engines) == 2
            and {e["path"] for e in engines} == {"/pkg/cavetto_rune_web_host_bg.wasm",
                                                 "/pkg/cavetto_spidermonkey.wasm"},
            "Expected one bundle and both engines")
    report["resources"] = assets
    source, = sources
    overlap = [min(source["end"], e["end"]) - max(source["start"], e["start"]) for e in engines]
    report["overlapMs"] = max(0, *overlap)
    report["stage"] = "showcase ready"
    suite.wait_bounds(cli, ready, "uikit-showcase-root")
    suite.run_cli(cli, ready, "acquire", "--role", "controller")
    report["actions"] = []
    offset = page_offset(initial)
    frame, revision = first["frameSeq"] + offset, first["revision"]
    for name in INPUTS:
        report["stage"] = name
        suite.wait_bounds(cli, ready, name)
        action = ["type", "--value", "Cavetto-CLI-79"] if name == "showcase-input" else ["click"]
        start = time.monotonic()
        try:
            result = suite.run_cli(cli, ready, "act", name, "--action", *action)["data"]
        except RuntimeError as error:
            # Preserve the failed round trip separately from confirmed inputs.
            if hasattr(error, "action_details"):
                report["failedAction"] = {"command": "act", "cliMs": round((time.monotonic() - start) * 1000, 2),
                                          **error.action_details}
            raise
        outcome = result["outcome"]
        require(outcome["route"] == "host_input" and outcome["eventDispatched"]
                and outcome["listenerInvoked"] and outcome["routedPublicId"] == name, name)
        event = {k: outcome[k] for k in ("frameId", "sceneRevision", "frameChanged")}
        event.update(target=name, cliMs=round((time.monotonic() - start) * 1000, 2))
        # Neither CLI latency nor follow-up polling measures the browser's
        # paint time. The 1200 ms frame deadline belongs to Web Preview.
        confirm_start = time.monotonic()
        try:
            suite.confirm_action_frame(cli, ready, event, result["receipt"]["stages"], web_offset=offset)
        finally:
            event["frameConfirmMs"] = round((time.monotonic() - confirm_start) * 1000, 2)
        confirmed = suite.uikit_frame(event, "web-frame-", legacy=False, previous=frame, web_offset=offset)
        require(type(event["sceneRevision"]) is int and event["sceneRevision"] >= revision,
                f"{name} returned an invalid scene revision")
        report["actions"].append(event)
        # The slider changes from 65 to 70 and the tab mounts a new panel.
        # A pending receipt may prove either transition with its later paint.
        if name in ("showcase-slider-inc", "tab-collections-btn"):
            require(confirmed > frame and event["sceneRevision"] > revision,
                    f"{name} did not advance both the frame and scene revision")
        frame, revision = confirmed, event["sceneRevision"]
        if name == "showcase-slider-inc":
            require(float(suite.query_node(cli, ready, "showcase-slider")["value"]) == 70, "Slider did not move")
    panel = suite.wait_bounds(cli, ready, "showcase-collections-panel")
    require(panel["observedRevision"] == event["sceneRevision"], "Wrong collection revision")
    report["stage"] = "final state"
    last = snapshot(time.monotonic() + STATE_TIMEOUT)
    final = last.get("browserReports") or {}
    require(final.get("pageBootId") == data["pageBootId"] and final.get("workerBooted") is True,
            "Page changed during startup inputs")
    timings = input_timings(initial, last, report["actions"])
    if timings:
        for event, timing in zip(report["actions"], timings, strict=True):
            event["browserTiming"] = timing
    report.pop("stage")
    return data["pageBootId"]


def startup_inputs(kit, bundle=None):
    """Resolve the demo separately from the kit without falling back on a mismatched build."""
    if bundle is None:
        bundle = kit / "dist/uikit-showcase.debug.js"
        if not bundle.is_file():
            raise ValueError("Missing kit demo. Supply --bundle with a built UI Kit debug bundle.")
    else:
        bundle = bundle.absolute()
    manifest, info = verified_bundle(bundle)
    if (not bundle.name.endswith(".debug.js") or info.get("framework") != "uikit-showcase"
            or info.get("build_profile") != "debug"):
        raise ValueError("Expected a UI Kit showcase debug bundle")
    inputs = [bundle, manifest]
    if info.get("sourcemap_file"):
        inputs.append(bundle.with_name(info["sourcemap_file"]))
    return inputs


def preview_root(kit, bundle, scratch):
    demo = startup_inputs(kit, bundle)
    if bundle is None:
        return kit, demo
    # The bridge only serves applications under its own dist. Keep the kit
    # immutable and copy the same validated runtime assets as the packager.
    web = scratch / "preview"
    stage_web_assets(kit, web)
    dist = web / "dist"
    dist.mkdir()
    for source in demo:
        shutil.copyfile(source, dist / source.name)
    return web, startup_inputs(web, dist / demo[0].name)


def provenance(web, demo, cli, bridge):
    """Bind both phases to the staged runtime and the driver that validated receipts."""
    pkg = web / "pkg"
    files = [cli, bridge, *demo, pkg / f"{HOST}.js", pkg / f"{HOST}_bg.wasm",
             pkg / "cavetto_spidermonkey.wasm",
             *(web / "platforms/web" / ("cavetto-" + name) for name in WEB_ASSETS),
             *(pkg / name for name in FONTS if name.endswith(".ttf"))]
    inputs = {p.name: sha256(p) for p in files}
    inputs.update({p.relative_to(web).as_posix(): sha256(p) for p in sorted((pkg / "snippets").rglob("*.js"))})
    runner = Path(__file__).resolve()
    scripts = (runner, runner.with_name("run-uikit-cli-suite.py"), runner.with_name("uikit_viewport.py"),
               runner.with_name("project_sdk.py"), runner.with_name("preview_input_timing.py"))
    return {"inputs": inputs, "scripts": {p.name: sha256(p) for p in scripts}}


def check(args):
    kit = args.kit.resolve()
    cli = kit / "bin/cavetto-dev"
    bridge = kit / "bin/cavetto-web-bridge"
    with ExitStack() as stack:
        root = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        web, demo = preview_root(kit, args.bundle, root)
        original = provenance(web, demo, cli, bridge)
        report = dict(original)
        args.out.mkdir(parents=True)
        ready = root / "ready.json"
        log = root / "log"
        env = dict(control_env(), XDG_RUNTIME_DIR=str(root), XDG_STATE_HOME=str(root / "state"))
        proc = stack.enter_context(running(
            [bridge, "--framework", "uikit", "--bundle", demo[0], "--web-root", web, "--data-dir", root / "data",
             "--listen", "127.0.0.1:0", "--ready-file", ready], cwd=kit, env=env,
            stdout=stack.enter_context(log.open("w")), stderr=subprocess.STDOUT))
        url = suite.await_descriptor(proc, log, "CAVETTO_WEB_BRIDGE_READY:", ready)["web_url"]
        pw = stack.enter_context(sync_playwright())
        browser = pw.chromium.launch(executable_path=args.executable)
        stack.callback(browser.close)
        report["browser"] = browser.version
        page = browser.new_page(viewport={"width": 1280, "height": 1600})
        page.add_init_script(f"performance.mark('cavetto.preview.measure', {{detail:{len(INPUTS)}}})")
        previous = None
        try:
            for phase in ("cold", "warm"):
                current = report[phase] = {"stage": "navigation"}
                deadline = time.monotonic() + 120
                if phase == "cold":
                    page.goto(url, wait_until="domcontentloaded", timeout=120000)
                else:
                    page.reload(wait_until="domcontentloaded", timeout=120000)
                previous = measure(page, ready, str(cli), previous, current, deadline)
                current["stage"] = "capture"
                page.screenshot(path=args.out / (phase + "-collections.png"))
                current.pop("stage")
            require(report["cold"]["overlapMs"] > 0, "Debug bundle loaded serially after the engines")
            require(provenance(web, demo, cli, bridge) == original, "Preview inputs changed during startup")
        except Exception as error:
            report["failure"] = {"phase": phase, "stage": current.pop("stage", "verify inputs"),
                                 "type": type(error).__name__}
            report["failure"].update(current.pop("failedAction", {}))
            raise
        finally:
            (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kit", type=Path, required=True)
    parser.add_argument("--bundle", type=Path,
                        help="External UI Kit debug bundle with adjacent manifest and declared source map")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--executable", default=shutil.which("chromium"))
    check(parser.parse_args())
