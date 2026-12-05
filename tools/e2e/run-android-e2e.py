#!/usr/bin/env python3
"""Official Zed v1.30.2 `gpui_android` KVM Android 35 Emulator Agent GUI Runtime E2E Runner.

Verifies on Android 35 AVD (`x86_64` + optional `arm64-v8a` build check):
- `gpui-android-dev-app` (`crates/gpui_android` + `gpui_wgpu` + `gpui-framework-host` + `AgentRuntimeCore` + `SqliteEvidenceStore` + `Hermes`)
- All 4 frameworks (`solid`, `svelte`, `vue`, `react`) + 66-component `uikit-showcase`
- `adb forward` + `gpui-dev` CLI (`status` DB5 `mobile_sandbox_sqlite`, `acquire`, `observe`, `query`, `act`, `cap list`, `reload`, `scenario`)
- Real Android OS touch tap (`adb shell input tap`) computed from GPUI prepaint `BoundsRect`
- Real Android framebuffer PNG verification via `adb exec-out screencap -p` + Pillow
"""

import argparse
import json
import os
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
    assert im.size[0] >= 400 and im.size[1] >= 600, f"Unexpected Android screenshot size {im.size}"
    assert max_stddev > 1.0, f"Android screenshot appears blank (stddev={max_stddev})"
    return {"width": im.size[0], "height": im.size[1], "max_stddev": max_stddev}


def run_framework(
    cli_bin: str,
    pkg_id: str,
    activity: str,
    framework: str,
    tls: bool,
    out_dir: Path,
) -> dict:
    host_port = free_port()
    token = "local-dev-token"
    scheme = "https" if tls else "http"
    endpoint = f"{scheme}://127.0.0.1:{host_port}"
    ready_target = "tab-overlays-btn" if framework == "uikit" else "save-settings-btn"

    subprocess.run(["adb", "shell", "am", "force-stop", pkg_id], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.run(["adb", "forward", "--remove", f"tcp:{host_port}"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.check_call(["adb", "forward", f"tcp:{host_port}", "tcp:8787"])
    subprocess.check_call(["adb", "logcat", "-c"])

    log_path = out_dir / f"android-{framework}.log"
    log_fh = open(log_path, "w", encoding="utf-8")
    log_proc = subprocess.Popen(
        ["adb", "logcat", "-b", "main,crash", "-v", "threadtime"],
        stdout=log_fh,
        stderr=subprocess.STDOUT,
    )
    try:
        subprocess.check_call([
            "adb",
            "shell",
            "am",
            "start",
            "-W",
            "-n",
            f"{pkg_id}/{activity}",
            "--es",
            "framework",
            framework,
            "--es",
            "tls",
            "1" if tls else "0",
        ])

        ready = False
        for _ in range(180):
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
            tail = log_path.read_text(encoding="utf-8", errors="ignore")[-3000:]
            raise RuntimeError(f"gpui-android-dev-app ({framework}) failed readiness:\n{tail}")

        st = run_cli(cli_bin, endpoint, token, None, "status")
        db5 = st["data"]["storeHealth"]["db5_capability"]
        assert db5["backend"] == "mobile_sandbox_sqlite", f"Expected mobile_sandbox_sqlite DB5 on Android, got {db5}"

        acq = run_cli(cli_bin, endpoint, token, None, "acquire", "--role", "controller")
        epoch = acq["data"]["lease_epoch"]

        # Wait for GPUI WgpuRenderer prepaint bounds
        tap_target = "tab-overlays-btn" if framework == "uikit" else "theme-toggle-btn"
        bounds = None
        for _ in range(80):
            q = run_cli(cli_bin, endpoint, token, epoch, "query", "--id", tap_target)
            matches = q.get("data", {}).get("matches", [])
            if matches and matches[0].get("bounds") and matches[0]["bounds"].get("width", 0) > 0:
                bounds = matches[0]["bounds"]
                break
            time.sleep(0.15)
        assert bounds is not None, f"Timed out waiting for GPUI Android prepaint bounds on '{tap_target}'"

        # Wait until GLES/Vulkan first frame has finished presenting and GpuiDevActivity holds focus
        for _ in range(120):
            log_fh.flush()
            log_txt = log_path.read_text(encoding="utf-8", errors="ignore")
            if "gpui_android: draw ok=true" in log_txt:
                focus_out = subprocess.check_output(
                    ["adb", "shell", "dumpsys", "window", "displays"],
                    text=True,
                    stderr=subprocess.DEVNULL,
                )
                if f"{pkg_id}/{pkg_id}{activity}" in focus_out or pkg_id in focus_out:
                    break
            time.sleep(0.25)

        # Capture screenshot dimensions to map logical bounds -> physical device pixels for `adb shell input tap`
        png_path = out_dir / f"android-{framework}.png"
        with open(png_path, "wb") as pf:
            subprocess.check_call(["adb", "exec-out", "screencap", "-p"], stdout=pf)
        png_stats = check_png_non_blank(png_path)

        obs_before = run_cli(cli_bin, endpoint, token, epoch, "observe")
        rev_before = obs_before["data"]["sceneRevision"]

        # Scale logical DP bounds -> device px using GCP root bounds or `adb shell wm density`
        root_b = (obs_before["data"].get("gcp", {}).get("root") or {}).get("bounds") or {}
        if root_b.get("width", 0) > 0:
            scale_x = float(png_stats["width"]) / float(root_b["width"])
        else:
            wm_out = subprocess.check_output(["adb", "shell", "wm", "density"], text=True)
            dpi = 420.0
            for line in wm_out.splitlines():
                if ":" in line and ("Override" in line or "Physical" in line):
                    dpi = float(line.split(":")[-1].strip())
            scale_x = dpi / 160.0
        tap_x = int(round((bounds["x"] + bounds["width"] / 2.0) * scale_x))
        tap_y = int(round((bounds["y"] + bounds["height"] / 2.0) * scale_x))
        assert 0 <= tap_x < png_stats["width"] and 0 <= tap_y < png_stats["height"], (
            f"Computed tap ({tap_x},{tap_y}) is outside Android framebuffer {png_stats['width']}x{png_stats['height']} "
            f"(bounds={bounds}, scale={scale_x})"
        )

        tapped_ok = False
        for _attempt in range(3):
            subprocess.check_call(["adb", "shell", "input", "tap", str(tap_x), str(tap_y)])
            for _ in range(20):
                obs_after = run_cli(cli_bin, endpoint, token, epoch, "observe")
                if obs_after["data"]["sceneRevision"] > rev_before:
                    tapped_ok = True
                    break
                time.sleep(0.15)
            if tapped_ok:
                break
        assert tapped_ok, f"Real Android `input tap` at ({tap_x},{tap_y}) did not trigger Scene revision change!"

        if framework == "uikit":
            assert run_cli(cli_bin, endpoint, token, epoch, "wait", "--id", "showcase-overlays-panel")["ok"]
            assert run_cli(cli_bin, endpoint, token, epoch, "act", "showcase-open-dialog-btn", "--action", "click")["ok"]
            assert run_cli(cli_bin, endpoint, token, epoch, "wait", "--id", "showcase-dialog")["ok"]
            assert run_cli(cli_bin, endpoint, token, epoch, "act", "showcase-close-dialog-btn", "--action", "click")["ok"]
        else:
            caps = run_cli(cli_bin, endpoint, token, epoch, "cap", "list")
            cap_ids = {c["descriptor"]["id"]: c["support"] for c in caps["data"]["capabilities"]}
            assert "os.health" in cap_ids, f"missing os.health in Android caps: {cap_ids}"
            assert cap_ids.get("media.camera", {}).get("status") == "unsupported", f"expected honest unsupported camera: {cap_ids}"

            rel = run_cli(cli_bin, endpoint, token, epoch, "reload")
            assert rel["ok"] and rel["data"]["new_generation"] == "gen-2", f"Android hot reload failed: {rel}"

            with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as tf:
                json.dump({
                    "scenario": {
                        "scenario_id": f"android-avd-settings-{framework}",
                        "scenario_version": "0.1.0",
                        "description": "Android KVM AVD Settings save retry verification",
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
                assert sc_res["ok"] and sc_res["data"]["outcome"] == "passed", f"Android scenario failed: {sc_res}"
            finally:
                os.unlink(sc_path)

        return {
            "ok": True,
            "os": "android",
            "gpui_backend": "official-zed-v1.30.2-gpui_android",
            "framework": framework,
            "tls": tls,
            "db5_backend": db5["backend"],
            "real_input_tap": [tap_x, tap_y],
            "screenshot": png_stats,
        }
    finally:
        subprocess.run(["adb", "shell", "am", "force-stop", pkg_id], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        subprocess.run(["adb", "forward", "--remove", f"tcp:{host_port}"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        log_proc.terminate()
        try:
            log_proc.wait(timeout=3)
        except subprocess.TimeoutExpired:
            log_proc.kill()
        log_fh.close()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--framework", default="solid", choices=["solid", "svelte", "vue", "react", "uikit"])
    ap.add_argument("--tls", action="store_true")
    ap.add_argument("--abi", default="x86_64", choices=["x86_64", "arm64-v8a"])
    ap.add_argument("--apk", default=None, help="Prebuilt APK path (skips cargo-ndk/gradle build if supplied)")
    ap.add_argument("--cli-bin", default=None)
    ap.add_argument("--out-dir", default="results/android-e2e")
    args = ap.parse_args()

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    cli_bin = args.cli_bin or ("target/release/gpui-dev" if Path("target/release/gpui-dev").exists() else "target/debug/gpui-dev")

    apk_path = Path(args.apk) if args.apk else None
    if apk_path is None:
        hbc_out = subprocess.check_output(
            ["python3", "tools/build_mobile_hbc.py", "--out-dir", "target/dev-hbc"],
            text=True,
        )
        build_env = os.environ.copy()
        for line in hbc_out.splitlines():
            if "=" in line:
                k, v = line.split("=", 1)
                build_env[k.strip()] = v.strip()

        android_proj = Path("platforms/mobile/android-dev-app")
        jni_libs = android_proj / "app/src/main/jniLibs"
        if jni_libs.exists():
            shutil.rmtree(jni_libs)
        subprocess.check_call(
            [
                "cargo",
                "ndk",
                "-t",
                args.abi,
                "-P",
                "31",
                "-o",
                str(jni_libs),
                "build",
                "-p",
                "gpui-android-dev-app",
                "--lib",
            ],
            env=build_env,
        )
        ndk_home = Path(os.environ["ANDROID_NDK_HOME"])
        triple = "x86_64-linux-android" if args.abi == "x86_64" else "aarch64-linux-android"
        cpp_shared = ndk_home / f"toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/lib/{triple}/libc++_shared.so"
        shutil.copy2(cpp_shared, jni_libs / args.abi / "libc++_shared.so")

        gradle_bin = shutil.which("gradle")
        if gradle_bin:
            subprocess.check_call([gradle_bin, ":app:assembleRelease", "--no-daemon"], cwd=android_proj, env=build_env)
        else:
            gradlew = android_proj / "gradlew"
            subprocess.check_call([str(gradlew), ":app:assembleRelease", "--no-daemon"], cwd=android_proj, env=build_env)
        apk_path = android_proj / "app/build/outputs/apk/release/app-release.apk"

    assert apk_path.is_file(), f"Missing APK at {apk_path}"
    pkg_id = "dev.gpui.devapp"
    activity = ".GpuiDevActivity"
    subprocess.run(["adb", "uninstall", pkg_id], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.check_call(["adb", "install", "--abi", args.abi, str(apk_path)])

    frameworks = ("solid", "svelte", "vue", "react", "uikit") if args.all else (args.framework,)
    for fw in frameworks:
        res = run_framework(cli_bin, pkg_id, activity, fw, args.tls, out_dir)
        print("ANDROID_E2E_PASS:" + json.dumps(res))
    return 0


if __name__ == "__main__":
    sys.exit(main())
