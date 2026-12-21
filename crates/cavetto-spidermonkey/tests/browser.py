"""Check live settings updates and source integrity in independent WASI Workers."""
import json
import shutil
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from playwright.sync_api import sync_playwright

HERE = Path(__file__).resolve().parent
DIST = HERE.parents[2] / "dist"
WASM = HERE.parent / "target/wasm32-wasip1/debug/examples/settings.wasm"
HEADERS = {"Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp"}


class LocalAssets(BaseHTTPRequestHandler):
    def do_GET(self):
        assets = {
            "/": (None, "text/html"),
            "/platforms/web/cavetto-wasi.js": (DIST.parent / "platforms/web/cavetto-wasi.js", "text/javascript"),
            "/worker.js": (HERE / "worker.js", "text/javascript"),
            "/settings.wasm": (WASM, "application/wasm"),
            "/debugger.wasm": (WASM.with_name("debugger.wasm"), "application/wasm"),
            "/debugger-worker.js": (HERE / "debugger-worker.js", "text/javascript"),
        }
        if self.path not in assets:
            self.send_error(404)
            return
        path, content_type = assets[self.path]
        data = path.read_bytes() if path else b"<!doctype html>"
        self.send_response(200)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(data)))
        for name, value in HEADERS.items():
            self.send_header(name, value)
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *_args):
        pass


def check(playwright, name, url):
    executable = shutil.which("chromium") if name == "chromium" else None
    browser = playwright[name].launch(executable_path=executable)
    try:
        page = browser.new_page()
        page.goto(url)
        inputs = [
            {"manifest": (DIST / f"{app}.js.manifest.json").read_text(),
             "source": (DIST / f"{app}.js").read_text()}
            for app in ("settings-solid", "settings-redux")
        ]
        # A harmless edit must invalidate the original manifest before any scene is emitted.
        inputs.append({**inputs[0], "source": inputs[0]["source"] + " "})
        result = page.evaluate("""async inputs => {
          const module = await WebAssembly.compileStreaming(fetch("settings.wasm"));
          const results = await Promise.all(inputs.map(input => new Promise((resolve, reject) => {
            const worker = new Worker("worker.js", {type:"module"});
            const timer = setTimeout(() => { worker.terminate(); reject(Error("Worker deadline")); }, 30000);
            worker.onerror = e => { clearTimeout(timer); worker.terminate(); reject(Error(e.message)); };
            worker.onmessage = e => { clearTimeout(timer); worker.terminate(); resolve(e.data); };
            worker.postMessage({module, input});
          })));
          return {isolated: crossOriginIsolated, imports: WebAssembly.Module.imports(module), results};
        }""", inputs)
        print(name, browser.version, json.dumps(result), flush=True)
        if not result["isolated"] or any(i["module"] != "wasi_snapshot_preview1" for i in result["imports"]):
            raise RuntimeError("unexpected WASM imports or missing cross-origin isolation")
        solid, redux, modified = result["results"]
        if (modified.get("error") != "WASI exit 1"
                or modified.get("diagnostic", "").strip() != 'Error: "source digest mismatch"'
                or modified.get("wroteOutput") is not False or "turns" in modified):
            raise RuntimeError(f"{name} Worker did not reject the changed bundle before output")
        for response in (solid, redux):
            if "error" in response:
                raise RuntimeError(f"{name} Worker failed: {response}")
            first, second = response["turns"]
            if (not first["engine"].startswith("JavaScript-C") or first["nodes"] == 0
                    or [first["label"], second["label"]] != ["Light Mode", "Dark Mode"]
                    or second["revision"] <= first["revision"]):
                raise RuntimeError("expected a live SpiderMonkey Scene update")
    finally:
        browser.close()


if __name__ == "__main__":
    with ThreadingHTTPServer(("127.0.0.1", 0), LocalAssets) as server, sync_playwright() as pw:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            for browser_name in sys.argv[1:] or ["chromium"]:
                check(pw, browser_name, f"http://127.0.0.1:{server.server_port}/")
        finally:
            server.shutdown()
            thread.join()
