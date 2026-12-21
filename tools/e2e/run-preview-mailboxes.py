#!/usr/bin/env python3
"""Exercise mailbox admission via the real Preview HUD and packaged loopback bridge."""
import argparse
import hashlib
import importlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
from urllib.parse import urlsplit

from playwright.sync_api import sync_playwright

foundation = importlib.import_module("run-foundation-cli")
lookup = importlib.import_module("run-web-product").LOOKUP
FULL = 25 * 1024 * 1024 + 8 * 4


def drive(page, url, out, report):
    page.on("pageerror", lambda error: report["errors"].append(str(error)))
    page.goto(url)
    page.wait_for_function("() => !document.querySelector('#cavetto-preview-hud').inert", timeout=65000)
    assert page.evaluate("crossOriginIsolated")
    snapshot = page.evaluate_handle("async () => (await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")
    pill = page.locator("#cavetto-hud-pill")
    limit = page.locator("#cavetto-hud-mailbox-limit")
    apply = page.locator("#cavetto-hud-mailbox-apply")
    generation = page.locator("#cavetto-hud-gen")
    usage = page.locator("#cavetto-hud-mailbox-usage")

    def workers():
        return {w for w in page.workers if w.url.endswith("/cavetto-spidermonkey-worker.js")}

    def settled():
        for _ in range(80):
            if len(workers()) <= 8:
                break
            page.wait_for_timeout(100)
        assert len(workers()) == 8
        return workers()

    def node(key, text="", after=0):
        result = page.wait_for_function(lookup, arg=dict(snapshot=snapshot, id=key, text=text, after=after))
        try:
            return result.json_value()
        finally:
            result.dispose()

    def click(key, target, text):
        start = node(key)
        box = start["bounds"]
        canvas = page.locator("canvas[data-rune-canvas]").bounding_box()
        point = [canvas["x"] + box["x"] + box["width"]/2, canvas["y"] + box["y"] + box["height"]/2]
        assert page.evaluate("([x,y]) => document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')", point)
        page.mouse.click(*point)
        end = node(target, text, start["revision"])
        assert end["frame"] > start["frame"]
        report["clicks"].append(dict(key=key, point=point, target=target, result=end))
        return end["name"]

    def capture(name):
        report[name] = dict(generation=generation.inner_text(), usage=usage.inner_text(), workers=len(settled()))
        page.screenshot(path=out / (name + ".png"))

    def reload():
        with page.expect_response("**/bridge/reload", timeout=45000) as response:
            page.locator("#cavetto-hud-reload").click()
        reply = response.value.json()
        report["reloads"].append(dict(ok=reply.get("ok"), http=response.value.status))
        return reply.get("ok")

    original = settled()
    click("nav-reader", "article-title", "Save a story")
    title = click("article-next", "article-title", "Bring your own")
    pill.click()
    capture("initial")
    first = generation.inner_text()
    assert usage.inner_text() == f"Default · {FULL:,} bytes reserved\n{FULL:,} bytes peak"
    limit.fill("48")
    apply.evaluate("button => button.click()")
    assert usage.inner_text().startswith("Default")
    limit.fill("-1")
    apply.click()
    assert not limit.evaluate("input => input.validity.valid") and usage.inner_text().startswith("Default")
    limit.fill("48")
    apply.click()
    assert usage.inner_text().startswith("48 MiB")
    assert reload() is False
    banner = page.locator("#cavetto-host-error-banner.visible")
    banner.wait_for(timeout=5000)
    report["denied"] = banner.inner_text()
    capture("rejected")
    assert "mailbox budget exceeded for books" in report["denied"]
    assert generation.inner_text() == first and workers() == original
    assert f"{FULL:,} bytes reserved" in usage.inner_text()
    page.locator("#cavetto-host-error-dismiss").click()
    pill.click()
    click("article-larger", "article-size", "20 px")
    assert node("article-title")["name"] == title
    page.screenshot(path=out / "reader.png")
    pill.click()
    limit.fill("64")
    apply.click()
    assert reload() is True
    node("home")
    capture("recovered")
    assert generation.inner_text() != first and not workers().intersection(original)
    assert usage.inner_text() == f"64 MiB · {FULL:,} bytes reserved\n{2*FULL:,} bytes peak"
    page.set_viewport_size({"width": 320, "height": 568})
    panel = page.locator("#cavetto-hud-panel")
    assert panel.evaluate("e => e.scrollWidth <= e.clientWidth")
    capture("narrow")
    limit.fill("")
    apply.click()
    assert usage.inner_text().startswith("Default")
    pill.click()
    page.set_viewport_size({"width": 1152, "height": 960})
    page.wait_for_function("() => document.querySelector('canvas[data-rune-canvas]').clientWidth === 1152")
    click("nav-books", "book-empty", "Open a book")
    page.screenshot(path=out / "books.png")
    assert not report["errors"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kit", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--executable", default=shutil.which("chromium"))
    args = parser.parse_args()
    out, kit = args.out.resolve(), args.kit.resolve()
    out.mkdir(parents=True, exist_ok=False)
    report = {"clicks": [], "reloads": [], "errors": [], "inputs": {}}
    for folder in ("bin", "platforms/web", "pkg", "dist", "apps/foundation"):
        for path in sorted((kit / folder).rglob("*")):
            if path.is_file():
                with path.open("rb") as source:
                    report["inputs"][str(path.relative_to(kit))] = hashlib.file_digest(source, "sha256").hexdigest()
    with tempfile.TemporaryDirectory() as temp, sync_playwright() as playwright:
        ready = Path(temp) / "ready.json"
        command = ["./bin/cavetto-web-bridge", "--listen", "127.0.0.1:0", "--ready-file", ready,
                   "--data-dir", temp, "--framework", "foundation", "--bundle", "dist/shell.js",
                   "--web-listen", "127.0.0.1:0"]
        # The controller publishes a separate session record outside --data-dir.
        # Isolate both locations and inherit no existing controller credentials.
        env = dict(HOME=temp, XDG_DATA_HOME=temp, XDG_RUNTIME_DIR=temp, XDG_STATE_HOME=temp)
        with foundation.running(command, cwd=kit, env=env, stdout=subprocess.DEVNULL) as process:
            foundation.until(lambda: ready.exists() or process.poll() is not None, 30)
            assert ready.exists(), "Preview bridge stopped before publishing its ready file"
            url = json.loads(ready.read_text())["preview_url"]
            assert urlsplit(url).hostname == "127.0.0.1"
            browser = playwright.chromium.launch(executable_path=args.executable)
            report["browser"] = browser.version
            page = browser.new_page(viewport={"width": 1152, "height": 960})
            try:
                drive(page, url, out, report)
                report["passed"] = True
            finally:
                if not report.get("passed"):
                    page.screenshot(path=out / "failure.png")
                (out / "report.json").write_text(json.dumps(report, indent=2))
                browser.close()


if __name__ == "__main__":
    main()
