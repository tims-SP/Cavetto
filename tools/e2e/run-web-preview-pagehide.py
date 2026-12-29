#!/usr/bin/env python3
"""Test Preview controller release with a real bridge and the kit's browser modules."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile

from playwright.sync_api import sync_playwright


# Navigation can destroy the console before Playwright sees the old document's
# message. Persist only counts, never the controller header or error contents.
OBSERVE = """
const report = console.error;
console.error = (...args) => {
  if (args[0] === "cavetto-web-runtime fatal error:") {
    sessionStorage.fatals = Number(sessionStorage.fatals || 0) + 1;
  }
  report(...args);
};
window.addEventListener("pagehide", event => {
  if (event.isTrusted) sessionStorage.hides = Number(sessionStorage.hides || 0) + 1;
});
const request = window.fetch;
window.fetch = (url, options) => {
  // Stop before engine boot. Only the controller owns the long-lived response.
  if (url.pathname === "/bridge/state") {
    window.claimed = true;
    return new Promise(() => {});
  }
  if (url.pathname === "/bridge/controller" && location.search === "?pending") {
    window.connecting = true;
    return new Promise((_, reject) => options.signal.addEventListener("abort",
      () => reject(options.signal.reason), {once:true}));
  }
  return request(url, options);
};
"""


def failure(page):
    page.get_by_text("Preview could not start", exact=True).wait_for(timeout=15000)
    page.get_by_role("link", name="Try again").wait_for()
    assert page.locator("#cavetto-preview-hud").evaluate("el => el.inert")
    return page.locator("#cavetto-startup-status").inner_text()


def exercise(context, url, bridge, locks):
    context.add_init_script(OBSERVE)
    if not locks:
        context.add_init_script("Object.defineProperty(navigator, 'locks', {value:undefined})")
        failed = context.new_page()
        failed.route("**/bridge/controller", lambda route: route.abort())
        failed.goto(url, wait_until="domcontentloaded")
        assert "Check that the local preview host is running" in failure(failed)
        failed.close()
    else:
        # Same pending request, but no pagehide. The 10 s timeout must be visible.
        waiting = context.new_page()
        waiting.goto(url + "?pending", wait_until="domcontentloaded")
        waiting.wait_for_function("window.connecting")
        assert "Check that the local preview host is running" in failure(waiting)
        waiting.close()
    owner = context.new_page()
    owner.goto(url + "?pending", wait_until="domcontentloaded")
    owner.wait_for_function("window.connecting")
    owner.goto(url, wait_until="domcontentloaded")
    owner.wait_for_function("window.claimed")
    assert owner.evaluate("Boolean(navigator.locks)") == locks
    owner.reload(wait_until="domcontentloaded")
    owner.wait_for_function("window.claimed")
    assert owner.evaluate("Number(sessionStorage.hides)") == 2
    assert owner.evaluate("Number(sessionStorage.fatals || 0)") == 0

    other = context.new_page()
    other.goto(url, wait_until="domcontentloaded")
    assert "already active" in failure(other)
    # Also keep the departing document alive so a late error panel is observable.
    owner.evaluate("window.dispatchEvent(new PageTransitionEvent('pagehide'))")
    other.reload(wait_until="domcontentloaded")
    other.wait_for_function("window.claimed")
    assert owner.evaluate("Number(sessionStorage.fatals || 0)") == 0

    bridge.terminate()
    bridge.wait(timeout=10)
    assert "Preview controller closed" in failure(other)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bridge-bin", required=True)
    parser.add_argument("--web-root", type=Path, default=Path.cwd())
    parser.add_argument("--executable")
    args = parser.parse_args()
    with sync_playwright() as driver:
        browser = driver.chromium.launch(executable_path=args.executable)
        for locks in (False, True):
            with tempfile.TemporaryDirectory() as data:
                bridge = subprocess.Popen([args.bridge_bin, "--web-root", str(args.web_root),
                                           "--data-dir", data], stdout=subprocess.PIPE, text=True)
                context = browser.new_context()
                try:
                    prefix = "CAVETTO_WEB_BRIDGE_READY:"
                    ready = next(line[len(prefix):] for line in bridge.stdout if line.startswith(prefix))
                    url = json.loads(ready)["web_url"]
                    assert url.startswith("http://127.0.0.1:")
                    exercise(context, url, bridge, locks)
                    print("PASS: navigation, reload, handoff and disconnect, locks =", locks)
                finally:
                    context.close()
                    if bridge.poll() is None:
                        bridge.terminate()
                        bridge.wait(timeout=10)
        browser.close()


if __name__ == "__main__":
    main()
