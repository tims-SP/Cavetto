#!/usr/bin/env python3
"""Build and run the standalone Rune Web benchmark in Chrome on Xvfb."""

import argparse
import functools
import hashlib
import http.server
import json
import os
import platform
import secrets
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path
from PIL import Image, ImageStat

from benchmark_evidence import BROWSER_SCHEMA, record_identity, source_identity

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from rune_web_assets import BENCH, copy_rune_assets

FRAMEWORKS = ("solid",)


def find_free_display() -> str:
    for n in range(130, 195):
        if not Path(f"/tmp/.X{n}-lock").exists():
            return f":{n}"
    return ":195"


def build_web_packages(pkg_root: Path) -> dict[str, Path]:
    subprocess.check_call(["node", "tools/build_bench.mjs"])
    subprocess.check_call(
        ["cargo", "build", "--locked", "-p", "cavetto-bench-web", "--target", "wasm32-unknown-unknown", "--release"]
    )
    wasm_in = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "wasm32-unknown-unknown/release/cavetto_bench_web.wasm"
    assert wasm_in.is_file(), f"Missing compiled {wasm_in}"

    shared_pkg = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "bench-web-wasm"
    if shared_pkg.exists():
        shutil.rmtree(shared_pkg)
    shared_pkg.mkdir(parents=True, exist_ok=True)
    subprocess.check_call(
        ["wasm-bindgen", "--target", "web", "--out-dir", str(shared_pkg), str(wasm_in)]
    )
    subprocess.check_call(["node", "tools/verify-web-abi.mjs", f"--stage-fonts-only={shared_pkg}"])

    packages: dict[str, Path] = {}
    for fw in FRAMEWORKS:
        d = pkg_root / f"bench-web-{fw}"
        if d.exists():
            shutil.rmtree(d)
        d.mkdir(parents=True, exist_ok=True)
        copy_rune_assets(shared_pkg, d, BENCH)
        shutil.copy2(Path("dist") / f"bench-{fw}.prod.js", d / f"bench-{fw}.prod.js")
        shutil.copy2(Path("platforms/web/bench-index.html"), d / "index.html")
        packages[fw] = d
    return packages


def package_total_bytes(pkg_dir: Path) -> int:
    return sum(p.stat().st_size for p in pkg_dir.rglob("*") if p.is_file())


def browser_report(cell: dict, pkg_dir: Path, chrome_bin: str) -> dict:
    """Report the browser VM separately. This workload does not start a WASI Worker."""
    version = subprocess.check_output([chrome_bin, "--version"], text=True, timeout=10).strip()
    if not version:
        raise ValueError("Could not identify browser version")
    return {
        "schema": BROWSER_SCHEMA,
        "suite": "b3_pipeline",
        "source": {
            "git_sha": cell["commit_sha"],
            "workload_sha256": hashlib.sha256((pkg_dir / "index.html").read_bytes()).hexdigest(),
            "js_bundle_sha256": cell["bundle_sha256"],
            "rune_wasm_sha256": hashlib.sha256((pkg_dir / f"{BENCH}_bg.wasm").read_bytes()).hexdigest(),
        },
        "browser": {
            "name": "chrome",
            "version": version,
            "os": platform.system(),
            "architecture": platform.machine(),
            "host_engine": "v8",
        },
        "runtime": {
            "mode": "native-js",
            "vm_execution_proof": {
                "frame_seq": cell["frame_seq"],
                "painted_revision": cell["painted_revision"],
                "steps": cell["immediate_burst_120"]["steps"],
            },
        },
        "framework": cell["framework"],
        "backend": cell["backend"],
        "profile": "normal",
        "status": "passed",
        "metrics": {
            "cold_start_ms": cell["cold_start_ms"],
            "peak_wasm_memory_bytes": cell["peak_wasm_memory_kib"] * 1024,
            "dropped_or_overwritten": cell["immediate_burst_120"]["dropped_or_overwritten"],
            "t4_gpu_present_latency_ms": None,
        },
    }


def run_single_web(fw: str, pkg_dir: Path, chrome_bin: str, out_dir: Path, shot_dir: Path) -> dict:
    nonce = secrets.token_urlsafe(24)
    received: dict[str, object] = {}
    event = threading.Event()

    class BenchHandler(http.server.SimpleHTTPRequestHandler):
        def end_headers(self):
            self.send_header("Cross-Origin-Opener-Policy", "same-origin")
            self.send_header("Cross-Origin-Embedder-Policy", "require-corp")
            self.send_header("Cache-Control", "no-store")
            super().end_headers()

        def log_message(self, format, *args):
            pass

        def do_POST(self):
            if self.path == "/__bench_report":
                if (event.is_set() or self.headers.get("Origin") != f"http://127.0.0.1:{port}"
                        or self.headers.get("X-Cavetto-Bench") != nonce):
                    self.send_error(403)
                    return
                try:
                    n = int(self.headers.get("Content-Length", "0"))
                    if not 0 < n <= 1024 * 1024:
                        raise ValueError("invalid report length")
                    received["payload"] = json.loads(self.rfile.read(n))
                except ValueError:
                    self.send_error(400)
                    return
                self.send_response(200)
                self.end_headers()
                self.wfile.write(b"ok")
                event.set()
            else:
                self.send_response(404)
                self.end_headers()

    handler = functools.partial(BenchHandler, directory=str(pkg_dir))
    httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    port = httpd.server_address[1]
    srv_thread = threading.Thread(target=httpd.serve_forever, daemon=True)
    srv_thread.start()

    display = find_free_display()
    xvfb = subprocess.Popen(
        ["Xvfb", display, "-screen", "0", "1280x800x24", "-ac", "+extension", "GLX", "+render", "-noreset"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    env = dict(os.environ, DISPLAY=display, LIBGL_ALWAYS_SOFTWARE="1")
    env.pop("WAYLAND_DISPLAY", None)
    env.pop("WAYLAND_SOCKET", None)
    with tempfile.TemporaryDirectory(prefix=f"cavetto-bench-web-{fw}-", ignore_cleanup_errors=True) as td:
        user_data = Path(td) / "profile"
        chrome = subprocess.Popen(
            [
                chrome_bin,
                *(["--no-sandbox"] if os.geteuid() == 0 else []),
                "--ozone-platform=x11",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-dev-shm-usage",
                f"--user-data-dir={user_data}",
                "--window-position=0,0",
                "--window-size=1280,800",
                f"--app=http://127.0.0.1:{port}/index.html?fw={fw}#{nonce}",
            ],
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        try:
            assert event.wait(timeout=120.0), f"Timed out waiting for Web bench report ({fw})"
            payload = received["payload"]
            if not isinstance(payload, dict) or "error" in payload:
                raise RuntimeError(f"Browser benchmark failed: {payload}")
            if (payload.get("schema") != "cavetto-perf-package/v2" or payload.get("backend") != "rune"
                    or payload.get("execution_mode") != "web-native-js"
                    or payload.get("bundle_bytes") != (pkg_dir / f"bench-{fw}.prod.js").stat().st_size):
                raise ValueError("Unexpected browser benchmark identity or workload size")

            png_stats = None
            if shutil.which("import"):
                time.sleep(0.25)
                png_path = shot_dir / f"web-{fw}.png"
                subprocess.check_call(["import", "-window", "root", str(png_path)], env=env)
                im = Image.open(png_path).convert("RGB")
                max_stddev = round(max(ImageStat.Stat(im).stddev), 2)
                assert max_stddev > 1.0, f"Rune benchmark screenshot blank for {fw}: stddev={max_stddev}"
                png_stats = {"width": im.size[0], "height": im.size[1], "max_stddev": max_stddev}

            payload["artifact_bytes"] = package_total_bytes(pkg_dir)
            payload["os_smoke"] = {"screenshot": png_stats}
            assert payload.get("t4_gpu_present_latency_ms") is None
            return payload
        finally:
            chrome.terminate()
            try:
                chrome.wait(timeout=4)
            except subprocess.TimeoutExpired:
                chrome.kill()
            xvfb.terminate()
            try:
                xvfb.wait(timeout=4)
            except subprocess.TimeoutExpired:
                xvfb.kill()
            httpd.shutdown()
            httpd.server_close()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--frameworks", default="solid")
    ap.add_argument("--out-dir", default="results/perf-suite")
    ap.add_argument("--pkg-root", default="dist")
    ap.add_argument("--build-only", action="store_true")
    args = ap.parse_args()
    source = source_identity()

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    shot_dir = Path("results/perf-screenshots")
    shot_dir.mkdir(parents=True, exist_ok=True)

    packages = build_web_packages(Path(args.pkg_root))
    for fw, p in packages.items():
        print(f"WEB_BENCH_PKG:{fw}:bytes={package_total_bytes(p)}:dir={p}")
    if args.build_only:
        return 0

    chrome_bin = shutil.which("google-chrome") or shutil.which("chromium") or shutil.which("chromium-browser")
    assert chrome_bin, "Chrome/Chromium not found"
    fws = [x.strip() for x in args.frameworks.split(",") if x.strip()]
    if fws != list(FRAMEWORKS):
        ap.error("Expected the single Solid workload")
    for fw in fws:
        payload = run_single_web(fw, packages[fw], chrome_bin, out_dir, shot_dir)
        record_identity(payload, "web", fw, source)
        report = browser_report(payload, packages[fw], chrome_bin)
        (out_dir / f"web-wasm32-{fw}.json").write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
        (out_dir / f"browser-{fw}.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
        print(f"WEB_PERF_PASS:web:wasm32:{fw}:bytes={payload['artifact_bytes']}:cold_ms={payload['cold_start_ms']}:wasm_kib={payload['peak_wasm_memory_kib']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
