#!/usr/bin/env python3
"""Systematic Cavetto DevCLI + Rune Host (UIKit + Motion) E2E Acceptance Suite.

Drives a native Dev Host or the live Rune Chrome Preview (`cavetto-web-bridge` + `cavetto-rune-web-host`) exclusively
through `cavetto-dev` CLI (`--ready-file`, `targets --prune`, `wait --ready`, cached
`acquire`, `act`, `query`, `wait`, `capture --out`, `app status`, `app reload`,
`cap list`, `trace`), plus OS keyboard events and X11 pointer presses.
"""

import argparse
import hashlib
from contextlib import ExitStack
import json
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path
from PIL import Image, ImageStat

if __package__:
    from .dev_credentials import control_env, control_failure
    from .uikit_anchors import run_anchors
    from .uikit_remount import check_action_frames, check_missing, check_sources, controller_args, run_remount
    from .uikit_viewport import (
        BASE_CONTROLS, DATA_CONTROLS, DEVICE_CONTROLS, PICKERS, Body, calendar_day, chart_pixels,
        pending_paint, picker_targets, separator_pixels, uikit_frame, vector_pixels, verify_picker,
        verify_selections, visible_bounds,
    )
else:
    from dev_credentials import control_env, control_failure
    from uikit_anchors import run_anchors
    from uikit_remount import check_action_frames, check_missing, check_sources, controller_args, run_remount
    from uikit_viewport import (
        BASE_CONTROLS, DATA_CONTROLS, DEVICE_CONTROLS, PICKERS, Body, calendar_day, chart_pixels,
        pending_paint, picker_targets, separator_pixels, uikit_frame, vector_pixels, verify_picker,
        verify_selections, visible_bounds,
    )


def run_cli(
    cli_bin: str,
    ready_file: Path,
    *args: str,
    timeout: float = 30.0,
    expect_missing: str | None = None,
) -> dict:
    cmd = [cli_bin, "--ready-file", str(ready_file), *args]
    env = control_env()
    if sys.platform.startswith("linux"):
        # The Host publishes the discovery key under its private runtime root.
        env["XDG_RUNTIME_DIR"] = str(ready_file.resolve().parent)
    res = subprocess.run(cmd, env=env, capture_output=True, text=True, timeout=timeout)
    if expect_missing is not None:
        return check_missing(expect_missing, res)
    if res.returncode != 0:
        raise control_failure(args[0], res)
    return json.loads(res.stdout)


def await_descriptor(process, log, prefix, ready_file, timeout=90):
    """Never block on a quiet Host pipe or publish private startup data."""
    deadline = time.monotonic() + timeout
    with log.open("r", encoding="utf-8", errors="replace") as source:
        while time.monotonic() < deadline:
            if process.poll() is not None:
                raise RuntimeError(f"Host exited before startup (exit {process.returncode})")
            offset = source.tell()
            line = source.readline()
            if not line.endswith("\n"):
                source.seek(offset)
                time.sleep(.05)
                continue
            if line.startswith(prefix):
                descriptor = json.loads(line[len(prefix):])
                if descriptor.get("pid") != process.pid or not ready_file.is_file():
                    raise RuntimeError("Wrong Host or missing ready descriptor")
                return descriptor
    raise TimeoutError("Timed out waiting for the Host ready descriptor")


def await_live_draw(cli_bin, ready_file, previous, timeout=15):
    """The Motion snapshot precedes painting. Wait for a fresh drawn proxy."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        stats = run_cli(cli_bin, ready_file, "render", "stats")["data"]
        if (stats.get("backend") == "rune" and stats["generation"] == previous["generation"]
                and stats["revision"] >= previous["revision"] and stats["drawn_frames"] > previous["drawn_frames"]
                and stats["render_path"]["drawn_live_proxies"] == 1):
            return stats
        time.sleep(.08)
    raise TimeoutError("Motion started but Rune did not paint one live proxy")


def query_node(cli_bin: str, ready_file: Path, node_id: str) -> dict:
    q = run_cli(cli_bin, ready_file, "query", "--id", node_id)
    matches = q.get("data", {}).get("matches", [])
    assert matches, f"Expected node id='{node_id}' to exist in scene, got {q}"
    return matches[0]


def check_wheel_receipt(result):
    """Check the nested action, including when the CLI batch itself exited successfully."""
    receipts = result.get("receipts")
    if not isinstance(receipts, list) or len(receipts) != 1 or not isinstance(receipts[0], dict):
        raise RuntimeError("Missing single wheel receipt")
    receipt = receipts[0]
    if (result.get("allOk") is True and result.get("executedSteps") == 1
            and receipt.get("ok") is True and receipt.get("method") == "host.input"):
        return
    error = receipt.get("error")
    code = error.get("code") if isinstance(error, dict) else None
    if code not in ("HOST_ACTION_EXPIRED", "HOST_ACTION_RESULT_UNKNOWN", "HOST_ACTION_FAILED"):
        code = "unconfirmed action"
    raise RuntimeError(f"Wheel input failed ({code})")


def confirm_action_frame(cli_bin, ready_file, event, stages, *, web_offset=0):
    """A submitted action must never be replayed while its frame is pending."""
    for key in ("LayoutComplete", "FrameComplete"):
        receipt = {field: stages[key][field] for field in ("status", "scene_revision", "frame_id")}
        if type(receipt["scene_revision"]) is not int or receipt["scene_revision"] != event["sceneRevision"]:
            raise ValueError("Invalid UI Kit frame receipt revision")
        if event.setdefault("frameReceipt", receipt) != receipt:
            raise ValueError("Layout and frame receipts disagree")
    if receipt["status"] != "pending":
        return
    deadline = time.monotonic() + 6
    while time.monotonic() < deadline:
        stats = run_cli(cli_bin, ready_file, "render", "stats")["data"]
        if pending_paint(event, stats, web_offset) is not None:
            event["paint"] = {key: stats[key] for key in ("backend", "generation", "revision", "drawn_frames")}
            return
        time.sleep(.05)
    raise TimeoutError("Pending UI Kit action has no matching Rune paint")


def wait_bounds(
    cli_bin: str,
    ready_file: Path,
    node_id: str,
    timeout: float = 10.0,
) -> dict:
    run_cli(cli_bin, ready_file, "wait", "--id", node_id, "--timeout-ms", str(int(timeout * 1000)))
    deadline = time.time() + timeout
    while time.time() < deadline:
        data = run_cli(cli_bin, ready_file, "query", "--id", node_id)["data"]
        if (data["boundsConsistent"] and data["sceneRevision"] == data["renderedSceneRevision"]
                and data["totalMatches"] == len(data["matches"]) == 1):
            node = data["matches"][0]
            bounds = node.get("bounds")
            if bounds and bounds["width"] > 0 and bounds["height"] > 0:
                return {**node, "observedRevision": data["sceneRevision"]}
        time.sleep(0.08)
    raise AssertionError(f"Timed out waiting for positive BoundsRect on '{node_id}'")


def wait_absent(
    cli_bin: str,
    ready_file: Path,
    node_id: str,
    *,
    after: int,
    timeout: float = 6.0,
) -> int:
    deadline = time.time() + timeout
    while time.time() < deadline:
        q = run_cli(cli_bin, ready_file, "query", "--id", node_id)
        data = q["data"]
        if (data["boundsConsistent"] and data["sceneRevision"] == data["renderedSceneRevision"]
                and data["sceneRevision"] > after and data["totalMatches"] == 0 and not data["matches"]):
            return data["sceneRevision"]
        time.sleep(0.08)
    raise AssertionError(f"Expected node id='{node_id}' to unmount within {timeout}s")


def capture_and_verify_png(
    cli_bin: str,
    ready_file: Path,
    out_png: Path,
    min_stddev: float = 6.0,
) -> dict:
    time.sleep(0.2)
    cap = run_cli(cli_bin, ready_file, "capture", "--out", str(out_png), timeout=30.0)
    assert cap.get("ok"), f"capture failed: {cap}"
    assert out_png.exists() and out_png.stat().st_size > 1000, f"Invalid captured PNG: {out_png}"
    im = Image.open(out_png).convert("RGB")
    stddev = round(max(ImageStat.Stat(im).stddev), 2)
    assert stddev >= min_stddev, f"Captured Rune canvas appears blank ({out_png}: stddev={stddev})"
    return {
        "path": str(out_png),
        "bytes": out_png.stat().st_size,
        "size": [im.width, im.height],
        "max_stddev": stddev,
    }


def os_key(key: str, pid: int, env: dict) -> None:
    """Use an isolated X server or the foreground Host on a desktop test runner."""
    codes = {"Tab": 48, "Escape": 53, "Up": 126, "Down": 125, "Return": 36}
    if key not in codes:
        raise ValueError(key)
    if type(pid) is not int or pid <= 0:
        raise ValueError("Expected a live Dev Host PID")
    if sys.platform == "darwin":
        code = codes[key]
        # A launched Rune window can have keyboard focus within its app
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
        name = {"Tab": "{TAB}", "Escape": "{ESC}", "Up": "{UP}", "Down": "{DOWN}", "Return": "{ENTER}"}[key]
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
        from project_x11 import X11
        X11(env, pid).key(key)
        return
    # Windows PowerShell cold-starts, loads WinForms, compiles the Win32 focus
    # helper with Add-Type, then may wait up to 5s for foreground activation.
    # That budget can exceed 12s on a loaded CI runner before the key is sent.
    timeout = 30 if sys.platform == "win32" else 12
    subprocess.check_call(cmd, env=env, timeout=timeout)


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
    digest = hashlib.sha256(bundle_path.read_bytes()).hexdigest()
    if not native:
        assert Path("pkg/cavetto_rune_web_host_bg.wasm").exists(), "Missing pkg/cavetto_rune_web_host_bg.wasm"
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
    display_height = 440 if args.remount_offset else (args.native_height if native else 1600)

    with ExitStack() as stack:
        td = stack.enter_context(tempfile.TemporaryDirectory(prefix="cavetto-uikit-cli-", ignore_cleanup_errors=True))
        td_path = Path(td)
        user_data = td_path / "chrome-profile"
        data_dir = td_path / "bridge-data"
        env = control_env()
        if use_xvfb:
            from project_x11 import desktop
            env.pop("WAYLAND_SOCKET", None)
            env = stack.enter_context(desktop(td_path, env, size=(1920, max(1300, display_height + 100))))
        ready_file = (Path(env["XDG_RUNTIME_DIR"]) if use_xvfb else td_path) / "runtime-ready.json"

        bridge_cmd = [
            bridge_bin,
            "--bundle", str(bundle_path),
            "--framework", "uikit",
            *(["--listen", "127.0.0.1:0", "--width", "1280", "--height", str(display_height)]
              if native else ["--web-root", str(Path.cwd())]),
            "--data-dir", str(data_dir),
            "--ready-file", str(ready_file),
        ]
        if args.tls:
            bridge_cmd.append("--tls")

        startup = td_path / "startup.log"
        host_log = stack.enter_context(startup.open("w"))
        browser_log = stack.enter_context((td_path / "browser.log").open("w")) if not native else None
        bridge_proc = subprocess.Popen(bridge_cmd, env=env, stdout=host_log, stderr=subprocess.STDOUT)
        chrome_proc = None
        try:
            prefix = "CAVETTO_DEV_HOST_READY:" if native else "CAVETTO_WEB_BRIDGE_READY:"
            ready = await_descriptor(bridge_proc, startup, prefix, ready_file)

            if not native:
                chrome_proc = subprocess.Popen(
                    [
                        chrome_bin,
                        "--ozone-platform=x11",
                        "--no-first-run",
                        "--no-default-browser-check",
                        "--disable-dev-shm-usage",
                        f"--user-data-dir={user_data}",
                        "--window-position=0,0",
                        f"--window-size=1280,{display_height}",
                        f"--app={ready['web_url']}",
                    ],
                    env=env,
                    stdout=subprocess.DEVNULL,
                    stderr=browser_log,
                )

            # Let the browser finish Rune and Worker startup before opening
            # a blocking Dev Runtime wait. Verify the running WASM engine too.
            proof = None
            if not native:
                # Match the browser E2E functional startup budget. Persist the
                # observed elapsed time separately from performance baselines.
                began = time.monotonic()
                deadline = began + 120
                while time.monotonic() < deadline:
                    if chrome_proc.poll() is not None:
                        raise RuntimeError(f"Chrome exited during startup (exit {chrome_proc.returncode})")
                    with urllib.request.urlopen(ready["web_url"].rstrip("/") + "/bridge/state", timeout=5) as response:
                        live = json.load(response)
                    reports = live.get("browserReports") or {}
                    first = reports.get("firstContentFrame") or {}
                    boot = {
                        "elapsed_ms": round(1000 * (time.monotonic() - began)),
                        "node_count": live.get("nodeCount"), "frame_seq": live.get("frameSeq"),
                        "revision": live.get("sceneRevision"), "content_revision": first.get("revision"),
                        "backend": reports.get("backend"), "renderer": reports.get("renderer"),
                        "worker_booted": reports.get("workerBooted"),
                    }
                    (screenshots_dir / "web-boot.json").write_text(json.dumps(boot, indent=2) + "\n")
                    if live.get("hostErrors"):
                        raise RuntimeError(f"Web Host reported errors during startup after {boot}")
                    if (boot["node_count"] and boot["frame_seq"] and boot["revision"]
                            and boot["worker_booted"] and boot["content_revision"]):
                        break
                    time.sleep(0.15)
                else:
                    raise TimeoutError("Chrome did not boot the Rune Host and Worker")
                if args.expect_engine == "spidermonkey":
                    assert live["browserReports"].get("backend") == "rune", "Expected Rune Web Host"
                    proof = live["browserReports"]["spiderMonkeyProof"]
                    assert proof["engine"].startswith("JavaScript-C") and proof["nodes"] > 0, proof
                    assert proof["instances"] == 1 and boot["renderer"] in ("cpu", "webgpu"), boot

            # 1. CLI wait --ready, targets --prune, app status, acquire (cached lease!)
            # Keep each RPC under the CLI's 15 s transport deadline. Cold
            # desktop graphics setup can consume most of one transport budget.
            ready_deadline = time.monotonic() + 90
            if native:
                while time.monotonic() < ready_deadline:
                    q = run_cli(cli_bin, ready_file, "query", "--id", "uikit-showcase-root")["data"]
                    if q["boundsConsistent"] and any(m.get("bounds") for m in q["matches"]):
                        break
                    time.sleep(.15)
                else:
                    raise TimeoutError("No rendered UI Kit root in 90 s")
            ready_ms = min(12000, max(1, int((ready_deadline - time.monotonic()) * 1000)))
            wait_res = run_cli(
                cli_bin, ready_file, "wait", "--ready", "--id", "uikit-showcase-root", "--timeout-ms", str(ready_ms)
            )
            assert wait_res["ok"] and wait_res.get("ready") is True, f"wait --ready failed: {wait_res}"

            targets_res = run_cli(cli_bin, ready_file, "targets", "--prune")
            assert targets_res["ok"], f"targets --prune failed: {targets_res}"

            app_st = run_cli(cli_bin, ready_file, "app", "status")
            assert app_st["ok"] and app_st["data"]["app"]["framework"] == "uikit", f"unexpected app status: {app_st}"

            acq_res = run_cli(cli_bin, ready_file, *controller_args(args.remount_cycles))
            assert acq_res["ok"] and acq_res["data"]["lease_epoch"] >= 1, f"acquire failed: {acq_res}"

            target = run_cli(cli_bin, ready_file, "debug", "targets")["data"]["targets"][0]
            assert target.get("backend") == "rune", target
            assert target.get("execution_mode") == ("native-window" if native else "web-wasi-worker"), target
            if args.expect_engine:
                assert target.get("engine") == args.expect_engine, target
            if target.get("engine") == "spidermonkey":
                from core_matrix import read_matrix
                os_target = {"darwin":"macos", "win32":"windows"}.get(sys.platform, sys.platform)
                def request(command):
                    response = run_cli(cli_bin, ready_file, command)
                    assert response["ok"], command
                    return response["data"]
                read_matrix(request, os_target if native else "web",
                            destination=screenshots_dir / "matrix.json")
            captures = {}
            viewport = wait_bounds(cli_bin, ready_file, "showcase-scroll-body")["bounds"]
            wheel = td_path / "wheel.json"
            routed = []

            def bounds(name):
                return query_node(cli_bin, ready_file, name)["bounds"]

            def scroll(point, dy):
                params = {"action":"scroll", "point":point, "scrollDelta":[0, dy]}
                wheel.write_text(json.dumps({"steps":[{"method":"host.input", "params":params}]}))
                result = run_cli(cli_bin, ready_file, "batch", "--file", str(wheel), "--stop-on-error")["data"]
                check_wheel_receipt(result)

            def snapshot():
                deadline = time.monotonic() + 10
                while time.monotonic() < deadline:
                    tree = run_cli(cli_bin, ready_file, "query", "--id", "uikit-showcase-root")["data"]
                    if tree["boundsConsistent"] and len(tree["matches"]) == 1:
                        return visible_bounds(tree["matches"][0])
                    time.sleep(.05)
                raise TimeoutError("Did not receive a coherent Rune UI tree")

            body = Body(viewport, snapshot, scroll)
            scrolls = body.scrolls

            def act(name, action="click", *options, in_body=False, point=None):
                if in_body:
                    body.inspect([name], action=True)
                locator = [name] if point is None else ["--point", point]
                data = run_cli(cli_bin, ready_file, "act", *locator, "--action", action, *options)["data"]
                outcome = data["outcome"]
                routed.append({k:outcome.get(k) for k in ("requestedTarget", "route", "resolvedPoint",
                               "routedPublicId", "listenerInvoked", "sceneRevision", "frameId")})
                try:
                    assert outcome["route"] == "host_input" and outcome["eventDispatched"], outcome
                    assert outcome["routedPublicId"] == name and outcome["listenerInvoked"], outcome
                    if not args.remount_cycles:
                        event = routed[-1]
                        event["frameChanged"] = outcome["frameChanged"]
                        confirm_action_frame(cli_bin, ready_file, event, data["receipt"]["stages"])
                        uikit_frame(event, "frame-" if native else "web-frame-", legacy=False)
                finally:
                    log = {"viewport": viewport, "scrolls": scrolls, "actions": routed}
                    if not args.remount_cycles:
                        log["bundle_sha256"] = digest
                    (screenshots_dir / "inputs.json").write_text(json.dumps(log, indent=2) + "\n")

            def switch_panel(button, next_panel):
                body.restore()
                act(button)
                wait_bounds(cli_bin, ready_file, next_panel)

            if args.remount_cycles:
                from browser_metrics import process_tree_rss_kib
                from project_x11 import X11
                def rpc(*params):
                    return run_cli(cli_bin, ready_file, *params)["data"]

                sources = None
                if args.remount_sources:
                    if __package__:
                        from .uikit_remount_sources import SourceChecks
                    else:
                        from uikit_remount_sources import SourceChecks
                    sources = SourceChecks(rpc, bundle_path, digest)
                details = run_remount(
                    args.remount_cycles, X11(env, (chrome_proc or bridge_proc).pid),
                    None if native else reports["windowGeometry"],
                    rpc,
                    lambda name: run_cli(cli_bin, ready_file, "act", name, "--action", "click", expect_missing=name),
                    switch_panel, act, lambda previous: await_live_draw(cli_bin, ready_file, previous),
                    lambda path: capture_and_verify_png(cli_bin, ready_file, path), screenshots_dir,
                    lambda: process_tree_rss_kib((chrome_proc or bridge_proc).pid),
                    archive_motion_trace=args.archive_motion_trace, sources=sources,
                    offset_body=body if args.remount_offset else None,
                    scroll_during_transition=args.scroll_during_transition,
                )
                if sources:
                    check_sources(sources.info, details["cycles"], digest)
                    details["sources"] = sources.info
                check_action_frames(details["cycles"], routed, "linux" if native else "web")
                if digest != hashlib.sha256(bundle_path.read_bytes()).hexdigest():
                    raise AssertionError("UI Kit bundle changed during the acceptance run")
                version = "v2" if args.archive_motion_trace else "v1"
                return {"schema": f"cavetto-uikit-remount/{version}", "bundle_sha256": digest,
                        "host": "native" if native else "web",
                        "display": "Xvfb", "engine": target.get("engine"), "backend": target["backend"],
                        "executionMode": target["execution_mode"], "worker_proof": proof,
                        "lease_epoch": acq_res["data"]["lease_epoch"], "routed_inputs": routed, **details}

            # 2. Base & Inputs (Avatar PNG + fallback, Slider track, Spinner, Skeleton, Inputs)
            body.reveal("showcase-separator", 1)
            separator_frame = screenshots_dir / "00-separator.png"
            captures["separator"] = capture_and_verify_png(cli_bin, ready_file, separator_frame)
            with Image.open(separator_frame) as frame:
                rule = separator_pixels(frame, viewport, body.coverage["showcase-separator"])
            body.restore()
            body.inspect(BASE_CONTROLS)

            act("showcase-slider-inc", in_body=True)
            time.sleep(0.1)
            slider_node = query_node(cli_bin, ready_file, "showcase-slider")
            assert float(slider_node.get("value", 0)) == 70, f"Expected slider value 70, got {slider_node}"

            act("showcase-input", "type", "--value", "Cavetto-CLI-79", in_body=True)
            act("showcase-checkbox", in_body=True)
            act("showcase-switch", in_body=True)
            captures["base_inputs"] = capture_and_verify_png(cli_bin, ready_file, screenshots_dir / "01-base-inputs.png")

            # 3. Collections & Data (all 24 components incl. VirtualList & CustomPaint Chart)
            switch_panel("tab-collections-btn", "showcase-collections-panel")
            pickers = {}
            for component in PICKERS:
                trigger, option = picker_targets(component)
                images = {}
                steps = pickers[component] = {}

                def observe(phase, control):
                    node = wait_bounds(cli_bin, ready_file, control)
                    steps[phase] = {"name": node["name"], "bounds": node["bounds"],
                                    "revision": node["observedRevision"]}
                    stem = f"{component}-{phase}"
                    path = screenshots_dir / (stem + ".png")
                    captures[stem] = capture_and_verify_png(cli_bin, ready_file, path)
                    with Image.open(path) as image:
                        images[phase] = image.convert("RGB")

                body.inspect([trigger], action=True)
                observe("before", trigger)
                act(trigger)
                observe("menu", option)
                act(option)
                steps["closed"] = wait_absent(cli_bin, ready_file, option, after=steps["menu"]["revision"])
                observe("after", trigger)
                verify_picker(component, steps, routed[-2:], viewport, images)
                images.clear()

            body.inspect(DATA_CONTROLS)

            # The Command is mounted only while its Sheet is open.
            act("showcase-command-trigger", in_body=True)
            pid = (chrome_proc or bridge_proc).pid
            for control in ("showcase-command", "showcase-command-input", "showcase-command-list"):
                body.coverage[control] = wait_bounds(cli_bin, ready_file, control)["bounds"]

            def command_selection(active):
                deadline = time.monotonic() + 10
                while time.monotonic() < deadline:
                    listing = wait_bounds(cli_bin, ready_file, "showcase-command-list")
                    options = [(child["name"], child["states"].get("selected"))
                               for child in listing.get("children", ()) if child["role"] == "option"]
                    if ([name for name, _ in options] == ["Show Alpha", "Show Beta"]
                            and all(selected is (name == active) for name, selected in options)):
                        return listing["observedRevision"]
                    time.sleep(.05)
                raise AssertionError(f"Expected Command selection {active}, observed {options}")

            command_selection("Show Alpha")
            for key, active in (("Up", "Show Beta"), ("Down", "Show Alpha"), ("Down", "Show Beta")):
                os_key(key, pid, env)
                selected_revision = command_selection(active)
            os_key("Return", pid, env)
            wait_absent(cli_bin, ready_file, "showcase-command-panel", after=selected_revision)
            assert query_node(cli_bin, ready_file, "showcase-tabs-b")["states"]["selected"] is True
            # Reopen from the restored trigger with no pointer or Tab intervention.
            os_key("Return", pid, env)
            reopened = command_selection("Show Alpha")
            os_key("Escape", pid, env)
            wait_absent(cli_bin, ready_file, "showcase-command-panel", after=reopened)
            assert query_node(cli_bin, ready_file, "showcase-tabs-b")["states"]["selected"] is True

            def selection(day):
                cell = query_node(cli_bin, ready_file, f"showcase-calendar-day-{day}")
                trigger = query_node(cli_bin, ready_file, "showcase-datepicker")
                return {"day": cell["name"], "selected": cell["states"]["selected"], "trigger": trigger["name"]}

            trigger = query_node(cli_bin, ready_file, "showcase-datepicker")
            before = trigger["name"].removeprefix("Pick a date ")
            day = calendar_day(before)
            act(f"showcase-calendar-day-{day}", in_body=True)
            selected_dates = [dict(selection(day), before=before)]
            act("showcase-datepicker", in_body=True)
            opened = wait_bounds(cli_bin, ready_file, "showcase-datepicker-dialog")
            act("showcase-datepicker-calendar-next")
            act("showcase-datepicker-calendar-day-9")
            wait_absent(cli_bin, ready_file, "showcase-datepicker-dialog", after=opened["observedRevision"])
            selected_dates.append(selection(9))
            chart = body.reveal("showcase-chart", 160)
            chart_frame = screenshots_dir / "02-collections-data.png"
            captures["collections_data"] = capture_and_verify_png(cli_bin, ready_file, chart_frame)
            with Image.open(chart_frame) as frame:
                bars = chart_pixels(frame, viewport, chart)

            # 4. Overlays (all 10 interactive + OS Escape dismissal!)
            switch_panel("tab-overlays-btn", "showcase-overlays-panel")

            # Dialog + real OS Escape dismissal + button close re-check
            act("showcase-open-dialog-btn")
            opened = wait_bounds(cli_bin, ready_file, "showcase-dialog")
            os_key("Escape", (chrome_proc or bridge_proc).pid, env)
            wait_absent(cli_bin, ready_file, "showcase-dialog", after=opened["observedRevision"])
            act("showcase-open-dialog-btn")
            opened = wait_bounds(cli_bin, ready_file, "showcase-dialog")
            act("showcase-close-dialog-btn")
            wait_absent(cli_bin, ready_file, "showcase-dialog", after=opened["observedRevision"])

            # A click on the backdrop should still dismiss. The previous click
            # on the button must have reached that button, not this listener.
            act("showcase-open-dialog-btn")
            opened = wait_bounds(cli_bin, ready_file, "showcase-dialog")
            dialog = opened["bounds"]
            assert dialog["x"] > 5 or dialog["y"] > 5, dialog
            act("showcase-dialog", point="5,5")
            wait_absent(cli_bin, ready_file, "showcase-dialog", after=opened["observedRevision"])

            overlay_flows = [
                ("showcase-open-alert-btn", "showcase-alert-dialog", "showcase-alert-confirm-btn"),
                ("showcase-open-popover-btn", "showcase-popover", "showcase-close-popover-btn"),
                ("showcase-open-tooltip-btn", "showcase-tooltip", "showcase-open-tooltip-btn"),
                ("showcase-open-hovercard-btn", "showcase-hovercard", "showcase-close-hovercard-btn"),
                ("showcase-open-dropdown-btn", "showcase-dropdown", "showcase-dropdown-measure"),
                ("showcase-open-contextmenu-btn", "showcase-contextmenu", "showcase-context-expand"),
                ("showcase-open-drawer-btn", "showcase-drawer", "showcase-close-drawer-btn"),
                ("showcase-open-toast-btn", "showcase-toast", "showcase-close-toast-btn"),
            ]
            menu_actions = {"showcase-dropdown": "Measure selected", "showcase-contextmenu": "Preview expanded"}
            menu_receipts = {}
            for open_btn, overlay_id, close_btn in overlay_flows:
                act(open_btn)
                opened = wait_bounds(cli_bin, ready_file, overlay_id)
                act(close_btn)
                wait_absent(cli_bin, ready_file, overlay_id, after=opened["observedRevision"])
                if overlay_id in menu_actions:
                    label = wait_bounds(cli_bin, ready_file, "showcase-overlay-result")
                    assert label["name"] == menu_actions[overlay_id], label
                    menu_receipts[overlay_id] = label["name"]

            anchors = None
            if use_xvfb:
                from project_x11 import X11
                anchors = run_anchors(
                    X11(env, (chrome_proc or bridge_proc).pid),
                    lambda name: run_cli(cli_bin, ready_file, "query", "--id", name)["data"],
                    lambda path: capture_and_verify_png(cli_bin, ready_file, path),
                    screenshots_dir,
                    browser=None if native else reports["windowGeometry"],
                )

            # Capture Sheet while open, then close
            act("showcase-open-sheet-btn")
            opened = wait_bounds(cli_bin, ready_file, "showcase-sheet")
            captures["overlays_sheet"] = capture_and_verify_png(cli_bin, ready_file, screenshots_dir / "03-overlays-sheet.png")
            act("showcase-close-sheet-btn")
            wait_absent(cli_bin, ready_file, "showcase-sheet", after=opened["observedRevision"])

            # 5. Desktop & Mobile Companions (10/10)
            switch_panel("tab-desktop-btn", "showcase-desktop-mobile-panel")
            body.inspect(DEVICE_CONTROLS)

            act("tool-inspect-btn", in_body=True)
            act("showcase-splitpane-grow-btn", in_body=True)
            act("showcase-treeview-item-host_state", in_body=True)
            def mobile_page():
                return query_node(cli_bin, ready_file, "showcase-mobile-page")["name"]

            act("showcase-bottomtabbar-feed", in_body=True)
            tab_visits = [mobile_page()]
            act("showcase-topbar-back", in_body=True)
            tab_visits.append(mobile_page())

            act("showcase-open-actionsheet-btn", in_body=True)
            opened = wait_bounds(cli_bin, ready_file, "showcase-actionsheet")
            act("showcase-actionsheet-profile")
            wait_absent(cli_bin, ready_file, "showcase-actionsheet", after=opened["observedRevision"])
            tab_visits.append(mobile_page())

            act("showcase-open-bottomsheet-btn", in_body=True)
            opened = wait_bounds(cli_bin, ready_file, "showcase-bottomsheet")
            captures["desktop_mobile"] = capture_and_verify_png(cli_bin, ready_file, screenshots_dir / "04-desktop-mobile.png")
            act("showcase-bottomsheet-close")
            wait_absent(cli_bin, ready_file, "showcase-bottomsheet", after=opened["observedRevision"])
            verify_selections(routed, selected_dates, tab_visits)

            # 6. Motion Lab (Animated Spring, m0-spring-box, Tween Start/Pause/Resume/Finish, Transition, SharedElement & Virtual Clock M1–M7)
            switch_panel("tab-motion-btn", "showcase-motion-panel")
            wait_bounds(cli_bin, ready_file, "p0-surface-card")
            vector = body.reveal("p0-vector-canvas", 90)
            vector_frame = screenshots_dir / "05-vector.png"
            captures["vector"] = capture_and_verify_png(cli_bin, ready_file, vector_frame)
            with Image.open(vector_frame) as frame:
                paint = vector_pixels(frame, viewport, vector)
            body.restore()
            wait_bounds(cli_bin, ready_file, "showcase-motion-group")
            wait_bounds(cli_bin, ready_file, "hero-thumb")

            anim_before = wait_bounds(cli_bin, ready_file, "showcase-animated-box")["bounds"]["width"]
            act("showcase-animated-toggle-btn")
            anim_samples = []
            anim_after = anim_before
            deadline_an = time.time() + 2.5
            while time.time() < deadline_an:
                anim_after = query_node(cli_bin, ready_file, "showcase-animated-box")["bounds"]["width"]
                anim_samples.append(round(anim_after, 1))
                if anim_after - anim_before > 80.0:
                    break
                time.sleep(0.08)
            assert anim_after - anim_before > 60.0, f"Animated spring box failed to expand: before={anim_before}, samples={anim_samples}"

            spring_before = wait_bounds(cli_bin, ready_file, "m0-spring-box")["bounds"]["width"]
            act("m0-spring-toggle-btn")
            spring_samples = []
            spring_after = spring_before
            deadline_sp = time.time() + 2.5
            while time.time() < deadline_sp:
                spring_after = query_node(cli_bin, ready_file, "m0-spring-box")["bounds"]["width"]
                spring_samples.append(round(spring_after, 1))
                if spring_after - spring_before > 80.0:
                    break
                time.sleep(0.08)
            assert spring_after - spring_before > 60.0, f"m0-spring-box retarget failed: {spring_before} -> {spring_samples}"

            # Check a live shared transition between mounted endpoints.
            clk_det = run_cli(cli_bin, ready_file, "clock", "mode", "deterministic_test")
            assert clk_det["ok"], f"clock mode deterministic_test failed: {clk_det}"
            thumb = bounds("hero-thumb")
            detail = wait_bounds(cli_bin, ready_file, "hero-detail")["bounds"]
            before_draw = run_cli(cli_bin, ready_file, "render", "stats")["data"]
            assert before_draw["render_path"]["drawn_live_proxies"] == 0, before_draw
            act("showcase-shared-toggle-btn")
            frame = run_cli(cli_bin, ready_file, "clock", "advance", "60")["data"]["presentation"]
            heroes = [p for p in frame["proxies"] if p["source_element_id"] == "hero-thumb"]
            assert len(heroes) == 1 and heroes[0]["kind"] == "live_proxy", frame
            hero = heroes[0]["bounds"]
            assert thumb["width"] < hero["width"] < detail["width"], (thumb, hero, detail)
            shared_draw = await_live_draw(cli_bin, ready_file, before_draw)
            (screenshots_dir / "shared-draw.json").write_text(json.dumps(
                {"before": before_draw, "during": shared_draw}, indent=2) + "\n")
            captures["hero_in_flight"] = capture_and_verify_png(
                cli_bin, ready_file, screenshots_dir / "shared-hero.png")

            # Finish and cancel are mutually exclusive terminal outcomes. Use
            # two real starts and compare rendered widths on a fixed clock.
            def tween_width(expected, advance_ms=0):
                if advance_ms:
                    frame = run_cli(cli_bin, ready_file, "clock", "advance", str(advance_ms))["data"]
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
            run_cli(cli_bin, ready_file, "wait", "--id", "showcase-tween-state-label", "--text", "pause")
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
            events = run_cli(cli_bin, ready_file, "motion", "trace", "256")["data"]["events"]
            terminal_events = [e["kind"] for e in events if e["track_id"] == "showcase-tween-width"
                               and e["kind"] in ("track_completed", "track_cancelled")]
            assert terminal_events == ["track_completed", "track_cancelled"], terminal_events

            # Virtual Clock + Trajectory Replay + MotionSpec Evaluation + Evidence Report (M3–M7)
            adv1 = run_cli(cli_bin, ready_file, "clock", "advance", "120")
            assert adv1["ok"], f"clock advance failed: {adv1}"
            step1 = run_cli(cli_bin, ready_file, "clock", "step")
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
            traj_res = run_cli(cli_bin, ready_file, "motion", "trajectory", "--file", str(traj_file))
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
            eval_res = run_cli(cli_bin, ready_file, "motion", "evaluate", "--file", str(spec_file))
            assert eval_res["ok"] and eval_res["data"]["report"]["passed"] is True, f"motion evaluate failed: {eval_res}"
            rep_res = run_cli(cli_bin, ready_file, "motion", "report", "--file", str(spec_file))
            assert rep_res["ok"] and rep_res["data"]["report"]["evaluation"]["passed"] is True, f"motion report failed: {rep_res}"

            graph_res = run_cli(cli_bin, ready_file, "motion", "graph")
            assert graph_res["ok"] and len(graph_res["data"]["graph"]["groups"]) >= 1, f"expected MotionGroup in graph: {graph_res}"
            trace_res = run_cli(cli_bin, ready_file, "motion", "trace", "100")
            assert trace_res["ok"] and len(trace_res["data"]["events"]) >= 5, f"expected rich motion trace events: {trace_res}"

            clk_live = run_cli(cli_bin, ready_file, "clock", "mode", "live_debug")
            assert clk_live["ok"], f"clock mode live_debug failed: {clk_live}"

            # Transition & AnimatedPresence exit/enter
            opened = wait_bounds(cli_bin, ready_file, "showcase-transition-card")
            act("showcase-transition-toggle-btn")
            wait_absent(cli_bin, ready_file, "showcase-transition-card", after=opened["observedRevision"])
            opened = wait_bounds(cli_bin, ready_file, "showcase-presence-card")
            act("showcase-presence-toggle-btn")
            wait_absent(cli_bin, ready_file, "showcase-presence-card", after=opened["observedRevision"])
            act("showcase-transition-toggle-btn")
            act("showcase-presence-toggle-btn")
            wait_bounds(cli_bin, ready_file, "showcase-transition-card")
            wait_bounds(cli_bin, ready_file, "showcase-presence-card")

            # Real OS Tab key focus traversal check
            os_key("Tab", (chrome_proc or bridge_proc).pid, env)
            time.sleep(0.1)
            captures["motion_lab"] = capture_and_verify_png(cli_bin, ready_file, screenshots_dir / "05-motion-lab.png")

            # 7. App reload + capability + trace verification
            reload_res = run_cli(cli_bin, ready_file, "app", "reload")
            assert reload_res["ok"] and reload_res["data"]["new_generation"] == "gen-2", f"app reload failed: {reload_res}"
            wait_res_2 = run_cli(cli_bin, ready_file, "wait", "--ready", "--timeout-ms", "20000", timeout=25.0)
            assert wait_res_2["ok"], f"post-reload wait --ready failed: {wait_res_2}"

            caps = run_cli(cli_bin, ready_file, "cap", "list")
            assert any(c["descriptor"]["id"] == "os.health" for c in caps["data"]["capabilities"])
            tr = run_cli(cli_bin, ready_file, "trace")
            assert tr["ok"] and len(tr["data"]["events"]) >= 5, f"expected rich trace events: {tr}"

            if digest != hashlib.sha256(bundle_path.read_bytes()).hexdigest():
                raise AssertionError("UI Kit bundle changed during the acceptance run")
            report = {
                "schema": "cavetto-uikit-cli-acceptance/v4",
                "bundle_sha256": digest,
                "pickers": pickers,
                "backend": target["backend"],
                "executionMode": target["execution_mode"],
                "host": "native" if native else "web",
                "os": sys.platform,
                "display": "Xvfb" if use_xvfb else "desktop",
                "engine": target.get("engine"),
                "worker_proof": proof,
                "observed_control_count": len(body.coverage),
                "overlays_verified": len(overlay_flows) + 2,  # Dialog and Sheet have separate flows.
                "menu_actions": menu_receipts,
                "anchored_presses": anchors,
                "selected_dates": selected_dates,
                "tab_visits": tab_visits,
                "motion_verified": {
                    "animated_spring_before": anim_before,
                    "animated_spring_samples": anim_samples,
                    "m0_spring_before": spring_before,
                    "m0_spring_samples": spring_samples,
                    "m0_spring_after": spring_after,
                    "shared_element_flip": True,
                    "shared_draw": {**{key: shared_draw[key] for key in
                                      ("backend", "drawn_frames", "generation", "revision")},
                                    **{key: shared_draw["render_path"][key] for key in
                                       ("renderer", "drawn_live_proxies")}},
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
                "observed_controls": body.coverage,
                "separator": rule,
                "chart": bars,
                "vector": paint,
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
                    chrome_proc.wait()
            bridge_proc.terminate()
            try:
                bridge_proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                bridge_proc.kill()
                bridge_proc.wait()


def main() -> int:
    ap = argparse.ArgumentParser(description="Cavetto DevCLI + Rune Host UIKit & Motion Acceptance Suite")
    ap.add_argument("--cli-bin", default=None)
    ap.add_argument("--bridge-bin", default=None)
    ap.add_argument("--native-host", help="Drive this Rune Dev Host directly instead of Chrome")
    height = ap.add_mutually_exclusive_group()
    height.add_argument("--native-height", type=int, default=1600,
                        help="Request this logical window height, e.g. 768 to exercise scrolling")
    height.add_argument("--remount-offset", action="store_true",
                        help="Scroll Motion before each shared transition in a 1280x440 window. Requires --remount-sources")
    ap.add_argument("--expect-engine", help="Require this engine in the live debug target")
    ap.add_argument("--tls", action="store_true")
    ap.add_argument("--screenshots-dir")
    ap.add_argument("--out")
    ap.add_argument("--remount-cycles", type=int, metavar="N",
                    help="Run N isolated motion and dialog remounts on X11 instead of the full suite")
    ap.add_argument("--remount-sources", action="store_true",
                    help="Verify mounted and retired nodes against the matching UI Kit debug source map")
    ap.add_argument("--scroll-during-transition", action="store_true",
                    help="Scroll the parent while the live proxy is active. Requires --remount-offset")
    ap.add_argument("--archive-motion-trace", action="store_true",
                    help="Record a continuous v2 Motion history across bounded trace windows")
    args = ap.parse_args()
    if not __debug__:
        ap.error("UI Kit acceptance requires Python assertions. Run without -O or PYTHONOPTIMIZE.")
    if args.scroll_during_transition and not args.remount_offset:
        ap.error("--scroll-during-transition requires --remount-offset")
    if args.remount_offset and not args.remount_sources:
        ap.error("--remount-offset requires --remount-sources")
    if args.remount_sources and args.remount_cycles is None:
        ap.error("--remount-sources requires --remount-cycles")
    if args.archive_motion_trace and args.remount_cycles is None:
        ap.error("--archive-motion-trace requires --remount-cycles")
    if args.remount_cycles is not None and (not sys.platform.startswith("linux") or args.remount_cycles < 2):
        ap.error("--remount-cycles requires Linux and at least two cycles")

    if args.remount_cycles:
        args.expect_engine = args.expect_engine or "spidermonkey"
        args.screenshots_dir = args.screenshots_dir or "target/reports/remount/screens"
        args.out = args.out or "target/reports/remount/report.json"
    else:
        args.screenshots_dir = args.screenshots_dir or "target/reports/uikit-cli-screenshots"
        args.out = args.out or "target/reports/uikit-cli-e2e-report.json"

    rep = run_suite(args)
    out_p = Path(args.out)
    out_p.parent.mkdir(parents=True, exist_ok=True)
    out_p.write_text(json.dumps(rep, indent=2) + "\n")
    marker = "UIKIT_REMOUNT_PASS:" if args.remount_cycles else "UIKIT_CLI_ACCEPTANCE_PASS:"
    print(marker + json.dumps(rep))
    return 0


if __name__ == "__main__":
    sys.exit(main())
