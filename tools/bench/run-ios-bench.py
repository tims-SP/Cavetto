#!/usr/bin/env python3
"""Build and run independent Release iOS Simulator .app benchmark packages on Rune."""

import argparse
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path
from PIL import Image, ImageStat

from benchmark_evidence import record_identity, source_identity

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "e2e"))
import ios_spidermonkey  # noqa: E402
from ios_bundle import write_plist  # noqa: E402

FRAMEWORKS = ("solid",)
_CLEANED_MOZJS_BUILD_TARGETS: set[tuple[str, str]] = set()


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


def build_ios_app(
    fw: str,
    pkg_root: Path,
    profile: str,
    target: str = "aarch64-apple-ios-sim",
    source_override: str | None = None,
) -> tuple[Path, str]:
    env = os.environ.copy()
    env.setdefault("IPHONEOS_DEPLOYMENT_TARGET", "16.0")
    js_abs = (Path("dist") / f"bench-{fw}.prod.js").resolve()
    assert js_abs.is_file(), f"Missing JS bundle: {js_abs}"
    env["CAVETTO_BENCH_JS"] = str(js_abs)

    cmd = ["cargo", "build", "--locked", "-p", "cavetto-bench-runner", "--target", target]
    if source_override:
        # JITless iOS SpiderMonkey needs the audited mozjs_sys source patch and
        # explicit clang target environment, same as the iOS e2e host build.
        cmd.extend(["--config", source_override])
        env = ios_spidermonkey.target_environment(env, target)
        # CI rust-cache may restore an old mozjs_sys build dir without its
        # Python virtualenv, so drop it once per target and let configure
        # recreate a clean tree (subsequent frameworks reuse the build).
        build_key = (target, profile)
        if build_key not in _CLEANED_MOZJS_BUILD_TARGETS:
            for stale in (Path(os.environ.get("CARGO_TARGET_DIR", "target")) / target / profile / "build").glob("mozjs_sys-*"):
                shutil.rmtree(stale, ignore_errors=True)
            _CLEANED_MOZJS_BUILD_TARGETS.add(build_key)
    cmd.extend(["--profile", profile, "--no-default-features", "--features", f"fw-{fw}"])
    subprocess.check_call(cmd, env=env)
    exe = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / target / profile / "cavetto-bench-runner"
    assert exe.is_file(), f"Missing iOS binary: {exe}"

    cap = fw.capitalize()
    app_dir = pkg_root / f"CavettoBench{cap}.app"
    if app_dir.exists():
        shutil.rmtree(app_dir)
    app_dir.mkdir(parents=True, exist_ok=True)
    exe_name = f"cavetto_bench_{fw}"
    shutil.copy2(exe, app_dir / exe_name)

    bundle_id = f"app.cavetto.bench.{fw}"
    write_plist(app_dir, exe_name, bundle_id, f"CavettoBench{cap}", f"Cavetto Bench {cap}",
                device=target == "aarch64-apple-ios")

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
    if subprocess.run(["xcrun", "simctl", "get_app_container", udid, bundle_id],
                      stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0:
        raise RuntimeError(f"{bundle_id} already installed, use a clean simulator")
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
        subprocess.check_call(["xcrun", "simctl", "uninstall", udid, bundle_id])
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()

    if payload.get("os") != "ios" or payload.get("arch") != "aarch64" or payload.get("backend") != "rune":
        raise ValueError(f"Unexpected iOS simulator benchmark identity: {payload}")
    payload["execution_env"] = "ios-simulator"
    payload["artifact_bytes"] = dir_size_bytes(app_dir)
    payload["os_smoke"] = {"screenshot": png_stats}
    assert payload.get("t4_gpu_present_latency_ms") is None
    return payload


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--frameworks", default="solid")
    ap.add_argument("--profile", default="bench-release")
    ap.add_argument("--out-dir", default="results/perf-suite")
    ap.add_argument("--skip-js", dest="skip_js", action="store_true")
    ap.add_argument("--package-device-ipas", action="store_true", help="Also build aarch64-apple-ios TrollStore .ipa packages")
    args = ap.parse_args()
    source = source_identity()

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    shot_dir = Path("results/perf-screenshots")
    shot_dir.mkdir(parents=True, exist_ok=True)
    pkg_root = Path("target/bench-packages/ios-arm64-sim")
    pkg_root.mkdir(parents=True, exist_ok=True)

    if not args.skip_js:
        subprocess.check_call(["node", "tools/build_bench.mjs"])

    udid = find_booted_or_available_iphone()
    fws = [x.strip() for x in args.frameworks.split(",") if x.strip()]
    mozjs_scratch = Path("target/ios-bench-mozjs-src")
    if mozjs_scratch.exists():
        shutil.rmtree(mozjs_scratch)
    mozjs_scratch.mkdir(parents=True, exist_ok=True)
    source_override = ios_spidermonkey.prepare(mozjs_scratch)
    if fws != list(FRAMEWORKS):
        ap.error("Expected the single Solid workload")
    for fw in fws:
        app_dir, bundle_id = build_ios_app(
            fw, pkg_root, args.profile, target="aarch64-apple-ios-sim", source_override=source_override
        )
        payload = run_ios_package(udid, app_dir, bundle_id, fw, out_dir, shot_dir)
        record_identity(payload, "ios", fw, source)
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
            dev_app_dir, _ = build_ios_app(
                fw, dev_stage, args.profile, target="aarch64-apple-ios", source_override=source_override
            )
            ipa_path = package_device_ipa(dev_app_dir, ipa_dir / f"CavettoBench{cap}.ipa")
            print(f"IOS_DEVICE_IPA_BUILT:{ipa_path}:bytes={ipa_path.stat().st_size}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
