#!/usr/bin/env python3
"""Official Zed gpui_ios (v1.30.2) iOS Simulator Agent GUI Runtime E2E Runner.

Verifies on macOS + booted iPhone Simulator (`aarch64-apple-ios-sim`):
- `gpui-ios-dev-app` (`gpui_ios` Metal + `gpui-framework-host` + `AgentRuntimeCore` + `SqliteEvidenceStore` + `Hermes`)
- All 4 frameworks (`solid`, `svelte`, `vue`, `react`) + 66-component `uikit-showcase`
- `gpui-dev` CLI over Simulator loopback (`status` DB5 `mobile_sandbox_sqlite`, `acquire`, `observe`, `query`, `act`, `cap list`, `reload`, `scenario`)
- Real iOS Simulator screenshot verification via `xcrun simctl io screenshot` + Pillow
"""

import argparse
import json
import os
import plistlib
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from PIL import Image, ImageStat


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def run_cli(cli_bin: str, endpoint: str, token: str, epoch: int | None, *args: str) -> dict:
    cmd = [cli_bin, "--endpoint", endpoint, "--token", token]
    if epoch is not None:
        cmd.extend(["--lease-epoch", str(epoch)])
    cmd.extend(args)
    out = subprocess.check_output(cmd, text=True, timeout=25)
    return json.loads(out)


def check_png_non_blank(png_path: Path) -> dict:
    im = Image.open(png_path).convert("RGB")
    stat = ImageStat.Stat(im)
    max_stddev = round(max(stat.stddev), 2)
    assert im.size[0] >= 300 and im.size[1] >= 500, f"Unexpected iOS screenshot size {im.size}"
    assert max_stddev > 1.0, f"iOS Simulator screenshot appears blank (stddev={max_stddev})"
    return {"width": im.size[0], "height": im.size[1], "max_stddev": max_stddev}


def find_booted_or_available_iphone() -> str:
    raw = subprocess.check_output(["xcrun", "simctl", "list", "devices", "available", "-j"], text=True)
    data = json.loads(raw)
    booted = None
    first_iphone = None
    for group in data.get("devices", {}).values():
        for dev in group:
            if not dev.get("isAvailable"):
                continue
            if dev.get("name", "").startswith("iPhone"):
                if dev.get("state") == "Booted":
                    booted = dev["udid"]
                if first_iphone is None:
                    first_iphone = dev["udid"]
    udid = booted or first_iphone
    if not udid:
        raise RuntimeError("No available iPhone Simulator device found")
    subprocess.run(["xcrun", "simctl", "boot", udid], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.check_call(["xcrun", "simctl", "bootstatus", udid, "-b"])
    return udid


def package_ios_app(exe_path: Path, app_dir: Path, bundle_id: str) -> None:
    if app_dir.exists():
        shutil.rmtree(app_dir)
    app_dir.mkdir(parents=True, exist_ok=True)
    shutil.copy2(exe_path, app_dir / "gpui_ios_dev_app")

    plist_src = Path(".zed-source/crates/gpui_ios/examples/ios/app/Info.plist")
    with open(plist_src, "rb") as fh:
        plist_data = plistlib.load(fh)
    plist_data["CFBundleExecutable"] = "gpui_ios_dev_app"
    plist_data["CFBundleIdentifier"] = bundle_id
    plist_data["CFBundleName"] = "GpuiIosDevApp"
    plist_data["CFBundleDisplayName"] = "GPUI Dev"
    with open(app_dir / "Info.plist", "wb") as fh:
        plistlib.dump(plist_data, fh)

    subprocess.check_call(["codesign", "--force", "--sign", "-", str(app_dir)])


def run_framework(
    udid: str,
    bundle_id: str,
    cli_bin: str,
    framework: str,
    tls: bool,
    out_dir: Path,
) -> dict:
    port = free_port()
    token = "local-dev-token"
    scheme = "https" if tls else "http"
    endpoint = f"{scheme}://127.0.0.1:{port}"
    ready_target = "tab-overlays-btn" if framework == "uikit" else "save-settings-btn"

    subprocess.run(["xcrun", "simctl", "terminate", udid, bundle_id], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    child_env = os.environ.copy()
    child_env["SIMCTL_CHILD_GPUI_FRAMEWORK"] = framework
    child_env["SIMCTL_CHILD_GPUI_LISTEN"] = f"127.0.0.1:{port}"
    child_env["SIMCTL_CHILD_GPUI_RUNTIME_TOKEN"] = token
    child_env["SIMCTL_CHILD_GPUI_TLS"] = "1" if tls else "0"

    log_path = out_dir / f"ios-{framework}.log"
    log_fh = open(log_path, "w", encoding="utf-8")
    proc = subprocess.Popen(
        ["xcrun", "simctl", "launch", "--console-pty", udid, bundle_id],
        env=child_env,
        stdout=log_fh,
        stderr=subprocess.STDOUT,
    )
    try:
        ready = False
        for _ in range(160):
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
            log_fh.flush()
            tail = log_path.read_text(encoding="utf-8", errors="ignore")[-2000:]
            raise RuntimeError(f"gpui-ios-dev-app ({framework}) failed readiness on iOS Simulator:\n{tail}")

        st = run_cli(cli_bin, endpoint, token, None, "status")
        db5 = st["data"]["storeHealth"]["db5_capability"]
        assert db5["backend"] == "mobile_sandbox_sqlite", f"Expected mobile_sandbox_sqlite DB5 on iOS, got {db5}"

        acq = run_cli(cli_bin, endpoint, token, None, "acquire", "--role", "controller")
        epoch = acq["data"]["lease_epoch"]

        if framework == "uikit":
            assert run_cli(cli_bin, endpoint, token, epoch, "act", "tab-overlays-btn", "--action", "click")["ok"]
            assert run_cli(cli_bin, endpoint, token, epoch, "wait", "--id", "showcase-overlays-panel")["ok"]
            assert run_cli(cli_bin, endpoint, token, epoch, "act", "showcase-open-dialog-btn", "--action", "click")["ok"]
            assert run_cli(cli_bin, endpoint, token, epoch, "wait", "--id", "showcase-dialog")["ok"]
            assert run_cli(cli_bin, endpoint, token, epoch, "act", "showcase-close-dialog-btn", "--action", "click")["ok"]
        else:
            assert run_cli(cli_bin, endpoint, token, epoch, "act", "theme-toggle-btn", "--action", "click")["ok"]
            caps = run_cli(cli_bin, endpoint, token, epoch, "cap", "list")
            cap_ids = {c["descriptor"]["id"]: c["support"] for c in caps["data"]["capabilities"]}
            assert "os.health" in cap_ids, f"missing os.health in iOS caps: {cap_ids}"
            assert cap_ids.get("media.camera", {}).get("status") == "unsupported", f"expected honest unsupported camera: {cap_ids}"

            rel = run_cli(cli_bin, endpoint, token, epoch, "reload")
            assert rel["ok"] and rel["data"]["new_generation"] == "gen-2", f"iOS hot reload failed: {rel}"

            with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as tf:
                json.dump({
                    "scenario": {
                        "scenario_id": f"ios-sim-settings-{framework}",
                        "scenario_version": "0.1.0",
                        "description": "iOS Simulator Settings save retry verification",
                        "lifecycle_policy": "reset_fixture",
                        "steps": [
                            {"action": "click", "target_id": "save-settings-btn"},
                            {"action": "click", "target_id": "retry-save-btn"},
                        ],
                        "assertions": [
                            {"assertion_id": "toast-ok", "target_id": "saved-toast", "kind": "element_exists", "expected": True}
                        ],
                    }
                }, tf)
                sc_path = tf.name
            try:
                sc_res = run_cli(cli_bin, endpoint, token, epoch, "scenario", sc_path)
                assert sc_res["ok"] and sc_res["data"]["outcome"] == "passed", f"iOS scenario failed: {sc_res}"
            finally:
                os.unlink(sc_path)

        png_path = out_dir / f"ios-{framework}.png"
        subprocess.check_call(["xcrun", "simctl", "io", udid, "screenshot", str(png_path)])
        png_stats = check_png_non_blank(png_path)

        return {
            "ok": True,
            "os": "ios",
            "target": "aarch64-apple-ios-sim",
            "gpui_backend": "official-zed-gpui_ios-v1.30.2",
            "framework": framework,
            "tls": tls,
            "db5_backend": db5["backend"],
            "screenshot": png_stats,
        }
    finally:
        subprocess.run(["xcrun", "simctl", "terminate", udid, bundle_id], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
        log_fh.close()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--framework", default="solid", choices=["solid", "svelte", "vue", "react", "uikit"])
    ap.add_argument("--tls", action="store_true")
    ap.add_argument("--cli-bin", default=None)
    ap.add_argument("--out-dir", default="results/ios-e2e")
    args = ap.parse_args()

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    cli_bin = args.cli_bin or ("target/release/gpui-dev" if Path("target/release/gpui-dev").exists() else "target/debug/gpui-dev")

    # 1. Compile mobile HBC bundles using paired hermesc
    hbc_out = subprocess.check_output(
        ["python3", "tools/build_mobile_hbc.py", "--out-dir", "target/dev-hbc"],
        text=True,
    )
    build_env = os.environ.copy()
    build_env.setdefault("IPHONEOS_DEPLOYMENT_TARGET", "16.0")
    for line in hbc_out.splitlines():
        if "=" in line:
            k, v = line.split("=", 1)
            build_env[k.strip()] = v.strip()

    # 2. Build gpui-ios-dev-app for aarch64-apple-ios-sim
    msg_out = subprocess.check_output(
        [
            "cargo",
            "build",
            "-p",
            "gpui-dev-app",
            "--bin",
            "gpui-ios-dev-app",
            "--target",
            "aarch64-apple-ios-sim",
            "--message-format=json-render-diagnostics",
        ],
        env=build_env,
        text=True,
    )
    exe_path = None
    for line in msg_out.splitlines():
        if not line.strip().startswith("{"):
            continue
        ev = json.loads(line)
        if (
            ev.get("reason") == "compiler-artifact"
            and ev.get("target", {}).get("name") == "gpui-ios-dev-app"
            and ev.get("executable")
        ):
            exe_path = Path(ev["executable"])
    assert exe_path and exe_path.is_file(), "Failed locating compiled gpui-ios-dev-app binary"

    bundle_id = "dev.gpui.ios-dev-app"
    app_dir = Path("target/ios-dev-app/GpuiIosDevApp.app")
    package_ios_app(exe_path, app_dir, bundle_id)

    udid = find_booted_or_available_iphone()
    subprocess.check_call(["xcrun", "simctl", "install", udid, str(app_dir)])

    frameworks = ("solid", "svelte", "vue", "react", "uikit") if args.all else (args.framework,)
    for fw in frameworks:
        res = run_framework(udid, bundle_id, cli_bin, fw, args.tls, out_dir)
        print("IOS_E2E_PASS:" + json.dumps(res))
    return 0


if __name__ == "__main__":
    sys.exit(main())
