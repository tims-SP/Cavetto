#!/usr/bin/env python3
"""Build and run 4 independent Release iOS Simulator .app benchmark packages on official Zed gpui_ios."""

import argparse
import json
import os
import plistlib
import shutil
import subprocess
import sys
import time
from pathlib import Path
from PIL import Image, ImageStat

FRAMEWORKS = ("solid", "svelte", "vue", "react")


def dir_size_bytes(path: Path) -> int:
    return sum(p.stat().st_size for p in path.rglob("*") if p.is_file())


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


def build_ios_app(fw: str, pkg_root: Path, profile: str, target: str = "aarch64-apple-ios-sim") -> tuple[Path, str]:
    env = os.environ.copy()
    env.setdefault("IPHONEOS_DEPLOYMENT_TARGET", "16.0")
    hbc_abs = (Path("target/bench-hbc") / f"bench-{fw}.hbc").resolve()
    assert hbc_abs.is_file(), f"Missing HBC file: {hbc_abs}"
    env["CAVETTO_BENCH_HBC"] = str(hbc_abs)

    subprocess.check_call(
        [
            "cargo",
            "build",
            "-p",
            "cavetto-bench-runner",
            "--target",
            target,
            "--profile",
            profile,
            "--no-default-features",
            "--features",
            f"fw-{fw}",
        ],
        env=env,
    )
    exe = Path("target") / target / profile / "cavetto-bench-runner"
    assert exe.is_file(), f"Missing iOS binary: {exe}"

    cap = fw.capitalize()
    app_dir = pkg_root / f"CavettoBench{cap}.app"
    if app_dir.exists():
        shutil.rmtree(app_dir)
    app_dir.mkdir(parents=True, exist_ok=True)
    exe_name = f"cavetto_bench_{fw}"
    shutil.copy2(exe, app_dir / exe_name)

    bundle_id = f"app.cavetto.bench.{fw}"
    plist_src = Path(".zed-source/crates/gpui_ios/examples/ios/app/Info.plist")
    with open(plist_src, "rb") as fh:
        plist_data = plistlib.load(fh)
    plist_data["CFBundleExecutable"] = exe_name
    plist_data["CFBundleIdentifier"] = bundle_id
    plist_data["CFBundleName"] = f"CavettoBench{cap}"
    plist_data["CFBundleDisplayName"] = f"Cavetto Bench {cap}"
    plist_data["MinimumOSVersion"] = "16.0"
    plist_data["UIDeviceFamily"] = [1, 2]
    if target == "aarch64-apple-ios":
        plist_data["CFBundleSupportedPlatforms"] = ["iPhoneOS"]
    with open(app_dir / "Info.plist", "wb") as fh:
        plistlib.dump(plist_data, fh)

    subprocess.check_call(["codesign", "--force", "--sign", "-", str(app_dir)])
    return app_dir, bundle_id


def package_device_ipa(app_dir: Path, ipa_path: Path) -> Path:
    import tempfile

    ipa_path = ipa_path.resolve()
    ipa_path.parent.mkdir(parents=True, exist_ok=True)
    if ipa_path.exists():
        ipa_path.unlink()
    with tempfile.TemporaryDirectory(prefix="cavetto-ipa-") as td:
        payload_dir = Path(td) / "Payload"
        payload_dir.mkdir(parents=True, exist_ok=True)
        shutil.copytree(app_dir, payload_dir / app_dir.name, symlinks=True)
        subprocess.check_call(["zip", "-qry", str(ipa_path), "Payload"], cwd=td)
    assert ipa_path.is_file() and ipa_path.stat().st_size > 0, f"Empty IPA: {ipa_path}"
    return ipa_path


def run_ios_package(udid: str, app_dir: Path, bundle_id: str, fw: str, out_dir: Path, shot_dir: Path) -> dict:
    subprocess.run(["xcrun", "simctl", "terminate", udid, bundle_id], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.run(["xcrun", "simctl", "uninstall", udid, bundle_id], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.check_call(["xcrun", "simctl", "install", udid, str(app_dir)])

    child_env = os.environ.copy()
    child_env["SIMCTL_CHILD_CAVETTO_BENCH_HOLD_MS"] = "2500"
    log_path = out_dir / f"ios-{fw}.log"
    png_path = shot_dir / f"ios-{fw}.png"
    log_fh = open(log_path, "w", encoding="utf-8")
    proc = subprocess.Popen(
        ["xcrun", "simctl", "launch", "--console-pty", udid, bundle_id],
        env=child_env,
        stdout=log_fh,
        stderr=subprocess.STDOUT,
    )
    payload = None
    png_stats = None
    try:
        deadline = time.time() + 120.0
        while time.time() < deadline:
            log_fh.flush()
            text = log_path.read_text(encoding="utf-8", errors="ignore")
            for line in text.splitlines():
                idx = line.find("CAVETTO_PERF_RESULT:")
                if idx >= 0:
                    payload = json.loads(line[idx + len("CAVETTO_PERF_RESULT:"):].strip())
                    break
            if payload is not None:
                break
            if proc.poll() is not None:
                break
            time.sleep(0.25)
        assert payload is not None, f"Missing CAVETTO_PERF_RESULT from iOS {fw}:\n{log_path.read_text(errors='ignore')[-2000:]}"

        time.sleep(0.4)
        subprocess.check_call(["xcrun", "simctl", "io", udid, "screenshot", str(png_path)])
        im = Image.open(png_path).convert("RGB")
        max_stddev = round(max(ImageStat.Stat(im).stddev), 2)
        assert max_stddev > 1.0, f"iOS bench screenshot blank for {fw}: stddev={max_stddev}"
        png_stats = {"width": im.size[0], "height": im.size[1], "max_stddev": max_stddev}
    finally:
        subprocess.run(["xcrun", "simctl", "terminate", udid, bundle_id], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        log_fh.close()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()

    payload["os"] = "ios"
    payload["arch"] = "arm64-sim"
    payload["backend"] = "official-zed-gpui_ios-v1.30.2"
    payload["artifact_bytes"] = dir_size_bytes(app_dir)
    payload["os_smoke"] = {"screenshot": png_stats}
    assert payload.get("t4_gpu_present_latency_ms") is None
    return payload


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--frameworks", default="solid,svelte,vue,react")
    ap.add_argument("--profile", default="bench-release")
    ap.add_argument("--out-dir", default="results/perf-suite")
    ap.add_argument("--skip-hbc", action="store_true")
    ap.add_argument("--package-device-ipas", action="store_true", help="Also build aarch64-apple-ios TrollStore .ipa packages")
    args = ap.parse_args()

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    shot_dir = Path("results/perf-screenshots")
    shot_dir.mkdir(parents=True, exist_ok=True)
    pkg_root = Path("target/bench-packages/ios-arm64-sim")
    pkg_root.mkdir(parents=True, exist_ok=True)

    if not args.skip_hbc:
        subprocess.check_call(["python3", "tools/bench/build_bench_hbc.py", "--out-dir", "target/bench-hbc"])

    udid = find_booted_or_available_iphone()
    fws = [x.strip() for x in args.frameworks.split(",") if x.strip()]
    for fw in fws:
        app_dir, bundle_id = build_ios_app(fw, pkg_root, args.profile, target="aarch64-apple-ios-sim")
        payload = run_ios_package(udid, app_dir, bundle_id, fw, out_dir, shot_dir)
        out_json = out_dir / f"ios-arm64-sim-{fw}.json"
        out_json.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
        print(f"IOS_PERF_PASS:ios:arm64-sim:{fw}:bytes={payload['artifact_bytes']}:cold_ms={payload['cold_start_ms']}:rss_kib={payload['peak_rss_kib']}")

    if args.package_device_ipas:
        dev_stage = Path("target/bench-packages/ios-arm64-device-stage")
        ipa_dir = Path("target/bench-packages/ios-arm64-device")
        dev_stage.mkdir(parents=True, exist_ok=True)
        ipa_dir.mkdir(parents=True, exist_ok=True)
        for fw in fws:
            cap = fw.capitalize()
            dev_app_dir, _ = build_ios_app(fw, dev_stage, args.profile, target="aarch64-apple-ios")
            ipa_path = package_device_ipa(dev_app_dir, ipa_dir / f"CavettoBench{cap}.ipa")
            print(f"IOS_DEVICE_IPA_BUILT:{ipa_path}:bytes={ipa_path.stat().st_size}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
