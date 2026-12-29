#!/usr/bin/env python3
"""Exercise WebDAV consent offline with the real site markup, headers and CSS."""
import argparse
from pathlib import Path
import shutil

from playwright.sync_api import expect, sync_playwright

SITE = Path(__file__).resolve().parents[2] / "platforms/web/site"
ORIGIN = "https://cavetto.invalid:8443"
PAGE = ORIGIN + "/?webdav=/dav/"
BOOT = """
import {mountSaveLocation} from "./save-location.js";
document.querySelector("#startup").hidden = true;
const slot = document.createElement("main");
document.body.append(slot);
window.changes = 0;
window.mount = config => mountSaveLocation(slot, config, () => window.changes++);
"""


def exercise(browser, out):
    errors = []
    context = browser.new_context(service_workers="block", viewport={"width": 390, "height": 640})
    headers = dict(line.strip().split(": ", 1) for line in (SITE / "_headers").read_text().splitlines()[1:])
    assets = {
        PAGE: ("text/html", (SITE / "index.html").read_bytes()),
        ORIGIN + "/site.css": ("text/css", (SITE / "site.css").read_bytes()),
        ORIGIN + "/start.js": ("text/javascript", BOOT),
        ORIGIN + "/save-location.js": ("text/javascript", (SITE / "save-location.js").read_bytes()),
        ORIGIN + "/cavetto.svg": ("image/svg+xml", b"<svg/>"),
    }

    def serve(route):
        # Fulfill from memory only. Never forward requests to a server.
        request = route.request
        icon = request.url == ORIGIN + "/cavetto.svg" and request.resource_type == "other"
        if (request.url not in assets or request.method != "GET" or
                not icon and request.resource_type not in {"document", "script", "stylesheet", "image"}):
            errors.append((request.method, request.resource_type, request.url if request.url in assets else "unknown"))
            return route.abort()
        mime, body = assets[request.url]
        route.fulfill(content_type=mime, body=body, headers=headers)

    context.route("**/*", serve)
    observer = context.new_page()
    observer.goto(PAGE)
    observer.evaluate("""() => {
      window.watch = new BroadcastChannel("test-pagehide");
      watch.onmessage = event => window.revoked = event.data;
    }""")
    page = context.new_page()
    page.on("pageerror", lambda error: errors.append(str(error)))
    dialog = page.get_by_role("dialog", name="WebDAV save location")
    choose = page.get_by_role("button", name="Choose WebDAV folder")
    cancel = dialog.get_by_role("button", name="Cancel")
    allow = dialog.get_by_role("button", name="Allow for this tab")
    revoke = page.get_by_role("button", name="Revoke WebDAV access")

    def open_page():
        # Firefox refuses even fulfilled navigations in offline mode.
        context.set_offline(False)
        page.goto(PAGE)
        context.set_offline(True)
        assert page.evaluate("!navigator.onLine && crossOriginIsolated && typeof mount === 'function'")
        assert page.evaluate("""() => {
          const invalid = [undefined, null, {}, {webdav:true}, {webdav:'/dav/sub/'},
            {webdav:'//other.invalid/dav/'}, {webdav:'/dav/?q'}, {webdav:'/dav/../'},
            {webdav:'/dav/', origin:'https://other.invalid'}, Object.create({webdav:'/dav/'}),
            {get webdav(){ throw Error('Getter called') }}];
          return invalid.every(config => mount(config) === null) && !document.querySelector('main:not(#startup)').childElementCount;
        }""")
        assert page.evaluate("() => { window.ui = mount({webdav:'/dav/'}); return ui.current === null && !changes; }")
        expect(choose).to_be_visible()

    try:
        open_page()
        choose.evaluate("button => button.click()")
        expect(dialog).to_have_count(0)
        choose.click()
        expect(cancel).to_be_focused()
        expect(dialog).to_contain_text(ORIGIN + "/dav/")
        allow.evaluate("button => button.click()")
        expect(dialog).to_be_visible()
        page.screenshot(path=out / "confirm.png")
        cancel.click()
        expect(dialog).to_have_count(0)
        assert page.evaluate("ui.current === null && !changes")

        choose.focus()
        page.keyboard.press("Enter")
        expect(cancel).to_be_focused()
        page.keyboard.press("Escape")
        expect(dialog).to_have_count(0)
        expect(choose).to_be_focused()
        assert page.evaluate("ui.current === null && !changes")

        page.keyboard.press("Space")
        expect(cancel).to_be_focused()
        page.keyboard.press("Tab")
        expect(allow).to_be_focused()
        page.keyboard.press("Enter")
        expect(revoke).to_be_focused()
        assert page.evaluate("() => { window.old = ui.current.signal; return !old.aborted && changes === 1; }")
        assert page.evaluate("ui.current.url") == ORIGIN + "/dav/"
        page.screenshot(path=out / "allowed.png")
        page.keyboard.press("Space")
        assert page.evaluate("old.aborted && ui.current === null && changes === 2")

        choose.click()
        allow.click()
        assert observer.evaluate("mount({webdav:'/dav/'}).current === null")
        assert page.evaluate("""() => {
          const {signal} = ui.current;
          const channel = new BroadcastChannel("test-pagehide");
          window.addEventListener("pagehide", () => {
            channel.postMessage(signal.aborted && !ui.current);
          });
          return old.aborted && !signal.aborted && changes === 3;
        }""")
        page.goto("about:blank")
        observer.wait_for_function("() => window.revoked === true", polling=50, timeout=5000)
        open_page()
        choose.click()
        allow.click()
        revoke.click()
        assert page.evaluate("ui.current === null && changes === 2")
        choose.click()
        page.evaluate("ui.dispose()")
        expect(dialog).to_have_count(0)
        expect(choose).to_have_count(0)
        assert page.evaluate("ui.current === null && !localStorage.length && !sessionStorage.length")
        assert not errors, errors
        print("PASS", browser.browser_type.name, browser.version, "click, keyboard, cancel, revoke, reopen")
    except Exception:
        page.screenshot(path=out / "first-failure.png")
        raise
    finally:
        context.close()


def main():
    if not __debug__:
        raise RuntimeError("Use Python with assertions enabled")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--browser", choices=("chromium", "firefox"), required=True)
    args = parser.parse_args()
    args.out.mkdir(parents=True)
    with sync_playwright() as pw:
        options = {"executable_path": shutil.which("chromium"), "chromium_sandbox": True} if args.browser == "chromium" else {}
        browser = getattr(pw, args.browser).launch(**options)
        try:
            exercise(browser, args.out)
        finally:
            browser.close()


if __name__ == "__main__":
    main()
