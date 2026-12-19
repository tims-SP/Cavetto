#!/usr/bin/env python3
"""Thin desktop launcher (macOS Cocoa/Metal, Windows Win32/DX11, Linux) delegating test & bench to TS suite."""

import argparse
import json
import os
import platform
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from dev_credentials import control_env, session_token


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def run_cli(cli_bin: str, endpoint: str, token: str, lease_epoch: int | None, *args: str) -> dict:
    cmd = [cli_bin, "--endpoint", endpoint]
    if lease_epoch is not None:
        cmd.extend(["--lease-epoch", str(lease_epoch)])
    cmd.extend(args)
    out = subprocess.check_output(cmd, env=control_env(token), text=True, timeout=20)
    return json.loads(out)


def default_backend(sys_name: str) -> str:
    if sys_name == "Darwin":
        return "zed-v1.30.2-gpui_macos"
    if sys_name == "Windows":
        return "zed-v1.30.2-gpui_windows"
    return "zed-v1.30.2-gpui_linux"


def run_single(
    app_bin: str,
    cli_bin: str,
    framework: str,
    bundle: str,
    mode: str,
    profile: str,
    tls: bool,
    require_frame_capture: bool,
    replays: int,
    steps: int,
    out_dir: Path,
    env: dict,
) -> dict:
    port = free_port()
    token = session_token()
    scheme = "https" if tls else "http"
    endpoint = f"{scheme}://127.0.0.1:{port}"
    ready_target = (
        "app"
        if mode == "bench"
        else ("tab-overlays-btn" if framework == "uikit" else "save-settings-btn")
    )
    app_fw = "solid" if framework == "uikit" else framework
    sys_name = platform.system()
    plat_id = "macos" if sys_name == "Darwin" else sys_name.lower()
    arch_id = platform.machine().lower()

    import shutil
    td_path = Path(tempfile.mkdtemp(prefix="cavetto-xplat-e2e-"))
    data_dir = td_path / "runtime-data"
    cmd = [
        app_bin,
        "--bundle", bundle,
        "--framework", app_fw,
        "--profile", profile,
        "--listen", f"127.0.0.1:{port}",
        "--data-dir", str(data_dir),
    ]
    if tls:
        cmd.append("--tls")
    if framework == "uikit":
        # The Compositor tab's G4/G5 blur card sits below the 680pt default fold; culled
        # off-screen layers never execute blur passes, so give the host a taller window.
        cmd += ["--width", "1000", "--height", "960"]

    import collections
    import threading
    log_tail: collections.deque[str] = collections.deque(maxlen=80)
    app_proc = subprocess.Popen(cmd, env=control_env(token, base=env), stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")

    def drain_stdout():
        assert app_proc.stdout is not None
        for line in app_proc.stdout:
            log_tail.append(line.rstrip("\r\n"))

    reader = threading.Thread(target=drain_stdout, daemon=True)
    reader.start()
    try:
        ready = False
        for _ in range(120):
            if app_proc.poll() is not None:
                break
            try:
                st = run_cli(cli_bin, endpoint, token, None, "status")
                if st.get("ok"):
                    obs = run_cli(cli_bin, endpoint, token, None, "observe")
                    if obs.get("ok") and ready_target in json.dumps(obs):
                        ready = True
                        break
            except Exception:
                pass
            time.sleep(0.25)
        if not ready:
            reader.join(timeout=1)
            logs = "\n".join(log_tail)[:2000]
            raise RuntimeError(f"cavetto-dev-host ({framework}/{mode}) failed readiness on {sys_name}: {logs}")

        st = run_cli(cli_bin, endpoint, token, None, "status")
        db5 = st["data"]["storeHealth"]["db5_capability"]
        assert db5["durable_wal"] is True, f"unexpected DB5 capability: {db5}"

        out_json = out_dir / f"{plat_id}-{arch_id}-{framework}-{mode}.json"
        ts_cmd = [
            "node",
            "tools/run-ts.mjs",
            "tests/ts/run-runtime-suite.ts",
            "--endpoint", endpoint,
            "--framework", framework,
            "--mode", mode,
            "--platform", plat_id,
            "--arch", arch_id,
            "--backend", default_backend(sys_name),
            "--steps", str(steps),
            "--replays", str(replays if mode == "full" and framework != "uikit" else 0),
            "--out", str(out_json),
        ]
        if require_frame_capture and mode == "full":
            ts_cmd.append("--require-capture")

        subprocess.check_call(ts_cmd, env=control_env(token, base=env))
        return json.loads(out_json.read_text(encoding="utf-8"))
    finally:
        app_proc.terminate()
        try:
            app_proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            app_proc.kill()
            app_proc.wait(timeout=3)
        shutil.rmtree(td_path, ignore_errors=True)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--framework", default="solid", choices=["solid", "uikit"])
    ap.add_argument("--all", action="store_true", help="Run Solid 2.0 + 81-component UIKit + Solid reactive host bench")
    ap.add_argument("--mode", default="full", choices=["full", "bench"])
    ap.add_argument("--bundle", default=None)
    ap.add_argument("--profile", default="release", choices=["debug", "release"])
    ap.add_argument("--tls", action="store_true")
    ap.add_argument("--require-frame-capture", action="store_true")
    ap.add_argument("--steps", type=int, default=20)
    ap.add_argument("--replays", type=int, default=20)
    ap.add_argument("--app-bin", default=None)
    ap.add_argument("--cli-bin", default=None)
    ap.add_argument("--out-dir", default="results/standard-suite")
    args = ap.parse_args()

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    exe_suffix = ".exe" if os.name == "nt" else ""
    target_dir = Path("target") / ("release" if args.profile == "release" and Path(f"target/release/cavetto-dev-host{exe_suffix}").exists() else "debug")
    app_bin = str(Path(args.app_bin or (target_dir / f"cavetto-dev-host{exe_suffix}")))
    cli_bin = str(Path(args.cli_bin or (target_dir / f"cavetto-dev{exe_suffix}")))

    env = control_env()
    xvfb = None
    if platform.system() == "Darwin":
        env.setdefault("GPUI_MACOS_DISABLE_METAL_DISPLAY_LINK", "1")
    elif platform.system() == "Linux" and not env.get("DISPLAY"):
        disp = ":94"
        xvfb = subprocess.Popen(
            ["Xvfb", disp, "-screen", "0", "1280x800x24", "-ac", "+extension", "GLX", "+render", "-noreset"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        env["DISPLAY"] = disp
        env.setdefault("LIBGL_ALWAYS_SOFTWARE", "1")
        env.setdefault("VK_ICD_FILENAMES", "/usr/share/vulkan/icd.d/lvp_icd.json")
        time.sleep(0.5)

    try:
        if args.all:
            for fw in ("solid",):
                res = run_single(
                    app_bin,
                    cli_bin,
                    fw,
                    f"dist/settings-{fw}.debug.js",
                    "full",
                    args.profile,
                    args.tls,
                    args.require_frame_capture,
                    args.replays if fw == "solid" else 5,
                    args.steps,
                    out_dir,
                    env,
                )
                print("XPLAT_E2E_PASS:" + json.dumps(res))
                bench_res = run_single(
                    app_bin,
                    cli_bin,
                    fw,
                    f"dist/{fw}.js",
                    "bench",
                    args.profile,
                    args.tls,
                    False,
                    0,
                    30,
                    out_dir,
                    env,
                )
                print("XPLAT_BENCH_PASS:" + json.dumps(bench_res))
            uikit_res = run_single(
                app_bin,
                cli_bin,
                "uikit",
                "dist/uikit-showcase.debug.js",
                "full",
                args.profile,
                args.tls,
                args.require_frame_capture,
                0,
                args.steps,
                out_dir,
                env,
            )
            print("XPLAT_E2E_PASS:" + json.dumps(uikit_res))
        else:
            default_bundle = (
                f"dist/{args.framework}.js"
                if args.mode == "bench"
                else ("dist/uikit-showcase.debug.js" if args.framework == "uikit" else f"dist/settings-{args.framework}.debug.js")
            )
            res = run_single(
                app_bin,
                cli_bin,
                args.framework,
                args.bundle or default_bundle,
                args.mode,
                args.profile,
                args.tls,
                args.require_frame_capture,
                args.replays,
                args.steps,
                out_dir,
                env,
            )
            print("XPLAT_E2E_PASS:" + json.dumps(res))
    finally:
        if xvfb is not None:
            xvfb.terminate()
            xvfb.wait(timeout=5)
    return 0


if __name__ == "__main__":
    sys.exit(main())
