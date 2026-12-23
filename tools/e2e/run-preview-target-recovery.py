#!/usr/bin/env python3
"""Check Target navigation, failed source recovery and late startup reports in Web Preview."""
import argparse
import importlib
from pathlib import Path
import subprocess
import tempfile
from urllib.parse import parse_qs, urlsplit

from playwright.sync_api import sync_playwright

from dev_credentials import control_env
from project_sdk import require, until

web = importlib.import_module("run-web-rendering")
SHOWCASE = "/dist/uikit-showcase.debug.js"
SETTINGS = "/dist/settings-solid.debug.js"


def bundle(url):
    return parse_qs(urlsplit(url).query).get("bundle")


def exercise(page, url, cli, ready):
    target = page.get_by_label("Target", exact=True)
    startup = page.locator("#cavetto-startup")
    hud = page.locator("#cavetto-preview-hud")

    def mounted(path, root):
        page.locator("#cavetto-preview-hud:not([inert])").wait_for(timeout=120000)
        until(lambda: web.frame(page), "interactive Rune frame", timeout=120)
        web.suite.wait_bounds(cli, ready, root, timeout=25)
        if not page.locator("#cavetto-hud-panel").is_visible():
            page.locator("#cavetto-hud-pill").click()
        require(startup.is_hidden() and target.input_value() == path, "Target disagrees with mounted app")
        label = "UIKit Showcase" if path == SHOWCASE else "Settings Solid"
        require(target.locator("option:checked").inner_text().startswith(label), "Wrong visible Target label")
        state = page.evaluate("async () => (await fetch('/bridge/state')).json()")
        require(not state["hostErrors"], "Unexpected error on the mounted target")
        return state["browserReports"]["pageBootId"], state["generation"]

    def select(path):
        with page.expect_navigation(wait_until="domcontentloaded"):
            target.select_option(value=path)
        require(bundle(page.url) == [path], "Target did not navigate to the selected bundle")

    page.goto(url, wait_until="domcontentloaded")
    mounted(SHOWCASE, "uikit-showcase-root")

    # Keep the source preload ahead of the optional engine race, even with a warm cache.
    # Hold the actual failure report until a different document owns the bridge.
    engines, reports = [], []

    def hold_failure(route):
        if any(item.get("source") == "startup" for item in route.request.post_data_json.get("hostErrors", [])):
            reports.append(route)
        else:
            route.continue_()

    page.route("**/cavetto_spidermonkey.wasm", lambda route: engines.append(route), times=1)
    page.route("**/bridge/telemetry", hold_failure)
    page.route(lambda url: urlsplit(url).path == "/bridge/source" and bundle(url) == [SETTINGS],
               lambda route: route.abort(), times=1)
    with page.expect_event("requestfailed", predicate=lambda req: urlsplit(req.url).path == "/bridge/source"
                           and bundle(req.url) == [SETTINGS]):
        select(SETTINGS)
    page.get_by_text("Preview could not start", exact=True).wait_for()
    status = startup.get_by_role("status")
    retry = startup.get_by_role("link", name="Try again")
    retry.wait_for()
    hint = "Could not load the preview bundle. Check the local build and try again."
    require(status.is_visible() and status.inner_text() == hint, "Missing bundle recovery guidance")
    require(status.evaluate("""el => {
        const rect = el.getBoundingClientRect();
        return rect.top >= 0 && rect.left >= 0 && rect.bottom <= innerHeight && rect.right <= innerWidth
            && el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight;
    }"""), "Bundle recovery guidance is clipped or outside the viewport")
    require(hud.evaluate("el => el.inert"), "Failed target enabled the HUD")
    until(lambda: hud.count() and reports and engines, "pending startup requests", timeout=5)
    require(len(reports) == len(engines) == 1, "Unexpected startup request count")
    report = reports[0].request.post_data_json
    require(report["hostErrors"][0]["source"] == "startup" and report["hostErrors"][0]["message"] == hint
            and report["frameSeq"] == 0, "Expected the failed target's startup report")
    engines[0].continue_()
    with page.expect_navigation(wait_until="domcontentloaded"):
        retry.click()
    require(bundle(page.url) == [SETTINGS], "Try again lost the selected path")
    recovered, _ = mounted(SETTINGS, "settings-app")
    require(recovered != report["browserReports"]["pageBootId"], "Retry reused the failed document")

    select(SHOWCASE)
    current = mounted(SHOWCASE, "uikit-showcase-root")
    require(current[0] != recovered, "Target did not start a new document")
    # Forward the paused request unchanged. Browser navigation alone is not evidence of rejection.
    late = reports[0].fetch(max_redirects=0)
    reports[0].fulfill(response=late)
    require(late.status == 409 and late.text() == "Preview controller closed",
            "The bridge did not reject the previous document's report")
    require(mounted(SHOWCASE, "uikit-showcase-root") == current, "Late failure replaced the active app")
    require(bundle(page.url) == [SHOWCASE], "Late failure changed the selected path")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--web-root", type=Path, default=Path.cwd())
    parser.add_argument("--web-bridge", type=Path, required=True)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--executable")
    args = parser.parse_args()
    kit = args.web_root.resolve()
    with tempfile.TemporaryDirectory() as directory, sync_playwright() as pw:
        root = Path(directory)
        ready, log = root / "ready.json", root / "bridge.log"
        command = [args.web_bridge.resolve(), "--framework", "uikit", "--bundle", kit / SHOWCASE[1:],
                   "--web-root", kit, "--data-dir", root / "data", "--listen", "127.0.0.1:0", "--ready-file", ready]
        env = dict(control_env(), XDG_RUNTIME_DIR=directory, XDG_STATE_HOME=str(root / "state"))
        with log.open("w") as output, web.running(command, cwd=kit, env=env, stdout=output,
                                                  stderr=subprocess.STDOUT) as proc:
            url = web.suite.await_descriptor(proc, log, "CAVETTO_WEB_BRIDGE_READY:", ready)["web_url"]
            browser = pw.chromium.launch(executable_path=args.executable)
            try:
                exercise(browser.new_page(viewport={"width": 1280, "height": 1000}),
                         url, str(args.cli.resolve()), ready)
            finally:
                browser.close()
    print("Preview Target source failure, retry and late report rejection passed")


if __name__ == "__main__":
    main()
