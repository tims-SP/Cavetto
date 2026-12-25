#!/usr/bin/env python3
"""Exercise Preview ownership with a real bridge, Chromium and a disposable origin."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import subprocess
import tempfile
from urllib.request import Request, urlopen

from playwright.sync_api import sync_playwright


def check(context, url, key):
    context.add_init_script('Object.defineProperty(navigator, "locks", {value: undefined})')
    first, second = context.new_page(), context.new_page()
    polls = [0, 0]

    def observe(index, response):
        if response.url == url + "bridge/poll" and response.ok:
            polls[index] += 1

    for i, page in enumerate((first, second)):
        page.on("response", lambda response, i=i: observe(i, response))

    def ready(page, action=None):
        with page.expect_response(lambda r: r.url == url + "bridge/poll" and r.ok, timeout=90000):
            if action:
                action()
        assert page.evaluate("crossOriginIsolated && !navigator.locks && !!indexedDB")

    def blocked():
        second.get_by_text("Preview could not start", exact=True).wait_for()
        assert "already active" in second.locator("#cavetto-startup-status").inner_text()
        assert second.locator("#cavetto-preview-hud").evaluate("element => element.inert")
        assert not second.workers and polls[1] == 0

    def storage(page, write=False):
        return page.evaluate("""async write => {
            const {openLibrary} = await import("/platforms/web/cavetto-foundation.js");
            const db = await openLibrary();
            try {
                if (db.backend !== "IndexedDB") throw Error("Expected IndexedDB");
                if (write) await db.writeHome("Documents/preview.txt", new Uint8Array([42]).buffer);
                return new Uint8Array(await db.readHome("Documents/preview.txt"))[0];
            } finally { db.close?.(); }
        }""", write)

    def queue_reload():
        req = Request(url + "bridge/queue-cmd", data=b'{"cmd_type":"reload_page"}',
                      headers={"Content-Type": "application/json", "X-Cavetto-Test": key})
        with urlopen(req, timeout=20) as response:
            return json.load(response)["ok"]

    def reload_owner(page):
        with ThreadPoolExecutor(max_workers=1) as pool:
            with page.expect_navigation(wait_until="domcontentloaded"), page.expect_response(
                    lambda r: r.url == url + "bridge/cmd-result" and r.ok):
                receipt = pool.submit(queue_reload)
            assert receipt.result()
        ready(page)
        assert storage(page) == 42

    ready(first, lambda: first.goto(url, wait_until="domcontentloaded"))
    assert storage(first, write=True) == 42
    second.goto(url, wait_until="domcontentloaded")
    blocked()
    first.bring_to_front()
    reload_owner(first)
    second.reload(wait_until="domcontentloaded")
    blocked()
    first.close()
    ready(second, lambda: second.get_by_role("link", name="Try again").click())
    assert storage(second) == 42
    reload_owner(second)
    print("PASS: second tab blocked, both owners reloaded by command, IndexedDB retained")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bridge-bin", required=True)
    parser.add_argument("--web-root", type=Path, default=Path.cwd())
    parser.add_argument("--executable", default=None)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as data, sync_playwright() as driver:
        bridge = subprocess.Popen([args.bridge_bin, "--web-root", str(args.web_root), "--data-dir", data,
                                   "--enable-preview-tests"], stdout=subprocess.PIPE, text=True)
        try:
            prefix = "CAVETTO_WEB_BRIDGE_READY:"
            ready = json.loads(next(line[len(prefix):] for line in bridge.stdout if line.startswith(prefix)))
            assert ready["web_url"].startswith("http://127.0.0.1:")
            browser = driver.chromium.launch(executable_path=args.executable)
            try:
                check(browser.new_context(), ready["web_url"], ready["preview_test_key"])
            finally:
                browser.close()
        finally:
            bridge.terminate()
            bridge.wait(timeout=10)


if __name__ == "__main__":
    main()
