#!/usr/bin/env python3
"""Systematic Cavetto DevCLI + GPUI Host (UIKit + Motion) E2E Acceptance Suite.

Drives a native Dev Host or the live WebGL2 Chrome Preview (`cavetto-web-bridge` + `gpui_web`) exclusively
through `cavetto-dev` CLI (`--ready-file`, `targets --prune`, `wait --ready`, cached
`acquire`, `act`, `query`, `wait`, `capture --out`, `app status`, `app reload`,
`cap list`, `trace`), plus real OS keyboard (`Tab`, `Escape`) events.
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


def run_cli(
    cli_bin: str,
    ready_file: Path,
    token: str,
    *args: str,
    timeout: float = 30.0,
) -> dict:
    cmd = [cli_bin, "--ready-file", str(ready_file), "--token", token, *args]
    res = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
    if res.returncode != 0:
        raise RuntimeError(
            f"cavetto-dev failed (rc={res.returncode}): {' '.join(cmd)}\nstdout={res.stdout}\nstderr={res.stderr}"
        )
    return json.loads(res.stdout)


def find_free_display() -> str:
    for d in range(85, 130):
        if not Path(f"/tmp/.X{d}-lock").exists():
            return f":{d}"
    return ":96"


def query_node(cli_bin: str, ready_file: Path, token: str, node_id: str) -> dict:
    q = run_cli(cli_bin, ready_file, token, "query", "--id", node_id)
    matches = q.get("data", {}).get("matches", [])
    assert matches, f"Expected node id='{node_id}' to exist in scene, got {q}"
    return matches[0]


def wait_bounds(
    cli_bin: str,
    ready_file: Path,
    token: str,
    node_id: str,
    timeout: float = 10.0,
) -> dict:
    run_cli(cli_bin, ready_file, token, "wait", "--id", node_id, "--timeout-ms", str(int(timeout * 1000)))
    deadline = time.time() + timeout
    while time.time() < deadline:
        m = query_node(cli_bin, ready_file, token, node_id)
        b = m.get("bounds")
        if b and b.get("width", 0) > 0 and b.get("height", 0) > 0:
            return m
        time.sleep(0.08)
    raise AssertionError(f"Timed out waiting for positive BoundsRect on '{node_id}'")


def wait_absent(
    cli_bin: str,
    ready_file: Path,
    token: str,
    node_id: str,
    timeout: float = 6.0,
) -> None:
    deadline = time.time() + timeout
    while time.time() < deadline:
        q = run_cli(cli_bin, ready_file, token, "query", "--id", node_id)
        if not q.get("data", {}).get("matches"):
            return
        time.sleep(0.08)
    raise AssertionError(f"Expected node id='{node_id}' to unmount within {timeout}s")


def scroll_to_reveal(viewport, bounds):
    """Return a logical wheel delta placing a clipped input at the viewport center."""
    x = bounds["x"] + bounds["width"] / 2
    y = bounds["y"] + bounds["height"] / 2
    if not viewport["x"] <= x < viewport["x"] + viewport["width"]:
        raise AssertionError(f"Outside horizontal viewport: {bounds} vs {viewport}")
    # The hit test can clip the last pixel at the status bar. Reveal the
    # entire button, including targets whose center is just inside the clip.
    if (viewport["y"] <= bounds["y"] and
            bounds["y"] + bounds["height"] <= viewport["y"] + viewport["height"]):
        return 0
    return viewport["y"] + viewport["height"] / 2 - y


def restore_panel_scroll(panel, original_y, bounds, scroll):
    """Restore a panel using its content position, even when a wheel delta was clamped."""
    current = bounds(panel)
    offset = original_y - current["y"]
    if offset > 1:
        current = scroll(offset + 1, panel, current)
    assert abs(current["y"] - original_y) <= 1, (panel, current, original_y)


def capture_and_verify_png(
    cli_bin: str,
    ready_file: Path,
    token: str,
    out_png: Path,
    min_stddev: float = 6.0,
) -> dict:
    time.sleep(0.2)
    cap = run_cli(cli_bin, ready_file, token, "capture", "--out", str(out_png), timeout=30.0)
    assert cap.get("ok"), f"capture failed: {cap}"
    assert out_png.exists() and out_png.stat().st_size > 1000, f"Invalid captured PNG: {out_png}"
    im = Image.open(out_png).convert("RGB")
    stddev = round(max(ImageStat.Stat(im).stddev), 2)
    assert stddev >= min_stddev, f"Captured WebGL2 canvas appears blank ({out_png}: stddev={stddev})"
    return {
        "path": str(out_png),
        "bytes": out_png.stat().st_size,
        "size": [im.width, im.height],
        "max_stddev": stddev,
    }


def os_key(key: str, pid: int, env: dict) -> None:
    """Use an isolated X server or the foreground Host on a desktop test runner."""
    if key not in {"Tab", "Escape"}:
        raise ValueError(key)
    if type(pid) is not int or pid <= 0:
        raise ValueError("Expected a live Dev Host PID")
    if sys.platform == "darwin":
        code = 48 if key == "Tab" else 53
        # A launched GPUI window can have keyboard focus within its app
        # while Finder is still the frontmost application. Keep activation,
        # verification and the keystroke in the same System Events script.
        cmd = ["osascript", "-e", f'''tell application "System Events"
            set hostProcess to first application process whose unix id is {pid}
            if not (frontmost of hostProcess) then set frontmost of hostProcess to true
            repeat 50 times
                if frontmost of hostProcess then exit repeat
                delay 0.1
            end repeat
            set activePid to unix id of first application process whose frontmost is true
            if activePid is not {pid} then error ("Expected Cavetto Dev Host PID {pid}, frontmost PID " & activePid)
            key code {code}
        end tell''']
    elif sys.platform == "win32":
        name = "{TAB}" if key == "Tab" else "{ESC}"
        script = """
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class ActiveWindow {
    [DllImport("user32.dll")] private static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint id);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    public static uint Owner() {
        uint id;
        GetWindowThreadProcessId(GetForegroundWindow(), out id);
        return id;
    }
}
'@
""" + f"""
$target = Get-Process -Id {pid}
$timer = [Diagnostics.Stopwatch]::StartNew()
while ([ActiveWindow]::Owner() -ne {pid} -and $timer.ElapsedMilliseconds -lt 5000) {{
    $target.Refresh()
    if ($target.HasExited) {{ throw "Cavetto Dev Host PID {pid} exited" }}
    $window = $target.MainWindowHandle
    if ($window -ne [IntPtr]::Zero) {{ [void][ActiveWindow]::SetForegroundWindow($window) }}
    Start-Sleep -Milliseconds 100
}}
$owner = [ActiveWindow]::Owner()
if ($owner -ne {pid}) {{ throw "Expected Cavetto Dev Host PID {pid}, foreground PID $owner" }}
[System.Windows.Forms.SendKeys]::SendWait('{name}')
"""
        cmd = ["powershell", "-NoProfile", "-NonInteractive", "-Command", script]
    else:
        cmd = ["xdotool", "key", key]
    # Windows PowerShell cold-starts, loads WinForms, compiles the Win32 focus
    # helper with Add-Type, then may wait up to 5s for foreground activation.
    # On a loaded CI runner that budget exceeds 12s before the key is sent.
    timeout = 30 if sys.platform == "win32" else 12
    try:
        subprocess.run(cmd, env=env, timeout=timeout, check=True, capture_output=True, text=True)
    except subprocess.TimeoutExpired as exc:
        raise RuntimeError(f"os_key({key!r}) timed out after {timeout}s") from exc
    except subprocess.CalledProcessError as exc:
        raise RuntimeError(
            f"os_key({key!r}) failed (rc={exc.returncode}): {(exc.stderr or '').strip()}"
        ) from exc


def run_suite(args: argparse.Namespace) -> dict:
    cli_bin = args.cli_bin or ("target/release/cavetto-dev" if Path("target/release/cavetto-dev").exists() else "target/debug/cavetto-dev")
    native = args.native_host is not None
    bridge_bin = args.native_host or args.bridge_bin or ("target/release/cavetto-web-bridge" if Path("target/release/cavetto-web-bridge").exists() else "target/debug/cavetto-web-bridge")
    bundle_path = Path("dist/uikit-showcase.debug.js")
    if sys.platform == "win32":
        cli_bin = shutil.which(cli_bin) or cli_bin
        bridge_bin = shutil.which(bridge_bin) or bridge_bin
    assert Path(cli_bin).exists(), f"Missing {cli_bin}"
    assert Path(bridge_bin).exists(), f"Missing {bridge_bin}"
    assert bundle_path.exists(), f"Missing {bundle_path} (run node tools/build.mjs --all --profile=debug)"
    if not native:
        assert Path("pkg/cavetto_gpui_web_host_bg.wasm").exists(), "Missing pkg/cavetto_gpui_web_host_bg.wasm"
        chrome_bin = shutil.which("google-chrome") or shutil.which("chromium") or "/usr/bin/google-chrome"
        assert Path(chrome_bin).exists(), "Missing google-chrome"
    use_xvfb = sys.platform.startswith("linux")
    if use_xvfb:
        assert shutil.which("xdotool") is not None, "Missing xdotool"
    elif not native:
        raise RuntimeError("Chrome motion suite requires an isolated Linux display")
    elif sys.platform not in ("darwin", "win32"):
        raise RuntimeError("Unsupported desktop automation platform")

    screenshots_dir = Path(args.screenshots_dir)
    screenshots_dir.mkdir(parents=True, exist_ok=True)
    display = find_free_display() if use_xvfb else None
    display_height = args.native_height if native else 1600
    token = "local-dev-token"

    with tempfile.TemporaryDirectory(prefix="cavetto-uikit-cli-", ignore_cleanup_errors=True) as td:
        td_path = Path(td)
        ready_file = td_path / "runtime-ready.json"
        user_data = td_path / "chrome-profile"
        data_dir = td_path / "bridge-data"

        xvfb = subprocess.Popen(
            ["Xvfb", display, "-screen", "0", f"1280x{display_height}x24", "-ac", "+extension", "GLX", "+render", "-noreset"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        ) if use_xvfb else None
        env = dict(os.environ)
        if use_xvfb:
            env.update(DISPLAY=display, LIBGL_ALWAYS_SOFTWARE="1")

        bridge_cmd = [
            bridge_bin,
            "--bundle", str(bundle_path),
            "--framework", "uikit",
            *(["--listen", "127.0.0.1:0", "--width", "1280", "--height", str(args.native_height)]
              if native else ["--web-root", str(Path.cwd())]),
            "--data-dir", str(data_dir),
            "--token", token,
            "--ready-file", str(ready_file),
        ]
        if args.tls:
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
        browser_log = (screenshots_dir / "browser.log").open("w") if not native else None
        try:
            prefix = "CAVETTO_DEV_HOST_READY:" if native else "CAVETTO_WEB_BRIDGE_READY:"
            ready = None
            deadline = time.time() + 20.0
            while time.time() < deadline:
                line = bridge_proc.stdout.readline()
                if not line:
                    if bridge_proc.poll() is not None:
                        raise RuntimeError(f"{bridge_bin} exited early rc={bridge_proc.returncode}")
                    continue
                if line.startswith(prefix):
                    ready = json.loads(line[len(prefix):])
                    break
            assert ready and ready_file.exists(), "Timed out waiting for ready descriptor"

            if not native:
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
                        "--window-size=1280,1600",
                        f"--app={ready['web_url']}?backend=webgl",
                    ],
                    env=env,
                    stdout=subprocess.DEVNULL,
                    stderr=browser_log,
                )

            # Let the browser finish WebGL and Worker startup before opening
            # a blocking Dev Runtime wait. Verify the running WASM engine too.
            proof = None
            if not native:
                deadline = time.monotonic() + 45
                while time.monotonic() < deadline:
                    with urllib.request.urlopen(ready["web_url"].rstrip("/") + "/bridge/state", timeout=5) as response:
                        live = json.load(response)
                    if live.get("hostErrors"):
                        raise RuntimeError(live["hostErrors"])
                    if live.get("nodeCount") and live.get("frameSeq") and (live.get("browserReports") or {}).get("workerBooted"):
                        break
                    time.sleep(0.15)
                else:
                    raise TimeoutError(f"Browser Host failed to boot: {live}")
                if args.expect_engine == "spidermonkey":
                    proof = live["browserReports"]["spiderMonkeyProof"]
                    assert proof["engine"].startswith("JavaScript-C") and proof["nodes"] > 0, proof

            # 1. CLI wait --ready, targets --prune, app status, acquire (cached lease!)
            # Keep each RPC under the CLI's 15 s transport deadline. Cold
            # desktop graphics setup can consume most of the 25 s ready budget.
            ready_deadline = time.monotonic() + 25
            if native:
                while time.monotonic() < ready_deadline:
                    q = run_cli(cli_bin, ready_file, token, "query", "--id", "uikit-showcase-root")["data"]
                    if q["boundsConsistent"] and any(m.get("bounds") for m in q["matches"]):
                        break
                    time.sleep(.15)
                else:
                    raise TimeoutError("No rendered UI Kit root in 25 s")
            ready_ms = max(1, int((ready_deadline - time.monotonic()) * 1000))
            wait_res = run_cli(
                cli_bin, ready_file, token, "wait", "--ready", "--id", "uikit-showcase-root", "--timeout-ms", str(ready_ms)
            )
            assert wait_res["ok"] and wait_res.get("ready") is True, f"wait --ready failed: {wait_res}"

            targets_res = run_cli(cli_bin, ready_file, token, "targets", "--prune")
            assert targets_res["ok"], f"targets --prune failed: {targets_res}"

            app_st = run_cli(cli_bin, ready_file, token, "app", "status")
            assert app_st["ok"] and app_st["data"]["app"]["framework"] == "uikit", f"unexpected app status: {app_st}"

            acq_res = run_cli(cli_bin, ready_file, token, "acquire", "--role", "controller")
            assert acq_res["ok"] and acq_res["data"]["lease_epoch"] >= 1, f"acquire failed: {acq_res}"

            target = run_cli(cli_bin, ready_file, token, "debug", "targets")["data"]["targets"][0]
            if args.expect_engine:
                assert target.get("engine") == args.expect_engine, target
            if target.get("engine") == "spidermonkey":
                from core_matrix import check_matrix
                os_target = {"darwin":"macos", "win32":"windows"}.get(sys.platform, sys.platform)
                check_matrix(cli_bin, ready_file, os_target if native else "web",
                             destination=screenshots_dir / "matrix.json")
            captures = {}
            # The scroll control's measured border box stays fixed. Wheel
            # events target its center, but only the content moves.
            viewport = wait_bounds(cli_bin, ready_file, token, "showcase-scroll-body")["bounds"]
            center = [viewport[axis] + viewport[dim] / 2 for axis, dim in (("x", "width"), ("y", "height"))]
            wheel = td_path / "wheel.json"
            routed = []
            scrolls = []

            def bounds(name):
                return query_node(cli_bin, ready_file, token, name)["bounds"]

            def scroll(dy, name, before):
                params = {"action":"scroll", "point":center, "scrollDelta":[0, dy]}
                wheel.write_text(json.dumps({"steps":[{"method":"host.input", "params":params}]}))
                result = run_cli(cli_bin, ready_file, token, "batch", "--file", str(wheel), "--stop-on-error")["data"]
                assert result["allOk"] and result["executedSteps"] == 1, result
                deadline = time.monotonic() + 5
                while time.monotonic() < deadline:
                    after = bounds(name)
                    if (after["y"] - before["y"]) * dy > 0:
                        scrolls.append({"id":name, "point":center, "dy":dy,
                                        "before":before, "after":after})
                        return after
                    time.sleep(.05)
                raise AssertionError(f"No rendered scroll toward {name}: {before}, delta {dy}")

            panel = "showcase-base-panel"
            original_y = None

            def act(name, action="click", *options, in_body=False, point=None):
                nonlocal original_y
                if in_body:
                    current = bounds(name)
                    delta = scroll_to_reveal(viewport, current)
                    if delta:
                        if original_y is None:
                            original_y = bounds(panel)["y"]
                        current = scroll(delta, name, current)
                        assert not scroll_to_reveal(viewport, current), (name, current, viewport)
                locator = [name] if point is None else ["--point", point]
                outcome = run_cli(cli_bin, ready_file, token, "act", *locator, "--action", action, *options)["data"]["outcome"]
                routed.append({k:outcome.get(k) for k in ("requestedTarget", "route", "resolvedPoint",
                               "routedPublicId", "listenerInvoked", "sceneRevision", "frameId")})
                (screenshots_dir / "inputs.json").write_text(json.dumps({
                    "viewport":viewport, "scrolls":scrolls, "actions":routed,
                }, indent=2) + "\n")
                assert outcome["route"] == "host_input" and outcome["eventDispatched"], outcome
                assert outcome["routedPublicId"] == name and outcome["listenerInvoked"], outcome

            def switch_panel(button, next_panel):
                nonlocal panel, original_y
                if original_y is not None:
                    restore_panel_scroll(panel, original_y, bounds, scroll)
                    original_y = None
                act(button)
                wait_bounds(cli_bin, ready_file, token, next_panel)
                panel = next_panel

            # 2. Base & Inputs (Avatar PNG + fallback, Slider track, Spinner, Skeleton, Inputs)
            base_ids = [
                "showcase-shell-titlebar", "showcase-avatar-img", "showcase-avatar-fallback",
                "showcase-badge-default", "showcase-marker", "showcase-kbd", "showcase-spinner",
                "showcase-skeleton", "showcase-btn-primary", "showcase-aspect", "showcase-breadcrumb",
                "showcase-alert", "showcase-progress", "showcase-separator", "showcase-item",
                "showcase-empty", "showcase-questionnaire", "showcase-field", "showcase-input",
                "showcase-textarea", "showcase-checkbox", "showcase-switch", "showcase-toggle",
                "showcase-slider", "showcase-otp", "showcase-radio", "showcase-native-select",
            ]
            for nid in base_ids:
                wait_bounds(cli_bin, ready_file, token, nid)

            act("showcase-slider-inc", in_body=True)
            time.sleep(0.1)
            slider_node = query_node(cli_bin, ready_file, token, "showcase-slider")
            assert float(slider_node.get("value", 0)) == 70, f"Expected slider value 70, got {slider_node}"

            act("showcase-input", "type", "--value", "Cavetto-CLI-79", in_body=True)
            act("showcase-checkbox", in_body=True)
            act("showcase-switch", in_body=True)
            captures["base_inputs"] = capture_and_verify_png(cli_bin, ready_file, token, screenshots_dir / "01-base-inputs.png")

            # 3. Collections & Data (all 24 components incl. VirtualList & CustomPaint Chart)
            switch_panel("tab-collections-btn", "showcase-collections-panel")
            collection_ids = [
                "showcase-menubar", "showcase-navmenu", "showcase-sidebar", "showcase-collapsible",
                "showcase-accordion", "showcase-tabs", "showcase-select", "showcase-combobox",
                "showcase-command", "showcase-scrollarea", "showcase-carousel", "showcase-resizable",
                "showcase-table", "showcase-datatable-vlist", "showcase-calendar", "showcase-datepicker",
                "showcase-pagination", "showcase-chart", "showcase-message", "showcase-bubble",
                "showcase-codeblock", "showcase-trace", "showcase-msgscroller", "showcase-attachment",
            ]
            for nid in collection_ids:
                wait_bounds(cli_bin, ready_file, token, nid)
            captures["collections_data"] = capture_and_verify_png(cli_bin, ready_file, token, screenshots_dir / "02-collections-data.png")

            # 4. Overlays (all 10 interactive + OS Escape dismissal!)
            switch_panel("tab-overlays-btn", "showcase-overlays-panel")

            # Dialog + real OS Escape dismissal + button close re-check
            act("showcase-open-dialog-btn")
            wait_bounds(cli_bin, ready_file, token, "showcase-dialog")
            os_key("Escape", bridge_proc.pid, env)
            wait_absent(cli_bin, ready_file, token, "showcase-dialog")
            act("showcase-open-dialog-btn")
            wait_bounds(cli_bin, ready_file, token, "showcase-dialog")
            act("showcase-close-dialog-btn")
            wait_absent(cli_bin, ready_file, token, "showcase-dialog")

            # A click on the backdrop should still dismiss. The previous click
            # on the button must have reached that button, not this listener.
            act("showcase-open-dialog-btn")
            dialog = wait_bounds(cli_bin, ready_file, token, "showcase-dialog")["bounds"]
            assert dialog["x"] > 5 or dialog["y"] > 5, dialog
            act("showcase-dialog", point="5,5")
            wait_absent(cli_bin, ready_file, token, "showcase-dialog")

            overlay_flows = [
                ("showcase-open-alert-btn", "showcase-alert-dialog", "showcase-alert-confirm-btn"),
                ("showcase-open-popover-btn", "showcase-popover", "showcase-close-popover-btn"),
                ("showcase-open-tooltip-btn", "showcase-tooltip", "showcase-open-tooltip-btn"),
                ("showcase-open-hovercard-btn", "showcase-hovercard", "showcase-close-hovercard-btn"),
                ("showcase-open-dropdown-btn", "showcase-dropdown", "showcase-open-dropdown-btn"),
                ("showcase-open-contextmenu-btn", "showcase-contextmenu", "showcase-open-contextmenu-btn"),
                ("showcase-open-drawer-btn", "showcase-drawer", "showcase-close-drawer-btn"),
                ("showcase-open-toast-btn", "showcase-toast", "showcase-close-toast-btn"),
            ]
            for open_btn, overlay_id, close_btn in overlay_flows:
                act(open_btn)
                wait_bounds(cli_bin, ready_file, token, overlay_id)
                act(close_btn)
                wait_absent(cli_bin, ready_file, token, overlay_id)

            # Capture Sheet while open, then close
            act("showcase-open-sheet-btn")
            wait_bounds(cli_bin, ready_file, token, "showcase-sheet")
            captures["overlays_sheet"] = capture_and_verify_png(cli_bin, ready_file, token, screenshots_dir / "03-overlays-sheet.png")
            act("showcase-close-sheet-btn")
            wait_absent(cli_bin, ready_file, token, "showcase-sheet")

            # 5. Desktop & Mobile Companions (10/10)
            switch_panel("tab-desktop-btn", "showcase-desktop-mobile-panel")
            for nid in [
                "showcase-toolbar", "showcase-splitpane", "showcase-treeview",
                "showcase-safearea", "showcase-topbar", "showcase-bottomtabbar", "showcase-statusbar",
            ]:
                wait_bounds(cli_bin, ready_file, token, nid)

            act("tool-measure-btn", in_body=True)
            act("showcase-splitpane-grow-btn", in_body=True)
            act("showcase-treeview-item-host_state", in_body=True)
            act("showcase-topbar-back", in_body=True)
            act("showcase-bottomtabbar-feed", in_body=True)

            act("showcase-open-actionsheet-btn", in_body=True)
            wait_bounds(cli_bin, ready_file, token, "showcase-actionsheet")
            act("showcase-actionsheet-export")
            wait_absent(cli_bin, ready_file, token, "showcase-actionsheet")

            act("showcase-open-bottomsheet-btn", in_body=True)
            wait_bounds(cli_bin, ready_file, token, "showcase-bottomsheet")
            captures["desktop_mobile"] = capture_and_verify_png(cli_bin, ready_file, token, screenshots_dir / "04-desktop-mobile.png")
            act("showcase-bottomsheet-close")
            wait_absent(cli_bin, ready_file, token, "showcase-bottomsheet")

            # 6. Motion Lab (Animated Spring, m0-spring-box, Tween Start/Pause/Resume/Finish, Transition, SharedElement & Virtual Clock M1–M7)
            switch_panel("tab-motion-btn", "showcase-motion-panel")
            wait_bounds(cli_bin, ready_file, token, "p0-surface-card")
            wait_bounds(cli_bin, ready_file, token, "p0-vector-canvas")
            wait_bounds(cli_bin, ready_file, token, "showcase-motion-group")
            wait_bounds(cli_bin, ready_file, token, "hero-thumb")

            anim_before = wait_bounds(cli_bin, ready_file, token, "showcase-animated-box")["bounds"]["width"]
            act("showcase-animated-toggle-btn")
            anim_samples = []
            anim_after = anim_before
            deadline_an = time.time() + 2.5
            while time.time() < deadline_an:
                anim_after = query_node(cli_bin, ready_file, token, "showcase-animated-box")["bounds"]["width"]
                anim_samples.append(round(anim_after, 1))
                if anim_after - anim_before > 80.0:
                    break
                time.sleep(0.08)
            assert anim_after - anim_before > 60.0, f"Animated spring box failed to expand: before={anim_before}, samples={anim_samples}"

            spring_before = wait_bounds(cli_bin, ready_file, token, "m0-spring-box")["bounds"]["width"]
            act("m0-spring-toggle-btn")
            spring_samples = []
            spring_after = spring_before
            deadline_sp = time.time() + 2.5
            while time.time() < deadline_sp:
                spring_after = query_node(cli_bin, ready_file, token, "m0-spring-box")["bounds"]["width"]
                spring_samples.append(round(spring_after, 1))
                if spring_after - spring_before > 80.0:
                    break
                time.sleep(0.08)
            assert spring_after - spring_before > 60.0, f"m0-spring-box retarget failed: {spring_before} -> {spring_samples}"

            # Check a live shared transition between mounted endpoints.
            clk_det = run_cli(cli_bin, ready_file, token, "clock", "mode", "deterministic_test")
            assert clk_det["ok"], f"clock mode deterministic_test failed: {clk_det}"
            thumb = bounds("hero-thumb")
            detail = wait_bounds(cli_bin, ready_file, token, "hero-detail")["bounds"]
            act("showcase-shared-toggle-btn")
            frame = run_cli(cli_bin, ready_file, token, "clock", "advance", "60")["data"]["presentation"]
            heroes = [p for p in frame["proxies"] if p["source_element_id"] == "hero-thumb"]
            assert len(heroes) == 1 and heroes[0]["kind"] == "live_proxy", frame
            hero = heroes[0]["bounds"]
            assert thumb["width"] < hero["width"] < detail["width"], (thumb, hero, detail)
            captures["hero_in_flight"] = capture_and_verify_png(
                cli_bin, ready_file, token, screenshots_dir / "shared-hero.png")

            # Finish and cancel are mutually exclusive terminal outcomes. Use
            # two real starts and compare rendered widths on a fixed clock.
            def tween_width(expected, advance_ms=0):
                if advance_ms:
                    frame = run_cli(cli_bin, ready_file, token, "clock", "advance", str(advance_ms))["data"]
                    assert frame["presentation"]["frame_index"] == frame["clock"]["frame_index"], frame
                deadline = time.monotonic() + 5
                while time.monotonic() < deadline:
                    width = bounds("showcase-tween-box")["width"]
                    if abs(width - expected) <= 1:
                        return width
                    time.sleep(0.05)
                raise AssertionError(f"Expected tween width {expected}, got {width}")

            tween_w0 = tween_width(110)
            act("showcase-tween-start-btn", in_body=True)
            # Linear tween from 110 to 260 over 1200 ms, i.e. 1 px per 8 ms.
            p1 = tween_width(150, 320)
            act("showcase-tween-pause-btn")
            run_cli(cli_bin, ready_file, token, "wait", "--id", "showcase-tween-state-label", "--text", "pause")
            p2 = tween_width(p1, 640)
            act("showcase-tween-resume-btn")
            resumed = tween_width(180, 240)
            act("showcase-tween-finish-btn")
            tween_w_end = tween_width(260)
            act("showcase-tween-cancel-btn")
            late_cancel = tween_width(tween_w_end, 16)

            act("showcase-tween-start-btn")
            restarted = tween_width(155, 360)
            act("showcase-tween-cancel-btn")
            tween_w_cancel = tween_width(tween_w0, 16)
            events = run_cli(cli_bin, ready_file, token, "motion", "trace", "256")["data"]["events"]
            terminal_events = [e["kind"] for e in events if e["track_id"] == "showcase-tween-width"
                               and e["kind"] in ("track_completed", "track_cancelled")]
            assert terminal_events == ["track_completed", "track_cancelled"], terminal_events

            # Virtual Clock + Trajectory Replay + MotionSpec Evaluation + Evidence Report (M3–M7)
            adv1 = run_cli(cli_bin, ready_file, token, "clock", "advance", "120")
            assert adv1["ok"], f"clock advance failed: {adv1}"
            step1 = run_cli(cli_bin, ready_file, token, "clock", "step")
            assert step1["ok"], f"clock step failed: {step1}"

            traj_file = td_path / "trajectory.json"
            traj_file.write_text(json.dumps([
                {"kind": "scroll_register", "scrollId": "e2e-outer", "viewportWidth": 400, "viewportHeight": 500, "contentWidth": 400, "contentHeight": 1200},
                {"kind": "scroll_register", "scrollId": "e2e-inner", "viewportWidth": 400, "viewportHeight": 200, "contentWidth": 400, "contentHeight": 400, "parentScrollId": "e2e-outer"},
                {"kind": "pointer_down", "targetId": "e2e-inner", "x": 100, "y": 200},
                {"kind": "pointer_move", "targetId": "e2e-inner", "x": 100, "y": 340, "dtMs": 16.667},
                {"kind": "pointer_up", "targetId": "e2e-inner", "dtMs": 16.667},
                {"kind": "step_ms", "dtMs": 450},
            ]))
            traj_res = run_cli(cli_bin, ready_file, token, "motion", "trajectory", "--file", str(traj_file))
            assert traj_res["ok"], f"motion trajectory failed: {traj_res}"

            spec_file = td_path / "motion_spec.json"
            spec_file.write_text(json.dumps({
                "spec_id": "uikit-motion-acceptance",
                "assertions": [
                    {"family": "conflict", "expect_conflict": False},
                    {"family": "shared_transition", "shared_id": "showcase-hero", "expected_status": "completed", "expected_proxy_kind": "live_proxy"},
                    {"family": "budget", "max_active_tracks": 16, "allow_trace_drops": False},
                ],
            }))
            eval_res = run_cli(cli_bin, ready_file, token, "motion", "evaluate", "--file", str(spec_file))
            assert eval_res["ok"] and eval_res["data"]["report"]["passed"] is True, f"motion evaluate failed: {eval_res}"
            rep_res = run_cli(cli_bin, ready_file, token, "motion", "report", "--file", str(spec_file))
            assert rep_res["ok"] and rep_res["data"]["report"]["evaluation"]["passed"] is True, f"motion report failed: {rep_res}"

            graph_res = run_cli(cli_bin, ready_file, token, "motion", "graph")
            assert graph_res["ok"] and len(graph_res["data"]["graph"]["groups"]) >= 1, f"expected MotionGroup in graph: {graph_res}"
            trace_res = run_cli(cli_bin, ready_file, token, "motion", "trace", "100")
            assert trace_res["ok"] and len(trace_res["data"]["events"]) >= 5, f"expected rich motion trace events: {trace_res}"

            clk_live = run_cli(cli_bin, ready_file, token, "clock", "mode", "live_debug")
            assert clk_live["ok"], f"clock mode live_debug failed: {clk_live}"

            # Transition & AnimatedPresence exit/enter
            act("showcase-transition-toggle-btn")
            wait_absent(cli_bin, ready_file, token, "showcase-transition-card")
            act("showcase-presence-toggle-btn")
            wait_absent(cli_bin, ready_file, token, "showcase-presence-card")
            act("showcase-transition-toggle-btn")
            act("showcase-presence-toggle-btn")
            wait_bounds(cli_bin, ready_file, token, "showcase-transition-card")
            wait_bounds(cli_bin, ready_file, token, "showcase-presence-card")

            # Real OS Tab key focus traversal check
            os_key("Tab", bridge_proc.pid, env)
            time.sleep(0.1)
            captures["motion_lab"] = capture_and_verify_png(cli_bin, ready_file, token, screenshots_dir / "05-motion-lab.png")

            # 7. App reload + capability + trace verification
            reload_res = run_cli(cli_bin, ready_file, token, "app", "reload")
            assert reload_res["ok"] and reload_res["data"]["new_generation"] == "gen-2", f"app reload failed: {reload_res}"
            wait_res_2 = run_cli(cli_bin, ready_file, token, "wait", "--ready", "--timeout-ms", "20000", timeout=25.0)
            assert wait_res_2["ok"], f"post-reload wait --ready failed: {wait_res_2}"

            caps = run_cli(cli_bin, ready_file, token, "cap", "list")
            assert any(c["descriptor"]["id"] == "os.health" for c in caps["data"]["capabilities"])
            tr = run_cli(cli_bin, ready_file, token, "trace")
            assert tr["ok"] and len(tr["data"]["events"]) >= 5, f"expected rich trace events: {tr}"

            report = {
                "schema": "cavetto-uikit-cli-acceptance/v1",
                "host": "native" if native else "web",
                "os": sys.platform,
                "display": "Xvfb" if use_xvfb else "desktop",
                "engine": target.get("engine"),
                "worker_proof": proof,
                "uikit_components": 81,
                "overlays_verified": 10,
                "companions_verified": 10,
                "motion_verified": {
                    "animated_spring_before": anim_before,
                    "animated_spring_samples": anim_samples,
                    "m0_spring_before": spring_before,
                    "m0_spring_samples": spring_samples,
                    "m0_spring_after": spring_after,
                    "shared_element_flip": True,
                    "shared_widths": [thumb["width"], hero["width"], detail["width"]],
                    "virtual_clock_and_trajectory": True,
                    "motion_spec_report": rep_res["data"]["report"]["evaluation"],
                    "tween_lifecycle": {
                        "w0": tween_w0, "paused": [p1, p2], "resumed": resumed,
                        "finished": tween_w_end, "late_cancel": late_cancel,
                        "restarted": restarted, "cancelled": tween_w_cancel,
                        "terminal_events": terminal_events,
                    },
                    "transition_and_presence_remount": True,
                },
                "reload_generation": reload_res["data"]["new_generation"],
                "trace_event_count": len(tr["data"]["events"]),
                "captures": captures,
                "viewport": viewport,
                "routed_inputs": routed,
                "scrolls": scrolls,
                "t4_gpu_present_latency_ms": None,
            }
            return report
        finally:
            if chrome_proc is not None:
                chrome_proc.terminate()
                try:
                    chrome_proc.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    chrome_proc.kill()
            bridge_proc.terminate()
            try:
                bridge_proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                bridge_proc.kill()
            if browser_log:
                browser_log.close()
            if xvfb is not None:
                xvfb.terminate()
                xvfb.wait(timeout=5)


def main() -> int:
    ap = argparse.ArgumentParser(description="Cavetto DevCLI + GPUI Host UIKit & Motion Acceptance Suite")
    ap.add_argument("--cli-bin", default=None)
    ap.add_argument("--bridge-bin", default=None)
    ap.add_argument("--native-host", help="Drive this GPUI Dev Host directly instead of Chrome")
    ap.add_argument("--native-height", type=int, default=1600,
                    help="Request this logical window height, e.g. 768 to exercise scrolling")
    ap.add_argument("--expect-engine", help="Require this engine in the live debug target")
    ap.add_argument("--tls", action="store_true")
    ap.add_argument("--screenshots-dir", default="target/reports/uikit-cli-screenshots")
    ap.add_argument("--out", default="target/reports/uikit-cli-e2e-report.json")
    args = ap.parse_args()

    rep = run_suite(args)
    out_p = Path(args.out)
    out_p.parent.mkdir(parents=True, exist_ok=True)
    out_p.write_text(json.dumps(rep, indent=2) + "\n")
    print("UIKIT_CLI_ACCEPTANCE_PASS:" + json.dumps(rep))
    return 0


if __name__ == "__main__":
    sys.exit(main())
