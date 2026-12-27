"""Record UI Kit in Web Preview, export, close the project and reopen offline.

Use a development kit containing dist/uikit-showcase.debug.js. Keep --out
private because it includes the original CLI receipts and unredacted pixels.
"""
import argparse
import importlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from urllib.parse import urlsplit

from playwright.sync_api import expect, sync_playwright

from project_sdk import require, sha256, until

web = importlib.import_module("run-web-rendering")
viewer = importlib.import_module("run-trace-viewer")
STEPS = (("tab-compositor-btn", "compositor-crisp-sibling"), ("tab-base-btn", "showcase-btn-primary"))


def record(cli, ready, out, manual):
    def call(*args):
        response = web.suite.run_cli(cli, ready, *args)
        require(response["ok"], f"Failed {args[0]}")
        return response

    revision = web.suite.wait_bounds(cli, ready, "uikit-showcase-root")["observedRevision"]
    call("acquire", "--ttl-secs", "80")
    recording = call("record", "start", "uikit", "--no-source")["data"]["recording"]["recording_id"]
    revisions, captures = [], []
    for seq, (target, visible) in enumerate(STEPS, 1):
        receipt = call("act", target)
        (out / f"action-{seq}.json").write_text(json.dumps(receipt))
        hit = receipt["data"]["outcome"]
        require(hit["routedPublicId"] == target and hit["listenerInvoked"], f"Missed {target}")
        current = web.suite.wait_bounds(cli, ready, visible)["observedRevision"]
        require(current > revision, f"No fresh frame for {visible}")
        revision = current
        revisions.append(current)
        frame = out / f"{seq}.png"
        capture = call("capture", "--mode", "window", "--out", str(frame))["data"]
        require(capture["captureSource"] == "canvas_readback", "Expected Preview canvas")
        captures.extend(["--frame", f"{seq}={frame}"] if manual else ["--capture", frame])

    stopped = call("record", "stop")["data"]["recording"]
    require(stopped["recording_id"] == recording, "Recording changed")
    receipt = call("record", "inspect", recording)
    journal = out / "inspect.json"
    journal.write_text(json.dumps(receipt))
    data = receipt["data"]
    info = data["recording"]
    require(info["recording_id"] == recording and info["completeness"] == "complete"
            and info["manifest"]["execution_mode"] == "web-wasi-worker", "Incomplete Preview recording")
    for seq, (entry, (target, _), rev) in enumerate(zip(data["entries"], STEPS, revisions, strict=True), 1):
        require(entry["rec_seq"] == seq and entry["family"] == "host_input"
                and entry["payload"]["routed_public_id"] == target and entry["expected_scene_rev"] == rev,
                f"Unexpected recorded input at step {seq}")
    trace = out / "recording.cavtrace"
    subprocess.run([sys.executable, viewer.TOOLS / "export_trace.py", journal, *captures, "--out", trace],
                   check=True, stdout=subprocess.PIPE, timeout=30)
    return trace, recording, revisions


def reopen(page, trace, recording, revisions, manual):
    unexpected = []
    page.on("pageerror", lambda err: unexpected.append("error"))
    viewer.load_viewer(page)
    page.on("request", lambda req: unexpected.append("request") if not req.url.startswith("blob:") else None)
    page.on("websocket", lambda ws: unexpected.append("websocket"))
    require(page.evaluate("!navigator.onLine"), "Viewer is online")
    with page.expect_file_chooser() as chooser:
        page.get_by_text("Import recording", exact=True).click()
    chooser.value.set_files(trace)
    expect(page.locator("#recording")).to_contain_text(recording)
    expect(page.locator("#redacted")).to_contain_text("payload")
    hashes = []
    for seq, button in ((1, None), (2, "#next"), (1, "#previous")):
        if button:
            page.click(button)
        frame = trace.parent / f"{seq}.png"
        expect(page.locator("#sequence")).to_have_text(f"Step {seq} of 2")
        caption = "Manual link" if manual else f"Runtime step {seq} · Scene revision {revisions[seq - 1]}"
        expect(page.locator("#caption")).to_contain_text(caption)
        evidence = page.locator("#evidence")
        for value in ("host_input", "click", str(revisions[seq - 1]), sha256(frame)):
            expect(evidence.get_by_text(value, exact=True)).to_be_visible()
        hashes.append(viewer.verify_pixels(page, frame))
        page.screenshot(path=trace.parent / f"offline-{len(hashes)}.png", full_page=True)
    require(hashes[0] == hashes[2] != hashes[1], "Wrong frame on backward or forward seek")
    require(not unexpected, "Unexpected viewer connection or page error")
    return hashes, len(unexpected)


def run(args, pw):
    kit, out = args.dev_home.resolve(), args.out.resolve()
    out.mkdir(mode=0o700, parents=True)
    cli, bridge = kit / "bin/cavetto-dev", kit / "bin/cavetto-web-bridge"
    bundle = kit / "dist/uikit-showcase.debug.js"
    with tempfile.TemporaryDirectory() as private:
        root = Path(private)
        ready, log = root / "ready.json", root / "startup"
        env = dict(web.control_env(), XDG_RUNTIME_DIR=private, XDG_STATE_HOME=str(root / "state"))
        command = [bridge, "--framework", "uikit", "--bundle", bundle, "--web-root", kit,
                   "--data-dir", root / "data", "--listen", "127.0.0.1:0", "--ready-file", ready]
        with log.open("w") as stream, web.running(command, cwd=kit, env=env, stdout=stream,
                                                  stderr=subprocess.STDOUT) as proc:
            url = web.suite.await_descriptor(proc, log, "CAVETTO_WEB_BRIDGE_READY:", ready)["web_url"]
            port = urlsplit(url).port
            require(port and url == f"http://127.0.0.1:{port}/", "Unexpected Preview URL")
            with pw.chromium.launch(executable_path=args.chromium) as browser:
                page = browser.new_page(viewport={"width": 1280, "height": 1000})
                try:
                    page.goto(url, wait_until="domcontentloaded")
                    until(lambda: web.frame(page), "Preview Worker and Rune frame")
                    trace, recording, revisions = record(str(cli), ready, out, args.legacy_manual)
                    original = sha256(trace)
                    require(proc.poll() is None, "Preview exited before export finished")
                except Exception:
                    page.screenshot(path=out / "preview-failure.png")
                    raise
    closed = proc.poll() is not None and not browser.is_connected()
    require(closed, "Project still open")
    with pw.chromium.launch(executable_path=args.chromium) as offline:
        page = offline.new_page()
        try:
            pixels, requests = reopen(page, trace, recording, revisions, args.legacy_manual)
        except Exception:
            page.screenshot(path=out / "offline-failure.png", full_page=True)
            raise
        version = offline.version
    require(sha256(trace) == original, "Original evidence changed")
    inputs = [cli, bridge, bundle, Path(str(bundle) + ".manifest.json"),
              *sorted((kit / "platforms/web").glob("cavetto-*.*")), kit / "pkg/cavetto_spidermonkey.wasm",
              kit / "pkg/cavetto_rune_web_host_bg.wasm", kit / "pkg/cavetto_rune_web_host.js"]
    report = {"browser": version, "link": "manual" if args.legacy_manual else "runtime",
              "inputs": {p.name: sha256(p) for p in inputs}, "trace_sha256": original,
              "viewer": {p.name: sha256(p) for p in (viewer.TOOLS / "trace-viewer").glob("*") if p.is_file()},
              "revisions": revisions, "rgba_sha256": pixels, "project_closed": closed, "offline_requests": requests}
    (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dev-home", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path, help="new private directory")
    parser.add_argument("--chromium")
    parser.add_argument("--legacy-manual", action="store_true", help="only for pre-link CLI and journal receipts")
    options = parser.parse_args()
    with sync_playwright() as playwright:
        run(options, playwright)
