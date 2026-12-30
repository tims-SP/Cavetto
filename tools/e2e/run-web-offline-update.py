"""Exercise integrity-pinned Web updates on one origin and Chromium profile."""
import argparse
from contextlib import suppress
import importlib
from http.server import SimpleHTTPRequestHandler
import json
from pathlib import Path
import shutil
import sys
import tempfile
from threading import Event
from unittest.mock import patch

from playwright.sync_api import sync_playwright

product = importlib.import_module("run-web-product")
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import package_web


def main():
    if not __debug__:
        raise RuntimeError("Enable assertions")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--site", type=Path, required=True, help="Existing static Web distribution")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--executable", default=shutil.which("chromium"))
    args = parser.parse_args()
    args.out.mkdir(parents=True)
    report = dict(steps=[], requests=[], errors=[], caches={})
    try:
        with tempfile.TemporaryDirectory() as root, sync_playwright() as pw:
            site = shutil.copytree(args.site, Path(root) / "site")
            index = (site / "index.html").read_text()
            start = (package_web.WEB / "site/start.js").read_bytes()

            def publish(version):
                # Use the real packager and Worker. Change only public build markers.
                marker = '<html data-build="' + version + '" '
                (site / "index.html").write_text(index.replace("<html ", marker, 1))
                (site / "start.js").write_bytes(start + b"\n// " + version.encode() + b"\n")
                script = site / "offline.js"
                script.unlink()
                package_web.write_offline_worker(site)
                name = script.read_text().split('"')[1]
                report["caches"][version] = name
                return name

            def session(offline):
                context = pw.chromium.launch_persistent_context(Path(root) / "profile",
                    executable_path=args.executable, offline=offline, viewport={"width":1152, "height":960})
                page = context.new_page()
                for other in context.pages:
                    if other != page:
                        other.close()
                report["browser"] = context.browser.version
                page.on("pageerror", lambda error: report["errors"].append(str(error)))
                page.set_default_timeout(20000)
                return context, page

            def step(name):
                print(name, flush=True)
                report["steps"].append(name)

            def ready(version):
                page.wait_for_function("() => startup.hidden || !retry.hidden", timeout=60000)
                assert page.is_hidden("#startup"), page.inner_text("#status")
                page.wait_for_function("() => !!navigator.serviceWorker.controller")
                assert page.locator("html").get_attribute("data-build") == version
                assert len(page.workers) == 8
                assert page.evaluate("async () => (await (await fetch('/start.js')).text()).trimEnd()").endswith("// " + version)
                snap = page.evaluate_handle("async () => (await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")
                try:
                    def node(key, text=""):
                        handle = page.wait_for_function(product.LOOKUP, arg=dict(snapshot=snap, id=key, text=text, after=0))
                        try:
                            return handle.json_value()
                        finally:
                            handle.dispose()

                    box = node("nav-reader")["bounds"]
                    page.mouse.click(box["x"] + box["width"]/2, box["y"] + box["height"]/2)
                    node("article-title", "Save a story")
                finally:
                    snap.dispose()

            def evict(cache, path):
                assert page.evaluate("async ([key, path]) => (await caches.open(key)).delete(path)", [cache, path])

            def recovery():
                response = page.reload()
                assert response.from_service_worker and response.status == 503
                assert page.get_by_role("link", name="Try again").is_visible()
                assert not page.workers and page.evaluate("crossOriginIsolated")

            def update(text):
                registration = page.evaluate_handle("() => navigator.serviceWorker.ready")
                try:
                    registration.evaluate("async r => { await r.update(); }")
                    page.locator("#notice span").filter(has_text=text).wait_for(timeout=60000)
                    # A prior failed attempt may have left this same notice visible.
                    # Wait for the current install (including failed-cache cleanup).
                    page.wait_for_function("r => !r.installing", arg=registration, timeout=60000)
                finally:
                    registration.dispose()

            first = publish("A")
            context, page = session(False)
            try:
                with product.serve(site, report["requests"]) as origin:
                    # The HTML can arrive even when the later module request fails.
                    # Test before installing the worker so no cache can repair this load.
                    blocked = ("**/start.js", "**/site.css")
                    for path in blocked:
                        page.route(path, lambda route: route.abort("internetdisconnected"))
                    response = page.goto(origin)
                    assert response.status == 200 and not response.from_service_worker
                    retry = page.get_by_role("link", name="Try again")
                    assert retry.is_visible() and page.is_hidden("#retry") and not page.workers
                    page.screenshot(path=args.out / "startup-without-script.png")
                    step("startup recovery without script or style")
                    for path in blocked:
                        page.unroute(path)
                    retry.click()
                    ready("A")
                    step("A installed")
                    page.evaluate("async () => { await caches.open('cavetto-web-v1-keep'); }")
                    original = (site / "start.js").read_bytes()
                    evict(first, "/start.js")
                    (site / "start.js").write_bytes(original + b"// wrong version")
                    recovery()
                    assert not page.evaluate("async k => !!await (await caches.open(k)).match('/start.js')", first)
                    step("mismatched repair refused")
                    (site / "start.js").write_bytes(original)
                    page.get_by_role("link", name="Try again").click()
                    ready("A")
                    step("pinned repair")
                    index_file = site / "index.html"
                    saved = index_file.read_bytes()
                    evict(first, "/index.html")
                    index_file.rename(Path(root) / "missing.html")
                    recovery()
                    index_file.write_bytes(saved)
                    page.get_by_role("link", name="Try again").click()
                    ready("A")
                    step("index-only loss and recovery")
                    evict(first, "/application.js")
                    context.set_offline(True)
                    assert page.reload().from_service_worker
                    page.locator("#retry").wait_for()
                    assert not page.workers and "Could not open" in page.inner_text("#status")
                    assert not page.get_by_role("link", name="Try again").is_visible()
                    context.set_offline(False)
                    page.locator("#retry").click()
                    ready("A")
                    step("module-only loss and recovery")
                    failed = publish("incomplete")
                    asset = site / "welcome.xml"
                    asset.rename(Path(root) / "missing.xml")
                    send = SimpleHTTPRequestHandler.copyfile

                    def transfer(handler, source, target):
                        # Chromium cancels parallel downloads when another asset fails.
                        with suppress(BrokenPipeError, ConnectionResetError):
                            send(handler, source, target)

                    with patch.object(SimpleHTTPRequestHandler, "copyfile", transfer):
                        for _ in range(2):  # Retry with the first failure notice still visible.
                            update("Update failed")
                            assert page.evaluate("async k => await caches.has(k)", first)
                            assert not page.evaluate("async k => await caches.has(k)", failed)
                    step("incomplete update rejected")
                    page.close()
                    context.close()
                    context, page = session(True)
                    assert page.goto(origin).from_service_worker
                    ready("A")
                    step("A reopened offline")
                    (Path(root) / "missing.xml").rename(asset)
                    # Stop Chromium while a real server response is in flight.
                    # The refresh uses only browser update discovery.
                    interrupted = publish("interrupted")
                    started, release = Event(), Event()

                    def hold(handler, source, target):
                        if handler.path == "/welcome.xml":
                            started.set()
                            release.wait(60)
                        transfer(handler, source, target)

                    with patch.object(SimpleHTTPRequestHandler, "copyfile", hold):
                        try:
                            context.set_offline(False)
                            assert page.reload().from_service_worker
                            ready("A")
                            assert started.wait(20), "Refresh did not start the update"
                            assert page.evaluate("async () => (await navigator.serviceWorker.ready).installing?.state") == "installing"
                            context.close()
                        finally:
                            release.set()
                    context, page = session(True)
                    assert page.goto(origin).from_service_worker
                    ready("A")
                    step("A reopened after closing Chromium during install")
                    second = publish("B")
                    context.set_offline(False)
                    update("Update ready")
                    assert page.reload().from_service_worker
                    ready("A")
                    page.locator("#notice span").filter(has_text="Update ready").wait_for()
                    assert page.evaluate("async () => !!(await navigator.serviceWorker.ready).waiting")
                    step("refresh keeps A while B waits")
                    page.close()
                    context.close()
                context, page = session(True)
                assert page.goto(origin).from_service_worker
                ready("B")
                assert not page.evaluate("async k => await caches.has(k)", first)
                assert not page.evaluate("async k => await caches.has(k)", interrupted)
                assert page.evaluate("async () => await caches.has('cavetto-web-v1-keep')")
                step("B reopened with server closed")
                evict(second, "/start.js")
                page.close()
                context.close()
                context, page = session(True)
                response = page.goto(origin)
                assert response.from_service_worker and response.status == 503
                assert page.get_by_role("link", name="Try again").is_visible()
                page.screenshot(path=args.out / "recovery.png")
                step("cold offline recovery without start.js")
                assert not report["errors"] and not any(path.startswith("/bridge") for path in report["requests"])
                report["passed"] = True
            except Exception:
                if not page.is_closed():
                    page.screenshot(path=args.out / "failure.png")
                    report["failure"] = page.locator("body").inner_text()[:500]
                raise
            finally:
                context.close()
    finally:
        (args.out / "report.json").write_text(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
