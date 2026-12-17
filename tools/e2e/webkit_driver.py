"""Keep a Playwright WebKit window open on `url` inside the current X display.

The Chromium harness must not depend on Playwright for pixels or input; WebKit is
the one exception, because this image only ships the Playwright build and its
standalone MiniBrowser is not installed. The window itself is still captured with
`import` and driven with `xdotool` by the harness.
"""

import sys

from playwright.sync_api import sync_playwright


def main() -> int:
    url = sys.argv[1]
    with sync_playwright() as pw:
        browser = pw.webkit.launch(headless=False)
        context = browser.new_context(viewport={"width": 1280, "height": 800})
        page = context.new_page()
        page.goto(url, wait_until="load")
        print("WEBKIT_WINDOW_READY", flush=True)
        while True:
            page.wait_for_timeout(1000)


if __name__ == "__main__":
    sys.exit(main())
