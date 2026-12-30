#!/usr/bin/env python3
"""
Real Xvfb + Mesa LIBGL_ALWAYS_SOFTWARE=1 Standard Test & Benchmark Launcher.

Thin platform launcher responsible for:
1. Booting headless Xvfb + Lavapipe Vulkan/OpenGL and `cavetto-dev-host`
2. Driving the host-owned X11 client with real pointer input and checking client pixels
3. Optionally verifying interactive SpiderMonkey scope-debugger pause/stack/step/continue
4. Delegating L4/L5/L6 verification + 20x replay + latency baseline capture to
   the unified TypeScript suite (`tests/ts/run-runtime-suite.ts`)
"""

import argparse
import hashlib
import json
import platform
import re
import subprocess
import sys
import tempfile
import time
import urllib.request
import ssl
from pathlib import Path
from PIL import Image, ImageStat

from compositor_scroll import check_scroll_frame, check_scroll_receipt, read_scroll_view
from dev_credentials import control_env, control_failure, session_token
from effect_pixels import check_effect_pixels, measure_blur_cycle, measure_blur_degradation, validate_effect_stats
from project_sdk import until
from project_x11 import X11, desktop
from x11_nested_scroll import measure_nested


def run_cli(cli_bin: str, endpoint: str, token: str, epoch: int | None, *args: str, timeout=25) -> dict:
    cmd = [cli_bin, "--endpoint", endpoint]
    if epoch is not None:
        cmd.extend(["--lease-epoch", str(epoch)])
    cmd.extend(args)
    if args[0] == "wait" and "--timeout-ms" in args:
        timeout = int(args[args.index("--timeout-ms") + 1]) / 1000 + 10
    result = subprocess.run(cmd, env=control_env(token), text=True, capture_output=True, timeout=timeout)
    if result.returncode:
        raise control_failure(args[0], result)
    return json.loads(result.stdout)


def run_cli_allow_fail(cli_bin: str, endpoint: str, token: str, epoch: int | None, *args: str,
                       timeout=25, expected_exit=None) -> dict:
    cmd = [cli_bin, "--endpoint", endpoint]
    if epoch is not None:
        cmd.extend(["--lease-epoch", str(epoch)])
    cmd.extend(args)
    proc = subprocess.run(cmd, env=control_env(token), text=True, capture_output=True, timeout=timeout)
    if expected_exit is not None and proc.returncode != expected_exit:
        raise AssertionError(f"Expected a rejected CLI action, got exit {proc.returncode}")
    raw = (proc.stdout or proc.stderr or "{}").strip()
    return json.loads(raw)


def check_png_non_blank(png_path: Path) -> dict:
    img = Image.open(png_path).convert("RGB")
    stat = ImageStat.Stat(img)
    stddev = max(stat.stddev)
    assert img.size[0] >= 800 and img.size[1] >= 600, f"Unexpected capture size {img.size}"
    assert stddev > 1.0, f"Captured screenshot appears blank/solid color (stddev={stddev})"
    return {"sha256": hashlib.sha256(png_path.read_bytes()).hexdigest(), "width": img.size[0], "height": img.size[1], "max_stddev": round(stddev, 2)}


def wait_rendered_settled(
    cli_bin: str, endpoint: str, token: str, epoch: int | None, timeout_s: float = 8.0
) -> dict:
    deadline = time.time() + timeout_s
    last = {}
    while time.time() < deadline:
        last = run_cli(cli_bin, endpoint, token, epoch, "observe", "--detail", "summary")
        data = last.get("data") or {}
        lrev = int(data.get("logicalSceneRevision") or 0)
        rrev = int(data.get("renderedSceneRevision") or 0)
        if lrev >= 1 and rrev >= lrev and data.get("boundsConsistent") is True and data.get("frameId"):
            # Let Rune complete end_frame hitbox swap before delivering OS X11 input.
            time.sleep(0.05)
            return data
        time.sleep(0.03)
    raise AssertionError(f"Timed out waiting for renderedSceneRevision to catch up: {last}")


def verify_scope_debug(cli_bin, endpoint, token, epoch, bundle, window, cx, cy):
    """Exercise the actual generated event handler and the lease-bound stop IDs."""
    def command(*args):
        return run_cli(cli_bin, endpoint, token, epoch, *args)["data"]

    def negative(code, *args):
        result = run_cli_allow_fail(cli_bin, endpoint, token, epoch, *args)
        assert result.get("ok") is False and result["error"]["code"] == code, result
        return result["error"]

    def pause():
        result = command("debug", "pause")
        if result["status"] == "accepted_pending":
            return None
        assert result["status"] == "paused" and result["pause"]["frames"], result["status"]
        return result["pause"]

    target = command("debug", "targets")["targets"][0]
    assert target["scope_debug_supported"] is True
    first = until(pause, "SpiderMonkey interrupt", timeout=10)
    pause_id = first["pause_id"]
    assert command("debug", "stack", pause_id)["pause"]["pause_id"] == pause_id
    assert pause()["pause_id"] == pause_id
    stepped = command("debug", "step-over", pause_id)
    assert stepped["action"] == "step_over"
    negative("STALE_PAUSE", "debug", "stack", pause_id)
    if stepped["pause"]:
        next_id = stepped["pause"]["pause_id"]
        assert next_id != pause_id
        command("debug", "continue", next_id)

    # Locate the compiled guard itself. A guessed adjacent line might precede
    # initialization or reassign the variable before the listener is reached.
    source = Path(bundle).read_text(encoding="utf-8")
    script_url = json.loads(Path(bundle + ".manifest.json").read_text(encoding="utf-8"))["artifact_id"]
    start = source.index("function dispatchHostEvent(")
    signature = source[start:source.index("\n  }", start)]
    event_list = re.search(r"\bconst\s+([A-Za-z_$][\w$]*)\s*=\s*Array\.isArray\(", signature)
    guard = re.search(r"\bif\s*\(([A-Za-z_$][\w$]*)\s*\|\|\s*!activePath\(", signature)
    assert event_list and guard, "compiled event dispatch no longer matches the debugger test"
    line = 1 + source.count("\n", 0, start + guard.start())
    stop_var = guard.group(1)
    command("debug", "breakpoint", script_url, str(line))
    rev_pre = wait_rendered_settled(cli_bin, endpoint, token, epoch)["sceneRevision"]
    window.click(cx, cy)

    def breakpoint():
        # Poll read-only. A pause request here could itself interrupt the JS
        # owner and make an unrelated interrupt look like a breakpoint.
        result = run_cli_allow_fail(cli_bin, endpoint, token, epoch, "debug", "snapshot")
        if not result["ok"]:
            assert result["error"]["code"] == "DEBUG_ERROR", result["error"]
            assert "not paused" in result["error"]["message"], result["error"]
            return None
        return result["data"]["snapshot"]

    snapshot = until(breakpoint, "physical input to hit dispatchHostEvent", timeout=12)
    assert snapshot["reason"] == "breakpoint", snapshot["reason"]
    frame = snapshot["frames"][0]
    assert frame["functionName"] == "dispatchHostEvent", frame["functionName"]
    assert frame["url"] == script_url, frame["url"]
    assert frame["location"]["lineNumber"] == line, frame["location"]
    assert {"file": script_url, "lines": [line]} in snapshot["breakpoints"]
    bp = pause()
    assert bp["reason"] == "breakpoint" and bp["pause_id"] != pause_id
    bp_id = bp["pause_id"]
    expression = ("debug", "eval-frame", bp_id, "0")

    def check_bool(expr, expected):
        read = command(*expression, expr)
        assert read["eval"]["result"] == {"type": "boolean", "value": expected}, read["eval"]

    check_bool(stop_var, False)
    check_bool(f"{stop_var} = true", True)
    changed = command("debug", "set-variable", bp_id, stop_var, "false")
    assert changed["set"]["value"] == {"type": "boolean", "value": False}
    check_bool(stop_var, False)
    changed = command("debug", "set-variable", bp_id, stop_var, "true")
    assert changed["set"]["value"] == {"type": "boolean", "value": True}
    const_err = negative("DEBUG_EVAL_UNSUPPORTED", *expression, f"{event_list.group(1)} = []")
    assert "evaluation threw" in const_err["message"], const_err
    negative("REVISION_MISMATCH", *expression, f"{stop_var} = false", "--revision", "rev-stale")
    check_bool(stop_var, True)

    before = command("status")["telemetry"]
    command("debug", "continue", bp_id)
    assert command("debug", "detach")["detached"] is True
    negative("STALE_PAUSE", "debug", "stack", bp_id)

    def dispatched():
        after = command("status")["telemetry"]
        return after if after["js_dispatch_seq"] > before["js_dispatch_seq"] else None

    after = until(dispatched, "modified dispatch to finish", timeout=12)
    assert after["failed_dispatches"] == before["failed_dispatches"]
    rev_post = wait_rendered_settled(cli_bin, endpoint, token, epoch)["sceneRevision"]
    assert rev_post == rev_pre, f"stopped event changed the scene from {rev_pre} to {rev_post}"
    window.click(cx, cy)
    until(lambda: command("observe")["sceneRevision"] > rev_post, "click after detach", timeout=12)
    return {"script": script_url, "line": line, "stepped": stepped["action"],
            "suppressed_revision": rev_post, "dispatch_seq": after["js_dispatch_seq"],
            "restored_revision": wait_rendered_settled(cli_bin, endpoint, token, epoch)["sceneRevision"]}


def compositor_env(env, renderer):
    """Keep automatic selection separate from each forced acceptance path."""
    if renderer == "auto":
        # Preserve installed ICD discovery. A pinned adapter or CPU override
        # would turn this into a different run even with the same binary.
        overrides = {"RUNE_CPU_FIRST", "RUNE_GPU_BACKEND", "WGPU_BACKEND", "WGPU_ADAPTER_NAME"}
        return {key: value for key, value in env.items() if key not in overrides}
    if renderer == "cpu":
        return dict(env, RUNE_CPU_FIRST="only", VK_DRIVER_FILES="/dev/null",
                    VK_ICD_FILENAMES="/dev/null")
    if renderer == "gpu":
        return dict(env, RUNE_CPU_FIRST="0", WGPU_BACKEND="vulkan")
    raise ValueError("Unsupported UI Kit renderer")


def verify_compositor(stats, requested):
    """An automatic run may hand over, but each observed frame must be valid."""
    path = stats["render_path"]
    validate_effect_stats(stats, path["renderer"] if requested == "auto" else requested)
    return compositor_sample(stats)


def compositor_sample(stats):
    path = stats["render_path"]
    return {"renderer": path["renderer"], "tier": path["tier"],
            "drawn_frames": stats["drawn_frames"]}


def run_single(
    app_bin: str,
    cli_bin: str,
    bundle: str,
    framework: str,
    mode: str,
    profile: str,
    tls: bool,
    expect_scope_debug: bool,
    replays: int,
    steps: int,
    out_dir: Path,
    uikit_renderer: str = "gpu",
) -> dict:
    with tempfile.TemporaryDirectory(prefix=f"cavetto-xvfb-{framework}-{mode}-") as directory:
        work_dir = Path(directory)
        try:
            with desktop(work_dir, control_env()) as env:
                return run_on_display(work_dir, env, app_bin, cli_bin, bundle, framework, mode,
                                      profile, tls, expect_scope_debug, replays, steps, out_dir, uikit_renderer)
        except (subprocess.SubprocessError, OSError) as exc:
            if mode != "nested-scroll":
                raise
            # Process exceptions carry argv, including private control and display addresses.
            if isinstance(exc, (subprocess.TimeoutExpired, TimeoutError)):
                raise TimeoutError("X11 nested scroll timed out") from None
            raise RuntimeError("X11 nested scroll process or capture failed") from None


def run_on_display(work_dir, env, app_bin, cli_bin, bundle, framework, mode,
                   profile, tls, expect_scope_debug, replays, steps, out_dir, uikit_renderer="gpu"):
    ready_file = work_dir / "ready.json"
    if framework == "uikit":
        env = compositor_env(env, uikit_renderer)
    app_fw = "solid" if framework == "uikit" else framework
    token = session_token()
    app_cmd = [
        app_bin,
        "--bundle", bundle,
        "--framework", app_fw,
        "--profile", profile,
        "--listen", "127.0.0.1:0",
        "--ready-file", str(ready_file),
        "--data-dir", str(work_dir / "data"),
    ]
    if tls:
        app_cmd.append("--tls")

    # A slow first frame must not turn readline into an infinite wait.
    # Keep draining verbose runtime output without exposing the session token.
    with (work_dir / "host.log").open("w") as log:
        app_proc = subprocess.Popen(app_cmd, env=control_env(token, base=env),
                                    stdout=log, stderr=subprocess.STDOUT)
    try:
        until(lambda: ready_file.exists() or app_proc.poll() is not None, "control descriptor", timeout=90)
        if app_proc.poll() is not None:
            # Host output can include source text and control credentials.
            # Expose only known launcher diagnoses, never the raw line.
            with (work_dir / "host.log").open("rb") as log:
                startup = log.read(64 * 1024)
            known = ("SpiderMonkey initialization budget exceeded",
                     "SpiderMonkey execution budget exceeded",
                     "source digest mismatch")
            reason = next((item for item in known if item.encode() in startup), "startup failed")
            raise RuntimeError(f"cavetto-dev-host exited with rc={app_proc.returncode} ({reason})")
        ready_info = json.loads(ready_file.read_text(encoding="utf-8"))
        assert ready_info["pid"] == app_proc.pid
        endpoint = ready_info["rpc_endpoint"]
        arch = platform.machine()
        smoke_info: dict = {}

        if mode in ("full", "nested-scroll"):
            acq = run_cli(cli_bin, endpoint, token, None, "acquire", "--role", "controller")
            epoch = acq["data"]["lease_epoch"]
            if mode == "nested-scroll":
                def command(*args, timeout=25, edge=False):
                    if edge:
                        return run_cli_allow_fail(cli_bin, endpoint, token, epoch, *args, timeout=timeout, expected_exit=2)
                    reply = run_cli(cli_bin, endpoint, token, epoch, *args, timeout=timeout)
                    assert reply["ok"] is True
                    return reply["data"]

                summary = measure_nested(X11(env, app_proc.pid), command, uikit_renderer, out_dir)
                print(f"XVFB_NESTED_SCROLL_PASS:{json.dumps(summary)}")
                return summary
            probe_target = "tab-overlays-btn" if framework == "uikit" else "theme-toggle-btn"

            q_target = None
            for _ in range(200):
                q_target = run_cli(cli_bin, endpoint, token, epoch, "query", "--id", probe_target)
                matches = q_target["data"].get("matches", [])
                if matches and matches[0].get("bounds") and matches[0]["bounds"].get("width", 0) > 0:
                    break
                time.sleep(0.1)
            assert q_target and q_target["data"]["matches"][0].get("bounds"), f"Expected prepaint bounds, got {q_target}"

            # Match the intended PID and stay in client-relative coordinates.
            window = X11(env, app_proc.pid)
            b = q_target["data"]["matches"][0]["bounds"]
            cx = round(b["x"] + b["width"] / 2)
            cy = round(b["y"] + b["height"] / 2)
            settled_obs = wait_rendered_settled(cli_bin, endpoint, token, epoch)
            rev_before = settled_obs["sceneRevision"]
            window.click(cx, cy)
            clicked = False
            for _ in range(30):
                obs_after = run_cli(cli_bin, endpoint, token, epoch, "observe")
                if obs_after["data"]["sceneRevision"] > rev_before:
                    clicked = True
                    break
                time.sleep(0.05)
            assert clicked, f"Real X11 click at ({cx},{cy}) did not mutate Scene revision!"

            raw_png = work_dir / "xvfb-root.png"
            window.screenshot(raw_png)
            png_stats = check_png_non_blank(raw_png)

            if framework == "solid":
                typed_res = run_cli_allow_fail(cli_bin, endpoint, token, epoch, "act", "endpoint-input", "--action", "type", "--value", "/v2")
                assert typed_res.get("ok") and typed_res["data"]["outcome"]["eventDispatched"] is True, typed_res
                dbl_res = run_cli_allow_fail(cli_bin, endpoint, token, epoch, "act", "theme-toggle-btn", "--action", "double_click")
                assert dbl_res.get("ok") and dbl_res["data"]["outcome"]["listenerInvoked"] is True, dbl_res

                sb_q = run_cli(cli_bin, endpoint, token, epoch, "query", "--id", "save-settings-btn")
                sb_b = sb_q["data"]["matches"][0]["bounds"]
                sb_pt = f"{sb_b['x'] + sb_b['width'] / 2.0:.1f},{sb_b['y'] + sb_b['height'] / 2.0:.1f}"
                run_cli(cli_bin, endpoint, token, epoch, "act", "open-dialog-btn", "--action", "click")
                assert run_cli(cli_bin, endpoint, token, epoch, "wait", "--id", "dialog-cancel-btn", "--ready")["ok"]
                cov_res = run_cli_allow_fail(cli_bin, endpoint, token, epoch, "act", "--point", sb_pt, "--action", "click")
                assert cov_res.get("ok") and cov_res["data"]["outcome"].get("routedPublicId") != "save-settings-btn", (
                    f"click at covered save-settings-btn coords must not route to save-settings-btn under overlay: {cov_res}"
                )
                # Close dialog if backdrop click did not dismiss it
                chk_dlg = run_cli(cli_bin, endpoint, token, epoch, "query", "--id", "dialog-cancel-btn")
                if chk_dlg["data"]["matches"]:
                    run_cli(cli_bin, endpoint, token, epoch, "act", "dialog-cancel-btn", "--action", "click")
                    assert run_cli(cli_bin, endpoint, token, epoch, "wait", "--id", "dialog-cancel-btn", "--state", "absent")["ok"]

                inv_res = run_cli_allow_fail(cli_bin, endpoint, token, epoch, "invoke", "theme-toggle-btn", "--action", "click")
                assert inv_res.get("ok") and inv_res["data"]["outcome"]["route"] == "framework_invoke", inv_res
                assert inv_res["data"]["receipt"]["stages"]["HostDispatchComplete"]["status"] == "not_required", inv_res
                # The native host waits 500 ms for the draw before returning.
                # A pending receipt never counts as a draw. Independently
                # observe this exact Scene, including after a slow first draw.
                invoke_out = inv_res["data"]["outcome"]
                assert invoke_out["sceneCommitted"] and invoke_out["frameworkFlushed"], inv_res
                drawn = wait_rendered_settled(cli_bin, endpoint, token, epoch)
                assert drawn["renderedSceneRevision"] == invoke_out["sceneRevision"], inv_res
                for phase in ("LayoutComplete", "FrameComplete"):
                    stage = inv_res["data"]["receipt"]["stages"][phase]
                    assert stage["scene_revision"] == invoke_out["sceneRevision"], inv_res
                    if invoke_out["frameChanged"]:
                        assert stage["status"] == "complete" and stage["frame_id"] == invoke_out["frameId"], inv_res
                    else:
                        assert stage["status"] == "pending" and stage["frame_id"] is None, inv_res
                        assert drawn["frameId"] != invoke_out["frameId"], inv_res
                smoke_info["slice2_rune_host_input"] = {
                    "type_focused_input": True,
                    "double_click_dispatched": True,
                    "covered_overlay_blocked_underneath": True,
                    "framework_invoke_not_required_host": True,
                    "framework_invoke_frame": drawn["frameId"],
                    "framework_invoke_receipt": inv_res["data"]["receipt"]["stages"]["FrameComplete"]["status"],
                }

            if expect_scope_debug and framework != "uikit":
                smoke_info["debugger"] = verify_scope_debug(
                    cli_bin, endpoint, token, epoch, bundle, window, cx, cy
                )

            # Loopback MCP endpoint check
            ssl_ctx = ssl.create_default_context()
            ssl_ctx.check_hostname = False
            ssl_ctx.verify_mode = ssl.CERT_NONE
            for mid, method, params in [
                (1, "initialize", {}),
                (2, "tools/list", {}),
                (3, "tools/call", {"name": "ui.observe", "arguments": {}}),
            ]:
                req = urllib.request.Request(
                    f"{endpoint}/mcp",
                    data=json.dumps({"jsonrpc": "2.0", "id": mid, "method": method, "params": params}).encode(),
                    headers={"Content-Type": "application/json", "Authorization": f"Bearer {token}"},
                    method="POST",
                )
                with urllib.request.urlopen(req, context=ssl_ctx, timeout=5) as resp:
                    assert "result" in json.loads(resp.read().decode())

            smoke_info.update({
                "xdotool_click": [cx, cy],
                "screenshot": png_stats,
                "mcp_verified": True,
                "scope_debug_verified": expect_scope_debug and framework != "uikit",
            })
            if framework == "uikit":
                wait_rendered_settled(cli_bin, endpoint, token, epoch)
                q_tab = run_cli(cli_bin, endpoint, token, epoch, "query", "--id", "tab-compositor-btn")
                tb = q_tab["data"]["matches"][0]["bounds"]
                window.click(tb["x"] + tb["width"] / 2, tb["y"] + tb["height"] / 2)
                # First use of the effect pipelines can compile Vulkan shaders.
                # This deadline is for readiness, never a performance threshold.
                assert run_cli(cli_bin, endpoint, token, epoch, "wait", "--id", "compositor-rotated-btn",
                               "--ready", "--timeout-ms", "90000")["ok"]
                wait_rendered_settled(cli_bin, endpoint, token, epoch, timeout_s=90)
                q_stage = run_cli(cli_bin, endpoint, token, epoch, "query", "--id", "compositor-transform-stage")
                sb = q_stage["data"]["matches"][0]["bounds"]
                # Click un-transformed decoy rect (left=20..96, top=10..40 relative to stage): must miss rotated button
                window.click(sb["x"] + 45, sb["y"] + 22)
                assert run_cli(cli_bin, endpoint, token, epoch, "wait", "--id", "compositor-stage-miss-label", "--text", "Stage misses: 1", "--ready")["ok"]
                wait_rendered_settled(cli_bin, endpoint, token, epoch)
                # Derive the transformed center independently from the layout
                # rectangle. The test button rotates 90° around its top left.
                window.click(sb["x"] + 20 + 130 - 15 * 1.25, sb["y"] + 10 + 20 + 38 * 1.25)
                assert run_cli(cli_bin, endpoint, token, epoch, "wait", "--id", "compositor-rotated-label", "--text", "Rotated clicks: 1", "--ready")["ok"]
                wait_rendered_settled(cli_bin, endpoint, token, epoch)

                stats = run_cli(cli_bin, endpoint, token, epoch, "render", "stats")["data"]
                samples = [verify_compositor(stats, uikit_renderer)]
                matrix = run_cli(cli_bin, endpoint, token, epoch, "matrix")["data"]["activeTarget"]
                assert matrix["backend"] == "rune" and matrix["executionMode"] == "native-window"
                boxes = {"transform-stage": sb}
                for name in ("crisp-sibling", "content-blur-auto", "backdrop-stage", "opacity-group"):
                    query = run_cli(cli_bin, endpoint, token, epoch, "query", "--id", f"compositor-{name}")
                    boxes[name] = query["data"]["matches"][0]["bounds"]
                screenshot = out_dir / f"linux-{arch}-uikit-compositor.png"
                window.screenshot(screenshot)
                smoke_info["compositor_e2e"] = {
                    "rotated_hit_verified": True,
                    "untransformed_decoy_missed": True,
                    "render_stats": stats,
                    "requested_renderer": uikit_renderer,
                    "drawn_renderers": samples,
                    "renderer": matrix["gpuRenderer"],
                    "sample_bounds": boxes,
                    "screenshot": check_png_non_blank(screenshot),
                    "samples": check_effect_pixels(screenshot, boxes),
                }
                if uikit_renderer == "cpu":
                    def capture_blur(target, label, step):
                        query = run_cli(cli_bin, endpoint, token, epoch, "query", "--id", target)
                        box = query["data"]["matches"][0]["bounds"]
                        point = [round(box["x"] + box["width"] / 2), round(box["y"] + box["height"] / 2)]
                        window.click(*point)
                        smoke_info.setdefault("blur_clicks", []).append({"target": target, "point": point})
                        run_cli(cli_bin, endpoint, token, epoch, "wait", "--id", "compositor-blur-state",
                                "--text", label, "--ready")
                        state = wait_rendered_settled(cli_bin, endpoint, token, epoch)
                        painted = run_cli(cli_bin, endpoint, token, epoch, "render", "stats")["data"]
                        assert painted["revision"] == state["renderedSceneRevision"]
                        shot = out_dir / f"linux-{arch}-uikit-blur-{step}.png"
                        window.screenshot(shot)
                        return shot, painted

                    smoke_info["blur_cycle"] = measure_blur_cycle(screenshot, boxes, stats, capture_blur)
                    last = smoke_info["blur_cycle"][-1]
                    smoke_info["blur_degradation"] = measure_blur_degradation(
                        out_dir / last["file"], boxes, last["stats"], capture_blur)
                # Validate both directions through the public control command
                # against painted child geometry, not the stationary viewport.
                def painted_node(identifier):
                    return run_cli(cli_bin, endpoint, token, epoch, "query", "--id", identifier)["data"]

                previous = run_cli(cli_bin, endpoint, token, epoch, "render", "stats")["data"]
                verify_compositor(previous, uikit_renderer)
                start = read_scroll_view(painted_node, previous["revision"])
                assert all(start[name] == box for name, box in boxes.items()), "initial layout changed"
                smoke_info["scroll_view"] = start
                smoke_info["scroll_frames"] = []
                ys = [sb["y"]]
                for delta in (-120, 120):
                    moved = run_cli(cli_bin, endpoint, token, epoch, "act", "showcase-scroll-body",
                                    "--action", "scroll", "--value", json.dumps([0, delta]))
                    assert moved["ok"], moved

                    def painted_position():
                        matches = painted_node("compositor-transform-stage")["matches"]
                        if matches and (box := matches[0].get("bounds")):
                            if (box["y"] - ys[-1]) * delta > 0:
                                return box
                        return None

                    ys.append(until(painted_position, "scroll offset in painted layout", timeout=12)["y"])
                    after = run_cli(cli_bin, endpoint, token, epoch, "render", "stats")["data"]
                    view = read_scroll_view(painted_node, after["revision"])
                    assert view["transform-stage"]["y"] == ys[-1], "unstable child position"
                    frame = check_scroll_receipt(moved["data"], previous, after)
                    label = "returned" if delta > 0 else "scrolled"
                    shot = out_dir / f"linux-{arch}-uikit-{label}.png"
                    window.screenshot(shot)
                    proof = check_scroll_frame(start, view, previous, after, uikit_renderer, shot, returning=delta > 0)
                    proof.update(frame=frame, file=shot.name, screenshot=check_png_non_blank(shot), view=view, stats=after)
                    smoke_info["scroll_frames"].append(proof)
                    sample = compositor_sample(after)
                    assert sample["drawn_frames"] > samples[-1]["drawn_frames"], "missing scroll frame"
                    samples.append(sample)
                    previous = after
                assert abs(ys[0] - ys[-1]) < 1, ys
                smoke_info["scroll_stage_y"] = ys
            if framework == "redux":
                subprocess.check_call([
                    "node",
                    "tools/run-ts.mjs",
                    "tests/ts/run-live-intervention-and-replay-e2e.ts",
                    "--principal", "cli-dev",
                    "--endpoint", endpoint,
                    "--bundle", bundle,
                ], env=control_env(token, base=env))
                acq_post = run_cli(cli_bin, endpoint, token, None, "acquire", "--role", "controller")
                epoch = acq_post["data"]["lease_epoch"]

            before_blank = wait_rendered_settled(cli_bin, endpoint, token, epoch)
            blank_res = run_cli(cli_bin, endpoint, token, epoch, "act", "--point", "5,5", "--action", "click")
            assert blank_res["ok"] and blank_res["data"]["outcome"]["eventDispatched"] is True, blank_res
            assert blank_res["data"]["outcome"]["listenerInvoked"] is False, blank_res
            assert blank_res["data"]["receipt"]["stages"]["FrameworkFlushComplete"]["status"] == "not_required", blank_res
            stages = blank_res["data"]["receipt"]["stages"]
            assert stages["HostDispatchComplete"]["status"] == "complete", blank_res
            assert stages["SceneCommitComplete"]["status"] == "not_required", blank_res
            # A blank click can clear keyboard focus and repaint Rune's
            # focus ring without invoking JS or committing a new Scene.
            outcome = blank_res["data"]["outcome"]
            assert outcome["focusNodeId"] is None and not outcome["sceneCommitted"], blank_res
            assert outcome["sceneRevision"] == before_blank["renderedSceneRevision"], blank_res
            for phase in ("LayoutComplete", "FrameComplete"):
                stage = stages[phase]
                if outcome["frameChanged"]:
                    assert stage["status"] == "complete", blank_res
                    assert stage["frame_id"] == outcome["frameId"] != before_blank["frameId"], blank_res
                    assert stage["scene_revision"] == outcome["sceneRevision"], blank_res
                else:
                    assert stage["status"] == "not_required" and stage["frame_id"] is None, blank_res
            smoke_info.setdefault("slice2_rune_host_input", {}).update(
                blank_point_not_required=True, blank_point_frame=stages["FrameComplete"]["status"],
            )

            # Reload cleanly so TS runtime suite executes from a pristine gen-2/reset UI state
            run_cli(cli_bin, endpoint, token, epoch, "reload")
        else:
            # Wait for first frame in bench mode
            for _ in range(120):
                st = run_cli(cli_bin, endpoint, token, None, "status")
                if st.get("ok") and (st["data"].get("telemetry") or {}).get("frame_seq", 0) >= 1:
                    break
                time.sleep(0.1)

        out_json = out_dir / f"linux-{arch}-{framework}-{mode}.json"
        ts_cmd = [
            "node",
            "tools/run-ts.mjs",
            "tests/ts/run-runtime-suite.ts",
            "--principal", "cli-dev",
            "--endpoint", endpoint,
            "--framework", framework,
            "--mode", mode,
            "--platform", "linux",
            "--arch", arch,

            "--steps", str(steps),
            "--replays", str(replays if mode == "full" and framework != "uikit" else 0),
            "--out", str(out_json),
        ]
        if mode == "full":
            ts_cmd.extend(["--require-capture", "--smoke-json", json.dumps(smoke_info)])
        subprocess.check_call(ts_cmd, env=control_env(token, base=env))
        summary = json.loads(out_json.read_text(encoding="utf-8"))
        print(f"XVFB_E2E_PASS:{json.dumps(summary)}")
        return summary
    finally:
        app_proc.terminate()
        try:
            app_proc.wait(timeout=3)
        except subprocess.TimeoutExpired:
            app_proc.kill()
            app_proc.wait()


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--app-bin", default="target/debug/cavetto-dev-host")
    parser.add_argument("--cli-bin", default="target/debug/cavetto-dev")
    parser.add_argument("--bundle", default="dist/settings-solid.debug.js")
    parser.add_argument("--framework", default="solid", choices=["solid", "uikit", "redux"])
    parser.add_argument("--uikit-renderer", default="gpu", choices=["gpu", "cpu", "auto"],
                        help="Require Vulkan (default), CPU without Vulkan, or observe Rune's automatic selection")
    parser.add_argument("--all", action="store_true", help="Run full Solid 2.0 + Redux + UIKit + Solid reactive host bench")
    parser.add_argument("--mode", default="full", choices=["full", "bench", "nested-scroll"])
    parser.add_argument("--profile", default="debug")
    parser.add_argument("--tls", action="store_true")
    parser.add_argument("--expect-scope-debug", action="store_true")
    parser.add_argument("--steps", type=int, default=20)
    parser.add_argument("--replays", type=int, default=20)
    parser.add_argument("--out-dir", default="results/standard-suite")
    args = parser.parse_args()

    out_dir = Path(args.out_dir)
    if args.mode == "nested-scroll":
        if not __debug__ or args.all or args.framework != "uikit" or args.uikit_renderer == "auto":
            parser.error("nested-scroll requires assertions, --framework uikit and a CPU or GPU renderer")
        if out_dir.exists() and any(out_dir.iterdir()):
            parser.error("nested-scroll requires a fresh output directory")
    out_dir.mkdir(parents=True, exist_ok=True)

    if args.all:
        for fw in ("solid",):
            run_single(
                args.app_bin,
                args.cli_bin,
                f"dist/settings-{fw}.debug.js",
                fw,
                "full",
                args.profile,
                args.tls,
                args.expect_scope_debug and fw == "solid",
                args.replays if fw == "solid" else 5,
                args.steps,
                out_dir,
            )
            run_single(
                args.app_bin,
                args.cli_bin,
                f"dist/{fw}.js",
                fw,
                "bench",
                args.profile,
                args.tls,
                False,
                0,
                30,
                out_dir,
            )
        run_single(
            args.app_bin,
            args.cli_bin,
            "dist/uikit-showcase.debug.js",
            "uikit",
            "full",
            args.profile,
            args.tls,
            False,
            0,
            args.steps,
            out_dir,
            args.uikit_renderer,
        )
        return 0

    run_single(
        args.app_bin,
        args.cli_bin,
        args.bundle,
        args.framework,
        args.mode,
        args.profile,
        args.tls,
        args.expect_scope_debug,
        args.replays,
        args.steps,
        out_dir,
        args.uikit_renderer,
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
