#!/usr/bin/env python3
"""Cavetto Rune KVM Android 35 Thin Launcher -> Unified TS Suite.

Verifies on Android 35 AVD (`x86_64` + optional `arm64-v8a` NDK build):
1. Builds `cavetto-dev-host-android` + APK and installs onto Android AVD via `adb`
2. Waits for `CAVETTO_RUNE_FRAME_DRAWN` + window focus
3. Captures `adb exec-out screencap -p` (`max_stddev > 1.0`)
4. Executes real OS touch (`adb shell input tap`) Smoke test verifying `sceneRevision` advances
5. Delegates L4/L5/L6 verification + 20x replay + latency/bench collection to
   `tests/ts/run-runtime-suite.ts` (`results/standard-suite/android-<abi>-<fw>-full.json`)
"""

import argparse
from contextlib import contextmanager
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import time
import zipfile
from pathlib import Path

from android_build import apk_state, check_local_build, check_new_apks
from android_elf import ARCHITECTURES, verify_android_library
from dev_credentials import android_token, control_env
from effect_pixels import validate_effect_stats
from foundation_mobile import PACKAGE


def run_cli(cli_bin: str, endpoint: str, token: str, epoch: int | None, *args: str) -> dict:
    cmd = [cli_bin, "--endpoint", endpoint]
    if epoch is not None:
        cmd.extend(["--lease-epoch", str(epoch)])
    cmd.extend(args)
    out = subprocess.check_output(cmd, env=control_env(token), text=True, timeout=25)
    return json.loads(out)


def wait_effect_frame(read_stats, previous: dict, attempts: int, interval: float) -> dict:
    """Require a later completed Rune frame with all three visible effects."""
    failure = "no newer frame"
    for _ in range(attempts):
        stats = read_stats()
        if stats["generation"] != previous["generation"]:
            raise AssertionError("Android host restarted during compositor check")
        if stats["drawn_frames"] > previous["drawn_frames"] and stats["revision"] >= previous["revision"]:
            try:
                validate_effect_stats(stats, stats["render_path"]["renderer"])
            except AssertionError as exc:
                failure = str(exc)
            else:
                return stats
        time.sleep(interval)
    raise AssertionError(f"Android compositor draw timed out: {failure}")


def check_png_non_blank(png_path: Path) -> dict:
    from PIL import Image, ImageStat

    im = Image.open(png_path).convert("RGB")
    stat = ImageStat.Stat(im)
    max_stddev = round(max(stat.stddev), 2)
    assert im.size[0] >= 400 and im.size[1] >= 600, f"Unexpected Android screenshot size {im.size}"
    assert max_stddev > 1.0, f"Android screenshot appears blank (stddev={max_stddev})"
    return {"width": im.size[0], "height": im.size[1], "max_stddev": max_stddev,
            "sha256": hashlib.sha256(png_path.read_bytes()).hexdigest()}


def native_library(apk: Path, abi: str) -> str:
    """The Gradle wrappers used for release smoke and adb run-as must use the same Rust library."""
    with zipfile.ZipFile(apk) as archive:
        name = f"lib/{abi}/libcavetto_dev_host_android.so"
        verify_android_library(archive, name, abi)
        verify_android_library(archive, f"lib/{abi}/libc++_shared.so", abi)
        with archive.open(name) as source:
            digest = hashlib.sha256()
            for block in iter(lambda: source.read(1024 * 1024), b""):
                digest.update(block)
            return digest.hexdigest()


@contextmanager
def fresh_install(apk: Path, abi: str):
    # Never uninstall an existing package to make a test pass.
    shell = ["adb", "shell"]
    if subprocess.check_output([*shell, "getprop", "ro.kernel.qemu"]).strip() != b"1":
        raise RuntimeError("Use a fresh Android test emulator")
    if PACKAGE in subprocess.check_output([*shell, "pm", "list", "packages", PACKAGE], text=True):
        raise RuntimeError("Expected a fresh AVD without an existing Cavetto installation")
    subprocess.check_call(["adb", "install", "--abi", abi, str(apk)])
    try:
        yield
    finally:
        subprocess.check_call(["adb", "uninstall", PACKAGE])


def android_pid() -> str:
    pid = subprocess.check_output(["adb", "shell", "pidof", PACKAGE], text=True, timeout=10).strip()
    if not re.fullmatch(r"[1-9][0-9]*", pid):
        raise RuntimeError("Expected one Dev Host process on the emulator")
    return pid


def wait_for_drawing(pid: str) -> None:
    deadline = time.monotonic() + 45
    while time.monotonic() < deadline:
        logs = subprocess.check_output(["adb", "logcat", "-d", f"--pid={pid}"], timeout=10)
        if b"CAVETTO_RUNE_FRAME_DRAWN" in logs:
            window = subprocess.check_output(["adb", "shell", "dumpsys", "window"], text=True, timeout=10)
            if any("mCurrentFocus" in line and PACKAGE + "/" in line for line in window.splitlines()):
                if android_pid() != pid:
                    raise RuntimeError("Dev Host restarted before the screenshot")
                return
        time.sleep(0.25)
    raise TimeoutError("No confirmed Rune draw and focused Android window")


def release_smoke(framework: str, out_dir: Path, library: str) -> dict:
    """No debug privilege, private key access, or runtime control for the release APK."""
    check = subprocess.run(["adb", "shell", "run-as", PACKAGE, "id"], capture_output=True, timeout=10)
    if not check.returncode or b"not debuggable" not in (check.stdout + check.stderr).lower():
        raise RuntimeError("Expected run-as to reject the non-debuggable release APK")
    subprocess.check_call(["adb", "shell", "am", "start", "-S", "-W", "-n", PACKAGE + "/.CavettoDevActivity",
                           "--es", "framework", framework, "--es", "tls", "0"], timeout=60)
    pid = android_pid()
    wait_for_drawing(pid)
    png = out_dir / f"android-release-{framework}.png"
    with png.open("wb") as image:
        subprocess.check_call(["adb", "exec-out", "screencap", "-p"], stdout=image, timeout=10)
    return {"apk_variant": "release", "library_sha256": library, "pid": int(pid),
            "draw": True, "focused": True, "run_as_denied": True, "screenshot": check_png_non_blank(png)}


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
    library: str,
    release: dict | None,
) -> dict:
    ready_target = "tab-overlays-btn" if framework == "uikit" else "save-settings-btn"
    subprocess.check_call(["adb", "shell", "am", "force-stop", pkg_id])
    host_port = int(subprocess.check_output(["adb", "forward", "tcp:0", "tcp:8787"]))
    scheme = "https" if tls else "http"
    endpoint = f"{scheme}://127.0.0.1:{host_port}"

    log_path = out_dir / f"android-{framework}.log"
    log_fh = open(log_path, "w", encoding="utf-8")
    log_proc = None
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

        pid = android_pid()
        log_proc = subprocess.Popen(
            ["adb", "logcat", f"--pid={pid}", "-b", "main,crash", "-v", "threadtime"],
            stdout=log_fh, stderr=subprocess.STDOUT,
        )
        token = android_token(["adb"], pkg_id, framework, tls)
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
        assert bounds is not None, f"Timed out waiting for Rune Android prepaint bounds on '{tap_target}'"

        wait_for_drawing(pid)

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
            def read_stats():
                return run_cli(cli_bin, endpoint, token, epoch, "render", "stats")["data"]

            pre_stats = read_stats()
            qt_comp = run_cli(cli_bin, endpoint, token, epoch, "query", "--id", "tab-compositor-btn")
            cb = qt_comp["data"]["matches"][0]["bounds"]
            subprocess.check_call(["adb", "shell", "input", "tap", str(int(round((cb["x"] + cb["width"] / 2.0) * scale_x))), str(int(round((cb["y"] + cb["height"] / 2.0) * scale_x)))])
            assert run_cli(cli_bin, endpoint, token, epoch, "wait", "--id", "compositor-rotated-btn")["ok"]
            effects = wait_effect_frame(read_stats, pre_stats, 120, 0.25)
            qs = run_cli(cli_bin, endpoint, token, epoch, "query", "--id", "compositor-transform-stage")["data"]["matches"][0]["bounds"]
            subprocess.check_call(["adb", "shell", "input", "tap", str(int(round((qs["x"] + 45.0) * scale_x))), str(int(round((qs["y"] + 22.0) * scale_x)))])
            assert run_cli(cli_bin, endpoint, token, epoch, "wait", "--id", "compositor-stage-miss-label",
                           "--text", "Stage misses: 1", "--ready")["ok"]
            wait_effect_frame(read_stats, effects, 40, 0.15)
            # Derive the transformed center from the 76x30 fixture's top-left
            # origin, just as in run-xvfb-e2e.py. The layout box is unrotated.
            center_x = qs["x"] + 20 + 130 - 15 * 1.25
            center_y = qs["y"] + 10 + 20 + 38 * 1.25
            subprocess.check_call(["adb", "shell", "input", "tap", str(round(center_x * scale_x)),
                                   str(round(center_y * scale_x))])
            assert run_cli(cli_bin, endpoint, token, epoch, "wait", "--id", "compositor-rotated-label",
                           "--text", "Rotated clicks: 1", "--ready")["ok"]
            comp_png = out_dir / "android-compositor.png"
            with open(comp_png, "wb") as pf:
                subprocess.check_call(["adb", "exec-out", "screencap", "-p"], stdout=pf)
            _ = check_png_non_blank(comp_png)
            run_cli(cli_bin, endpoint, token, epoch, "reload")

        smoke_info = {"real_input_tap": [tap_x, tap_y], "screenshot": png_stats,
                      "apk_variant": "debug", "library_sha256": library, "release_smoke": release}
        out_json = suite_dir / f"android-{abi}-{framework}-full.json"
        subprocess.check_call([
            "node",
            "tools/run-ts.mjs",
            "tests/ts/run-runtime-suite.ts",
            "--principal", "cli-dev",
            "--endpoint", endpoint,
            "--framework", framework,
            "--mode", "full",
            "--platform", "android",
            "--arch", abi,

            "--steps", str(steps),
            "--replays", str(replays if framework != "uikit" else 0),
            "--smoke-json", json.dumps(smoke_info),
            "--out", str(out_json),
        ], env=control_env(token))
        return json.loads(out_json.read_text(encoding="utf-8"))
    finally:
        subprocess.run(["adb", "shell", "am", "force-stop", pkg_id], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        subprocess.run(["adb", "forward", "--remove", f"tcp:{host_port}"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if log_proc is not None:
            log_proc.terminate()
            try:
                log_proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                log_proc.kill()
                log_proc.wait()
        log_fh.close()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--android-system", action="store_true", help="Run the Foundation emulator system input and lifecycle checks")
    ap.add_argument("--framework", choices=["solid", "uikit", "foundation"], default=None,
                    help="Defaults to Foundation unless --all is passed")
    ap.add_argument("--tls", action="store_true")
    ap.add_argument("--abi", default="x86_64", choices=["x86_64", "arm64-v8a"])
    ap.add_argument("--package-abis", default=None, help="Comma-separated ABIs required in each APK, in addition to --abi")
    ap.add_argument("--profile", default="release", choices=["debug", "release"])
    ap.add_argument("--steps", type=int, default=15)
    ap.add_argument("--replays", type=int, default=20)
    ap.add_argument("--apk", type=Path, help="Prebuilt Gradle debug APK for adb run-as, with the chosen Rust profile")
    ap.add_argument("--release-apk", type=Path, help="Additional non-debuggable APK for release launch and drawing")
    operation = ap.add_mutually_exclusive_group()
    operation.add_argument("--build-only", action="store_true", help="Build or verify APKs and exit before adb")
    operation.add_argument("--preflight-only", action="store_true", help="Check local build prerequisites without building")
    ap.add_argument("--cli-bin", default=None)
    ap.add_argument("--out-dir", default="results/android-e2e")
    ap.add_argument("--suite-dir", default="results/standard-suite")
    args = ap.parse_args()
    if args.framework is None:
        args.framework = "solid" if args.all else "foundation"
    if args.android_system and args.framework != "foundation":
        ap.error("--android-system requires --framework foundation")
    if args.framework == "foundation" and (args.all or args.tls):
        ap.error("Use --framework foundation on a fresh test emulator, without --all or --tls")

    apk_path = args.apk
    release_apk = args.release_apk
    if args.preflight_only and (apk_path or release_apk):
        ap.error("--preflight-only checks a local build; omit --apk and --release-apk")
    if release_apk and (not apk_path or args.framework == "foundation"):
        ap.error("--release-apk requires --apk and a standard runtime suite")
    if args.all and args.profile == "release" and apk_path and not release_apk:
        ap.error("A release run of --all requires both --release-apk and --apk")
    pkg_abis = []
    for abi in (args.package_abis or "").split(","):
        abi = abi.strip()
        if not abi:
            continue
        if abi not in ARCHITECTURES:
            ap.error(f"Unsupported --package-abis entry: {abi}")
        if abi not in pkg_abis:
            pkg_abis.append(abi)
    if args.abi not in pkg_abis:
        pkg_abis.append(args.abi)

    if apk_path is None:
        android_proj = Path("platforms/mobile/cavetto-dev-host")
        build_env = control_env()
        try:
            toolchain = check_local_build(android_proj, pkg_abis, build_env)
        except (RuntimeError, OSError) as error:
            ap.error(f"Android build prerequisite: {error}")
        if args.preflight_only:
            print("ANDROID_BUILD_PREFLIGHT_OK:" + ",".join(pkg_abis))
            return 0
        bundle_env = subprocess.check_output(
            ["python3", "tools/build_mobile_bundles.py", "--out-dir", "target/dev-sm-bundles"],
            text=True,
        )
        for line in bundle_env.splitlines():
            if "=" in line:
                k, v = line.split("=", 1)
                build_env[k.strip()] = v.strip()

        jni_libs = android_proj / "app/src/main/jniLibs"
        if jni_libs.exists():
            shutil.rmtree(jni_libs)
        jni_libs.mkdir(parents=True, exist_ok=True)
        ndk_cmd = [toolchain.cargo, "ndk"]
        for a in pkg_abis:
            ndk_cmd.extend(["-t", a])
        ndk_cmd.extend(["-P", "31", "-o", str(jni_libs), "rustc", "--locked", "-p", "cavetto-dev-host-android", "--lib"])
        build_env["CXXSTDLIB"] = "c++_shared"
        if args.profile == "release":
            ndk_cmd.append("--release")
        # Check engine and libc++ imports before Android loads the cdylib.
        ndk_cmd.extend(["--", "-Clink-arg=-Wl,--no-undefined"])
        subprocess.check_call(ndk_cmd, env=build_env)
        for abi, library_path in toolchain.libcxx.items():
            shutil.copy2(library_path, jni_libs / abi / "libc++_shared.so")

        # Use a single cargo-ndk product. Never add android:debuggable to a release APK.
        tasks = [":app:assembleDebug"]
        outputs = android_proj / "app/build/outputs/apk"
        if args.framework != "foundation":
            tasks.append(":app:assembleRelease")
            release_apk = outputs / "release/app-release.apk"
        apk_path = outputs / "debug/app-debug.apk"
        before = {path: apk_state(path) for path in (apk_path, release_apk) if path}
        subprocess.check_call([toolchain.gradle, *tasks, "--no-daemon"], cwd=android_proj, env=build_env)
        check_new_apks(before)

    libraries = {abi: native_library(apk_path, abi) for abi in pkg_abis}
    if release_apk:
        for abi, digest in libraries.items():
            if native_library(release_apk, abi) != digest:
                raise RuntimeError(f"Debug and release APKs contain different Dev Host libraries for {abi}")
    library = libraries[args.abi]
    if args.build_only:
        result = "ABI_VERIFIED" if args.apk else "BUILT"
        for variant, path in (("debug", apk_path), ("release", release_apk)):
            if path:
                print(f"ANDROID_INTERACTIVE_APK_{result}:{variant}:{path}:bytes={path.stat().st_size}")
        return 0
    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    suite_dir = Path(args.suite_dir)
    suite_dir.mkdir(parents=True, exist_ok=True)
    cli_bin = args.cli_bin or ("target/release/cavetto-dev" if Path("target/release/cavetto-dev").exists() else "target/debug/cavetto-dev")

    if args.framework == "foundation":
        serial = subprocess.check_output(["adb", "get-serialno"], text=True).strip()
        if args.android_system:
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
    # Pin all commands, including teardown, to the same emulator.
    os.environ["ANDROID_SERIAL"] = subprocess.check_output(["adb", "get-serialno"], text=True).strip()
    frameworks = ("solid", "uikit") if args.all else (args.framework,)
    release = {}
    if release_apk:
        with fresh_install(release_apk, args.abi):
            for fw in frameworks:
                release[fw] = release_smoke(fw, out_dir, library)
                print("ANDROID_RELEASE_SMOKE_PASS:" + json.dumps(release[fw]))
    with fresh_install(apk_path, args.abi):
        for fw in frameworks:
            rep = args.replays if fw == "solid" else 3
            res = run_framework(cli_bin, PACKAGE, ".CavettoDevActivity", fw, args.abi, args.tls, rep,
                                args.steps, out_dir, suite_dir, "spidermonkey", library, release.get(fw))
            print("ANDROID_E2E_PASS:" + json.dumps(res))
    return 0


if __name__ == "__main__":
    sys.exit(main())
