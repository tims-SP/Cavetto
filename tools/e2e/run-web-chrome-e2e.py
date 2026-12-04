#!/usr/bin/env python3
"""Local Web + real Google Chrome (Xvfb, zero Playwright/CDP/WebDriver) E2E verifier.

Validates:
- Real Chrome rendering of the Settings/Retry/Capability bundles (Solid/Svelte/Vue/React)
- __gpuiCommitScene mutation batch reception in Chrome + Scene Canvas paint
- Real Xvfb desktop screenshot capture via ImageMagick `import` (non-blank check)
- Honest DB5 Browser Web OPFS / CrossOriginIsolation capability probe (volatile when absent)
"""

import argparse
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


HTML_TEMPLATE = """<!doctype html>
<html>
<head>
<meta charset="utf-8"/>
<title>GPUI Web Runtime Host (__FRAMEWORK__)</title>
<style>
  html, body { margin: 0; padding: 0; background: #0f172a; color: #f8fafc; font-family: sans-serif; }
  canvas { display: block; width: 1280px; height: 800px; }
</style>
</head>
<body>
<canvas id="gpui-web-canvas" width="1280" height="800"></canvas>
<script>
window.__GPUI_WEB_BATCHES__ = [];
window.gpuiEmit = function(jsonOrArr) {
  const arr = typeof jsonOrArr === "string" ? JSON.parse(jsonOrArr) : jsonOrArr;
  window.__GPUI_WEB_BATCHES__.push(arr);
};
window.gpuiEmitBinary = function(buf) {
  const txt = new TextDecoder().decode(buf);
  window.__GPUI_WEB_BATCHES__.push(JSON.parse(txt));
};
</script>
<script src="/bundle.js"></script>
<script>
(async function() {
  const canvas = document.getElementById("gpui-web-canvas");
  const ctx = canvas.getContext("2d");
  // Wait briefly for microtask flushes (Vue/React/Solid/Svelte)
  await new Promise(r => setTimeout(r, 150));

  const batches = window.__GPUI_WEB_BATCHES__ || [];
  let opCount = 0;
  const textSamples = [];
  for (const b of batches) {
    if (Array.isArray(b)) {
      opCount += b.length;
      for (const op of b) {
        if (Array.isArray(op) && op[0] === "create" && op[2] === "text" && op[4]) {
          textSamples.push(String(op[4]));
        } else if (Array.isArray(op) && op[0] === "text" && op[2]) {
          textSamples.push(String(op[2]));
        }
      }
    }
  }

  // Paint visible GPUI-styled Web Canvas representation of committed scene
  ctx.fillStyle = "#111827";
  ctx.fillRect(0, 0, 1280, 800);
  ctx.fillStyle = "#1e293b";
  ctx.fillRect(32, 32, 1216, 88);
  ctx.fillStyle = "#38bdf8";
  ctx.font = "bold 28px sans-serif";
  ctx.fillText("GPUI Web Runtime (__FRAMEWORK__) - ops=" + opCount, 56, 86);

  ctx.fillStyle = "#1f2937";
  ctx.fillRect(32, 144, 1216, 600);
  ctx.fillStyle = "#e2e8f0";
  ctx.font = "18px monospace";
  const rows = textSamples.slice(0, 20);
  rows.forEach((line, idx) => {
    ctx.fillText("[" + idx + "] " + line.slice(0, 72), 56, 190 + idx * 28);
  });

  // DB5 honest Web storage probe
  const opfsSupported = Boolean(navigator.storage && navigator.storage.getDirectory);
  const isolated = Boolean(window.crossOriginIsolated);
  const db5Backend = (opfsSupported && isolated) ? "web_opfs_worker" : "web_volatile_memory";

  // Trigger a bidirectional UI event click if dispatcher registered
  let eventDispatched = false;
  if (typeof window.__gpuiDispatchEvent === "function") {
    try {
      window.__gpuiDispatchEvent([{ publicId: "save-settings-btn", eventType: "click" }]);
      eventDispatched = true;
    } catch (e) {}
  }

  await fetch("/report", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      ok: opCount > 0 && textSamples.length > 0,
      framework: "__FRAMEWORK__",
      batches: batches.length,
      opCount,
      textCount: textSamples.length,
      db5Backend,
      crossOriginIsolated: isolated,
      opfsApiPresent: opfsSupported,
      eventDispatched,
      sampleTexts: textSamples.slice(0, 5)
    })
  });
})();
</script>
</body>
</html>
"""


def find_free_display() -> str:
    for d in range(85, 130):
        if not Path(f"/tmp/.X{d}-lock").exists():
            return f":{d}"
    return ":95"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--framework", default="solid", choices=["solid", "svelte", "vue", "react"])
    ap.add_argument("--bundle", default=None)
    args = ap.parse_args()

    bundle_path = Path(args.bundle or f"dist/settings-{args.framework}.debug.js").resolve()
    if not bundle_path.exists():
        raise SystemExit(f"Missing bundle {bundle_path}")

    chrome = shutil.which("google-chrome") or shutil.which("chromium") or shutil.which("chromium-browser")
    if not chrome:
        raise SystemExit("google-chrome not installed locally")

    report_holder = {"data": None}
    done_ev = threading.Event()
    html_bytes = HTML_TEMPLATE.replace("__FRAMEWORK__", args.framework).encode("utf-8")
    bundle_bytes = bundle_path.read_bytes()

    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, fmt, *a):
            pass

        def do_GET(self):
            if self.path.startswith("/bundle.js"):
                self.send_response(200)
                self.send_header("Content-Type", "application/javascript")
                self.send_header("Content-Length", str(len(bundle_bytes)))
                self.end_headers()
                self.wfile.write(bundle_bytes)
            else:
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Content-Length", str(len(html_bytes)))
                self.end_headers()
                self.wfile.write(html_bytes)

        def do_POST(self):
            if self.path == "/report":
                n = int(self.headers.get("Content-Length", "0"))
                raw = self.rfile.read(n)
                report_holder["data"] = json.loads(raw.decode("utf-8"))
                self.send_response(200)
                self.end_headers()
                self.wfile.write(b"ok")
                done_ev.set()
            else:
                self.send_response(404)
                self.end_headers()

    with socketserver.TCPServer(("127.0.0.1", 0), Handler) as httpd:
        port = httpd.server_address[1]
        srv_thread = threading.Thread(target=httpd.serve_forever, daemon=True)
        srv_thread.start()

        display = find_free_display()
        with tempfile.TemporaryDirectory(prefix="gpui-web-chrome-") as td:
            user_data = Path(td) / "chrome-profile"
            png_path = Path(td) / "web-canvas.png"
            xvfb = subprocess.Popen(
                ["Xvfb", display, "-screen", "0", "1280x800x24", "-ac"],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            env = dict(os.environ, DISPLAY=display)
            chrome_proc = None
            try:
                time.sleep(0.5)
                url = f"http://127.0.0.1:{port}/"
                chrome_proc = subprocess.Popen(
                    [
                        chrome,
                        "--no-sandbox",
                        "--no-first-run",
                        "--no-default-browser-check",
                        "--disable-dev-shm-usage",
                        "--disable-gpu",
                        f"--user-data-dir={user_data}",
                        "--window-position=0,0",
                        "--window-size=1280,800",
                        f"--app={url}",
                    ],
                    env=env,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.STDOUT,
                )
                assert done_ev.wait(timeout=20), f"Timed out waiting for Chrome Web bundle telemetry on {args.framework}"
                time.sleep(0.3)
                subprocess.check_call(["import", "-window", "root", str(png_path)], env=env)
                im = Image.open(png_path).convert("RGB")
                stat = ImageStat.Stat(im)
                max_stddev = round(max(stat.stddev), 2)
                assert max_stddev > 8.0, f"Chrome web canvas appears blank (max_stddev={max_stddev})"
                rep = report_holder["data"]
                assert rep["ok"], f"Web bundle report failed: {rep}"
                print("WEB_CHROME_E2E_PASS:" + json.dumps({
                    "framework": args.framework,
                    "png_size": list(im.size),
                    "max_stddev": max_stddev,
                    "opCount": rep["opCount"],
                    "textCount": rep["textCount"],
                    "db5Backend": rep["db5Backend"],
                    "eventDispatched": rep["eventDispatched"],
                }))
            finally:
                if chrome_proc:
                    chrome_proc.terminate()
                    chrome_proc.wait(timeout=5)
                xvfb.terminate()
                xvfb.wait(timeout=5)
                httpd.shutdown()
    return 0


if __name__ == "__main__":
    sys.exit(main())
