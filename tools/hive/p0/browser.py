from playwright.sync_api import sync_playwright, expect
from pathlib import Path
import shutil

with sync_playwright() as pw:
    b = pw.chromium.launch(executable_path=shutil.which("chromium"))
    for case in ["missing", "hang"]:
        page = b.new_page()
        page.clock.install()

        def respond(route):
            if route.request.url.endswith(".js"):
                if ready[0]:
                    return route.fulfill(
                        content_type="text/javascript",
                        body="export function startPreview(){window.started=true}",
                    )
                if case == "missing":
                    return route.fulfill(status=404)
                return route.fulfill(
                    content_type="text/javascript",
                    body="await new Promise(resolve=>setTimeout(resolve,40000));export function startPreview(){window.started=true}",
                )
            route.fulfill(
                content_type="text/html",
                body=Path("work/platforms/web/cavetto-web-runtime.html").read_text(),
            )

        ready = [False]
        page.route("http://localhost/**", respond)
        page.goto("http://localhost/?bundle=ui", wait_until="domcontentloaded")
        page.clock.fast_forward(31000)
        expect(page.locator("#cavetto-startup a")).to_have_text("Try again", timeout=2000)
        expect(page.locator("#cavetto-startup-status")).to_contain_text("JavaScript modules")
        page.clock.fast_forward(20000)
        assert not page.evaluate("window.started")
        ready[0] = True
        page.locator("#cavetto-startup a").click()
        page.wait_for_function("window.started===true", timeout=2000)
        assert page.url.endswith("?bundle=ui")
        print(case, "→ retry → started", flush=True)
        page.close()
    b.close()
