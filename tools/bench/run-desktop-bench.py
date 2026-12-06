#!/usr/bin/env python3
"""Build and run 4 independent standalone Release benchmark binaries on Linux Xvfb, macOS, or Windows."""

import argparse
import json
import os
import platform
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from PIL import Image, ImageStat

FRAMEWORKS = ("solid", "svelte", "vue", "react")


def find_free_display() -> str:
    for n in range(110, 195):
        if not Path(f"/tmp/.X{n}-lock").exists():
            return f":{n}"
    return ":199"


def host_platform_and_arch() -> tuple[str, str]:
    sys_name = platform.system().lower()
    mach = platform.machine().lower()
    if sys_name == "darwin":
        return "macos", ("arm64" if mach in ("arm64", "aarch64") else "x86_64")
    if sys_name == "windows":
        return "windows", ("amd64" if mach in ("amd64", "x86_64") else mach)
    return "linux", ("x86_64" if mach in ("amd64", "x86_64") else mach)


def build_standalone_binary(fw: str, pkg_dir: Path, profile: str) -> Path:
    exe_suffix = ".exe" if os.name == "nt" else ""
    env = os.environ.copy()
    hbc_abs = (Path("target/bench-hbc") / f"bench-{fw}.hbc").resolve()
    assert hbc_abs.is_file(), f"Missing HBC file: {hbc_abs}"
    env["CAVETTO_BENCH_HBC"] = str(hbc_abs)
    cmd = [
        "cargo",
        "build",
        "-p",
        "cavetto-bench-runner",
        "--profile",
        profile,
        "--no-default-features",
        "--features",
        f"fw-{fw}",
    ]
    subprocess.check_call(cmd, env=env)
    built = Path("target") / profile / f"cavetto-bench-runner{exe_suffix}"
    assert built.is_file(), f"Missing built binary: {built}"
    pkg_dir.mkdir(parents=True, exist_ok=True)
    out_bin = pkg_dir / f"cavetto-bench-{fw}{exe_suffix}"
    shutil.copy2(built, out_bin)
    return out_bin


def run_linux_xvfb(bin_path: Path, fw: str, out_json: Path, screenshot_dir: Path) -> dict:
    display = find_free_display()
    xvfb = subprocess.Popen(
        ["Xvfb", display, "-screen", "0", "1280x800x24", "-ac", "+extension", "GLX", "+render", "-noreset"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    env = os.environ.copy()
    env["DISPLAY"] = display
    env["LIBGL_ALWAYS_SOFTWARE"] = "1"
    env.setdefault("WINIT_UNIX_BACKEND", "x11")
    try:
        time.sleep(0.4)
        proc = subprocess.Popen(
            [str(bin_path), "--out", str(out_json), "--hold-ms", "1500"],
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
        )
        png_stats = None
        screenshot_path = screenshot_dir / f"linux-{fw}.png"
        deadline = time.time() + 90.0
        while not out_json.is_file() and time.time() < deadline:
            if proc.poll() is not None:
                break
            time.sleep(0.2)
        if out_json.is_file() and shutil.which("import"):
            time.sleep(0.25)
            subprocess.check_call(["import", "-window", "root", str(screenshot_path)], env=env)
            im = Image.open(screenshot_path).convert("RGB")
            max_stddev = round(max(ImageStat.Stat(im).stddev), 2)
            assert max_stddev > 1.0, f"Linux bench screenshot blank for {fw}: stddev={max_stddev}"
            png_stats = {"width": im.size[0], "height": im.size[1], "max_stddev": max_stddev}
        out, _ = proc.communicate(timeout=30)
        assert proc.returncode == 0, f"{bin_path} exited {proc.returncode}:\n{out}"
        payload = json.loads(out_json.read_text(encoding="utf-8"))
        payload["os_smoke"] = {"screenshot": png_stats}
        out_json.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
        return payload
    finally:
        xvfb.terminate()
        try:
            xvfb.wait(timeout=5)
        except subprocess.TimeoutExpired:
            xvfb.kill()


def run_native_desktop(bin_path: Path, fw: str, out_json: Path) -> dict:
    env = os.environ.copy()
    if platform.system() == "Darwin":
        env.setdefault("GPUI_MACOS_DISABLE_METAL_DISPLAY_LINK", "1")
    out = subprocess.check_output(
        [str(bin_path), "--out", str(out_json), "--hold-ms", "0"],
        env=env,
        text=True,
        timeout=120,
    )
    assert out_json.is_file(), f"Missing output JSON {out_json}:\n{out}"
    return json.loads(out_json.read_text(encoding="utf-8"))


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--frameworks", default="solid,svelte,vue,react")
    ap.add_argument("--profile", default="bench-release")
    ap.add_argument("--out-dir", default="results/perf-suite")
    ap.add_argument("--skip-hbc", action="store_true")
    args = ap.parse_args()

    plat, arch = host_platform_and_arch()
    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    pkg_dir = Path("target/bench-packages") / f"{plat}-{arch}"
    screenshot_dir = Path("results/perf-screenshots")
    screenshot_dir.mkdir(parents=True, exist_ok=True)

    if not args.skip_hbc:
        subprocess.check_call(["python3", "tools/bench/build_bench_hbc.py", "--out-dir", "target/bench-hbc"])

    fws = [x.strip() for x in args.frameworks.split(",") if x.strip()]
    for fw in fws:
        bin_path = build_standalone_binary(fw, pkg_dir, args.profile)
        out_json = out_dir / f"{plat}-{arch}-{fw}.json"
        if out_json.exists():
            out_json.unlink()
        if plat == "linux":
            payload = run_linux_xvfb(bin_path, fw, out_json, screenshot_dir)
        else:
            payload = run_native_desktop(bin_path, fw, out_json)
        assert payload.get("schema") == "cavetto-perf-package/v1", f"Bad payload for {fw}: {payload}"
        assert payload.get("t4_gpu_present_latency_ms") is None
        print(f"DESKTOP_PERF_PASS:{plat}:{arch}:{fw}:bytes={payload.get('artifact_bytes')}:cold_ms={payload.get('cold_start_ms')}:rss_kib={payload.get('peak_rss_kib')}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
