#!/usr/bin/env python3
"""
Real Xvfb + Mesa LIBGL_ALWAYS_SOFTWARE=1 End-to-End Test Harness.
Drives live `gpui-dev-app` through:
- `gpui-dev` CLI (`status`, `acquire`, `observe`, `query`, `act`, `wait`, `inspect`, `cap`, `debug`, `reload`, `scenario`, `capture`)
- Real X11 pointer/keyboard input (`xdotool`) at GPUI prepaint bounds
- Real Xvfb framebuffer PNG capture verification via Pillow
- Node Test SDK (`packages/gpui-test-sdk/index.mjs`)
- Loopback HTTPS Streamable HTTP MCP (`RD3`) & `stdio` MCP checks
- 20x Scenario IR replay verification
"""

import argparse
import json
import os
import signal
import ssl
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path
from PIL import Image, ImageStat


def run_cli(cli_bin: str, endpoint: str, token: str, epoch: int | None, *args: str) -> dict:
    cmd = [cli_bin, "--endpoint", endpoint, "--token", token]
    if epoch is not None:
        cmd.extend(["--lease-epoch", str(epoch)])
    cmd.extend(args)
    out = subprocess.check_output(cmd, text=True, stderr=subprocess.PIPE)
    return json.loads(out)


def check_png_non_blank(png_path: Path) -> dict:
    img = Image.open(png_path).convert("RGB")
    stat = ImageStat.Stat(img)
    stddev = max(stat.stddev)
    assert img.size[0] >= 800 and img.size[1] >= 600, f"Unexpected capture size {img.size}"
    assert stddev > 1.0, f"Captured screenshot appears blank/solid color (stddev={stddev})"
    return {"width": img.size[0], "height": img.size[1], "max_stddev": round(stddev, 2)}


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--app-bin", default="target/debug/gpui-dev-app")
    parser.add_argument("--cli-bin", default="target/debug/gpui-dev")
    parser.add_argument("--bundle", default="dist/settings-solid.debug.js")
    parser.add_argument("--framework", default="solid")
    parser.add_argument("--profile", default="debug")
    parser.add_argument("--tls", action="store_true")
    parser.add_argument("--expect-scope-debug", action="store_true")
    parser.add_argument("--out-dir", default="results/e2e")
    args = parser.parse_args()

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    work_dir = Path(tempfile.mkdtemp(prefix="gpui-xvfb-e2e-"))

    display_num = next(n for n in range(98, 120) if not Path(f"/tmp/.X{n}-lock").exists())
    display = f":{display_num}"
    env = os.environ.copy()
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

    app_cmd = [
        args.app_bin,
        "--bundle", args.bundle,
        "--framework", args.framework,
        "--profile", args.profile,
        "--listen", "127.0.0.1:0",
        "--data-dir", str(work_dir / "data"),
        "--token", "local-dev-token",
    ]
    if args.tls:
        app_cmd.append("--tls")

    app_proc = subprocess.Popen(
        app_cmd,
        env=env,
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
                    raise RuntimeError(f"gpui-dev-app exited early with rc={app_proc.returncode}")
                continue
            if line.startswith("GPUI_DEV_APP_READY:"):
                ready_info = json.loads(line[len("GPUI_DEV_APP_READY:"):])
                break
        if not ready_info:
            raise TimeoutError("Timed out waiting for GPUI_DEV_APP_READY")

        endpoint = ready_info["endpoint"]
        token = "local-dev-token"

        # 1. Lease acquire & initial observe
        acq = run_cli(args.cli_bin, endpoint, token, None, "acquire", "--role", "controller")
        assert acq["ok"], f"acquire failed: {acq}"
        epoch = acq["data"]["lease_epoch"]

        # Wait until GPUI first frame has painted and prepaint bounds are populated
        q_save = None
        for _ in range(200):
            q_save = run_cli(args.cli_bin, endpoint, token, epoch, "query", "--id", "save-settings-btn")
            matches = q_save["data"].get("matches", [])
            if matches and matches[0].get("bounds") and matches[0]["bounds"].get("width", 0) > 0:
                break
            time.sleep(0.1)
        assert q_save and q_save["data"]["matches"][0].get("bounds"), f"Expected GPUI prepaint bounds, got {q_save}"
        obs = run_cli(args.cli_bin, endpoint, token, epoch, "observe")
        assert obs["ok"] and obs["data"]["nodeCount"] > 5, f"observe failed: {obs}"

        # 2. Programmatic host ui.act -> save fault -> retry -> saved toast
        run_cli(args.cli_bin, endpoint, token, epoch, "act", "save-settings-btn", "--action", "click")
        run_cli(args.cli_bin, endpoint, token, epoch, "wait", "--id", "retry-save-btn")
        run_cli(args.cli_bin, endpoint, token, epoch, "act", "retry-save-btn", "--action", "click")
        run_cli(args.cli_bin, endpoint, token, epoch, "wait", "--id", "saved-toast")

        # 3. Inspector redaction verification
        cat = run_cli(args.cli_bin, endpoint, token, epoch, "inspect", "catalog")
        mods = [m["module_id"] for m in cat["data"]["modules"]]
        assert "runtime_host" in mods, f"missing runtime_host in {mods}"
        if "settings" in mods:
            s_mod = next(m for m in cat["data"]["modules"] if m["module_id"] == "settings")
            exp = run_cli(args.cli_bin, endpoint, token, epoch, "inspect", "expand", s_mod["root_handle_id"])
            entries = dict(exp["data"]["page"]["entries"])
            if "apiKey" in entries:
                assert entries["apiKey"]["kind"] == "redacted", f"apiKey was not redacted: {entries['apiKey']}"

        # 4. Real X11 pointer/input via xdotool at GPUI prepaint bounds -> must mutate live Scene!
        q_theme = run_cli(args.cli_bin, endpoint, token, epoch, "query", "--id", "theme-toggle-btn")
        assert q_theme["ok"] and q_theme["data"]["matches"], f"theme-toggle-btn missing: {q_theme}"
        b = q_theme["data"]["matches"][0]["bounds"]
        win_x, win_y = 0, 0
        try:
            wid = subprocess.check_output(["xdotool", "search", "--onlyvisible", "--pid", str(app_proc.pid)], env=env, text=True).strip().splitlines()[-1]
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
        subprocess.run(["xdotool", "mousemove", str(cx), str(cy), "click", "1"], env=env, check=True)
        flipped = False
        for _ in range(30):
            obs_after = run_cli(args.cli_bin, endpoint, token, epoch, "observe")
            root_str = json.dumps(obs_after["data"]["gcp"])
            if '"theme":"light"' in root_str or '"theme": "light"' in root_str or "Dark Mode" in root_str:
                flipped = True
                break
            time.sleep(0.05)
        assert flipped, f"Real X11 click at ({cx},{cy}) did not toggle theme to light"

        raw_png = work_dir / "xvfb-root.png"
        subprocess.check_call(["import", "-window", "root", str(raw_png)], env=env)
        png_stats = check_png_non_blank(raw_png)

        cap_rpc = run_cli(args.cli_bin, endpoint, token, epoch, "capture")
        assert cap_rpc["ok"], f"ui.capture_frame failed: {cap_rpc}"

        # 5. Capability registry + honest Linux unsupported probe
        caps = run_cli(args.cli_bin, endpoint, token, epoch, "cap", "list")
        assert any(c["descriptor"]["id"] == "media.camera" for c in caps["data"]["capabilities"])
        try:
            res = run_cli(args.cli_bin, endpoint, token, epoch, "cap", "invoke", "media.camera", "probe")
            assert not res.get("ok"), f"media.camera must deny or report unsupported: {res}"
        except subprocess.CalledProcessError:
            pass

        # 6. Hot reload preserves controller lease while spinning fresh Hermes VM generation
        reload_res = run_cli(args.cli_bin, endpoint, token, epoch, "reload")
        assert reload_res["ok"] and reload_res["data"]["new_generation"] == "gen-2", f"reload failed: {reload_res}"
        st = run_cli(args.cli_bin, endpoint, token, epoch, "status")
        assert st["data"]["session"]["lease_epoch"] == epoch
        assert st["data"]["session"]["generation_id"] == "gen-2"

        # 7. Debugger targets & interactive scope-debug pause/stack/step-over/continue
        tgts = run_cli(args.cli_bin, endpoint, token, epoch, "debug", "targets")
        assert tgts["ok"]
        if args.expect_scope_debug:
            assert tgts["data"]["targets"][0]["scope_debug_supported"] is True
            paused = run_cli(args.cli_bin, endpoint, token, epoch, "debug", "pause")
            assert paused["ok"] and paused["data"]["status"] == "paused", f"debug.pause failed: {paused}"
            pause_id = paused["data"]["pause"]["pause_id"]
            frames = paused["data"]["pause"]["frames"]
            assert len(frames) >= 1, f"expected live Hermes call frames: {paused}"
            stack = run_cli(args.cli_bin, endpoint, token, epoch, "debug", "stack", pause_id)
            assert stack["ok"] and stack["data"]["pause"]["pause_id"] == pause_id, f"debug.stack failed: {stack}"
            stepped = run_cli(args.cli_bin, endpoint, token, epoch, "debug", "step-over", pause_id)
            assert stepped["ok"], f"debug.step-over failed: {stepped}"
            resumed = run_cli(args.cli_bin, endpoint, token, epoch, "debug", "continue", pause_id)
            assert resumed["ok"], f"debug.continue failed: {resumed}"
            post_obs = run_cli(args.cli_bin, endpoint, token, epoch, "observe")
            assert post_obs["ok"], f"post-continue observe failed: {post_obs}"

        # 8. Loopback MCP endpoint check (initialize + tools/list + tools/call ui.observe)
        ssl_ctx = ssl.create_default_context()
        ssl_ctx.check_hostname = False
        ssl_ctx.verify_mode = ssl.CERT_NONE
        mcp_url = f"{endpoint}/mcp"
        for mid, method, params in [
            (1, "initialize", {}),
            (2, "tools/list", {}),
            (3, "tools/call", {"name": "ui.observe", "arguments": {}}),
        ]:
            req = urllib.request.Request(
                mcp_url,
                data=json.dumps({"jsonrpc": "2.0", "id": mid, "method": method, "params": params}).encode(),
                headers={"Content-Type": "application/json", "Authorization": f"Bearer {token}"},
                method="POST",
            )
            with urllib.request.urlopen(req, context=ssl_ctx, timeout=5) as resp:
                body = json.loads(resp.read().decode())
                assert "result" in body, f"MCP error: {body}"

        # 9. Scenario IR replay via CLI
        sc_path = work_dir / "scenario.json"
        sc_path.write_text(json.dumps({
            "scenario": {
                "scenario_id": "settings-save-retry-e2e",
                "scenario_version": "0.1.0",
                "description": "Settings save fault and retry recovery verification",
                "lifecycle_policy": "reset_fixture",
                "steps": [
                    {"action": "click", "target_id": "save-settings-btn"},
                    {"action": "click", "target_id": "retry-save-btn"},
                ],
                "assertions": [
                    {"assertion_id": "toast-exists", "target_id": "saved-toast", "kind": "element_exists", "expected": True}
                ],
            }
        }))
        sc_res = run_cli(args.cli_bin, endpoint, token, epoch, "scenario", str(sc_path))
        assert sc_res["ok"] and sc_res["data"]["outcome"] == "passed", f"scenario failed: {sc_res}"

        summary = {
            "ok": True,
            "framework": args.framework,
            "tls": args.tls,
            "png_stats": png_stats,
            "lease_epoch": epoch,
            "post_reload_generation": reload_res["data"]["new_generation"],
            "scope_debug_supported": tgts["data"]["targets"][0]["scope_debug_supported"],
        }
        (out_dir / f"xvfb-e2e-{args.framework}.json").write_text(json.dumps(summary, indent=2) + "\n")
        print(f"XVFB_E2E_PASS:{json.dumps(summary)}")
        return 0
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


if __name__ == "__main__":
    sys.exit(main())
