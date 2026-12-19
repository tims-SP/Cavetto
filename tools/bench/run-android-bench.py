#!/usr/bin/env python3
"""Build and run Release Android APK (Solid 2.0 flavor) on KVM AVD."""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path
from PIL import Image, ImageStat

from benchmark_evidence import record_identity, source_identity

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from verify_package import verify_android_apk

FRAMEWORKS = ("solid",)
CHUNK_RE = re.compile(r"CAVETTO_PERF_CHUNK:([a-z]+):(\d+):(\d+):(.*)$")


def gradle_cmd(android_proj: Path) -> str:
    g = shutil.which("gradle")
    if g:
        return g
    gw = android_proj / "gradlew"
    assert gw.is_file(), "Neither gradle nor gradlew found"
    return str(gw)


def build_flavor_apk(fw: str, build_abis: list[str], android_proj: Path) -> Path:
    env = os.environ.copy()
    js_abs = (Path("dist") / f"bench-{fw}.prod.js").resolve()
    assert js_abs.is_file(), f"Missing JS bundle: {js_abs}"
    env["CAVETTO_BENCH_JS"] = str(js_abs)
    # SpiderMonkey's C++ runtime is libc++_shared on Android; without this
    # mozjs_sys emits `-lstdc++`, which the NDK sysroot does not provide.
    env["CXXSTDLIB"] = "c++_shared"

    flavor_jni = android_proj / "app" / "src" / fw / "jniLibs"
    if flavor_jni.exists():
        shutil.rmtree(flavor_jni)
    flavor_jni.mkdir(parents=True, exist_ok=True)

    ndk_cmd = ["cargo", "ndk"]
    for a in build_abis:
        ndk_cmd.extend(["-t", a])
    ndk_cmd.extend([
        "-P",
        "31",
        "-o",
        str(flavor_jni),
        "rustc",
        "--locked",
        "-p",
        "cavetto-bench-android",
        "--lib",
        "--release",
        "--no-default-features",
        "--features",
        f"fw-{fw}",
        # Catch unresolved native/libc++ imports before Android loads the cdylib.
        "--",
        "-Clink-arg=-Wl,--no-undefined",
        "-Clink-arg=-Wl,-z,max-page-size=16384",
    ])
    subprocess.check_call(ndk_cmd, env=env)
    llvm = Path(os.environ["ANDROID_NDK_HOME"]) / "toolchains/llvm/prebuilt/linux-x86_64"
    for a in build_abis:
        triple = "x86_64-linux-android" if a == "x86_64" else "aarch64-linux-android"
        cpp_shared = llvm / f"sysroot/usr/lib/{triple}/libc++_shared.so"
        # AGP can package the NDK's full DWARF when it cannot locate a strip tool.
        # Write only to staging, preserving the original sysroot and dynamic symbols.
        subprocess.check_call([
            str(llvm / "bin/llvm-objcopy"), "--strip-debug",
            str(cpp_shared), str(flavor_jni / a / "libc++_shared.so"),
        ])

    task = f":app:assemble{fw.capitalize()}Release"
    subprocess.check_call([gradle_cmd(android_proj), task, "--no-daemon"], cwd=android_proj, env=env)
    apk_path = android_proj / f"app/build/outputs/apk/{fw}/release/app-{fw}-release.apk"
    assert apk_path.is_file(), f"Missing flavor APK: {apk_path}"
    for abi in build_abis:
        verify_android_apk(apk_path, abi, f"app.cavetto.bench.{fw}")
    return apk_path


def run_android_apk(apk_path: Path, fw: str, abi: str, out_dir: Path, shot_dir: Path) -> dict:
    pkg_id = f"app.cavetto.bench.{fw}"
    activity = "app.cavetto.bench.CavettoBenchActivity"
    packages = subprocess.check_output(["adb", "shell", "pm", "list", "packages", pkg_id], text=True)
    if f"package:{pkg_id}" in packages.splitlines():
        raise RuntimeError(f"{pkg_id} already installed, use a clean test AVD")
    subprocess.check_call(["adb", "install", "--abi", abi, str(apk_path)])
    launch_time = subprocess.check_output(["adb", "shell", "date", "+%s.%3N"], text=True).strip()

    log_path = out_dir / f"android-{fw}.log"
    png_path = shot_dir / f"android-{fw}.png"
    log_fh = open(log_path, "w", encoding="utf-8")
    log_proc = subprocess.Popen(
        ["adb", "logcat", "-T", launch_time, "-v", "raw", "cavetto-bench-android:I", "*:S"],
        stdout=log_fh,
        stderr=subprocess.STDOUT,
    )

    chunks: dict[int, str] = {}
    expected_total: int | None = None
    done = False
    try:
        subprocess.check_call(["adb", "shell", "am", "start", "-n", f"{pkg_id}/{activity}"])
        deadline = time.time() + 150.0
        while time.time() < deadline:
            log_fh.flush()
            text = log_path.read_text(encoding="utf-8", errors="ignore")
            for line in text.splitlines():
                if "CAVETTO_BENCH_ERROR:" in line:
                    raise RuntimeError(line)
                m = CHUNK_RE.search(line)
                if m and m.group(1) == fw:
                    idx = int(m.group(2))
                    expected_total = int(m.group(3))
                    chunks[idx] = m.group(4)
                if f"CAVETTO_PERF_DONE:{fw}" in line:
                    done = True
            if done and expected_total is not None and len(chunks) == expected_total:
                break
            time.sleep(0.3)

        assert done and expected_total is not None and len(chunks) == expected_total, (
            f"Incomplete CAVETTO_PERF_CHUNK for Android {fw} ({len(chunks)}/{expected_total}):\n"
            + log_path.read_text(errors="ignore")[-2000:]
        )
        raw_json = "".join(chunks[i] for i in range(expected_total))
        payload = json.loads(raw_json)

        raw_png = subprocess.check_output(["adb", "exec-out", "screencap", "-p"], timeout=20)
        png_path.write_bytes(raw_png)
        im = Image.open(png_path).convert("RGB")
        max_stddev = round(max(ImageStat.Stat(im).stddev), 2)
        assert max_stddev > 1.0, f"Android bench screenshot blank for {fw}: stddev={max_stddev}"
        png_stats = {"width": im.size[0], "height": im.size[1], "max_stddev": max_stddev}
    finally:
        subprocess.run(["adb", "shell", "am", "force-stop", pkg_id], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        log_proc.terminate()
        try:
            log_proc.wait(timeout=3)
        except subprocess.TimeoutExpired:
            log_proc.kill()
        log_fh.close()
        subprocess.check_call(["adb", "uninstall", pkg_id])

    arch = {"arm64-v8a": "aarch64", "x86_64": "x86_64"}[abi]
    if payload.get("os") != "android" or payload.get("arch") != arch or payload.get("backend") != "rune":
        raise ValueError(f"Unexpected Android benchmark identity: {payload}")
    payload["abi"] = abi
    payload["artifact_bytes"] = apk_path.stat().st_size
    payload["os_smoke"] = {"screenshot": png_stats}
    assert payload.get("t4_gpu_present_latency_ms") is None
    return payload


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--frameworks", default="solid")
    ap.add_argument("--abi", default="x86_64", choices=["x86_64", "arm64-v8a"])
    ap.add_argument("--package-abis", default="arm64-v8a,x86_64", help="Comma-separated ABIs packaged into each flavor APK")
    ap.add_argument("--out-dir", default="results/perf-suite")
    ap.add_argument("--skip-js", dest="skip_js", action="store_true")
    ap.add_argument("--build-only", action="store_true")
    args = ap.parse_args()
    source = source_identity()

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    shot_dir = Path("results/perf-screenshots")
    shot_dir.mkdir(parents=True, exist_ok=True)
    android_proj = Path("platforms/mobile/cavetto-bench")
    build_abis = [x.strip() for x in args.package_abis.split(",") if x.strip()]
    if len(set(build_abis)) != len(build_abis) or set(build_abis) - {"arm64-v8a", "x86_64"}:
        ap.error("Expected unique supported Android ABIs")
    if args.abi not in build_abis:
        build_abis.append(args.abi)

    if not args.skip_js:
        subprocess.check_call(["node", "tools/build_bench.mjs"])

    fws = [x.strip() for x in args.frameworks.split(",") if x.strip()]
    if fws != list(FRAMEWORKS):
        ap.error("Expected the single Solid workload")
    for fw in fws:
        apk_path = build_flavor_apk(fw, build_abis, android_proj)
        print(f"ANDROID_APK_BUILT:{fw}:abi={args.abi}:package_abis={','.join(build_abis)}:bytes={apk_path.stat().st_size}:path={apk_path}")
        if args.build_only:
            continue
        payload = run_android_apk(apk_path, fw, args.abi, out_dir, shot_dir)
        payload["package_abis"] = build_abis
        record_identity(payload, "android", fw, source)
        out_json = out_dir / f"android-{args.abi}-{fw}.json"
        out_json.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
        print(f"ANDROID_PERF_PASS:android:{args.abi}:{fw}:bytes={payload['artifact_bytes']}:cold_ms={payload['cold_start_ms']}:rss_kib={payload['peak_rss_kib']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
