#!/usr/bin/env python3
"""Open a packaged site, use the actual Rune canvas, then restart the browser offline."""
from __future__ import annotations

import argparse
from contextlib import contextmanager
import hashlib
from http.client import HTTPConnection
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import shutil
import tempfile
import threading
from urllib.parse import urlsplit

from playwright.sync_api import TimeoutError as PlaywrightTimeoutError, sync_playwright

RSS = b"""<rss version="2.0"><channel><title>Reading</title>
<item><title>Spring</title><description>On the first walk.</description></item>
<item><title>Autumn</title><description>Leaves in the river.</description></item>
</channel></rss>"""
EXPORT = b"Autumn\n\nLeaves in the river.\n"
DIGEST = hashlib.sha256(EXPORT).hexdigest()
SAVED = "Documents/article-" + DIGEST[:16] + ".txt"


@contextmanager
def serve(site, requests, *, isolated=True):
    headers = (site / "_headers").read_text().strip().splitlines()
    assert headers[0] == "/*"
    allowed = {"/" + path.relative_to(site).as_posix() for path in site.rglob("*") if path.is_file()}
    allowed.add("/")

    class Static(SimpleHTTPRequestHandler):
        def __init__(self, *args, **kwargs):
            super().__init__(*args, directory=site, **kwargs)

        def log_message(self, *args):
            pass

        def do_GET(self):
            requests.append(self.path)
            if self.path not in allowed:
                self.send_error(404)
                return
            super().do_GET()

        def end_headers(self):
            for line in headers[1:]:
                key, value = line.strip().split(": ", 1)
                if isolated or key != "Cross-Origin-Embedder-Policy":
                    self.send_header(key, value)
            super().end_headers()

    with ThreadingHTTPServer(("127.0.0.1", 0), Static) as server:
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}/"
        finally:
            server.shutdown()
            worker.join()


# The generated binding is already loaded by the application. Observe only
# its published, painted GCP geometry. Never call a controller or listener.
LOOKUP = """({snapshot, id, text, after}) => {
  const snap = JSON.parse(snapshot(true));
  if (snap.sceneRevision <= after || !snap.gcp?.root) return false;
  const pending = [snap.gcp.root];
  while (pending.length) {
    const {id:key, name, bounds, children, value} = pending.pop();
    if (key === id && bounds?.width > 0 && bounds.height > 0 &&
        (!text || name?.includes(text))) {
      return {revision:snap.sceneRevision, frame:snap.frameSeq, name, bounds, value};
    }
    pending.push(...(children || []));
  }
  return false;
}"""


def verify_export(page):
    actual = page.evaluate("""async path => {
      const {openLibrary} = await import('/cavetto-foundation.js');
      const library = await openLibrary();
      try { return Array.from(new Uint8Array(await library.readHome(path, 262144))); }
      finally { library.close?.(); }
    }""", SAVED)
    assert bytes(actual) == EXPORT


def check_page(page, report, out, storage, offline):
    label = "offline" if offline else "online"
    page.wait_for_function("() => startup.hidden || !retry.hidden", timeout=70000)
    assert page.locator("#startup").is_hidden(), page.locator("#status").inner_text()
    assert page.evaluate("() => crossOriginIsolated && !document.querySelector('#cavetto-preview-hud')")
    assert len([w for w in page.workers if w.url.endswith("/cavetto-spidermonkey-worker.js")]) == 8

    snapshot = page.evaluate_handle("async () => (await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")

    def node(key, text="", after=0):
        params = {"snapshot":snapshot, "id": key, "text": text, "after": after}
        result = page.wait_for_function(LOOKUP, arg=params, timeout=15000)
        try:
            return result.json_value()
        finally:
            result.dispose()

    def click(key, target, text="", *, files=None):
        before = node(key)
        box = before["bounds"]
        x, y = box["x"] + box["width"] / 2, box["y"] + box["height"] / 2
        assert page.evaluate("([x,y]) => !!document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')", [x,y])
        if files is None:
            page.mouse.click(x, y)
        else:
            with page.expect_file_chooser() as chooser:
                page.mouse.click(x, y)
            chooser.value.set_files(files)
        try:
            result = node(target, text, before["revision"])
        except PlaywrightTimeoutError:
            current = page.evaluate(LOOKUP, {"snapshot": snapshot, "id": target, "text": "", "after": 0})
            report["failedStep"] = {"input": key, "mode": label, "target": target, "expected": text,
                                    "beforeFrame": before["frame"], "observed": current,
                                    "controllerState": page.evaluate("navigator.serviceWorker?.controller?.state")}
            raise
        assert result["frame"] > before["frame"]
        report["steps"].append({"input": key, "observed": target, "revision": result["revision"],
                                "frame": result["frame"], "mode": label})
        return result

    def picture(name):
        path = out / (name + ".png")
        page.screenshot(path=path)
        report["screens"][name] = hashlib.sha256(path.read_bytes()).hexdigest()

    node("home")
    picture(label + "-home")
    if offline:
        node("skin-badge", "Cavetto Deck")
        click("nav-settings", "appearance-summary", "Light theme")
        click("nav-home", "home")
        click("nav-reader", "article-title", "Spring")
        click("article-resume", "article-title", "Autumn")
        click("nav-board", "board-title", "Autumn")
        click("board-read", "article-title", "Autumn")
        click("nav-files", "file-receipt-toggle")
    else:
        click("nav-settings", "appearance-summary", "Dark theme")
        click("settings-open-services", "settings-control-status", "Developer control is unavailable")
        assert node("settings-manager-status")["name"] == "Package manager available."
        click("settings-back", "settings-open-services")
        click("theme-light", "appearance-summary", "Light theme")
        click("nav-home", "home")
        click("nav-reader", "article-title", "Save a story")
        click("reader-source-menu", "reader-open-feed")
        click("reader-open-feed", "reader-feed-status", "Local feed saved",
              files={"name":"private.xml", "mimeType":"application/xml", "buffer":RSS})
        click("reader-open-feed", "reader-feed-status", "Selection cancelled.", files=[])
        click("reader-open-feed", "reader-feed-status", "Could not load",
              files={"name":"invalid.xml", "mimeType":"application/xml", "buffer":b"<rss/>"})
        click("reader-source-menu", "article-title", "Spring")
        click("article-next", "article-title", "Autumn")
        click("collect", "board-title", "Autumn")
        click("skin-deck", "skin-badge", "Cavetto Deck")
        click("save-as", "picker-title", "Autumn")
        click("save-cancel", "file-receipt", "cancel")
        click("nav-board", "board-title", "Autumn")
        click("save-as", "picker-title", "Autumn")
        click("save-documents", "file-receipt-toggle")
    node("file-storage", storage)
    receipt = json.loads(node("file-receipt")["value"])
    assert receipt["status"] == "saved" and receipt["file"] == SAVED, receipt
    assert receipt["bytes"] == len(EXPORT) and receipt["sha256"] == DIGEST, receipt
    shown = click("file-receipt-toggle", "file-digest")
    assert shown["name"].replace(" ", "") == DIGEST
    verify_export(page)
    report[label] = receipt
    picture(label + "-receipt")
    if offline:
        click("nav-board", "board-title", "Autumn")
        click("save-as", "picker-title", "Autumn")
        conflict = click("save-documents", "file-receipt", "exists")
        report["conflict"] = json.loads(conflict["value"])
        assert report["conflict"] == {"status": "conflict", "file": SAVED}
        verify_export(page)


def exercise(options, engine, profile, out, storage):
    report = {"engine": engine.name, "storage": storage, "steps": [], "screens": {},
              "errors": [], "unexpectedRequests": [], "navigations": {"online": [], "offline": []}}
    requests = []
    site = options.site
    report["offlineScript"] = hashlib.sha256((site / "offline.js").read_bytes()).hexdigest()

    def session(offline):
        # WPE's emulated offline mode rejects navigations before dispatch to
        # the service worker. Prove the test server is unreachable instead,
        # then require every response on restart to come from that worker.
        check_stopped = offline and engine.name == "webkit"
        if check_stopped:
            server = HTTPConnection(urlsplit(origin).netloc, timeout=2)
            try:
                server.connect()
            except ConnectionRefusedError:
                report["restart"] = {"serverRefused": True, "emulatedOffline": False,
                                     "fromWorker": 0, "otherResponses": 0, "failed": 0}
            else:
                raise AssertionError("Static test server still reachable")
            finally:
                server.close()
        context = engine.launch_persistent_context(
            profile, executable_path=options.executable, viewport={"width":1152, "height":1040},
            offline=offline and not check_stopped)
        report["browser"] = context.browser.version
        if storage == "IndexedDB":
            context.add_init_script("if (navigator.storage?.getDirectory) "
                                    "Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
        page = context.pages[0]
        navigations = report["navigations"]["offline" if offline else "online"]
        page.on("framenavigated", lambda frame: navigations.append(frame.url) if frame == page.main_frame else None)
        page.on("pageerror", lambda err: report["errors"].append(str(err)))
        page.on("console", lambda m: report["errors"].append(m.text) if m.type == "error" else None)

        def check(request):
            path = urlsplit(request.url)
            if path.scheme in ("http", "https") and (not request.url.startswith(origin) or
                    request.method != "GET" or path.path.startswith("/bridge/") or path.query):
                report["unexpectedRequests"].append([request.method, path.path])

        context.on("request", check)
        if check_stopped:
            def response_source(response):
                if urlsplit(response.url).scheme in ("http", "https"):
                    key = "fromWorker" if response.from_service_worker else "otherResponses"
                    report["restart"][key] += 1

            def failed(request):
                report["restart"]["failed"] += 1

            context.on("response", response_source)
            context.on("requestfailed", failed)
        try:
            response = page.goto(origin, wait_until="domcontentloaded")
            assert response and response.ok and response.from_service_worker == offline
            check_page(page, report, out, storage, offline)
            assert not report["errors"] and not report["unexpectedRequests"], report
            page.wait_for_function("() => navigator.serviceWorker.controller?.state === 'activated'", timeout=45000)
            assert navigations == [origin], navigations
            if check_stopped:
                restart = report["restart"]
                assert restart["fromWorker"] > 0 and restart["otherResponses"] == restart["failed"] == 0, restart
            if not offline:
                other = context.new_page()
                other.goto(origin)
                other.get_by_text("Cavetto is open in another tab.", exact=False).wait_for()
                assert not other.workers
                other.close()
                report["secondTabBlocked"] = True
                # Chromium may restore open tabs on the next persistent launch.
                # Close the workspace explicitly so the offline navigation cannot
                # race a restored writer. Keep the two-tab denial check above.
                page.close()
        except Exception:
            page.screenshot(path=out / "first-failure.png")
            raise
        finally:
            context.close()
            (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")

    with serve(site, requests) as origin:
        session(False)
    assert not any(path.startswith("/bridge") for path in requests)
    # Both browser process and HTTP server have exited. Reuse profile only.
    session(True)
    print("PASS", storage, report["browser"], len(report["steps"]), "painted interactions")


def main():
    if not __debug__:
        raise RuntimeError("Use Python with assertions enabled")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--site", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--storage", choices=["OPFS", "IndexedDB"])
    parser.add_argument("--browser", choices=["chromium", "firefox", "webkit"], default="chromium",
                        help="WebKit uses a stopped origin and checks every response on restart")
    parser.add_argument("--executable", help="override the selected Playwright browser executable")
    options = parser.parse_args()
    if options.browser == "chromium" and options.executable is None:
        options.executable = shutil.which("chromium")
    options.out.mkdir(parents=True)
    with sync_playwright() as playwright:
        engine = getattr(playwright, options.browser)
        with serve(options.site, [], isolated=False) as unisolated:
            browser = engine.launch(executable_path=options.executable)
            page = browser.new_page()
            page.goto(unisolated)
            page.get_by_text("COOP and COEP", exact=False).wait_for()
            assert not page.workers
            backends = ["OPFS", "IndexedDB"]
            if engine.name == "webkit" and not page.evaluate("() => !!navigator.storage?.getDirectory"):
                backends = ["IndexedDB"]
            browser.close()
        for backend in ([options.storage] if options.storage else backends):
            out = options.out / backend
            out.mkdir()
            with tempfile.TemporaryDirectory() as profile:
                exercise(options, engine, profile, out, backend)


if __name__ == "__main__":
    main()
