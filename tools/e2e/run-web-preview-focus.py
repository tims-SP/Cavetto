#!/usr/bin/env python3
"""Check Preview keyboard focus and active source across edits and target changes."""

import argparse
import importlib
import tempfile
from datetime import datetime, timezone
from pathlib import Path

from playwright.sync_api import sync_playwright

from project_sdk import require, until

web = importlib.import_module("run-web-rendering")
Project = importlib.import_module("run-web-project").Project


def focused(page, control):
    actual = page.evaluate("document.activeElement.id || document.activeElement.tagName")
    require(actual == "cavetto-hud-" + control, f"Expected HUD {control} focus, got {actual}")


def open_target(page):
    page.locator("#cavetto-hud-pill").click()
    page.keyboard.press("Tab")  # Inspector
    page.keyboard.press("Tab")
    focused(page, "bundle")
    return page.get_by_label("Target", exact=True)


def edits(project):
    page = project.page
    target = open_target(page)
    original = project.source.read_text()
    cursor = project.watch_result("idle")
    generation = project.state()["generation"]
    revision = project.check_map(reverse=True)
    project.inspect_saved_build(revision)
    original_line = original[:original.index('id="save-note"')].count("\n") + 1
    line = original_line
    for step, offset, label in (("edit", 1, "Edited"), ("broken", 2, "Edited"), ("fixed", 3, "Fixed")):
        broken = step == "broken"
        text = "\n" * offset + original.replace("No saved note", "Invalid" if broken else label)
        project.source.write_text(text + "\nconst broken: = ;\n" if broken else text)
        if broken:
            cursor = project.watch_result("build_failed", after=cursor, revision=revision)
            page.locator("#cavetto-hud-watch").filter(has_text="Build failed").wait_for()
        else:
            cursor = project.watch_result("reloaded", after=cursor)
            generation += 1
            project.check_watch_feedback()
            previous = revision
            revision = project.check_map(reverse=True)
            require(revision != previous, "Edit did not change the active build")
            frame = project.inspect_saved_build(revision)
            require(frame["generation"] == generation, "MCP saw the wrong frame")
        project.status(label)
        focused(page, "bundle")
        require(target.input_value() == "/dist/app.debug.js" and target.locator("option").count() == 1,
                "SDK target changed")
        require(project.state()["generation"] == generation
                and page.locator("#cavetto-hud-gen").inner_text() == f"gen-{generation}", "Wrong HUD generation")
        page.screenshot(path=project.output / f"{step}.png")
        if broken:
            # The failed edit moved the declaration on disk. Check the last painted version.
            source = project.control("source", "--id", "save-note")
            inspected, = project.mcp(("ui.inspect_node", {"publicId": "save-note"}))
            require(inspected["ok"] and inspected["data"]["source"] == source, "MCP and CLI sources differ")
            owner = source["matches"][0]["projectSource"]
            require(source["status"] == "resolved" and not source.get("stale")
                    and source["activeCodeRevision"] == source["sourcemapRevision"] == revision
                    and owner["path"] == "src/main.tsx" and owner["line"] == line, "Lost last good source")
            page.keyboard.press("Escape")
            focused(page, "pill")
            page.locator("#cavetto-hud-inspector-btn").click()
            page.locator(".cavetto-tree-row").filter(has_text="#save-note").click()
            panel = page.locator("#cavetto-insp-source")
            panel.locator("code").wait_for()
            require(panel.locator("code").inner_text() == f"src/main.tsx:{line}"
                    and revision in panel.inner_text(), "Inspector showed the failed edit")
            page.screenshot(path=project.output / "last-good.png")
            page.keyboard.press("Escape")
            focused(page, "inspector-btn")
            open_target(page)
        else:
            line = original_line + offset
        project.record(step, generation=generation, revision=revision, line=line, focus="bundle")
    project.check_inspector_source(revision)


def keyboard_reload(page, target, cli, ready, out):
    bundle = target.input_value()
    for _ in range(3):  # mailbox limit, Apply, Reload
        page.keyboard.press("Tab")
    focused(page, "reload")
    generation = page.locator("#cavetto-hud-gen")
    expected = int(generation.inner_text().removeprefix("gen-")) + 1
    with page.expect_response("**/bridge/reload") as reply:
        page.keyboard.press("Enter")
    require(reply.value.json()["ok"], "Keyboard reload failed")
    page.locator("#cavetto-hud-reload:enabled:not([aria-disabled=true])").wait_for()
    focused(page, "reload")
    web.suite.wait_bounds(cli, ready, "settings-app")
    require(target.input_value() == bundle and generation.inner_text() == f"gen-{expected}",
            "Reload changed target or missed the next generation")
    page.screenshot(path=out / "reloaded.png")
    # Keep a real lease refusal in flight while the user repeats Enter and moves on.
    expiry = web.suite.run_cli(cli, ready, "status")["data"]["session"].get("lease_expires_at")
    if expiry:
        deadline = datetime.fromisoformat(expiry.replace("Z", "+00:00"))
        until(lambda: datetime.now(timezone.utc) > deadline, "HUD lease expiry", timeout=8)
    web.suite.run_cli(cli, ready, "acquire", "--ttl-secs", "30")
    requests = []

    def repeat(route):
        requests.append(route.request)
        if len(requests) == 1:
            page.keyboard.press("Enter")
            page.keyboard.press("Tab")
        route.continue_()

    page.route("**/bridge/reload", repeat)
    with page.expect_response("**/bridge/reload") as refusal:
        page.keyboard.press("Enter")
    require(refusal.value.json()["error"]["code"] == "LEASE_CONFLICT", "Expected lease refusal")
    page.locator("#cavetto-host-error-banner.visible").wait_for()
    focused(page, "capture")
    require(len(requests) == 1 and target.input_value() == bundle
            and generation.inner_text() == f"gen-{expected}", "Repeated or misdirected reload")
    page.screenshot(path=out / "refused.png")
    for _ in range(4):
        page.keyboard.press("Shift+Tab")
    focused(page, "bundle")


def targets(args, page, root):
    kit = args.dev_home.resolve()
    ready, log = root / "ready.json", root / "bridge.log"
    cli = str(kit / "bin/cavetto-dev")
    initial = kit / "dist/uikit-showcase.debug.js"
    command = [kit / "bin/cavetto-web-bridge", "--framework", "uikit", "--bundle", initial,
               "--web-root", kit, "--data-dir", root / "data", "--listen", "127.0.0.1:0", "--ready-file", ready]
    env = dict(web.control_env(), XDG_RUNTIME_DIR=str(root), XDG_STATE_HOME=str(root / "state"))
    with log.open("w") as output, web.running(command, env=env, cwd=kit, stdout=output) as proc:
        url = web.suite.await_descriptor(proc, log, "CAVETTO_WEB_BRIDGE_READY:", ready)["web_url"]
        page.goto(url, wait_until="domcontentloaded")
        for key, name, node in [(None, "uikit-showcase", "uikit-showcase-root"),
                                ("ArrowDown", "settings-solid", "settings-app"),
                                ("ArrowUp", "uikit-showcase", "uikit-showcase-root")]:
            if key:
                with page.expect_navigation(wait_until="domcontentloaded"):
                    page.keyboard.press(key)
            page.locator("#cavetto-preview-hud:not([inert])").wait_for()
            until(lambda: web.frame(page), "painted target")
            web.suite.wait_bounds(cli, ready, node)
            target = open_target(page)
            bundle = f"/dist/{name}.debug.js"
            require(target.input_value() == bundle, "Target disagrees with mounted root")
            print("Target", bundle, node, flush=True)
            if key == "ArrowDown":
                keyboard_reload(page, target, cli, ready, args.out)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ("--dev-home", "--sdk", "--out"):
        parser.add_argument(flag, required=True, type=Path)
    parser.add_argument("--offline", action="store_true")
    parser.add_argument("--executable")
    args = parser.parse_args()
    args.out.mkdir(parents=True)
    with tempfile.TemporaryDirectory() as home, sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=args.executable)
        project = Project(args, Path(home), browser)
        with project.start(True):
            edits(project)
        targets(args, browser.new_page(), Path(home))
        project.record("keyboard-targets-passed")
        browser.close()
