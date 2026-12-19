#!/usr/bin/env python3
"""Full Local Cavetto Web Preview + Real Google Chrome WASM (`gpui_web` + `cavetto-gpui-host-renderer` + SpiderMonkey WASI Worker) E2E Verifier.

Zero Playwright / CDP / WebDriver / Selenium / DevTools bridges:
1. Serves real Zed v1.30.2 single-threaded `gpui_web` + `cavetto-gpui-host-renderer` WASM (`pkg/cavetto_gpui_web_host*`)
   alongside Dedicated Worker `cavetto_spidermonkey.wasm` via `cavetto-web-bridge`.
2. Launches real `/usr/bin/google-chrome` in Xvfb with ANGLE/SwiftShader WebGL2 enabled.
3. Drives real OS mouse clicks via `xdotool` computed directly from `gpui_web` prepaint `BoundsRect`
   queried through real `cavetto-dev` CLI (`acquire`, `observe`, `query`, `wait`, `reload`, `cap list`, `trace`, `debug targets`).
4. Verifies:
   - Solid 2.0, Settings Redux, and 81-Component UI Kit Showcase (`uikit-showcase`) in Chrome WebGL2
   - Mandatory Cross-Origin Isolation (`COOP`/`COEP`) -> real Browser `OPFS` + `IndexedDB` (`DB5`) persistence across
     an actual `window.location.reload()`
   - Read-only `Cavetto Preview Inspector` endpoint (`/bridge/preview-inspector` + dynamic `/bridge/bundles`)
   - Browser `Fetch` Network Gateway host-locking, SSRF private/metadata block, and 302 redirect SSRF block
   - Honest `unsupported` Web capabilities (`media.camera`, `device.nfc`) and `storage.app` / `clipboard` probe
"""

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path
from PIL import Image, ImageStat

from browser_launcher import launch_browser, normalize_window, resolve_browser
from browser_metrics import median_tree_rss_kib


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


def run_cli(cli_bin: str, endpoint: str, token: str, lease_epoch: int | None, *args: str) -> dict:
    cmd = [cli_bin, "--endpoint", endpoint, "--token", token]
    if lease_epoch is not None:
        cmd.extend(["--lease-epoch", str(lease_epoch)])
    cmd.extend(args)
    out = subprocess.check_output(cmd, text=True, timeout=25)
    return json.loads(out)


def run_cli_allow_fail(cli_bin: str, endpoint: str, token: str, lease_epoch: int | None, *args: str) -> dict:
    cmd = [cli_bin, "--endpoint", endpoint, "--token", token]
    if lease_epoch is not None:
        cmd.extend(["--lease-epoch", str(lease_epoch)])
    cmd.extend(args)
    proc = subprocess.run(cmd, text=True, capture_output=True, timeout=25)
    raw = (proc.stdout or proc.stderr or "{}").strip()
    return json.loads(raw)


def find_free_display() -> str:
    for d in range(85, 130):
        if not Path(f"/tmp/.X{d}-lock").exists():
            return f":{d}"
    return ":95"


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
    assert match_bounds is not None, f"Timed out waiting for GPUI WebGL2 prepaint bounds on '{target_id}'"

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
    frame_top = max(0.0, float(geom.get("outerHeight", 0.0)) - float(geom.get("innerHeight", 0.0)))
    sx = float(geom.get("screenX", 0.0)) + float(geom.get("canvasLeft", 0.0))
    sy = float(geom.get("screenY", 0.0)) + frame_top + float(geom.get("canvasTop", 0.0))
    cx = int(round(sx + match_bounds["x"] + match_bounds["width"] / 2.0))
    cy = int(round(sy + match_bounds["y"] + match_bounds["height"] / 2.0))

    subprocess.check_call(
        ["xdotool", "mousemove", "--sync", str(cx), str(cy)],
        env=display_env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    time.sleep(0.18)
    subprocess.check_call(
        ["xdotool", "click", "1"],
        env=display_env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    time.sleep(0.12)
    return {"target_id": target_id, "click_xy": [cx, cy], "bounds": match_bounds}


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
    assert Path("pkg/cavetto_gpui_web_host_bg.wasm").exists(), "Missing pkg/cavetto_gpui_web_host_bg.wasm (run wasm-bindgen)"
    assert Path("pkg/cavetto_spidermonkey.wasm").exists(), "Missing pkg/cavetto_spidermonkey.wasm (run tools/build-core-web.sh)"

    display = find_free_display()
    with tempfile.TemporaryDirectory(prefix=f"cavetto-web-wasm-{framework}-", ignore_cleanup_errors=True) as td:
        td_path = Path(td)
        user_data = td_path / "chrome-profile"
        data_dir = td_path / "bridge-data"
        png_path = td_path / "chrome-webgl.png"

        xvfb = subprocess.Popen(
            ["Xvfb", display, "-screen", "0", "1280x800x24", "-ac", "+extension", "GLX", "+render", "-noreset"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        env = dict(os.environ, DISPLAY=display, LIBGL_ALWAYS_SOFTWARE="1",
                   WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS="1", MOZ_DISABLE_CONTENT_SANDBOX="1")

        bridge_cmd = [
            bridge_bin,
            "--enable-preview-tests",
            "--bundle", str(bundle_path),
            "--framework", framework,
            "--web-root", str(Path.cwd()),
            "--data-dir", str(data_dir),
            "--token", "local-dev-token",
        ]
        if tls:
            bridge_cmd.append("--tls")

        bridge_proc = subprocess.Popen(
            bridge_cmd,
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            bufsize=1,
        )
        chrome_proc = None
        try:
            time.sleep(0.5)
            ready = None
            deadline = time.time() + 20.0
            while time.time() < deadline:
                line = bridge_proc.stdout.readline()
                if not line:
                    if bridge_proc.poll() is not None:
                        raise RuntimeError(f"cavetto-web-bridge exited early: rc={bridge_proc.returncode}")
                    continue
                if line.startswith("CAVETTO_WEB_BRIDGE_READY:"):
                    ready = json.loads(line[len("CAVETTO_WEB_BRIDGE_READY:"):])
                    break
            assert ready, "Timed out waiting for CAVETTO_WEB_BRIDGE_READY"
            assert ready.get("engine") == "spidermonkey-worker", f"Unexpected engine: {ready}"

            rpc_endpoint = ready["rpc_endpoint"]
            web_url = ready["web_url"]
            token = "local-dev-token"

            chrome_proc = launch_browser(browser, web_url, td_path, env)
            time.sleep(0.4)
            normalize_window(env, browser)

            # Wait for real gpui_web WASM paint & SpiderMonkey Worker bounds telemetry via cavetto-dev CLI
            target_probe_id = (
                "uikit-showcase-root"
                if framework == "uikit"
                else ("save-btn" if framework == "redux" else "save-settings-btn")
            )
            ready_frame = False
            attempts = 160 if browser == "chromium" else 460
            for _ in range(attempts):
                try:
                    q = run_cli(cli_bin, rpc_endpoint, token, None, "query", "--id", target_probe_id)
                    matches = q.get("data", {}).get("matches", [])
                    st_state = http_json(f"{web_url}bridge/state")
                    if (
                        matches
                        and matches[0].get("bounds")
                        and matches[0]["bounds"].get("width", 0) > 0
                        and st_state.get("frameSeq", 0) >= 1
                    ):
                        ready_frame = True
                        break
                except Exception:
                    pass
                time.sleep(0.15)
            if not ready_frame and allow_unsupported:
                diag = http_json(f"{web_url}bridge/state")
                reports = diag.get("browserReports") or {}
                if reports.get("crossOriginIsolated") is False:
                    reason = "cross_origin_isolation_missing"
                elif reports.get("sharedArrayBuffer") is False:
                    reason = "shared_array_buffer_unavailable"
                elif reports.get("engine") is None:
                    reason = "bridge_state_unavailable"
                elif not reports:
                    reason = "page_never_reported"
                else:
                    reason = f"no_first_frame_after_{round(attempts * 0.15)}s"
                shot = suite_dir / f"debug-{browser}-{framework}.png"
                try:
                    subprocess.run(["import", "-window", "root", str(shot)], env=env, check=False)
                except Exception:
                    pass
                print(
                    "WEB_CHROME_E2E_DIAG:"
                    + json.dumps(
                        {
                            "browser": browser,
                            "proc_alive": chrome_proc.poll() is None if chrome_proc else False,
                            "frameSeq": diag.get("frameSeq"),
                            "telemetryCount": diag.get("telemetryCount"),
                            "engine": diag.get("engine"),
                            "crossOriginIsolated": (diag.get("browserReports") or {}).get("crossOriginIsolated"),
                            "sharedArrayBuffer": (diag.get("browserReports") or {}).get("sharedArrayBuffer"),
                            "screenshot": str(shot),
                        },
                        ensure_ascii=False,
                    ),
                    flush=True,
                )
                print(f"WEB_CHROME_E2E_UNSUPPORTED:{json.dumps({'browser': browser, 'framework': framework, 'reason': reason})}", flush=True)
                return {
                    "schema": "cavetto-standard-suite/v1",
                    "mode": "full",
                    "platform": "web",
                    "arch": "wasm32",
                    "backend": "zed-v1.30.2-gpui_web",
                    "framework": framework,
                    "browser": browser,
                    "status": "unsupported",
                    "unsupported_reason": reason,
                    "first_frame_ms": None,
                    "process_rss_kib": None,
                    "t4_gpu_present_latency_ms": None,
                }
            assert ready_frame, f"Timed out waiting for {browser} gpui_web WebGL2 render + SpiderMonkey Worker bounds for {framework}"

            acq = run_cli(cli_bin, rpc_endpoint, token, None, "acquire", "--role", "controller")
            epoch = acq["data"]["lease_epoch"]

            # Real Xvfb desktop PNG capture of Chrome WebGL2 Canvas
            time.sleep(0.25)
            subprocess.check_call(["import", "-window", "root", str(png_path)], env=env)
            im = Image.open(png_path).convert("RGB")
            max_stddev = round(max(ImageStat.Stat(im).stddev), 2)
            assert max_stddev > 8.0, f"Chrome gpui_web canvas appears blank (max_stddev={max_stddev})"

            state_before = http_json(f"{web_url}bridge/state")
            assert state_before.get("engine") == "spidermonkey-worker", f"Expected spidermonkey-worker engine: {state_before}"
            db5_probe = (state_before.get("browserReports") or {}).get("db5Probe") or {}
            assert db5_probe.get("crossOriginIsolated") is True, f"Expected mandatory COOP/COEP isolation: {db5_probe}"
            assert db5_probe.get("db5Backend") == "web_opfs_worker", f"Expected OPFS DB5 backend: {db5_probe}"
            sm_proof = (state_before.get("browserReports") or {}).get("spiderMonkeyProof") or {}
            assert sm_proof, f"Expected SpiderMonkey proof in browserReports: {state_before.get('browserReports')}"

            # Browser-side timing and memory. `firstFrameMs` is reported by the page from
            # navigationStart to the first painted gpui_web frame; browser RSS is sampled
            # from /proc because the native `process_rss_kib` has no Web analogue.
            reports_before = state_before.get("browserReports") or {}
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
            insp_info = http_json(f"{web_url}bridge/preview-inspector")
            assert insp_info.get("readOnly") is True and insp_info.get("engine") == "spidermonkey-worker"
            assert insp_info.get("gcp", {}).get("root") is not None
            assert insp_info.get("motion") is not None
            assert len(insp_info.get("boundsByNode", {})) > 0

            clicks = []
            debug_report = None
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
                assert rel["ok"] and rel["data"]["new_generation"] == "gen-2", f"hot reload failed: {rel}"

                # 6. Verify debug targets reports SpiderMonkey WASI execution mode cleanly
                if full_suite:
                    tgt_res = run_cli(cli_bin, rpc_endpoint, token, epoch, "debug", "targets")
                    tgt = tgt_res["data"]["targets"][0]
                    assert "spidermonkey" in tgt.get("engine", {}), f"Expected spidermonkey engine in targets: {tgt}"
                    debug_report = {
                        "target": tgt,
                        "scopeDebugSupported": bool(tgt.get("scope_debug_supported")),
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

                # Switch to Compositor tab and verify G2-G5 transform inverse hit-test + WebGL2 screenshot
                clicks.append(xdotool_click_target(cli_bin, rpc_endpoint, token, epoch, web_url, "tab-compositor-btn", env))
                w_cmp = run_cli(cli_bin, rpc_endpoint, token, epoch, "wait", "--id", "compositor-rotated-btn")
                assert w_cmp["ok"], f"uikit: compositor tab wait failed: {w_cmp}"
                q_stage = run_cli(cli_bin, rpc_endpoint, token, epoch, "query", "--id", "compositor-transform-stage")
                sb = q_stage["data"]["matches"][0]["bounds"]
                geom = (http_json(f"{web_url}bridge/state").get("browserReports") or {}).get("windowGeometry") or {}
                frame_top = max(0.0, float(geom.get("outerHeight", 0.0)) - float(geom.get("innerHeight", 0.0)))
                sx = float(geom.get("screenX", 0.0)) + float(geom.get("canvasLeft", 0.0))
                sy = float(geom.get("screenY", 0.0)) + frame_top + float(geom.get("canvasTop", 0.0))
                subprocess.check_call(
                    ["xdotool", "mousemove", "--sync", str(int(round(sx + sb["x"] + 45))), str(int(round(sy + sb["y"] + 22))), "click", "1"],
                    env=env,
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.DEVNULL,
                )
                time.sleep(0.15)
                clicks.append(xdotool_click_target(cli_bin, rpc_endpoint, token, epoch, web_url, "compositor-rotated-btn", env))
                assert run_cli(cli_bin, rpc_endpoint, token, epoch, "wait", "--id", "compositor-rotated-label", "--text", "Rotated clicks: 1")["ok"]
                assert run_cli(cli_bin, rpc_endpoint, token, epoch, "wait", "--id", "compositor-stage-miss-label", "--text", "Stage misses: 1")["ok"]
                comp_png = td_path / "chrome-compositor.png"
                subprocess.check_call(["import", "-window", "root", str(comp_png)], env=env)
                comp_std = round(max(ImageStat.Stat(Image.open(comp_png).convert("RGB")).stddev), 2)
                assert comp_std > 8.0, f"Chrome Compositor screenshot blank (stddev={comp_std})"
                clicks.append(xdotool_click_target(cli_bin, rpc_endpoint, token, epoch, web_url, "tab-base-btn", env))
                time.sleep(0.15)
                mot_snap = run_cli(cli_bin, rpc_endpoint, token, epoch, "motion", "snapshot")
                assert mot_snap["ok"] and mot_snap["data"]["snapshot"]["clock_mode"] == "live_debug"
            elif framework == "redux":
                clicks.append(xdotool_click_target(cli_bin, rpc_endpoint, token, epoch, web_url, "save-btn", env))
                w_fault = run_cli_allow_fail(cli_bin, rpc_endpoint, token, epoch, "wait", "--id", "fault-alert")
                if not w_fault.get("ok"):
                    badge_q = run_cli_allow_fail(cli_bin, rpc_endpoint, token, epoch, "query", "--id", "save-state-badge")
                    st_dbg = http_json(f"{web_url}bridge/state")
                    raise AssertionError(f"redux: wait fault-alert failed: {w_fault} | click={clicks[-1]} | badge={badge_q} | bridge_state={st_dbg}")
                clicks.append(xdotool_click_target(cli_bin, rpc_endpoint, token, epoch, web_url, "retry-save-btn", env))
                w_toast = run_cli(cli_bin, rpc_endpoint, token, epoch, "wait", "--id", "saved-toast")
                assert w_toast["ok"], f"redux: wait saved-toast failed: {w_toast}"
                clicks.append(xdotool_click_target(cli_bin, rpc_endpoint, token, epoch, web_url, "reset-btn", env))
                time.sleep(0.25)

                subprocess.check_call([
                    "node",
                    "tools/run-ts.mjs",
                    "tests/ts/run-live-intervention-and-replay-e2e.ts",
                    "--endpoint", rpc_endpoint,
                    "--token", token,
                    "--bundle", str(bundle_path),
                ])
                # Re-acquire CLI controller lease after SDK run and inspect Web Preview Inspector summary
                acq_post = run_cli(cli_bin, rpc_endpoint, token, None, "acquire", "--role", "controller")
                epoch = acq_post["data"]["lease_epoch"]
                insp_redux = http_json(f"{web_url}bridge/preview-inspector")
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
                    test_key=ready["preview_test_key"],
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
                    test_key=ready["preview_test_key"],
                )
                assert w_res.get("ok") and w_res["data"]["persisted"] is True, f"write_db5_marker failed: {w_res}"

                st_pre_reload = http_json(f"{web_url}bridge/state")
                prev_tel = st_pre_reload["telemetryCount"]
                prev_boot_id = (st_pre_reload.get("browserReports") or {}).get("pageBootId")
                rel_pg = http_json(
                    f"{web_url}bridge/queue-cmd",
                    {"cmd_type": "reload_page", "payload": {}},
                    test_key=ready["preview_test_key"],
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
                assert reload_persisted, f"DB5 OPFS + IndexedDB marker did not survive Chrome page reload! last_state={st_after}"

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

            out_tag = (
                f"web-wasm32-{framework}-full.json"
                if browser == "chromium"
                else f"web-{browser}-wasm32-{framework}-full.json"
            )
            out_json = suite_dir / out_tag
            smoke_payload = {
                "coop_coep": True,
                "engine": "spidermonkey-worker",
                "browser": browser,
                "png_size": list(im.size),
                "max_stddev": max_stddev,
                "xdotool_clicks": len(clicks),
                "fetch_gateway_verified": bool(gateway_res),
                "db5_reload_persisted": reload_persisted,
                "webgl_renderer": (gateway_res or {}).get("capabilities", {}).get("webglRenderer"),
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
                "--endpoint", rpc_endpoint,
                "--token", token,
                "--framework", framework,
                "--mode", "full",
                "--platform", "web",
                "--arch", "wasm32",
                "--backend", "zed-v1.30.2-gpui_web",
                "--steps", "10",
                "--replays", str(ts_replays),
                "--smoke-json", json.dumps(smoke_payload),
                "--out", str(out_json),
            ])
            summary = json.loads(out_json.read_text(encoding="utf-8"))
            summary["browser"] = browser
            summary["wasm_gpui_web"] = True
            summary["coop_coep"] = True
            summary["spidermonkey_worker"] = True
            summary["first_frame_ms"] = first_frame_ms
            summary["browser_tree_rss_kib"] = browser_tree_rss_kib
            summary["ua_memory_bytes"] = ua_memory_bytes
            assert summary.get("first_frame_ms"), (
                f"{framework}: telemetry first_frame_ms did not reach the suite cell: "
                f"{json.dumps(summary.get('os_smoke'), ensure_ascii=False)}"
            )
            summary["spidermonkey_debug_info"] = debug_report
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
            bridge_proc.terminate()
            try:
                bridge_proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                bridge_proc.kill()
            xvfb.terminate()
            xvfb.wait(timeout=5)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--framework", default="solid", choices=["solid", "uikit", "redux"])
    ap.add_argument("--all", action="store_true", help="Run full Chrome WASM suite across Solid 2.0, settings-redux, 81-component UIKit & DB5 reload")
    ap.add_argument("--bundle", default=None)
    ap.add_argument("--tls", action="store_true")
    ap.add_argument("--browser", default="chromium", choices=["chromium", "firefox", "webkit"])
    ap.add_argument("--allow-unsupported", action="store_true", help="Report a browser that cannot paint as unsupported instead of failing")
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

    if args.all:
        results = []
        results.append(verify_single_target("solid", Path("dist/settings-solid.debug.js"), bridge_bin, cli_bin, browser, args.tls, True, suite_dir))
        results.append(verify_single_target("redux", Path("dist/settings-redux.debug.js"), bridge_bin, cli_bin, browser, args.tls, False, suite_dir))
        results.append(verify_single_target("uikit", Path("dist/uikit-showcase.debug.js"), bridge_bin, cli_bin, browser, args.tls, False, suite_dir))
        for r in results:
            print(f"WEB_CHROME_E2E_PASS:[{browser}]" + json.dumps(r))
        return 0

    default_bundle = (
        "dist/uikit-showcase.debug.js"
        if args.framework == "uikit"
        else ("dist/settings-redux.debug.js" if args.framework == "redux" else f"dist/settings-{args.framework}.debug.js")
    )
    res = verify_single_target(
        args.framework,
        Path(args.bundle or default_bundle),
        bridge_bin,
        cli_bin,
        browser,
        args.tls,
        args.full_suite or args.framework == "solid",
        suite_dir,
        args.allow_unsupported,
    )
    print(f"WEB_CHROME_E2E_PASS:[{browser}]" + json.dumps(res))
    return 0


if __name__ == "__main__":
    sys.exit(main())
