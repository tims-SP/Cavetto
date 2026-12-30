#!/usr/bin/env python3
"""Full Local Cavetto Web Preview + Real Google Chrome WASM (`Rune` + `cavetto-rune-host-renderer` + SpiderMonkey WASI Worker) E2E Verifier.

Zero Playwright / CDP / WebDriver / Selenium / DevTools bridges:
1. Serves real single-threaded `Rune` + `cavetto-rune-host-renderer` WASM (`pkg/cavetto_rune_web_host*`)
   alongside Dedicated Worker `cavetto_spidermonkey.wasm` via `cavetto-web-bridge`.
2. Launches real `/usr/bin/google-chrome` in Xvfb.
3. Drives real OS mouse clicks via `xdotool` computed directly from `Rune` painted `BoundsRect`
   queried through real `cavetto-dev` CLI (`acquire`, `observe`, `query`, `wait`, `reload`, `cap list`, `trace`, `debug targets`).
4. Verifies:
   - Solid 2.0, Settings Redux, and 81-Component UI Kit Showcase (`uikit-showcase`) in Chrome
   - Mandatory Cross-Origin Isolation (`COOP`/`COEP`) -> real Browser `OPFS` + `IndexedDB` (`DB5`) persistence across
     an actual `window.location.reload()`
   - Read-only `Cavetto Preview Inspector` endpoint (`/bridge/preview-inspector` + dynamic `/bridge/bundles`)
   - Browser `Fetch` Network Gateway host-locking, SSRF private/metadata block, and 302 redirect SSRF block
   - Honest `unsupported` Web capabilities (`media.camera`, `device.nfc`) and `storage.app` / `clipboard` probe
"""

import argparse
from contextlib import ExitStack, contextmanager
import hashlib
import json
import os
import re
import secrets
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path
from PIL import Image, ImageStat

from browser_launcher import launch_browser, normalize_window, resolve_browser
from browser_metrics import canvas_origin, median_tree_rss_kib
from dev_credentials import control_env, control_failure, session_token
from project_sdk import engine_version, require


def http_json(url: str, body: dict | None = None, timeout: float = 15.0, *, test_key: str | None = None) -> dict:
    data = None if body is None else json.dumps(body).encode("utf-8")
    req = urllib.request.Request(
        url,
        data=data,
        headers={"Content-Type": "application/json"} if data is not None else {},
        method="POST" if data is not None else "GET",
    )
    if test_key is not None:
        req.add_header("X-Cavetto-Test", test_key)
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return json.loads(resp.read().decode("utf-8"))


def cli_process(cli_bin: str, endpoint: str, token: str, lease_epoch: int | None, *args: str):
    cmd = [cli_bin, "--endpoint", endpoint]
    if lease_epoch is not None:
        cmd.extend(["--lease-epoch", str(lease_epoch)])
    cmd.extend(args)
    try:
        return subprocess.run(cmd, env=control_env(token), text=True, capture_output=True, timeout=25)
    except subprocess.TimeoutExpired:
        raise subprocess.SubprocessError(f"cavetto-dev {args[0]} timed out") from None


def run_cli(cli_bin: str, endpoint: str, token: str, lease_epoch: int | None, *args: str) -> dict:
    proc = cli_process(cli_bin, endpoint, token, lease_epoch, *args)
    if proc.returncode:
        # Keep startup probes retryable without printing command arguments.
        raise subprocess.SubprocessError(str(control_failure(args[0], proc)))
    return json.loads(proc.stdout)


def check_web_debug(cli_bin, endpoint, token, epoch, target, generation):
    """WASI must reject frame operations explicitly, even when no pause exists."""
    if (target.get("engine") != "spidermonkey" or target.get("execution_mode") != "web-wasi-worker"
            or target.get("backend") != "rune" or target.get("generation_id") != generation
            or target.get("scope_debug_supported") is not False
            or target.get("source_breakpoints_supported") is not False):
        raise AssertionError("Unexpected WASI debugger capabilities")
    receipts = {}
    for args in [("snapshot",), ("set-variable", "absent", "x", "1"),
                 ("eval-frame", "absent", "0", "x"), ("breakpoint", "app.js", "1")]:
        proc = cli_process(cli_bin, endpoint, token, epoch, "debug", *args)
        try:
            reply = json.loads(proc.stdout)
            code = reply["error"]["code"]
            if proc.returncode != 2 or reply["ok"] is not False or code != "UNSUPPORTED_CAPABILITY":
                raise AssertionError(f"Unexpected WASI debugger result for {args[0]}")
        except (TypeError, ValueError, KeyError, RecursionError):
            raise AssertionError(f"Missing WASI debugger receipt for {args[0]}") from None
        receipts[args[0]] = code
    return receipts


def bridge_ready(process, stream, timeout=20):
    """Read one complete record without hanging on a partial line or logging its test key."""
    deadline = time.monotonic() + timeout
    offset = 0
    while time.monotonic() < deadline:
        if process.poll() is not None:
            raise RuntimeError(f"cavetto-web-bridge exited early: rc={process.returncode}")
        block = os.pread(stream.fileno(), 65536, offset)
        lines = block.split(b"\n")
        for line in lines[:-1]:
            offset += len(line) + 1
            if line.startswith(b"CAVETTO_WEB_BRIDGE_READY:"):
                try:
                    record = json.loads(line.split(b":", 1)[1])
                except (ValueError, RecursionError):
                    raise RuntimeError("Invalid Web Preview ready record") from None
                if not isinstance(record, dict):
                    raise RuntimeError("Invalid Web Preview ready record")
                return record
        if len(block) == 65536 and len(lines) == 1:
            raise RuntimeError("Web Preview ready record exceeds 64 KiB")
        time.sleep(0.05)
    raise TimeoutError("Timed out waiting for CAVETTO_WEB_BRIDGE_READY")


def canvas_measurement(image, geometry):
    """Only visible application pixels count. Exclude browser chrome and the 40 px preview bar."""
    left, top = canvas_origin(geometry)
    right = min(image.width, round(left + float(geometry["canvasWidth"])))
    bottom = min(image.height, round(top + float(geometry["canvasHeight"])))
    x, y = max(0, round(left)), max(0, round(top) + 40)
    # Ignore the window border. A title or a high-contrast toolbar alone used
    # to satisfy the full-desktop variance test when the app was blank.
    region = (x + 8, y + 8, right - 8, bottom - 8)
    if right - x < 48 or bottom - y < 48:
        raise RuntimeError("No visible application region in the browser window")
    pixels = image.crop(region).convert("RGB")
    spread = round(max(ImageStat.Stat(pixels).stddev), 2)
    if spread <= 5:
        raise RuntimeError(f"Blank Rune application inside browser, max stddev {spread}")
    return {"region": list(region), "max_stddev": spread, "rgb_sha256": hashlib.sha256(pixels.tobytes()).hexdigest()}


def xdotool_click_target(
    cli_bin: str,
    endpoint: str,
    token: str,
    lease_epoch: int,
    web_url: str,
    target_id: str,
    display_env: dict,
    timeout: float = 12.0,
) -> dict:
    deadline = time.time() + timeout
    match_bounds = None
    while time.time() < deadline:
        q = run_cli(cli_bin, endpoint, token, lease_epoch, "query", "--id", target_id)
        matches = q.get("data", {}).get("matches", [])
        if matches and matches[0].get("bounds") and matches[0]["bounds"].get("width", 0) > 0:
            match_bounds = matches[0]["bounds"]
            break
        time.sleep(0.15)
    assert match_bounds is not None, f"Timed out waiting for Rune painted bounds on '{target_id}'"

    geom = {}
    prev_sig = None
    while time.time() < deadline:
        state = http_json(f"{web_url}bridge/state")
        cand = (state.get("browserReports") or {}).get("windowGeometry") or {}
        if float(cand.get("canvasWidth", 0.0)) > 0.0 and int(state.get("frameSeq", 0)) >= 2:
            sig = (
                cand.get("screenX"),
                cand.get("screenY"),
                cand.get("outerHeight"),
                cand.get("innerHeight"),
                cand.get("canvasLeft"),
                cand.get("canvasTop"),
            )
            if sig == prev_sig:
                geom = cand
                break
            prev_sig = sig
        time.sleep(0.08)
    assert geom, f"Timed out waiting for stabilized Chrome windowGeometry before clicking '{target_id}'"
    sx, sy = canvas_origin(geom)
    cx = int(round(sx + match_bounds["x"] + match_bounds["width"] / 2.0))
    cy = int(round(sy + match_bounds["y"] + match_bounds["height"] / 2.0))
    xdotool_click_point(display_env, cx, cy)
    return {"target_id": target_id, "click_xy": [cx, cy], "bounds": match_bounds}


def xdotool_click_point(display_env, cx, cy):
    subprocess.check_call(
        ["xdotool", "mousemove", str(cx), str(cy)],
        env=display_env,
        timeout=5,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    # A retry can be at the same location. Waiting for pointer motion would
    # hang in that case. Check the actual position before issuing the button.
    position = subprocess.check_output(
        ["xdotool", "getmouselocation", "--shell"], env=display_env, timeout=5, text=True,
    )
    xy = dict(line.split("=", 1) for line in position.splitlines() if "=" in line)
    assert (int(xy["X"]), int(xy["Y"])) == (cx, cy), "Target lies outside the active Xvfb display"
    subprocess.check_call(
        ["xdotool", "click", "1"],
        env=display_env,
        timeout=5,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    time.sleep(0.12)


def suite_path(directory: Path, browser: str, framework: str) -> Path:
    tag = "" if browser == "chromium" else f"-{browser}"
    return directory / f"web{tag}-wasm32-{framework}-full.json"


def verify_worker(state, observations, phase, *, generation_id=None):
    """Check each painted single-app Worker without publishing the page or its proof."""
    require(phase in ("reloaded", "refreshed") if observations else phase == "started",
            "unexpected Worker observation")
    require(state.get("engine") == "spidermonkey-worker", "Expected spidermonkey-worker engine")
    reports = state.get("browserReports")
    require(isinstance(reports, dict) and reports.get("workerBooted") is True, "missing booted Web worker")
    page = reports.get("pageBootId")
    proof = reports.get("spiderMonkeyProof")
    current = dict(event=phase, target="web", backend=reports.get("backend"), renderer=reports.get("renderer"),
                   proof=proof, frame=state.get("frameSeq"), generation=state.get("generation"), page=page)
    engine_version([*observations, current])
    require(isinstance(page, str) and page.strip() and type(state.get("sceneRevision")) is int
            and proof["revision"] <= state["sceneRevision"], "missing Worker page or painted revision")
    if observations:
        previous = observations[-1]
        require(current["frame"] > previous["frame"], "stale Worker frame")
        if phase == "reloaded":
            require(page == previous["page"] and generation_id == f'gen-{current["generation"]}',
                    "wrong Worker after hot reload")
        else:
            require(page != previous["page"], "page refresh retained the previous Worker page")
    observations.append(current)
    return reports["workerBooted"]


def startup_summary(state: dict, query: dict) -> dict:
    """Only record readiness signals. Exclude URLs, raw errors, RPC data and application text."""
    reports = state.get("browserReports") or {}
    matches = query.get("matches") or []
    bounds = (matches[0].get("bounds") or {}) if matches else {}

    def count(value):
        return value if type(value) is int and value >= 0 else 0

    def flag(key):
        value = reports.get(key)
        return value if type(value) is bool else None

    summary = {
        "bridgeStateReceived": state.get("ok") is True,
        "pageReported": bool(reports.get("pageBootId")),
        "workerBooted": reports.get("workerBooted") is True,
        "firstContentRevision": count((reports.get("firstContentFrame") or {}).get("revision")),
        "frameSeq": count(state.get("frameSeq")),
        "telemetryCount": count(state.get("telemetryCount")),
        "hostErrorCount": len(state.get("hostErrors") or []),
        "matches": len(matches),
        "boundsConsistent": query.get("boundsConsistent") is True,
        "positiveBounds": bounds.get("width", 0) > 0 and bounds.get("height", 0) > 0,
        "crossOriginIsolated": flag("crossOriginIsolated"),
        "sharedArrayBuffer": flag("sharedArrayBuffer"),
    }
    logical = count(query.get("sceneRevision"))
    rendered = count(query.get("renderedSceneRevision"))
    summary.update(sceneRevision=logical, renderedSceneRevision=rendered)
    summary["ready"] = (summary["workerBooted"] and summary["firstContentRevision"] > 0
                        and summary["frameSeq"] > 0 and summary["positiveBounds"]
                        and summary["boundsConsistent"] and logical == rendered > 0
                        and query.get("totalMatches") == len(matches) == 1)
    return summary


def record_unavailable(directory: Path, browser: str, framework: str, reports: dict, *, alive: bool) -> dict:
    # A timeout, missing telemetry or a crashed browser is not a capability probe.
    if not alive:
        raise RuntimeError(f"{browser} exited before the first frame")
    if reports.get("crossOriginIsolated") is False:
        reason = "cross_origin_isolation_missing"
    elif reports.get("sharedArrayBuffer") is False:
        reason = "shared_array_buffer_unavailable"
    else:
        raise RuntimeError(f"{browser} failed to paint without a confirmed unsupported prerequisite")
    cell = {
        "schema": "cavetto-standard-suite/v2",
        "mode": "full",
        "platform": "web",
        "arch": "wasm32",
        "backend": "rune",
        "framework": framework,
        "browser": browser,
        "status": "unsupported",
        "unsupported_reason": reason,
        "first_frame_ms": None,
        "process_rss_kib": None,
        "t4_gpu_present_latency_ms": None,
    }
    for field, key in (("commit_sha", "GITHUB_SHA"), ("ci_run_id", "GITHUB_RUN_ID")):
        if os.environ.get(key):
            cell[field] = os.environ[key]
    suite_path(directory, browser, framework).write_text(json.dumps(cell, indent=2) + "\n", encoding="utf-8")
    return cell


@contextmanager
def chromium_keyring(env: dict):
    """Give Chromium an unlocked keyring on the disposable X11 session bus."""
    daemon = shutil.which("gnome-keyring-daemon")
    if not daemon:
        yield
        return

    # An empty XFCE home otherwise prompts for a new keyring before navigation.
    # Keep the browser's native password store and send a fresh secret only on stdin.
    control = Path(env["XDG_RUNTIME_DIR"]) / "keyring"
    process = subprocess.Popen(
        [daemon, "--foreground", "--components=secrets", "--unlock", f"--control-directory={control}"],
        env=env, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    try:
        with process.stdin as stream:
            stream.write(secrets.token_hex(32).encode("ascii"))
        subprocess.run(["gdbus", "wait", "--session", "--timeout", "15", "org.freedesktop.secrets"],
                       env=env, check=True)
        if process.poll() is not None:
            raise RuntimeError("Private Chromium keyring exited during startup")
        yield
    finally:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def verify_single_target(
    framework: str,
    bundle_path: Path,
    bridge_bin: str,
    cli_bin: str,
    browser: str,
    tls: bool,
    full_suite: bool,
    suite_dir: Path,
    allow_unsupported: bool = False,
) -> dict:
    assert bundle_path.exists(), f"Missing bundle: {bundle_path}"
    assert Path("pkg/cavetto_rune_web_host_bg.wasm").exists(), "Missing pkg/cavetto_rune_web_host_bg.wasm (run wasm-bindgen)"
    assert Path("pkg/cavetto_spidermonkey.wasm").exists(), "Missing pkg/cavetto_spidermonkey.wasm (run tools/build-core-web.sh)"

    from project_x11 import desktop
    with ExitStack() as stack:
        td = stack.enter_context(tempfile.TemporaryDirectory(
            prefix=f"cavetto-web-wasm-{framework}-", ignore_cleanup_errors=True,
        ))
        td_path = Path(td)
        data_dir = td_path / "bridge-data"
        png_path = td_path / "chrome-rune.png"

        env = control_env()
        env.pop("WAYLAND_SOCKET", None)
        env = stack.enter_context(desktop(td_path, env, size=(1280, 800)))

        if browser == "chromium":
            stack.enter_context(chromium_keyring(env))

        token = session_token()
        bridge_cmd = [
            bridge_bin,
            "--enable-preview-tests",
            "--listen", "127.0.0.1:0",
            "--bundle", str(bundle_path),
            "--framework", framework,
            "--web-root", str(Path.cwd()),
            "--data-dir", str(data_dir),
        ]
        if tls:
            bridge_cmd.append("--tls")

        ready_stream = stack.enter_context(tempfile.TemporaryFile(dir=td_path))
        bridge_proc = subprocess.Popen(
            bridge_cmd,
            env=control_env(token, base=env),
            stdout=ready_stream,
            stderr=subprocess.DEVNULL,
        )
        chrome_proc = None
        try:
            ready = bridge_ready(bridge_proc, ready_stream)
            test_key = ready.pop("preview_test_key")
            assert ready.get("engine") == "spidermonkey-worker", "Unexpected Web bridge engine"

            rpc_endpoint = ready["rpc_endpoint"]
            web_url = ready["web_url"]

            chrome_proc = launch_browser(browser, web_url, td_path, env)
            time.sleep(0.4)
            normalize_window(env, browser)

            # Wait for real Rune WASM paint & SpiderMonkey Worker bounds telemetry via cavetto-dev CLI
            target_probe_id = (
                "uikit-showcase-root"
                if framework == "uikit"
                else ("save-btn" if framework == "redux" else "save-settings-btn")
            )
            ready_frame = False
            st_state, query = {}, {}
            deadline = time.monotonic() + 120
            while time.monotonic() < deadline and chrome_proc.poll() is None and bridge_proc.poll() is None:
                try:
                    st_state = http_json(f"{web_url}bridge/state")
                    query = {}
                    q = run_cli(cli_bin, rpc_endpoint, token, None, "query", "--id", target_probe_id)
                    query = q.get("data") or {}
                    signals = startup_summary(st_state, query)
                    if signals["hostErrorCount"] and not signals["workerBooted"]:
                        break
                    if signals["ready"]:
                        ready_frame = True
                        break
                except (OSError, subprocess.SubprocessError):
                    pass
                time.sleep(0.15)
            if not ready_frame:
                alive = chrome_proc.poll() is None
                summary = startup_summary(st_state, query)
                summary.update(browser=browser, proc_alive=alive, bridge_alive=bridge_proc.poll() is None)
                # The browser address bar and unfiltered error banners must
                # stay out of the shared CI evidence archive.
                print("WEB_CHROME_E2E_DIAG:" + json.dumps(summary), flush=True)
                if allow_unsupported:
                    return record_unavailable(suite_dir, browser, framework,
                                              st_state.get("browserReports") or {}, alive=alive)
                raise AssertionError(f"Missing {browser} Rune frame or SpiderMonkey Worker bounds for {framework}")

            acq = run_cli(cli_bin, rpc_endpoint, token, None, "acquire", "--role", "controller")
            epoch = acq["data"]["lease_epoch"]

            # Real Xvfb desktop PNG capture of Chrome Canvas
            time.sleep(0.25)
            subprocess.check_call(["import", "-window", "root", str(png_path)], env=env)
            im = Image.open(png_path).convert("RGB")
            max_stddev = round(max(ImageStat.Stat(im).stddev), 2)
            assert max_stddev > 8.0, f"Chrome Rune canvas appears blank (max_stddev={max_stddev})"

            state_before = http_json(f"{web_url}bridge/state")
            workers = []
            worker_booted = verify_worker(state_before, workers, "started")
            db5_probe = (state_before.get("browserReports") or {}).get("db5Probe") or {}
            assert db5_probe.get("crossOriginIsolated") is True, f"Expected mandatory COOP/COEP isolation: {db5_probe}"
            assert db5_probe.get("db5Backend") == "web_opfs_worker", f"Expected OPFS DB5 backend: {db5_probe}"

            # Browser-side timing and memory. `firstFrameMs` is reported by the page from
            # navigationStart to the first painted Rune frame; browser RSS is sampled
            # from /proc because the native `process_rss_kib` has no Web analogue.
            reports_before = state_before.get("browserReports") or {}
            assert reports_before.get("backend") == "rune"
            assert reports_before.get("renderer") in ("cpu", "webgpu")
            canvas = canvas_measurement(im, reports_before["windowGeometry"])
            first_frame_ms = reports_before.get("firstFrameMs")
            assert isinstance(first_frame_ms, (int, float)) and first_frame_ms > 0, (
                f"Expected firstFrameMs in browserReports for {framework}: {reports_before.keys()}"
            )
            ua_memory_bytes = reports_before.get("uaMemoryBytes")
            browser_tree_rss_kib = median_tree_rss_kib(chrome_proc.pid) if chrome_proc else None
            assert browser_tree_rss_kib, f"Could not sample browser process tree RSS for {framework}"

            # Verify dynamic /bridge/bundles & read-only /bridge/preview-inspector
            bundles_info = http_json(f"{web_url}bridge/bundles")
            assert any(b.get("label") == "UIKit Showcase (81)" for b in bundles_info.get("bundles", [])), (
                f"Expected UIKit Showcase (81) in /bridge/bundles: {bundles_info}"
            )
            insp_info = http_json(f"{web_url}bridge/preview-inspector", test_key=test_key)
            assert insp_info.get("readOnly") is True and insp_info.get("engine") == "spidermonkey-worker"
            assert insp_info.get("gcp", {}).get("root") is not None
            assert insp_info.get("motion") is not None
            assert len(insp_info.get("boundsByNode", {})) > 0

            clicks = []
            debug_report = None
            compositor_pixels = None
            if framework == "solid":
                # 1. Real OS mouse click on save-settings-btn -> fault -> retry-save-btn
                clicks.append(xdotool_click_target(cli_bin, rpc_endpoint, token, epoch, web_url, "save-settings-btn", env))
                w_retry = run_cli(cli_bin, rpc_endpoint, token, epoch, "wait", "--id", "retry-save-btn")
                assert w_retry["ok"], f"{framework}: wait retry-save-btn failed: {w_retry}"

                # 2. Real OS mouse click on retry-save-btn -> saved-toast
                clicks.append(xdotool_click_target(cli_bin, rpc_endpoint, token, epoch, web_url, "retry-save-btn", env))
                w_toast = run_cli(cli_bin, rpc_endpoint, token, epoch, "wait", "--id", "saved-toast")
                assert w_toast["ok"], f"{framework}: wait saved-toast failed: {w_toast}"

                # 3. Real OS mouse click on theme-toggle-btn -> verify scene revision advances
                rev_before = run_cli(cli_bin, rpc_endpoint, token, epoch, "observe")["data"]["sceneRevision"]
                clicks.append(xdotool_click_target(cli_bin, rpc_endpoint, token, epoch, web_url, "theme-toggle-btn", env))
                rev_after = rev_before
                for _ in range(30):
                    rev_after = run_cli(cli_bin, rpc_endpoint, token, epoch, "observe")["data"]["sceneRevision"]
                    if rev_after > rev_before:
                        break
                    time.sleep(0.1)
                assert rev_after > rev_before, f"{framework}: xdotool click on theme-toggle-btn did not commit new revision"

                # 4. Also verify cavetto-dev CLI host.input (real DOM canvas dispatch) + blank point + framework.invoke over bridge
                act_res = run_cli(cli_bin, rpc_endpoint, token, epoch, "act", "theme-toggle-btn", "--action", "click")
                assert act_res["ok"] and act_res["data"]["outcome"]["eventDispatched"] is True, (
                    f"{framework}: cavetto-dev act failed: {act_res}"
                )
                blank_web = run_cli(cli_bin, rpc_endpoint, token, epoch, "act", "--point", "5,5", "--action", "click")
                assert blank_web["ok"] and blank_web["data"]["outcome"]["listenerInvoked"] is False, (
                    f"{framework}: web blank host.input expected listenerInvoked=false: {blank_web}"
                )
                assert blank_web["data"]["receipt"]["stages"]["FrameworkFlushComplete"]["status"] == "not_required", blank_web
                inv_web = run_cli(cli_bin, rpc_endpoint, token, epoch, "invoke", "theme-toggle-btn", "--action", "click")
                assert inv_web["ok"] and inv_web["data"]["outcome"]["route"] == "framework_invoke", inv_web
                assert inv_web["data"]["receipt"]["stages"]["HostDispatchComplete"]["status"] == "not_required", inv_web

                # 5. Hot reload gen-1 -> gen-2 over live Chrome SpiderMonkey WASI Worker bridge
                rel = run_cli(cli_bin, rpc_endpoint, token, epoch, "reload")
                require(rel["ok"] is True and rel["data"]["new_generation"] == "gen-2", "hot reload failed")

                # 6. Verify debug targets reports SpiderMonkey WASI execution mode cleanly
                if full_suite:
                    tgt_res = run_cli(cli_bin, rpc_endpoint, token, epoch, "debug", "targets")
                    tgt = tgt_res["data"]["targets"][0]
                    debug_report = {
                        "target": {name: tgt[name] for name in (
                            "backend", "build_profile", "engine", "engine_version", "execution_mode",
                            "framework", "generation_id", "scope_debug_supported", "source_breakpoints_supported",
                        ) if name in tgt},
                        "scopeDebugSupported": tgt.get("scope_debug_supported"),
                        "unsupportedCommands": check_web_debug(
                            cli_bin, rpc_endpoint, token, epoch, tgt, rel["data"]["new_generation"],
                        ),
                    }

                # 7. Capability registry + trace checks
                caps = run_cli(cli_bin, rpc_endpoint, token, epoch, "cap", "list")
                assert any(c["descriptor"]["id"] == "os.health" for c in caps["data"]["capabilities"])
                tr = run_cli(cli_bin, rpc_endpoint, token, epoch, "trace")
                assert tr["ok"] and len(tr["data"]["events"]) >= 2, f"unexpected empty trace: {tr}"

            elif framework == "uikit":
                # Click Overlays & Data tab button via real OS mouse click
                clicks.append(xdotool_click_target(cli_bin, rpc_endpoint, token, epoch, web_url, "tab-overlays-btn", env))
                w_ov = run_cli(cli_bin, rpc_endpoint, token, epoch, "wait", "--id", "showcase-overlays-panel")
                assert w_ov["ok"], f"uikit: overlays panel wait failed: {w_ov}"
                # Open 81-component showcase Dialog via real OS mouse click & dismiss
                clicks.append(xdotool_click_target(cli_bin, rpc_endpoint, token, epoch, web_url, "showcase-open-dialog-btn", env))
                w_dlg = run_cli(cli_bin, rpc_endpoint, token, epoch, "wait", "--id", "showcase-dialog")
                assert w_dlg["ok"], f"uikit: showcase-dialog wait failed: {w_dlg}"
                clicks.append(xdotool_click_target(cli_bin, rpc_endpoint, token, epoch, web_url, "showcase-close-dialog-btn", env))
                time.sleep(0.2)

                # Switch to Compositor tab and verify G2-G5 transform inverse hit-test + canvas screenshot
                clicks.append(xdotool_click_target(cli_bin, rpc_endpoint, token, epoch, web_url, "tab-compositor-btn", env))
                w_cmp = run_cli(cli_bin, rpc_endpoint, token, epoch, "wait", "--id", "compositor-rotated-btn")
                assert w_cmp["ok"], f"uikit: compositor tab wait failed: {w_cmp}"
                q_stage = run_cli(cli_bin, rpc_endpoint, token, epoch, "query", "--id", "compositor-transform-stage")
                sb = q_stage["data"]["matches"][0]["bounds"]
                geom = (http_json(f"{web_url}bridge/state").get("browserReports") or {}).get("windowGeometry") or {}
                sx, sy = canvas_origin(geom)
                xdotool_click_point(env, round(sx + sb["x"] + 45), round(sy + sb["y"] + 22))
                clicks.append(xdotool_click_target(cli_bin, rpc_endpoint, token, epoch, web_url, "compositor-rotated-btn", env))
                assert run_cli(cli_bin, rpc_endpoint, token, epoch, "wait", "--id", "compositor-rotated-label", "--text", "Rotated clicks: 1")["ok"]
                assert run_cli(cli_bin, rpc_endpoint, token, epoch, "wait", "--id", "compositor-stage-miss-label", "--text", "Stage misses: 1")["ok"]
                comp_png = td_path / "chrome-compositor.png"
                subprocess.check_call(["import", "-window", "root", str(comp_png)], env=env)
                comp_std = round(max(ImageStat.Stat(Image.open(comp_png).convert("RGB")).stddev), 2)
                assert comp_std > 8.0, f"Chrome Compositor screenshot blank (stddev={comp_std})"
                from effect_pixels import check_effect_pixels
                boxes = {}
                for name in ("crisp-sibling", "content-blur-auto", "backdrop-stage", "opacity-group", "transform-stage"):
                    query = run_cli(cli_bin, rpc_endpoint, token, epoch, "query", "--id", "compositor-" + name)["data"]
                    assert query["boundsConsistent"] and len(query["matches"]) == 1, name
                    box = query["matches"][0]["bounds"]
                    boxes[name] = {**box, "x": box["x"] + sx, "y": box["y"] + sy}
                compositor_pixels = check_effect_pixels(comp_png, boxes)
                clicks.append(xdotool_click_target(cli_bin, rpc_endpoint, token, epoch, web_url, "tab-base-btn", env))
                time.sleep(0.15)
                mot_snap = run_cli(cli_bin, rpc_endpoint, token, epoch, "motion", "snapshot")
                assert mot_snap["ok"] and mot_snap["data"]["snapshot"]["clock_mode"] == "live_debug"
            elif framework == "redux":
                clicks.append(xdotool_click_target(cli_bin, rpc_endpoint, token, epoch, web_url, "save-btn", env))
                w_fault = run_cli(cli_bin, rpc_endpoint, token, epoch, "wait", "--id", "fault-alert")
                assert w_fault.get("ok"), "redux: wait fault-alert failed"
                clicks.append(xdotool_click_target(cli_bin, rpc_endpoint, token, epoch, web_url, "retry-save-btn", env))
                w_toast = run_cli(cli_bin, rpc_endpoint, token, epoch, "wait", "--id", "saved-toast")
                assert w_toast["ok"], f"redux: wait saved-toast failed: {w_toast}"
                clicks.append(xdotool_click_target(cli_bin, rpc_endpoint, token, epoch, web_url, "reset-btn", env))
                time.sleep(0.25)

                subprocess.check_call([
                    "node",
                    "tools/run-ts.mjs",
                    "tests/ts/run-live-intervention-and-replay-e2e.ts",
                    "--principal", "cli-dev",
                    "--endpoint", rpc_endpoint,
                    "--bundle", str(bundle_path),
                ], env=control_env(token))
                # Re-acquire CLI controller lease after SDK run and inspect Web Preview Inspector summary
                acq_post = run_cli(cli_bin, rpc_endpoint, token, None, "acquire", "--role", "controller")
                epoch = acq_post["data"]["lease_epoch"]
                insp_redux = http_json(f"{web_url}bridge/preview-inspector", test_key=test_key)
                assert any(
                    str(m.get("summary", {}).get("module_id", "")).startswith("redux:")
                    for m in insp_redux.get("inspectorModules", [])
                ), f"Expected redux inspector module in /bridge/preview-inspector: {insp_redux}"
                assert insp_redux["generationId"] != insp_info["generationId"]
                assert all(m["summary"]["generation_id"] == insp_redux["generationId"]
                           for m in insp_redux["inspectorModules"])
                assert len(insp_redux.get("interventions", [])) >= 1
                assert len(insp_redux.get("recordings", [])) >= 1
                assert len(insp_redux.get("coverage", [])) >= 1
                assert len(insp_redux.get("testRuns", [])) >= 1

            if framework in ("solid", "redux"):
                generation = rel["data"]["new_generation"] if framework == "solid" else insp_redux["generationId"]
                state_hot = http_json(f"{web_url}bridge/state")
                worker_booted = verify_worker(state_hot, workers, "reloaded", generation_id=generation)

            gateway_res = None
            reload_persisted = False
            if full_suite:
                # Fetch Network Gateway + Capabilities suite in Chrome
                gw_cmd = http_json(
                    f"{web_url}bridge/queue-cmd",
                    {
                        "cmd_type": "run_gateway_suite",
                        "payload": {
                            "echoUrl": ready["echo_url"],
                            "echoOrigin": ready["echo_origin"],
                            "echoRedirectUrl": ready["echo_redirect_url"],
                        },
                    },
                    test_key=test_key,
                )
                assert gw_cmd.get("ok"), f"run_gateway_suite failed: {gw_cmd}"
                gateway_res = gw_cmd["data"]
                fg = gateway_res["fetchGateway"]
                assert fg["defaultDenyBlocked"] is True, f"defaultDenyBlocked false: {fg}"
                assert fg["ssrfBlocked"] is True, f"ssrfBlocked false: {fg}"
                assert fg["allowedEchoOk"] is True, f"allowedEchoOk false: {fg}"
                assert fg["redirectBlocked"] is True, f"redirectBlocked false: {fg}"
                caps_res = gateway_res["capabilities"]
                assert caps_res["camProbe"]["status"] == "unsupported"
                assert caps_res["nfcProbe"]["status"] == "unsupported"
                assert caps_res["storageGet"]["value"] == "v1"

                # Write OPFS + IndexedDB DB5 marker -> full page reload -> verify persistence restored
                marker_val = f"db5-chrome-reload-{os.getpid()}"
                w_res = http_json(
                    f"{web_url}bridge/queue-cmd",
                    {"cmd_type": "write_db5_marker", "payload": {"marker": marker_val, "grant": "network.http"}},
                    test_key=test_key,
                )
                assert w_res.get("ok") and w_res["data"]["persisted"] is True, f"write_db5_marker failed: {w_res}"

                st_pre_reload = http_json(f"{web_url}bridge/state")
                prev_tel = st_pre_reload["telemetryCount"]
                prev_boot_id = (st_pre_reload.get("browserReports") or {}).get("pageBootId")
                rel_pg = http_json(
                    f"{web_url}bridge/queue-cmd",
                    {"cmd_type": "reload_page", "payload": {}},
                    test_key=test_key,
                )
                assert rel_pg.get("ok"), f"reload_page failed: {rel_pg}"

                st_after = None
                for _ in range(140):
                    st_after = http_json(f"{web_url}bridge/state")
                    reports_after = st_after.get("browserReports") or {}
                    probe_after = reports_after.get("db5Probe") or {}
                    prior_opfs = probe_after.get("priorOpfs") or {}
                    prior_idb = probe_after.get("priorIdb") or {}
                    if (
                        st_after.get("telemetryCount", 0) > prev_tel
                        and reports_after.get("pageBootId") not in (None, prev_boot_id)
                        and reports_after.get("workerBooted") is True
                        and prior_opfs.get("marker") == marker_val
                        and prior_idb.get("marker") == marker_val
                        and st_after.get("nodeCount", 0) >= 5
                        and st_after.get("sceneRevision", 0) >= 1
                    ):
                        reload_persisted = True
                        break
                    time.sleep(0.15)
                require(reload_persisted, "DB5 OPFS + IndexedDB marker did not survive Chrome page reload!")
                worker_booted = verify_worker(st_after, workers, "refreshed")

            # Steady-state browser metrics. Microtask memory sampling starts after the
            # first paint and `measureUserAgentSpecificMemory()` resolves asynchronously,
            # so re-read the page report once the suite has finished interacting.
            reports_late: dict = {}
            for _ in range(24):
                reports_late = http_json(f"{web_url}bridge/state").get("browserReports") or {}
                if reports_late.get("uaMemoryBytes") or reports_late.get("uaMemoryUnavailable"):
                    break
                time.sleep(0.25)
            ua_memory_bytes = reports_late.get("uaMemoryBytes")
            ua_memory_unavailable = reports_late.get("uaMemoryUnavailable")
            if ua_memory_bytes is None and not ua_memory_unavailable:
                # The probe is requested but never settles in this Chromium build,
                # so record the timeout instead of a silently missing value.
                ua_memory_unavailable = "pending_timeout"
            js_heap_bytes = reports_late.get("jsHeapBytes")
            tree_rss = median_tree_rss_kib(chrome_proc.pid) if chrome_proc else None
            if tree_rss:
                browser_tree_rss_kib = tree_rss
            if ua_memory_unavailable:
                print(f"WEB_UA_MEMORY_UNAVAILABLE: {ua_memory_unavailable}", flush=True)

            out_json = suite_path(suite_dir, browser, framework)
            smoke_payload = {
                "coop_coep": True,
                "engine": "spidermonkey-worker",
                "browser": browser,
                "png_size": list(im.size),
                "max_stddev": max_stddev,
                "canvas": canvas,
                "browser_db5_backend": db5_probe["db5Backend"],
                "xdotool_clicks": len(clicks),
                "fetch_gateway_verified": bool(gateway_res),
                "db5_reload_persisted": reload_persisted,
                "renderer": reports_late.get("renderer"),
                "webgpu_api_present": reports_late.get("webgpuApiPresent"),
                "gpu_fallback": reports_late.get("gpuFallback"),
                "first_frame_ms": first_frame_ms,
                "frames_painted": reports_late.get("framesPainted") or reports_before.get("framesPainted"),
                "browser_tree_rss_kib": browser_tree_rss_kib,
                "ua_memory_bytes": ua_memory_bytes,
                "ua_memory_unavailable": ua_memory_unavailable,
                "js_heap_bytes": js_heap_bytes,
            }
            ts_replays = 5 if framework == "solid" else 0
            subprocess.check_call([
                "node",
                "tools/run-ts.mjs",
                "tests/ts/run-runtime-suite.ts",
                "--principal", "cli-dev",
                "--endpoint", rpc_endpoint,
                "--framework", framework,
                "--mode", "full",
                "--platform", "web",
                "--arch", "wasm32",
                "--backend", "rune",
                "--steps", "10",
                "--replays", str(ts_replays),
                "--smoke-json", json.dumps(smoke_payload),
                "--out", str(out_json),
            ], env=control_env(token))
            summary = json.loads(out_json.read_text(encoding="utf-8"))
            summary["browser"] = browser
            summary["wasm_rune_web"] = True
            summary["coop_coep"] = True
            summary["spidermonkey_worker"] = worker_booted
            summary["first_frame_ms"] = first_frame_ms
            summary["browser_tree_rss_kib"] = browser_tree_rss_kib
            summary["ua_memory_bytes"] = ua_memory_bytes
            assert summary.get("first_frame_ms"), (
                f"{framework}: telemetry first_frame_ms did not reach the suite cell: "
                f"{json.dumps(summary.get('os_smoke'), ensure_ascii=False)}"
            )
            summary["spidermonkey_debug_info"] = debug_report
            if compositor_pixels:
                summary["compositor_pixels"] = compositor_pixels
            summary["fetch_gateway_verified"] = bool(gateway_res)
            summary["db5_reload_persisted"] = reload_persisted
            out_json.write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
            return summary
        finally:
            if chrome_proc:
                chrome_proc.terminate()
                try:
                    chrome_proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    chrome_proc.kill()
                    chrome_proc.wait(timeout=5)
            bridge_proc.terminate()
            try:
                bridge_proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                bridge_proc.kill()
                bridge_proc.wait(timeout=5)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--framework", default="solid", choices=["solid", "uikit", "redux"])
    ap.add_argument("--all", action="store_true", help="Run full Chrome WASM suite across Solid 2.0, settings-redux, 81-component UIKit & DB5 reload")
    ap.add_argument("--bundle", default=None)
    ap.add_argument("--tls", action="store_true")
    ap.add_argument("--browser", default="chromium", choices=["chromium", "firefox", "webkit"])
    ap.add_argument("--allow-unsupported", action="store_true", help="Report confirmed missing isolation or SharedArrayBuffer as unsupported")
    ap.add_argument("--full-suite", action="store_true")
    ap.add_argument("--bridge-bin", default=None)
    ap.add_argument("--cli-bin", default=None)
    ap.add_argument("--suite-dir", default="results/standard-suite")
    args = ap.parse_args()

    browser = args.browser
    resolve_browser(browser)  # raises when the requested browser is missing

    suite_dir = Path(args.suite_dir)
    suite_dir.mkdir(parents=True, exist_ok=True)
    bridge_bin = args.bridge_bin or ("target/release/cavetto-web-bridge" if Path("target/release/cavetto-web-bridge").exists() else "target/debug/cavetto-web-bridge")
    cli_bin = args.cli_bin or ("target/release/cavetto-dev" if Path("target/release/cavetto-dev").exists() else "target/debug/cavetto-dev")

    frameworks = ("solid", "redux", "uikit") if args.all else (args.framework,)
    for framework in frameworks:
        stem = "uikit-showcase" if framework == "uikit" else f"settings-{framework}"
        bundle = Path(args.bundle) if args.bundle and not args.all else Path(f"dist/{stem}.debug.js")
        result = verify_single_target(
            framework, bundle, bridge_bin, cli_bin, browser, args.tls,
            framework == "solid" or (args.full_suite and not args.all), suite_dir, args.allow_unsupported,
        )
        status = "UNSUPPORTED" if result.get("status") == "unsupported" else "PASS"
        print(f"WEB_CHROME_E2E_{status}:[{browser}]" + json.dumps(result))
    return 0


if __name__ == "__main__":
    sys.exit(main())
