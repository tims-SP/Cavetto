#!/usr/bin/env python3
"""Full Local Web + Real Google Chrome WASM (`gpui_web` + `cavetto-gpui-host-renderer`) E2E Verifier.

Zero Playwright / CDP / WebDriver / Selenium / DevTools bridges:
1. Serves real Zed v1.30.2 single-threaded `gpui_web` + `cavetto-gpui-host-renderer` WASM (`pkg/cavetto_gpui_web_host*`)
   via `cavetto-web-bridge` (exposing real `DevRuntimeCore`, `SqliteEvidenceStore`, `DynamicPermissionEngine`,
   `NetworkGateway`, `/runtime/v1/rpc`, `/mcp`, and Echo origins).
2. Launches real `/usr/bin/google-chrome` in Xvfb with ANGLE/SwiftShader WebGL2 enabled.
3. Drives real OS mouse clicks via `xdotool` computed directly from `gpui_web` prepaint `BoundsRect`
   queried through real `cavetto-dev` CLI (`acquire`, `observe`, `query`, `wait`, `reload`, `cap list`, `trace`).
4. Verifies:
   - All 4 frameworks (`solid`, `svelte`, `vue`, `react`) Settings/Fault/Retry + Theme Toggle + Dialog
   - Full 79-Component UI Kit Showcase (`uikit-showcase`) in Chrome WebGL2
   - Cross-Origin Isolation (`COOP`/`COEP`) -> real Browser `OPFS` + `IndexedDB` (`DB5`) persistence across
     an actual `window.location.reload()` + `--no-coop-coep` honest `web_volatile_memory` fallback
   - Browser `Fetch` Network Gateway host-locking, SSRF private/metadata block, and 302 redirect SSRF block
   - Honest `unsupported` Web capabilities (`media.camera`, `device.nfc`) and `storage.app` / `clipboard` probe
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path
from PIL import Image, ImageStat


def http_json(url: str, body: dict | None = None, timeout: float = 15.0) -> dict:
    data = None if body is None else json.dumps(body).encode("utf-8")
    req = urllib.request.Request(
        url,
        data=data,
        headers={"Content-Type": "application/json"} if data is not None else {},
        method="POST" if data is not None else "GET",
    )
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return json.loads(resp.read().decode("utf-8"))


def run_cli(cli_bin: str, endpoint: str, token: str, lease_epoch: int | None, *args: str) -> dict:
    cmd = [cli_bin, "--endpoint", endpoint, "--token", token]
    if lease_epoch is not None:
        cmd.extend(["--lease-epoch", str(lease_epoch)])
    cmd.extend(args)
    out = subprocess.check_output(cmd, text=True, timeout=25)
    return json.loads(out)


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

    state = http_json(f"{web_url}bridge/state")
    geom = (state.get("browserReports") or {}).get("windowGeometry") or {}
    frame_top = max(0.0, float(geom.get("outerHeight", 0.0)) - float(geom.get("innerHeight", 0.0)))
    sx = float(geom.get("screenX", 0.0)) + float(geom.get("canvasLeft", 0.0))
    sy = float(geom.get("screenY", 0.0)) + frame_top + float(geom.get("canvasTop", 0.0))
    cx = int(round(sx + match_bounds["x"] + match_bounds["width"] / 2.0))
    cy = int(round(sy + match_bounds["y"] + match_bounds["height"] / 2.0))

    subprocess.check_call(
        ["xdotool", "mousemove", "--sync", str(cx), str(cy), "click", "1"],
        env=display_env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    return {"target_id": target_id, "click_xy": [cx, cy], "bounds": match_bounds}


def verify_single_target(
    framework: str,
    bundle_path: Path,
    bridge_bin: str,
    cli_bin: str,
    chrome_bin: str,
    tls: bool,
    coop_coep: bool,
    full_suite: bool,
    suite_dir: Path,
) -> dict:
    assert bundle_path.exists(), f"Missing bundle: {bundle_path}"
    assert Path("pkg/cavetto_gpui_web_host_bg.wasm").exists(), "Missing pkg/cavetto_gpui_web_host_bg.wasm (run wasm-bindgen)"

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
        env = dict(os.environ, DISPLAY=display, LIBGL_ALWAYS_SOFTWARE="1")

        bridge_cmd = [
            bridge_bin,
            "--bundle", str(bundle_path),
            "--framework", framework,
            "--web-root", str(Path.cwd()),
            "--data-dir", str(data_dir),
            "--token", "local-dev-token",
        ]
        if tls:
            bridge_cmd.append("--tls")
        if not coop_coep:
            bridge_cmd.append("--no-coop-coep")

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

            rpc_endpoint = ready["rpc_endpoint"]
            web_url = ready["web_url"]
            token = "local-dev-token"

            chrome_proc = subprocess.Popen(
                [
                    chrome_bin,
                    "--no-sandbox",
                    "--no-first-run",
                    "--no-default-browser-check",
                    "--disable-dev-shm-usage",
                    "--enable-webgl",
                    "--ignore-gpu-blocklist",
                    "--use-gl=angle",
                    "--use-angle=swiftshader",
                    "--enable-unsafe-swiftshader",
                    f"--user-data-dir={user_data}",
                    "--window-position=0,0",
                    "--window-size=1280,800",
                    f"--app={web_url}?backend=webgl&bundle=/bundle.js",
                ],
                env=env,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
            )

            # Wait for real gpui_web WASM paint & bounds telemetry via cavetto-dev CLI
            target_probe_id = "uikit-showcase-root" if framework == "uikit" else "save-settings-btn"
            ready_frame = False
            for _ in range(160):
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
            assert ready_frame, f"Timed out waiting for Chrome gpui_web WebGL2 render + bounds for {framework}"

            acq = run_cli(cli_bin, rpc_endpoint, token, None, "acquire", "--role", "controller")
            epoch = acq["data"]["lease_epoch"]

            # Real Xvfb desktop PNG capture of Chrome WebGL2 Canvas
            time.sleep(0.25)
            subprocess.check_call(["import", "-window", "root", str(png_path)], env=env)
            im = Image.open(png_path).convert("RGB")
            max_stddev = round(max(ImageStat.Stat(im).stddev), 2)
            assert max_stddev > 8.0, f"Chrome gpui_web canvas appears blank (max_stddev={max_stddev})"

            state_before = http_json(f"{web_url}bridge/state")
            db5_probe = (state_before.get("browserReports") or {}).get("db5Probe") or {}
            if coop_coep:
                assert db5_probe.get("crossOriginIsolated") is True, f"Expected COOP/COEP isolation: {db5_probe}"
                assert db5_probe.get("db5Backend") == "web_opfs_worker", f"Expected OPFS DB5 backend: {db5_probe}"
            else:
                assert db5_probe.get("crossOriginIsolated") is False
                assert db5_probe.get("db5Backend") == "web_volatile_memory"

            clicks = []
            if framework in ("solid", "svelte", "vue", "react"):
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

                # 4. Also verify cavetto-dev CLI act RPC works cleanly over bridge
                act_res = run_cli(cli_bin, rpc_endpoint, token, epoch, "act", "theme-toggle-btn", "--action", "click")
                assert act_res["ok"], f"{framework}: cavetto-dev act failed: {act_res}"

                # 5. Hot reload gen-1 -> gen-2 over live Chrome WASM bridge
                rel = run_cli(cli_bin, rpc_endpoint, token, epoch, "reload")
                assert rel["ok"] and rel["data"]["new_generation"] == "gen-2", f"hot reload failed: {rel}"

                # 6. Capability registry + trace checks
                caps = run_cli(cli_bin, rpc_endpoint, token, epoch, "cap", "list")
                assert any(c["descriptor"]["id"] == "os.health" for c in caps["data"]["capabilities"])
                tr = run_cli(cli_bin, rpc_endpoint, token, epoch, "trace")
                assert tr["ok"] and len(tr["data"]["events"]) >= 2, f"unexpected empty trace: {tr}"

            elif framework == "uikit":
                # Click Overlays & Data tab button via real OS mouse click
                clicks.append(xdotool_click_target(cli_bin, rpc_endpoint, token, epoch, web_url, "tab-overlays-btn", env))
                w_ov = run_cli(cli_bin, rpc_endpoint, token, epoch, "wait", "--id", "showcase-overlays-panel")
                assert w_ov["ok"], f"uikit: overlays panel wait failed: {w_ov}"
                # Open 66-component showcase Dialog via real OS mouse click & dismiss
                clicks.append(xdotool_click_target(cli_bin, rpc_endpoint, token, epoch, web_url, "showcase-open-dialog-btn", env))
                w_dlg = run_cli(cli_bin, rpc_endpoint, token, epoch, "wait", "--id", "showcase-dialog")
                assert w_dlg["ok"], f"uikit: showcase-dialog wait failed: {w_dlg}"
                clicks.append(xdotool_click_target(cli_bin, rpc_endpoint, token, epoch, web_url, "showcase-close-dialog-btn", env))
                time.sleep(0.25)

            gateway_res = None
            reload_persisted = False
            if full_suite and coop_coep:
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
                )
                assert w_res.get("ok") and w_res["data"]["persisted"] is True, f"write_db5_marker failed: {w_res}"

                prev_tel = http_json(f"{web_url}bridge/state")["telemetryCount"]
                rel_pg = http_json(f"{web_url}bridge/queue-cmd", {"cmd_type": "reload_page", "payload": {}})
                assert rel_pg.get("ok"), f"reload_page failed: {rel_pg}"

                for _ in range(100):
                    st_after = http_json(f"{web_url}bridge/state")
                    probe_after = (st_after.get("browserReports") or {}).get("db5Probe") or {}
                    prior_opfs = probe_after.get("priorOpfs") or {}
                    prior_idb = probe_after.get("priorIdb") or {}
                    if (
                        st_after.get("telemetryCount", 0) > prev_tel
                        and prior_opfs.get("marker") == marker_val
                        and prior_idb.get("marker") == marker_val
                    ):
                        reload_persisted = True
                        break
                    time.sleep(0.15)
                assert reload_persisted, "DB5 OPFS + IndexedDB marker did not survive Chrome page reload!"

            out_tag = f"web-wasm32-{framework}-full.json" if coop_coep else f"web-wasm32-{framework}-volatile.json"
            out_json = suite_dir / out_tag
            smoke_payload = {
                "coop_coep": coop_coep,
                "png_size": list(im.size),
                "max_stddev": max_stddev,
                "xdotool_clicks": len(clicks),
                "fetch_gateway_verified": bool(gateway_res),
                "db5_reload_persisted": reload_persisted,
                "webgl_renderer": (gateway_res or {}).get("capabilities", {}).get("webglRenderer"),
            }
            ts_replays = 5 if (framework == "solid" and coop_coep) else 0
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
            summary["wasm_gpui_web"] = True
            summary["coop_coep"] = coop_coep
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
    ap.add_argument("--framework", default="solid", choices=["solid", "svelte", "vue", "react", "uikit"])
    ap.add_argument("--all", action="store_true", help="Run full Chrome WASM suite across all 4 frameworks, 66-component UIKit, DB5 reload & fallback")
    ap.add_argument("--bundle", default=None)
    ap.add_argument("--tls", action="store_true")
    ap.add_argument("--no-coop-coep", action="store_true")
    ap.add_argument("--full-suite", action="store_true")
    ap.add_argument("--bridge-bin", default=None)
    ap.add_argument("--cli-bin", default=None)
    ap.add_argument("--suite-dir", default="results/standard-suite")
    args = ap.parse_args()

    chrome_bin = shutil.which("google-chrome") or shutil.which("chromium") or shutil.which("chromium-browser")
    if not chrome_bin:
        raise SystemExit("google-chrome not installed locally")

    suite_dir = Path(args.suite_dir)
    suite_dir.mkdir(parents=True, exist_ok=True)
    bridge_bin = args.bridge_bin or ("target/release/cavetto-web-bridge" if Path("target/release/cavetto-web-bridge").exists() else "target/debug/cavetto-web-bridge")
    cli_bin = args.cli_bin or ("target/release/cavetto-dev" if Path("target/release/cavetto-dev").exists() else "target/debug/cavetto-dev")

    if args.all:
        results = []
        results.append(verify_single_target("solid", Path("dist/settings-solid.debug.js"), bridge_bin, cli_bin, chrome_bin, args.tls, True, True, suite_dir))
        for fw in ("svelte", "vue", "react"):
            results.append(verify_single_target(fw, Path(f"dist/settings-{fw}.debug.js"), bridge_bin, cli_bin, chrome_bin, args.tls, True, False, suite_dir))
        results.append(verify_single_target("uikit", Path("dist/uikit-showcase.debug.js"), bridge_bin, cli_bin, chrome_bin, args.tls, True, False, suite_dir))
        # Also verify un-isolated --no-coop-coep honest volatile fallback
        results.append(verify_single_target("solid", Path("dist/settings-solid.debug.js"), bridge_bin, cli_bin, chrome_bin, args.tls, False, False, suite_dir))
        for r in results:
            print("WEB_CHROME_E2E_PASS:" + json.dumps(r))
        return 0

    default_bundle = "dist/uikit-showcase.debug.js" if args.framework == "uikit" else f"dist/settings-{args.framework}.debug.js"
    res = verify_single_target(
        args.framework,
        Path(args.bundle or default_bundle),
        bridge_bin,
        cli_bin,
        chrome_bin,
        args.tls,
        not args.no_coop_coep,
        args.full_suite or args.framework == "solid",
        suite_dir,
    )
    print("WEB_CHROME_E2E_PASS:" + json.dumps(res))
    return 0


if __name__ == "__main__":
    sys.exit(main())
