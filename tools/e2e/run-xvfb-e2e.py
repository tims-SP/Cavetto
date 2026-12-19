#!/usr/bin/env python3
"""
Real Xvfb + Mesa LIBGL_ALWAYS_SOFTWARE=1 Standard Test & Benchmark Launcher.

Thin platform launcher responsible for:
1. Booting headless Xvfb + Lavapipe Vulkan/OpenGL and `cavetto-dev-host`
2. Running real X11 `xdotool` OS mouse input Smoke + root PNG screenshot check (`stddev > 1.0`)
3. Optionally verifying interactive SpiderMonkey scope-debugger pause/stack/step/continue
4. Delegating L4/L5/L6 verification + 20x replay + latency baseline capture to
   the unified TypeScript suite (`tests/ts/run-runtime-suite.ts`)
"""

import argparse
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

from dev_credentials import control_env, session_token


def run_cli(cli_bin: str, endpoint: str, token: str, epoch: int | None, *args: str) -> dict:
    cmd = [cli_bin, "--endpoint", endpoint]
    if epoch is not None:
        cmd.extend(["--lease-epoch", str(epoch)])
    cmd.extend(args)
    out = subprocess.check_output(cmd, env=control_env(token), text=True, stderr=subprocess.PIPE, timeout=25)
    return json.loads(out)


def run_cli_allow_fail(cli_bin: str, endpoint: str, token: str, epoch: int | None, *args: str) -> dict:
    cmd = [cli_bin, "--endpoint", endpoint]
    if epoch is not None:
        cmd.extend(["--lease-epoch", str(epoch)])
    cmd.extend(args)
    proc = subprocess.run(cmd, env=control_env(token), text=True, capture_output=True, timeout=25)
    raw = (proc.stdout or proc.stderr or "{}").strip()
    return json.loads(raw)


def check_png_non_blank(png_path: Path) -> dict:
    img = Image.open(png_path).convert("RGB")
    stat = ImageStat.Stat(img)
    stddev = max(stat.stddev)
    assert img.size[0] >= 800 and img.size[1] >= 600, f"Unexpected capture size {img.size}"
    assert stddev > 1.0, f"Captured screenshot appears blank/solid color (stddev={stddev})"
    return {"width": img.size[0], "height": img.size[1], "max_stddev": round(stddev, 2)}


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
            # Let GPUI complete end_frame hitbox swap before delivering OS X11 input.
            time.sleep(0.05)
            return data
        time.sleep(0.03)
    raise AssertionError(f"Timed out waiting for renderedSceneRevision to catch up: {last}")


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
) -> dict:
    work_dir = Path(tempfile.mkdtemp(prefix=f"cavetto-xvfb-{framework}-{mode}-"))
    display_num = next(n for n in range(98, 125) if not Path(f"/tmp/.X{n}-lock").exists())
    display = f":{display_num}"
    env = control_env()
    env["DISPLAY"] = display
    env["LIBGL_ALWAYS_SOFTWARE"] = "1"
    env["MESA_GL_VERSION_OVERRIDE"] = "3.3"
    lvp_icd = Path("/usr/share/vulkan/icd.d/lvp_icd.json")
    if lvp_icd.exists():
        env["VK_ICD_FILENAMES"] = str(lvp_icd)

    xvfb = subprocess.Popen(
        ["Xvfb", display, "-screen", "0", "1280x800x24", "-ac", "+extension", "GLX", "+render", "-noreset"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    time.sleep(0.8)

    app_fw = "solid" if framework in ("uikit", "redux") else framework
    token = session_token()
    app_cmd = [
        app_bin,
        "--bundle", bundle,
        "--framework", app_fw,
        "--profile", profile,
        "--listen", "127.0.0.1:0",
        "--data-dir", str(work_dir / "data"),
    ]
    if tls:
        app_cmd.append("--tls")

    app_proc = subprocess.Popen(
        app_cmd,
        env=control_env(token, base=env),
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        bufsize=1,
    )

    ready_info = None
    deadline = time.time() + 30.0
    try:
        assert app_proc.stdout is not None
        while time.time() < deadline:
            line = app_proc.stdout.readline()
            if not line:
                if app_proc.poll() is not None:
                    raise RuntimeError(f"cavetto-dev-host exited early with rc={app_proc.returncode}")
                continue
            if line.startswith("CAVETTO_DEV_HOST_READY:"):
                ready_info = json.loads(line[len("CAVETTO_DEV_HOST_READY:"):])
                break
        if not ready_info:
            raise TimeoutError("Timed out waiting for CAVETTO_DEV_HOST_READY")

        endpoint = ready_info["endpoint"]
        arch = platform.machine()
        smoke_info: dict = {}

        if mode == "full":
            acq = run_cli(cli_bin, endpoint, token, None, "acquire", "--role", "controller")
            epoch = acq["data"]["lease_epoch"]
            probe_target = "tab-overlays-btn" if framework == "uikit" else "theme-toggle-btn"

            q_target = None
            for _ in range(200):
                q_target = run_cli(cli_bin, endpoint, token, epoch, "query", "--id", probe_target)
                matches = q_target["data"].get("matches", [])
                if matches and matches[0].get("bounds") and matches[0]["bounds"].get("width", 0) > 0:
                    break
                time.sleep(0.1)
            assert q_target and q_target["data"]["matches"][0].get("bounds"), f"Expected prepaint bounds, got {q_target}"

            # Real X11 pointer Smoke via xdotool at GPUI prepaint bounds
            b = q_target["data"]["matches"][0]["bounds"]
            win_x, win_y = 0, 0
            try:
                wid = subprocess.check_output(
                    ["xdotool", "search", "--onlyvisible", "--pid", str(app_proc.pid)],
                    env=env,
                    text=True,
                ).strip().splitlines()[-1]
                geom = subprocess.check_output(["xdotool", "getwindowgeometry", "--shell", wid], env=env, text=True)
                for gl in geom.splitlines():
                    if gl.startswith("X="):
                        win_x = int(gl.split("=")[1])
                    elif gl.startswith("Y="):
                        win_y = int(gl.split("=")[1])
            except Exception:
                pass
            cx = int(win_x + b["x"] + b["width"] / 2)
            cy = int(win_y + b["y"] + b["height"] / 2)
            settled_obs = wait_rendered_settled(cli_bin, endpoint, token, epoch)
            rev_before = settled_obs["sceneRevision"]
            subprocess.run(["xdotool", "mousemove", str(cx), str(cy), "click", "1"], env=env, check=True)
            clicked = False
            for _ in range(30):
                obs_after = run_cli(cli_bin, endpoint, token, epoch, "observe")
                if obs_after["data"]["sceneRevision"] > rev_before:
                    clicked = True
                    break
                time.sleep(0.05)
            assert clicked, f"Real X11 click at ({cx},{cy}) did not mutate Scene revision!"

            raw_png = work_dir / "xvfb-root.png"
            subprocess.check_call(["import", "-window", "root", str(raw_png)], env=env)
            png_stats = check_png_non_blank(raw_png)

            if mode == "full":
                blank_res = run_cli(cli_bin, endpoint, token, epoch, "act", "--point", "5,5", "--action", "click")
                assert blank_res["ok"] and blank_res["data"]["outcome"]["eventDispatched"] is True, blank_res
                assert blank_res["data"]["outcome"]["listenerInvoked"] is False, blank_res
                assert blank_res["data"]["receipt"]["stages"]["FrameworkFlushComplete"]["status"] == "not_required", blank_res
                assert blank_res["data"]["receipt"]["stages"]["FrameComplete"]["status"] == "not_required", blank_res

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
                    assert inv_res["data"]["receipt"]["stages"]["FrameComplete"]["status"] == "complete", inv_res
                    smoke_info["slice2_gpui_host_input"] = {
                        "blank_point_not_required": True,
                        "type_focused_input": True,
                        "double_click_dispatched": True,
                        "covered_overlay_blocked_underneath": True,
                        "framework_invoke_not_required_host": True,
                    }

            if expect_scope_debug and framework != "uikit":
                tgts = run_cli(cli_bin, endpoint, token, epoch, "debug", "targets")
                assert tgts["data"]["targets"][0]["scope_debug_supported"] is True
                paused = run_cli(cli_bin, endpoint, token, epoch, "debug", "pause")
                pause_id = paused["data"]["pause"]["pause_id"]
                assert len(paused["data"]["pause"]["frames"]) >= 1
                bp_file = paused["data"]["pause"]["frames"][0].get("fileName") or "<cavetto-bundle>"
                assert run_cli(cli_bin, endpoint, token, epoch, "debug", "stack", pause_id)["ok"]
                assert run_cli(cli_bin, endpoint, token, epoch, "debug", "step-over", pause_id)["ok"]
                assert run_cli(cli_bin, endpoint, token, epoch, "debug", "continue", pause_id)["ok"]

                src_lines = Path(bundle).read_text(encoding="utf-8", errors="ignore").splitlines()
                bp_fn_line = next(
                    (idx + 1 for idx, ln in enumerate(src_lines) if "function dispatchHostEvent(" in ln),
                    None,
                )
                assert bp_fn_line is not None, f"Missing dispatchHostEvent in {bundle}"
                fn_snippet = "\n".join(src_lines[bp_fn_line - 1 : min(len(src_lines), bp_fn_line + 15)])
                list_m = re.search(r"\bconst\s+([A-Za-z_$][\w$]*)\s*=\s*Array\.isArray\(", fn_snippet)
                stop_m = re.search(r"\blet\s+([A-Za-z_$][\w$]*)\s*=\s*false\b", fn_snippet)
                list_var = list_m.group(1) if list_m else "list"
                stop_var = stop_m.group(1) if stop_m else "stopped"
                stop_bp_line = next(
                    (
                        idx + 1
                        for idx in range(bp_fn_line - 1, min(len(src_lines), bp_fn_line + 15))
                        if f"if ({stop_var} || !ev)" in src_lines[idx]
                    ),
                    bp_fn_line + 4,
                )
                bp_res = run_cli(cli_bin, endpoint, token, epoch, "debug", "breakpoint", bp_file, str(stop_bp_line))
                assert bp_res["ok"], f"native debug breakpoint failed: {bp_res}"
                rev_pre_bp = run_cli(cli_bin, endpoint, token, epoch, "observe")["data"]["sceneRevision"]
                subprocess.check_call(
                    ["xdotool", "mousemove", "--sync", str(cx), str(cy), "click", "1"],
                    env=env,
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.DEVNULL,
                )
                time.sleep(0.15)
                bp_pause = None
                for _ in range(40):
                    p_try = run_cli(cli_bin, endpoint, token, epoch, "debug", "pause")
                    frames_try = (p_try.get("data") or {}).get("pause", {}).get("frames") or []
                    if (
                        frames_try
                        and frames_try[0].get("functionName") == "dispatchHostEvent"
                        and int(frames_try[0].get("line", 0)) >= stop_bp_line
                    ):
                        bp_pause = p_try
                        break
                    if frames_try:
                        run_cli(cli_bin, endpoint, token, epoch, "debug", "continue", p_try["data"]["pause"]["pause_id"])
                    time.sleep(0.05)
                assert bp_pause is not None, "Timed out waiting for Native dispatchHostEvent breakpoint pause"
                bp_pause_id = bp_pause["data"]["pause"]["pause_id"]

                eval_read = run_cli(cli_bin, endpoint, token, epoch, "debug", "eval-frame", bp_pause_id, "0", stop_var)
                assert eval_read["ok"] and eval_read["data"]["eval"]["ok"] is True, f"native eval read failed: {eval_read}"
                assert eval_read["data"]["eval"]["value"].get("value") is False, f"expected {stop_var}===false: {eval_read}"

                eval_mut = run_cli(cli_bin, endpoint, token, epoch, "debug", "eval-frame", bp_pause_id, "0", f"{stop_var} = true")
                assert eval_mut["ok"] and eval_mut["data"]["eval"]["ok"] is True, f"native eval mutate failed: {eval_mut}"
                assert eval_mut["data"]["eval"]["value"].get("value") is True, f"expected {stop_var}=true return: {eval_mut}"

                eval_const_err = run_cli(cli_bin, endpoint, token, epoch, "debug", "eval-frame", bp_pause_id, "0", f"{list_var} = []")
                assert eval_const_err["ok"] and eval_const_err["data"]["eval"]["ok"] is False, (
                    f"const reassignment must return eval.ok=false: {eval_const_err}"
                )

                eval_stale = run_cli_allow_fail(
                    cli_bin, endpoint, token, epoch, "debug", "eval-frame", bp_pause_id, "0", stop_var, "--revision", "rev-stale"
                )
                assert eval_stale.get("ok") is False and (eval_stale.get("error") or {}).get("code") == "REVISION_MISMATCH", (
                    f"expected REVISION_MISMATCH on stale revision: {eval_stale}"
                )

                assert run_cli(cli_bin, endpoint, token, epoch, "debug", "continue", bp_pause_id)["ok"]
                time.sleep(0.12)
                rev_post_bp = run_cli(cli_bin, endpoint, token, epoch, "observe")["data"]["sceneRevision"]
                assert rev_post_bp == rev_pre_bp, (
                    f"expected stopped=true L4 mutation to short-circuit click handler (rev {rev_pre_bp} vs {rev_post_bp})"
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

            smoke_info = {
                "xdotool_click": [cx, cy],
                "screenshot": png_stats,
                "mcp_verified": True,
                "scope_debug_verified": expect_scope_debug and framework != "uikit",
            }
            if framework == "uikit":
                wait_rendered_settled(cli_bin, endpoint, token, epoch)
                q_tab = run_cli(cli_bin, endpoint, token, epoch, "query", "--id", "tab-compositor-btn")
                tb = q_tab["data"]["matches"][0]["bounds"]
                subprocess.check_call(
                    ["xdotool", "mousemove", "--sync", str(int(win_x + tb["x"] + tb["width"] / 2)), str(int(win_y + tb["y"] + tb["height"] / 2)), "click", "1"],
                    env=env,
                )
                assert run_cli(cli_bin, endpoint, token, epoch, "wait", "--id", "compositor-rotated-btn", "--ready")["ok"]
                wait_rendered_settled(cli_bin, endpoint, token, epoch)
                q_stage = run_cli(cli_bin, endpoint, token, epoch, "query", "--id", "compositor-transform-stage")
                sb = q_stage["data"]["matches"][0]["bounds"]
                # Click un-transformed decoy rect (left=20..96, top=10..40 relative to stage): must miss rotated button
                subprocess.check_call(
                    ["xdotool", "mousemove", "--sync", str(int(win_x + sb["x"] + 45)), str(int(win_y + sb["y"] + 22)), "click", "1"],
                    env=env,
                )
                assert run_cli(cli_bin, endpoint, token, epoch, "wait", "--id", "compositor-stage-miss-label", "--text", "Stage misses: 1", "--ready")["ok"]
                wait_rendered_settled(cli_bin, endpoint, token, epoch)
                q_rot = run_cli(cli_bin, endpoint, token, epoch, "query", "--id", "compositor-rotated-btn")
                rb = q_rot["data"]["matches"][0]["bounds"]
                subprocess.check_call(
                    ["xdotool", "mousemove", "--sync", str(int(win_x + rb["x"] + rb["width"] / 2)), str(int(win_y + rb["y"] + rb["height"] / 2)), "click", "1"],
                    env=env,
                )
                assert run_cli(cli_bin, endpoint, token, epoch, "wait", "--id", "compositor-rotated-label", "--text", "Rotated clicks: 1", "--ready")["ok"]
                wait_rendered_settled(cli_bin, endpoint, token, epoch)

                rs_auto = run_cli(cli_bin, endpoint, token, epoch, "render", "stats")["data"]
                assert rs_auto["compositor_layers_drawn"] > 0 and rs_auto["blur_passes_executed"] > 0 and rs_auto["backdrop_captures_executed"] > 0, (
                    f"expected live GPU compositor/blur telemetry, got {rs_auto}"
                )
                assert rs_auto["active_pool_bytes"] > 0, f"expected pooled GPU targets: {rs_auto}"

                rs_gauss = run_cli(cli_bin, endpoint, token, epoch, "render", "blur-algorithm", "gaussian")["data"]
                assert rs_gauss["active_blur_override"] == "gaussian" and rs_gauss["last_resolved_blur_algorithm"] == "gaussian", rs_gauss
                gauss_png = work_dir / "xvfb-compositor-gaussian.png"
                subprocess.check_call(["import", "-window", "root", str(gauss_png)], env=env)
                gauss_stats = check_png_non_blank(gauss_png)

                rs_kawase = run_cli(cli_bin, endpoint, token, epoch, "render", "blur-algorithm", "dual_kawase")["data"]
                assert rs_kawase["active_blur_override"] == "dual_kawase" and rs_kawase["last_resolved_blur_algorithm"] == "dual_kawase", rs_kawase
                kawase_png = work_dir / "xvfb-compositor-kawase.png"
                subprocess.check_call(["import", "-window", "root", str(kawase_png)], env=env)
                kawase_stats = check_png_non_blank(kawase_png)

                rs_restored = run_cli(cli_bin, endpoint, token, epoch, "render", "blur-algorithm", "auto")["data"]
                assert rs_restored["active_blur_override"] == "auto", rs_restored
                smoke_info["compositor_e2e"] = {
                    "rotated_hit_verified": True,
                    "untransformed_decoy_missed": True,
                    "render_stats_auto": rs_auto,
                    "render_stats_gaussian": rs_gauss,
                    "render_stats_dual_kawase": rs_kawase,
                    "screenshot_gaussian": gauss_stats,
                    "screenshot_kawase": kawase_stats,
                }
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
            "--backend", "zed-v1.30.2-gpui_linux",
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
        xvfb.terminate()
        try:
            xvfb.wait(timeout=3)
        except subprocess.TimeoutExpired:
            xvfb.kill()


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--app-bin", default="target/debug/cavetto-dev-host")
    parser.add_argument("--cli-bin", default="target/debug/cavetto-dev")
    parser.add_argument("--bundle", default="dist/settings-solid.debug.js")
    parser.add_argument("--framework", default="solid", choices=["solid", "uikit", "redux"])
    parser.add_argument("--all", action="store_true", help="Run full Solid 2.0 + Redux + UIKit + Solid reactive host bench")
    parser.add_argument("--mode", default="full", choices=["full", "bench"])
    parser.add_argument("--profile", default="debug")
    parser.add_argument("--tls", action="store_true")
    parser.add_argument("--expect-scope-debug", action="store_true")
    parser.add_argument("--steps", type=int, default=20)
    parser.add_argument("--replays", type=int, default=20)
    parser.add_argument("--out-dir", default="results/standard-suite")
    args = parser.parse_args()

    out_dir = Path(args.out_dir)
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
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
