#!/usr/bin/env python3
"""Build and run 4 independent Web WASM+JS Release benchmark packages in headless Chrome WebGL2."""

import argparse
import functools
import http.server
import json
import os
import shutil
import socketserver
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path
from PIL import Image, ImageStat

FRAMEWORKS = ("solid", "svelte", "vue", "react")


def find_free_display() -> str:
    for n in range(130, 195):
        if not Path(f"/tmp/.X{n}-lock").exists():
            return f":{n}"
    return ":195"


def build_web_packages(pkg_root: Path) -> dict[str, Path]:
    subprocess.check_call(["node", "tools/build_bench.mjs"])
    subprocess.check_call(
        ["cargo", "build", "-p", "cavetto-bench-web", "--target", "wasm32-unknown-unknown", "--release"]
    )
    wasm_in = Path("target/wasm32-unknown-unknown/release/cavetto_bench_web.wasm")
    assert wasm_in.is_file(), f"Missing compiled {wasm_in}"

    shared_pkg = Path("target/bench-web-wasm")
    if shared_pkg.exists():
        shutil.rmtree(shared_pkg)
    shared_pkg.mkdir(parents=True, exist_ok=True)
    subprocess.check_call(
        ["wasm-bindgen", "--target", "web", "--out-dir", str(shared_pkg), str(wasm_in)]
    )
    wasm_opt = shutil.which("wasm-opt")
    if wasm_opt:
        wasm_bg = shared_pkg / "cavetto_bench_web_bg.wasm"
        subprocess.check_call([wasm_opt, "-Oz", str(wasm_bg), "-o", str(wasm_bg)])

    packages: dict[str, Path] = {}
    for fw in FRAMEWORKS:
        d = pkg_root / f"bench-web-{fw}"
        if d.exists():
            shutil.rmtree(d)
        d.mkdir(parents=True, exist_ok=True)
        shutil.copy2(shared_pkg / "cavetto_bench_web.js", d / "cavetto_bench_web.js")
        shutil.copy2(shared_pkg / "cavetto_bench_web_bg.wasm", d / "cavetto_bench_web_bg.wasm")
        shutil.copy2(Path("dist") / f"bench-{fw}.prod.js", d / f"bench-{fw}.prod.js")
        shutil.copy2(Path("platforms/web/bench-index.html"), d / "index.html")
        packages[fw] = d
    return packages


def package_total_bytes(pkg_dir: Path) -> int:
    return sum(p.stat().st_size for p in pkg_dir.iterdir() if p.is_file())


def run_single_web(fw: str, pkg_dir: Path, chrome_bin: str, out_dir: Path, shot_dir: Path) -> dict:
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
                n = int(self.headers.get("Content-Length", "0"))
                body = self.rfile.read(n).decode("utf-8")
                received["payload"] = json.loads(body)
                self.send_response(200)
                self.end_headers()
                self.wfile.write(b"ok")
                event.set()
            else:
                self.send_response(404)
                self.end_headers()

    handler = functools.partial(BenchHandler, directory=str(pkg_dir))
    httpd = socketserver.TCPServer(("127.0.0.1", 0), handler)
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
    with tempfile.TemporaryDirectory(prefix=f"cavetto-bench-web-{fw}-", ignore_cleanup_errors=True) as td:
        user_data = Path(td) / "profile"
        chrome = subprocess.Popen(
            [
                chrome_bin,
                "--no-sandbox",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-dev-shm-usage",
                "--enable-webgl",
                "--ignore-gpu-blocklist",
                "--use-gl=angle",
                "--use-angle=swiftshader",
                "--enable-unsafe-swiftshader",
                f"--user-data-dir={user_data}",
                "--window-position=0,0",
                "--window-size=1280,800",
                f"--app=http://127.0.0.1:{port}/index.html?fw={fw}",
            ],
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        try:
            assert event.wait(timeout=120.0), f"Timed out waiting for Web bench report ({fw})"
            payload = received["payload"]
            assert isinstance(payload, dict)

            png_stats = None
            if shutil.which("import"):
                time.sleep(0.25)
                png_path = shot_dir / f"web-{fw}.png"
                subprocess.check_call(["import", "-window", "root", str(png_path)], env=env)
                im = Image.open(png_path).convert("RGB")
                max_stddev = round(max(ImageStat.Stat(im).stddev), 2)
                assert max_stddev > 1.0, f"WebGL2 bench screenshot blank for {fw}: stddev={max_stddev}"
                png_stats = {"width": im.size[0], "height": im.size[1], "max_stddev": max_stddev}

            payload["artifact_bytes"] = package_total_bytes(pkg_dir)
            payload["os_smoke"] = {"screenshot": png_stats}
            assert payload.get("t4_gpu_present_latency_ms") is None
            out_json = out_dir / f"web-wasm32-{fw}.json"
            out_json.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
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
    ap.add_argument("--frameworks", default="solid,svelte,vue,react")
    ap.add_argument("--out-dir", default="results/perf-suite")
    ap.add_argument("--pkg-root", default="dist")
    ap.add_argument("--build-only", action="store_true")
    args = ap.parse_args()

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
    for fw in fws:
        payload = run_single_web(fw, packages[fw], chrome_bin, out_dir, shot_dir)
        print(f"WEB_PERF_PASS:web:wasm32:{fw}:bytes={payload['artifact_bytes']}:cold_ms={payload['cold_start_ms']}:rss_kib={payload['peak_rss_kib']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
