#!/usr/bin/env python3
"""Run the public feed picker example in a disposable Chromium profile."""

import argparse
import importlib
import json
from pathlib import Path
import shutil
import tempfile

from playwright.sync_api import sync_playwright
from project_sdk import project_artifact, require, sha256, until

Project = importlib.import_module("run-web-project").Project
APP = "org.example.notes"
MARKER = "test-content-5591"
SAMPLE = ('<feed xmlns="http://www.w3.org/2005/Atom"><title>本地</title>\r\n'
          f'<entry><id>1</id><content>{MARKER} 🙂</content></entry></feed>')


def exercise(project):
    project.example("pick-feed")
    config = project.root / "cavetto.json"
    info = json.loads(config.read_text())
    info["permissions"] = ["file.picker"]
    config.write_text(json.dumps(info, ensure_ascii=False, indent=2) + "\n")
    project.run(["npm", "run", "typecheck"])
    project.run(["npm", "run", "build"])
    release = project_artifact(project, "release", guide=True)
    project.record("picker-release", **release)
    dialogs = []

    def status(code):
        until(lambda: (project.query("pick-status") or {}).get("name") == code, code, timeout=20)
        project.state()
        project.record("picker-status", code=code)

    with project.start(False, control="pick-feed"):
        debug = project_artifact(project, "debug", guide=True)
        require(debug["source_sha256"] == release["source_sha256"], "source changed after release build")
        project.record("picker-build", **debug)
        page = project.page
        page.on("filechooser", lambda _: dialogs.append(True))
        modal = page.get_by_role("dialog", name="Share a feed with this app?")
        activate = page.locator("#cavetto-picker-open")

        def confirm():
            modal.wait_for(timeout=12000)
            require(page.locator("#cavetto-picker-app").inner_text() == APP, "wrong document recipient")
            require("full text" in modal.inner_text(), "no scope disclosure")
            status("Choosing")
            project.expect_state("pick-feed", "enabled", False)

        button = page.locator('[role="document"]').get_by_role("button", name="选择本地订阅文件", exact=True)

        def expect_trigger():
            project.expect_state("pick-feed", "enabled", True)
            until(lambda: button.evaluate("el => el === document.activeElement"), "trigger focus", timeout=5)

        def choose(name, content, expected, *, keyboard=False):
            if keyboard:
                button.focus(timeout=5000)
                page.keyboard.press("Enter")
            else:
                project.pointer("pick-feed")
            confirm()
            previous = len(dialogs)
            with page.expect_file_chooser(timeout=12000) as event:
                if keyboard:
                    page.keyboard.press("Tab")
                    require(activate.evaluate("el => el === document.activeElement"), "focus outside the dialog")
                    page.keyboard.press("Enter")
                else:
                    activate.click()
            require(len(dialogs) == previous + 1 and not event.value.is_multiple(), "invalid file prompt")
            event.value.set_files([] if name is None else
                                  {"name": name, "mimeType": "application/xml", "buffer": content})
            status(expected)
            require(not modal.is_visible(), "prompt still open")
            if keyboard:
                expect_trigger()
                project.record("trigger-restored", result=expected)

        status("Ready")
        project.check_map("pick-feed", reverse=True)
        project.control("acquire", "--ttl-secs", "60")
        project.control("act", "pick-feed", "--action", "click")
        status("DENIED")
        require(not modal.is_visible() and not dialogs, "CLI input authorized a document")
        project.pointer("pick-feed")
        confirm()
        page.screenshot(path=project.output / "consent.png")
        activate.evaluate("el => el.click()")
        require(modal.is_visible() and not dialogs, "synthetic consent reached the chooser")
        page.keyboard.press("Escape")
        status("CANCELLED")
        # Use the accessible button reflected from Rune, then actual key
        # events. No synthetic HTMLElement.click() can approve this prompt.
        project.expect_state("pick-feed", "enabled", True)
        button.focus(timeout=5000)
        for key in ("Enter", "Space"):
            page.keyboard.press(key)
            confirm()
            require(page.locator("#cavetto-picker-cancel").evaluate("el => el === document.activeElement"),
                    "the dialog did not start on its safe action")
            page.keyboard.press(key)
            status("CANCELLED")
            # Space must activate the same control without refocusing it.
            expect_trigger()
            project.record("accessible-picker", key=key, trigger_restored=True)
        choose(None, None, "CANCELLED")
        choose("bad.xml", b"\xff", "INVALID_ENCODING")
        choose("private.txt", SAMPLE.encode(), "INVALID_FILE")
        choose("private.atom", b"<feed/>", "INVALID_CONTENT")
        choose("large.xml", b"x" * (2 * 1024 * 1024 + 1), "TOO_LARGE")
        choose("private.ATOM", ("\ufeff" + SAMPLE).encode(), "Selected", keyboard=True)
        details = str(len(SAMPLE)) + " 个字符 · 2 行"
        require(project.node("pick-details")["name"] == details, "unexpected character or line count")
        page.screenshot(path=project.output / "selected.png")
        # Replace the owner while the prompt is pending. The old file dialog
        # must retire without sending an answer into the replacement Worker.
        project.pointer("pick-feed")
        confirm()
        before = project.state()["generation"]
        project.control("acquire", "--ttl-secs", "60")
        project.control("app", "reload")
        until(lambda: project.state()["generation"] == before + 1, "replacement generation")
        modal.wait_for(state="hidden")
        status("Ready")
        choose("fresh.atom", SAMPLE.encode(), "Selected")
        require(project.node("pick-details")["name"] == details, "new worker did not receive the document")
        require(MARKER not in project.log.read_text() and "private.ATOM" not in project.log.read_text(),
                "host emitted private selection details")
        project.record("retired", reload=True, dialogs=len(dialogs))

    info["permissions"] = []
    config.write_text(json.dumps(info, ensure_ascii=False, indent=2) + "\n")
    with project.start(False, control="pick-feed"):
        require(sha256(project.source) == release["source_sha256"], "guide changed for no-permission case")
        project.pointer("pick-feed")
        status("DENIED")
        require(not project.page.locator("#cavetto-picker-dialog").is_visible(), "missing grant prompted")
        project.record("undeclared-denied", **project_artifact(project, "debug", guide=True))
    project.record("passed", scenario="file.picker")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sdk", type=Path, required=True)
    parser.add_argument("--dev-home", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--executable", default=shutil.which("chromium"))
    parser.add_argument("--offline", action="store_true")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix="cavetto-picker-") as scratch, sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=args.executable)
        try:
            exercise(Project(args, Path(scratch), browser))
        finally:
            browser.close()


if __name__ == "__main__":
    main()
