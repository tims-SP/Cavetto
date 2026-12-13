#!/usr/bin/env python3
"""Official Zed v1.30.2 `gpui_android` KVM Android 35 Thin Launcher -> Unified TS Suite.

Verifies on Android 35 AVD (`x86_64` + optional `arm64-v8a` NDK build):
1. Builds `cavetto-dev-host-android` + APK and installs onto Android AVD via `adb`
2. Waits for `cavetto_gpui_android: draw ok=true` + window focus
3. Captures `adb exec-out screencap -p` (`max_stddev > 1.0`)
4. Executes real OS touch (`adb shell input tap`) Smoke test verifying `sceneRevision` advances
5. Delegates L4/L5/L6 verification + 20x replay + latency/bench collection to
   `tests/ts/run-runtime-suite.ts` (`results/standard-suite/android-<abi>-<fw>-full.json`)
"""

import argparse
import json
import os
import shutil
import socket
import subprocess
import sys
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
    abi: str,
    tls: bool,
    replays: int,
    steps: int,
    out_dir: Path,
    suite_dir: Path,
    engine: str,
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
            raise RuntimeError(f"cavetto-dev-host-android ({framework}) failed readiness:\n{tail}")

        st = run_cli(cli_bin, endpoint, token, None, "status")
        target = run_cli(cli_bin, endpoint, token, None, "debug", "targets")["data"]["targets"][0]
        assert target["engine"] == engine, target
        db5 = st["data"]["storeHealth"]["db5_capability"]
        assert db5["backend"] == "mobile_sandbox_sqlite", f"Expected mobile_sandbox_sqlite DB5 on Android, got {db5}"

        acq = run_cli(cli_bin, endpoint, token, None, "acquire", "--role", "controller")
        epoch = acq["data"]["lease_epoch"]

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

        for _ in range(120):
            log_fh.flush()
            log_txt = log_path.read_text(encoding="utf-8", errors="ignore")
            if "cavetto_gpui_android: draw ok=true" in log_txt:
                focus_out = subprocess.check_output(
                    ["adb", "shell", "dumpsys", "window", "displays"],
                    text=True,
                    stderr=subprocess.DEVNULL,
                )
                if f"{pkg_id}/{pkg_id}{activity}" in focus_out or pkg_id in focus_out:
                    break
            time.sleep(0.25)

        png_path = out_dir / f"android-{framework}.png"
        with open(png_path, "wb") as pf:
            subprocess.check_call(["adb", "exec-out", "screencap", "-p"], stdout=pf)
        png_stats = check_png_non_blank(png_path)

        obs_before = run_cli(cli_bin, endpoint, token, epoch, "observe")
        rev_before = obs_before["data"]["sceneRevision"]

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
            f"Computed tap ({tap_x},{tap_y}) is outside Android framebuffer {png_stats['width']}x{png_stats['height']}"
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

        # Verify Compositor G2-G5 tab & rotated tap on Android before reload
        if framework == "uikit":
            pre_stats = run_cli(cli_bin, endpoint, token, epoch, "render", "stats")["data"]
            pre_layers = int(pre_stats.get("compositor_layers_drawn", 0))
            qt_comp = run_cli(cli_bin, endpoint, token, epoch, "query", "--id", "tab-compositor-btn")
            cb = qt_comp["data"]["matches"][0]["bounds"]
            subprocess.check_call(["adb", "shell", "input", "tap", str(int(round((cb["x"] + cb["width"] / 2.0) * scale_x))), str(int(round((cb["y"] + cb["height"] / 2.0) * scale_x)))])
            assert run_cli(cli_bin, endpoint, token, epoch, "wait", "--id", "compositor-rotated-btn")["ok"]
            comp_frame_idx = 0
            for _ in range(120):
                try:
                    st_now = run_cli(cli_bin, endpoint, token, epoch, "render", "stats")["data"]
                    if int(st_now.get("compositor_layers_drawn", 0)) > pre_layers:
                        comp_frame_idx = int(st_now.get("frame_index", 0))
                        break
                except Exception:
                    pass
                time.sleep(0.25)
            assert comp_frame_idx > 0, "Timed out waiting for Android GPUI compositor frame draw before touch smoke"
            qs = run_cli(cli_bin, endpoint, token, epoch, "query", "--id", "compositor-transform-stage")["data"]["matches"][0]["bounds"]
            subprocess.check_call(["adb", "shell", "input", "tap", str(int(round((qs["x"] + 45.0) * scale_x))), str(int(round((qs["y"] + 22.0) * scale_x)))])
            for _ in range(40):
                try:
                    st_after = run_cli(cli_bin, endpoint, token, epoch, "render", "stats")["data"]
                    if int(st_after.get("frame_index", 0)) > comp_frame_idx:
                        break
                except Exception:
                    pass
                time.sleep(0.15)
            qr = run_cli(cli_bin, endpoint, token, epoch, "query", "--id", "compositor-rotated-btn")["data"]["matches"][0]["bounds"]
            subprocess.check_call(["adb", "shell", "input", "tap", str(int(round((qr["x"] + qr["width"] / 2.0) * scale_x))), str(int(round((qr["y"] + qr["height"] / 2.0) * scale_x)))])
            assert run_cli(cli_bin, endpoint, token, epoch, "wait", "--id", "compositor-rotated-label", "--text", "Rotated clicks: 1")["ok"]
            comp_png = out_dir / "android-compositor.png"
            with open(comp_png, "wb") as pf:
                subprocess.check_call(["adb", "exec-out", "screencap", "-p"], stdout=pf)
            _ = check_png_non_blank(comp_png)
            run_cli(cli_bin, endpoint, token, epoch, "reload")

        smoke_info = {"real_input_tap": [tap_x, tap_y], "screenshot": png_stats}
        out_json = suite_dir / f"android-{abi}-{framework}-full.json"
        subprocess.check_call([
            "node",
            "tools/run-ts.mjs",
            "tests/ts/run-runtime-suite.ts",
            "--endpoint", endpoint,
            "--token", token,
            "--framework", framework,
            "--mode", "full",
            "--platform", "android",
            "--arch", abi,
            "--backend", "official-zed-v1.30.2-gpui_android",
            "--steps", str(steps),
            "--replays", str(replays if framework != "uikit" else 0),
            "--smoke-json", json.dumps(smoke_info),
            "--out", str(out_json),
        ])
        return json.loads(out_json.read_text(encoding="utf-8"))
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
    ap.add_argument("--android-system", action="store_true", help="Run the Foundation emulator system input and lifecycle checks")
    ap.add_argument("--engine", choices=["hermes", "spidermonkey"], default="spidermonkey")
    ap.add_argument("--framework", choices=["solid", "uikit", "foundation"],
                    help="Defaults to Foundation for SpiderMonkey and Solid for the Hermes suite")
    ap.add_argument("--tls", action="store_true")
    ap.add_argument("--abi", default="x86_64", choices=["x86_64", "arm64-v8a"])
    ap.add_argument("--package-abis", default=None, help="Comma-separated ABIs packaged into app-release.apk")
    ap.add_argument("--profile", default="release", choices=["debug", "release"])
    ap.add_argument("--steps", type=int, default=15)
    ap.add_argument("--replays", type=int, default=20)
    ap.add_argument("--apk", default=None, help="Prebuilt APK path (skips cargo-ndk/gradle build if supplied)")
    ap.add_argument("--build-only", action="store_true", help="Only build APK and exit before adb install/E2E")
    ap.add_argument("--cli-bin", default=None)
    ap.add_argument("--out-dir", default="results/android-e2e")
    ap.add_argument("--suite-dir", default="results/standard-suite")
    args = ap.parse_args()
    if args.framework is None:
        args.framework = "foundation" if args.engine == "spidermonkey" and not args.all else "solid"
    if args.android_system and args.framework != "foundation":
        ap.error("--android-system requires --framework foundation")
    if args.framework == "foundation" and (args.engine != "spidermonkey" or args.all or args.tls):
        ap.error("Use --framework foundation with --engine spidermonkey on a fresh test simulator, without --all or --tls")

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    suite_dir = Path(args.suite_dir)
    suite_dir.mkdir(parents=True, exist_ok=True)
    cli_bin = args.cli_bin or ("target/release/cavetto-dev" if Path("target/release/cavetto-dev").exists() else "target/debug/cavetto-dev")

    apk_path = Path(args.apk) if args.apk else None
    if apk_path is None:
        bundle_env = subprocess.check_output(
            ["python3", "tools/build_mobile_hbc.py", "--out-dir", "target/dev-hbc", "--engine", args.engine],
            text=True,
        )
        build_env = os.environ.copy()
        for line in bundle_env.splitlines():
            if "=" in line:
                k, v = line.split("=", 1)
                build_env[k.strip()] = v.strip()

        pkg_abis = [x.strip() for x in (args.package_abis or args.abi).split(",") if x.strip()]
        if args.abi not in pkg_abis:
            pkg_abis.append(args.abi)
        android_proj = Path("platforms/mobile/cavetto-dev-host")
        jni_libs = android_proj / "app/src/main/jniLibs"
        if jni_libs.exists():
            shutil.rmtree(jni_libs)
        jni_libs.mkdir(parents=True, exist_ok=True)
        ndk_cmd = ["cargo", "ndk"]
        for a in pkg_abis:
            ndk_cmd.extend(["-t", a])
        ndk_cmd.extend(["-P", "31", "-o", str(jni_libs), "rustc", "-p", "cavetto-dev-host-android", "--lib"])
        ndk_cmd.extend(["--no-default-features", "--features", args.engine])
        if args.engine == "spidermonkey":
            build_env["CXXSTDLIB"] = "c++_shared"
        if args.profile == "release":
            ndk_cmd.append("--release")
        # Check engine and libc++ imports before Android loads the cdylib.
        ndk_cmd.extend(["--", "-Clink-arg=-Wl,--no-undefined"])
        subprocess.check_call(ndk_cmd, env=build_env)
        ndk_home = Path(os.environ["ANDROID_NDK_HOME"])
        for a in pkg_abis:
            triple = "x86_64-linux-android" if a == "x86_64" else "aarch64-linux-android"
            cpp_shared = ndk_home / f"toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/lib/{triple}/libc++_shared.so"
            shutil.copy2(cpp_shared, jni_libs / a / "libc++_shared.so")

        # The product test reads back the exact saved bytes with adb run-as.
        variant = "debug" if args.framework == "foundation" else "release"
        task = ":app:assemble" + variant.capitalize()
        gradle_bin = shutil.which("gradle")
        if gradle_bin:
            subprocess.check_call([gradle_bin, task, "--no-daemon"], cwd=android_proj, env=build_env)
        else:
            gradlew = android_proj / "gradlew"
            subprocess.check_call([str(gradlew), task, "--no-daemon"], cwd=android_proj, env=build_env)
        apk_path = android_proj / f"app/build/outputs/apk/{variant}/app-{variant}.apk"

    assert apk_path.is_file(), f"Missing APK at {apk_path}"
    if args.build_only:
        print(f"ANDROID_INTERACTIVE_APK_BUILT:{apk_path}:bytes={apk_path.stat().st_size}")
        return 0
    if args.framework == "foundation":
        serial = subprocess.check_output(["adb", "get-serialno"], text=True).strip()
        if args.android_system:
            from foundation_mobile import PACKAGE
            adb = ["adb", "-s", serial, "shell"]
            if subprocess.check_output([*adb, "getprop", "ro.kernel.qemu"]).strip() != b"1":
                ap.error("--android-system requires a test emulator")
            if PACKAGE in subprocess.check_output([*adb, "pm", "list", "packages", PACKAGE], text=True):
                ap.error("--android-system needs a fresh AVD without an existing Cavetto installation")
        subprocess.check_call(["adb", "-s", serial, "install", "-r", "--abi", args.abi, str(apk_path)])
        return subprocess.call([
            sys.executable, "tools/e2e/run-foundation-cli.py", "--android-serial", serial,
            "--cli", cli_bin, "--motion", "--out", str(out_dir / "foundation"),
            *(["--android-system", "--task"] if args.android_system else []),
        ])
    pkg_id = "app.cavetto.devhost"
    activity = ".CavettoDevActivity"
    subprocess.run(["adb", "uninstall", pkg_id], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.check_call(["adb", "install", "--abi", args.abi, str(apk_path)])

    frameworks = ("solid", "uikit") if args.all else (args.framework,)
    for fw in frameworks:
        rep = args.replays if fw == "solid" else 3
        res = run_framework(cli_bin, pkg_id, activity, fw, args.abi, args.tls, rep, args.steps, out_dir, suite_dir, args.engine)
        print("ANDROID_E2E_PASS:" + json.dumps(res))
    return 0


if __name__ == "__main__":
    sys.exit(main())
