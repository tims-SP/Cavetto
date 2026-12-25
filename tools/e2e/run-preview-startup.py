#!/usr/bin/env python3
"""Measure a fresh Chromium Preview and its reload with the same five UI Kit inputs."""
import argparse
from contextlib import ExitStack
import importlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

from playwright.sync_api import sync_playwright

from dev_credentials import control_env
from project_sdk import require, sha256, until

suite = importlib.import_module("run-uikit-cli-suite")
running = importlib.import_module("run-foundation-cli").running
INPUTS = ("showcase-slider-inc", "showcase-input", "showcase-checkbox", "showcase-switch", "tab-collections-btn")


def measure(page, ready, cli, previous, report, deadline):
    def started():
        state = page.evaluate("async () => (await fetch('/bridge/state')).json()")
        require(not state["hostErrors"], "Host error during startup")
        data = state.get("browserReports") or {}
        if data.get("pageBootId") == previous or not data.get("workerBooted"):
            return
        if state["nodeCount"] and state["frameSeq"] and state["sceneRevision"] and data.get("firstInteractiveMs"):
            return data

    data = until(started, "first interactive Rune content", timeout=deadline - time.monotonic())
    first = data["firstContentFrame"]
    proof = data["spiderMonkeyProof"]
    require(first["frameSeq"] > 0 and first["revision"] > 0 and data["backend"] == "rune"
            and proof["engine"].startswith("JavaScript-C") and proof["nodes"] > 0
            and proof["instances"] == 1 and data["renderer"] in ("cpu", "webgpu"),
            "Missing first content or Worker proof")
    report.update({k: data[k] for k in ("renderer", "firstFrameMs", "firstContentFrame",
                                        "firstInteractiveMs", "spiderMonkeyBoot")})
    # Fetch and streaming compilation overlap. Do not add the two durations.
    assets = report["resources"] = page.evaluate("""() => performance.getEntriesByType("resource")
      .filter(e => e.name.endsWith(".wasm") || new URL(e.name).pathname === "/bridge/source")
      .map(e => ({path:new URL(e.name).pathname, start:e.startTime, end:e.responseEnd, bytes:e.transferSize}))""")
    sources = [e for e in assets if e["path"] == "/bridge/source"]
    engines = [e for e in assets if e["path"].endswith(".wasm")]
    require(len(sources) == 1 and sources[0]["bytes"] and len(engines) == 2
            and {e["path"] for e in engines} == {"/pkg/cavetto_rune_web_host_bg.wasm",
                                                 "/pkg/cavetto_spidermonkey.wasm"},
            "Expected one bundle and both engines")
    source, = sources
    overlap = [min(source["end"], e["end"]) - max(source["start"], e["start"]) for e in engines]
    report["overlapMs"] = max(0, *overlap)
    suite.wait_bounds(cli, ready, "uikit-showcase-root")
    suite.run_cli(cli, ready, "acquire", "--role", "controller")
    report["actions"] = []
    frame = first["frameSeq"]
    for name in INPUTS:
        suite.wait_bounds(cli, ready, name)
        action = ["type", "--value", "Cavetto-CLI-79"] if name == "showcase-input" else ["click"]
        start = time.monotonic()
        result = suite.run_cli(cli, ready, "act", name, "--action", *action)["data"]
        outcome = result["outcome"]
        require(outcome["route"] == "host_input" and outcome["eventDispatched"]
                and outcome["listenerInvoked"] and outcome["routedPublicId"] == name, name)
        event = {k: outcome[k] for k in ("frameId", "sceneRevision", "frameChanged")}
        event.update(target=name, cliMs=round((time.monotonic() - start) * 1000, 2))
        report["actions"].append(event)
        suite.confirm_action_frame(cli, ready, event, result["receipt"]["stages"])
        frame = suite.uikit_frame(event, "web-frame-", legacy=False, previous=frame)
        if name == "showcase-slider-inc":
            require(float(suite.query_node(cli, ready, "showcase-slider")["value"]) == 70, "Slider did not move")
    panel = suite.wait_bounds(cli, ready, "showcase-collections-panel")
    require(panel["observedRevision"] == event["sceneRevision"], "Wrong collection revision")
    return data["pageBootId"]


def check(args):
    args.out.mkdir(parents=True)
    kit = args.kit.resolve()
    cli = kit / "bin/cavetto-dev"
    bridge = kit / "bin/cavetto-web-bridge"
    bundle = kit / "dist/uikit-showcase.debug.js"
    inputs = [cli, bridge, bundle, Path(str(bundle) + ".manifest.json"), kit / "platforms/web/cavetto-web-runtime.js",
              kit / "pkg/cavetto_rune_web_host_bg.wasm", kit / "pkg/cavetto_spidermonkey.wasm"]
    report = {"inputs": {p.name: sha256(p) for p in inputs}}
    with ExitStack() as stack:
        root = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        ready = root / "ready.json"
        log = root / "log"
        env = dict(control_env(), XDG_RUNTIME_DIR=str(root), XDG_STATE_HOME=str(root / "state"))
        proc = stack.enter_context(running(
            [bridge, "--framework", "uikit", "--bundle", bundle, "--web-root", kit, "--data-dir", root / "data",
             "--listen", "127.0.0.1:0", "--ready-file", ready], cwd=kit, env=env,
            stdout=stack.enter_context(log.open("w")), stderr=subprocess.STDOUT))
        url = suite.await_descriptor(proc, log, "CAVETTO_WEB_BRIDGE_READY:", ready)["web_url"]
        pw = stack.enter_context(sync_playwright())
        browser = pw.chromium.launch(executable_path=args.executable)
        stack.callback(browser.close)
        report["browser"] = browser.version
        page = browser.new_page(viewport={"width": 1280, "height": 1600})
        previous = None
        try:
            for phase in ("cold", "warm"):
                deadline = time.monotonic() + 120
                if phase == "cold":
                    page.goto(url, wait_until="domcontentloaded", timeout=120000)
                else:
                    page.reload(wait_until="domcontentloaded", timeout=120000)
                report[phase] = {}
                previous = measure(page, ready, str(cli), previous, report[phase], deadline)
                page.screenshot(path=args.out / (phase + "-collections.png"))
            require(report["cold"]["overlapMs"] > 0, "Debug bundle loaded serially after the engines")
        finally:
            (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kit", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--executable", default=shutil.which("chromium"))
    check(parser.parse_args())
