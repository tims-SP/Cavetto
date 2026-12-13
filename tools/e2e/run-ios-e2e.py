#!/usr/bin/env python3
"""Official Zed gpui_ios (v1.30.2) iOS Simulator Thin Launcher -> Unified TS Runtime & Benchmark Suite."""

import argparse
import json
import os
import plistlib
import shutil
import socket
import subprocess
import sys
import time
import tempfile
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


def package_ios_app(exe_path: Path, app_dir: Path, bundle_id: str, device: bool = False) -> None:
    if app_dir.exists():
        shutil.rmtree(app_dir)
    app_dir.mkdir(parents=True, exist_ok=True)
    shutil.copy2(exe_path, app_dir / "cavetto_dev_host_ios")

    plist_src = Path(".zed-source/crates/gpui_ios/examples/ios/app/Info.plist")
    with open(plist_src, "rb") as fh:
        plist_data = plistlib.load(fh)
    plist_data["CFBundleExecutable"] = "cavetto_dev_host_ios"
    plist_data["CFBundleIdentifier"] = bundle_id
    plist_data["CFBundleName"] = "CavettoDevHost"
    plist_data["CFBundleDisplayName"] = "Cavetto Dev Host"
    plist_data["MinimumOSVersion"] = "16.0"
    plist_data["UIDeviceFamily"] = [1, 2]
    if device:
        plist_data["CFBundleSupportedPlatforms"] = ["iPhoneOS"]
    with open(app_dir / "Info.plist", "wb") as fh:
        plistlib.dump(plist_data, fh)

    subprocess.check_call(["codesign", "--force", "--sign", "-", str(app_dir)])


def package_device_ipa(app_dir: Path, ipa_path: Path) -> Path:
    ipa_path = ipa_path.resolve()
    ipa_path.parent.mkdir(parents=True, exist_ok=True)
    if ipa_path.exists():
        ipa_path.unlink()
    with tempfile.TemporaryDirectory(prefix="cavetto-ios-dev-ipa-") as td:
        payload_dir = Path(td) / "Payload"
        payload_dir.mkdir(parents=True, exist_ok=True)
        shutil.copytree(app_dir, payload_dir / app_dir.name, symlinks=True)
        subprocess.check_call(["zip", "-qry", str(ipa_path), "Payload"], cwd=td)
    assert ipa_path.is_file() and ipa_path.stat().st_size > 0, f"Empty IPA: {ipa_path}"
    return ipa_path


def run_framework(
    udid: str,
    bundle_id: str,
    cli_bin: str,
    framework: str,
    tls: bool,
    replays: int,
    steps: int,
    out_dir: Path,
    suite_dir: Path,
    engine: str,
) -> dict:
    port = free_port()
    token = "local-dev-token"
    scheme = "https" if tls else "http"
    endpoint = f"{scheme}://127.0.0.1:{port}"
    ready_target = "tab-overlays-btn" if framework == "uikit" else "save-settings-btn"

    subprocess.run(["xcrun", "simctl", "terminate", udid, bundle_id], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    child_env = os.environ.copy()
    child_env["SIMCTL_CHILD_CAVETTO_FRAMEWORK"] = framework
    child_env["SIMCTL_CHILD_CAVETTO_LISTEN"] = f"127.0.0.1:{port}"
    child_env["SIMCTL_CHILD_CAVETTO_DEV_RUNTIME_TOKEN"] = token
    child_env["SIMCTL_CHILD_CAVETTO_TLS"] = "1" if tls else "0"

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
            raise RuntimeError(f"cavetto-dev-host-ios ({framework}) failed readiness on iOS Simulator:\n{tail}")

        st = run_cli(cli_bin, endpoint, token, None, "status")
        target = run_cli(cli_bin, endpoint, token, None, "debug", "targets")["data"]["targets"][0]
        assert target["engine"] == engine, target
        db5 = st["data"]["storeHealth"]["db5_capability"]
        assert db5["backend"] == "mobile_sandbox_sqlite", f"Expected mobile_sandbox_sqlite DB5 on iOS, got {db5}"

        # Real iOS Simulator Metal screenshot Smoke before TS suite
        png_path = out_dir / f"ios-{framework}.png"
        subprocess.check_call(["xcrun", "simctl", "io", udid, "screenshot", str(png_path)])
        png_stats = check_png_non_blank(png_path)
        smoke_info = {"screenshot": png_stats}

        out_json = suite_dir / f"ios-arm64-sim-{framework}-full.json"
        subprocess.check_call([
            "node",
            "tools/run-ts.mjs",
            "tests/ts/run-runtime-suite.ts",
            "--endpoint", endpoint,
            "--token", token,
            "--framework", framework,
            "--mode", "full",
            "--platform", "ios",
            "--arch", "arm64-sim",
            "--backend", "official-zed-gpui_ios-v1.30.2",
            "--steps", str(steps),
            "--replays", str(replays if framework != "uikit" else 0),
            "--smoke-json", json.dumps(smoke_info),
            "--out", str(out_json),
        ])
        return json.loads(out_json.read_text(encoding="utf-8"))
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
    ap.add_argument("--engine", choices=["hermes", "spidermonkey"], default="spidermonkey")
    ap.add_argument("--framework", choices=["solid", "uikit", "foundation"],
                    help="Defaults to Foundation for SpiderMonkey and Solid for the Hermes suite")
    ap.add_argument("--tls", action="store_true")
    ap.add_argument("--ios-system", action="store_true", help="Use a new disposable iPhone and test background/resume")
    ap.add_argument("--profile", default="release", choices=["debug", "release"])
    ap.add_argument("--build-device-ipa", default=None, help="Also build aarch64-apple-ios TrollStore .ipa at this path")
    ap.add_argument("--steps", type=int, default=15)
    ap.add_argument("--replays", type=int, default=20)
    ap.add_argument("--cli-bin", default=None)
    ap.add_argument("--out-dir", default="results/ios-e2e")
    ap.add_argument("--suite-dir", default="results/standard-suite")
    args = ap.parse_args()
    if args.framework is None:
        args.framework = "foundation" if args.engine == "spidermonkey" and not args.all else "solid"
    if args.ios_system and args.framework != "foundation":
        ap.error("--ios-system requires --framework foundation")
    if args.framework == "foundation" and (args.engine != "spidermonkey" or args.all or args.tls):
        ap.error("Use --framework foundation with --engine spidermonkey on a fresh test simulator, without --all or --tls")

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    suite_dir = Path(args.suite_dir)
    suite_dir.mkdir(parents=True, exist_ok=True)
    cli_bin = args.cli_bin or ("target/release/cavetto-dev" if Path("target/release/cavetto-dev").exists() else "target/debug/cavetto-dev")

    bundle_env = subprocess.check_output(
        [sys.executable, "tools/build_mobile_hbc.py", "--out-dir", "target/dev-hbc", "--engine", args.engine],
        text=True,
    )
    build_env = os.environ.copy()
    build_env.setdefault("IPHONEOS_DEPLOYMENT_TARGET", "16.0")
    for line in bundle_env.splitlines():
        if "=" in line:
            k, v = line.split("=", 1)
            build_env[k.strip()] = v.strip()

    def build_target_exe(target_triple: str, source_override: str | None) -> Path:
        cargo_cmd = [
            "cargo",
            "build",
            "-p",
            "cavetto-dev-host",
            "--bin",
            "cavetto-dev-host-ios",
            "--target",
            target_triple,
            "--no-default-features", "--features", args.engine,
        ]
        if source_override:
            cargo_cmd.extend(["--locked", "--config", source_override])
        if args.profile == "release":
            cargo_cmd.append("--release")
        cargo_cmd.append("--message-format=json-render-diagnostics")
        msg_out = subprocess.check_output(cargo_cmd, env=build_env, text=True)
        found = None
        mozjs_out = None
        for line in msg_out.splitlines():
            if not line.strip().startswith("{"):
                continue
            ev = json.loads(line)
            if ev.get("reason") == "build-script-executed" and "mozjs_sys" in ev["package_id"]:
                mozjs_out = Path(ev["out_dir"])
            if (
                ev.get("reason") == "compiler-artifact"
                and ev.get("target", {}).get("name") == "cavetto-dev-host-ios"
                and ev.get("executable")
            ):
                found = Path(ev["executable"])
        assert found and found.is_file(), f"Failed locating compiled cavetto-dev-host-ios binary for {target_triple}"
        if source_override:
            if not mozjs_out:
                raise RuntimeError("Missing mozjs_sys Cargo build script output")
            ios_spidermonkey.verify_build(found, mozjs_out, target_triple,
                                          out_dir / f"{target_triple}-build.json")
        return found

    bundle_id = "app.cavetto.devhost"
    with tempfile.TemporaryDirectory(prefix="cavetto-ios-build-") as scratch:
        source_override = None
        if args.engine == "spidermonkey":
            import ios_spidermonkey
            source_override = ios_spidermonkey.prepare(Path(scratch))
            build_env = ios_spidermonkey.target_environment(build_env)
        if args.build_device_ipa:
            dev_exe = build_target_exe("aarch64-apple-ios", source_override)
            dev_app_dir = Path("target/ios-dev-app-device/CavettoDevHost.app")
            package_ios_app(dev_exe, dev_app_dir, bundle_id, device=True)
            ipa_path = package_device_ipa(dev_app_dir, Path(args.build_device_ipa))
            print(f"IOS_DEV_IPA_BUILT:{ipa_path}:bytes={ipa_path.stat().st_size}")

        exe_path = build_target_exe("aarch64-apple-ios-sim", source_override)
    app_dir = Path("target/ios-dev-app/CavettoDevHost.app")
    package_ios_app(exe_path, app_dir, bundle_id, device=False)

    if args.framework == "foundation":
        from contextlib import nullcontext
        from foundation_mobile import fresh_iphone
        device = fresh_iphone() if args.ios_system else nullcontext(find_booted_or_available_iphone())
        with device as udid:
            subprocess.check_call(["xcrun", "simctl", "install", udid, str(app_dir)])
            return subprocess.call([
                sys.executable, "tools/e2e/run-foundation-cli.py", "--ios-udid", udid,
                "--cli", cli_bin, "--motion", "--out", str(out_dir / "foundation"),
                *(["--ios-system", "--task"] if args.ios_system else []),
            ])
    udid = find_booted_or_available_iphone()
    subprocess.check_call(["xcrun", "simctl", "install", udid, str(app_dir)])
    frameworks = ("solid", "uikit") if args.all else (args.framework,)
    for fw in frameworks:
        rep = args.replays if fw == "solid" else 3
        res = run_framework(udid, bundle_id, cli_bin, fw, args.tls, rep, args.steps, out_dir, suite_dir, args.engine)
        print("IOS_E2E_PASS:" + json.dumps(res))
    return 0


if __name__ == "__main__":
    sys.exit(main())
