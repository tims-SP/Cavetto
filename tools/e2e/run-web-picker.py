#!/usr/bin/env python3
"""Run the public feed picker example in a disposable Chromium profile."""

import argparse
import importlib
import json
from pathlib import Path
import shutil
import tempfile

from playwright.sync_api import expect, sync_playwright
from dev_credentials import session_token
from project_sdk import project_artifact, require, sha256, until

Project = importlib.import_module("run-web-project").Project
observer = importlib.import_module("run-project-sources").observer
APP = "org.example.notes"
MARKER = "test-content-5591"
SAMPLE = ('<feed xmlns="http://www.w3.org/2005/Atom"><title>本地</title>\r\n'
          f'<entry><id>1</id><content>{MARKER} 🙂</content></entry></feed>')


def exercise(project):
    project.env["CAVETTO_DEV_OBSERVER_TOKEN"] = session_token()
    project.example("pick-feed")
    config = project.root / "cavetto.json"
    info = json.loads(config.read_text())

    def declare_picker(enabled):
        info["permissions"] = ["file.picker"] if enabled else []
        config.write_text(json.dumps(info, ensure_ascii=False, indent=2) + "\n")

    declare_picker(True)
    project.run(["npm", "run", "typecheck"])
    project.run(["npm", "run", "build"])
    release = project_artifact(project, "release", guide=True)
    project.record("picker-release", **release)
    dialogs = []

    def check_picker(enabled):
        active = project.check_capabilities(["file.picker"] if enabled else [])
        expected = {
            "app_id": active["app_id"], "code_revision": active["code_revision"],
            "protocol": 1, "activation": "user_gesture",
        } if enabled else None
        cli = project.control("app", "status")["telemetry"]["project_file_picker"]
        reply = observer(project)("app.status")
        require(reply["ok"] and reply["data"]["telemetry"]["project_file_picker"] == cli == expected,
                "unexpected browser picker report from the CLI or Observer")
        project.record("browser-picker", report=cli)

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
            # Rune can publish the accessibility mirror after the scene.
            expect(button).to_be_enabled()
            expect(button).to_be_focused()

        def reload_app(*, pending, permission=None):
            before = project.state()
            previous = len(dialogs)
            if permission is not None:
                declare_picker(permission)
                project.run(["npm", "run", "build", "--", "--profile=debug"])
            require(modal.is_visible() == pending, "unexpected selection state at reload")
            project.control("acquire", "--ttl-secs", "60")
            project.control("app", "reload")
            project.next_generation(before["generation"], control="pick-feed")
            modal.wait_for(state="hidden")
            status("Ready")
            check_picker(permission is not False)
            require(project.state()["browserReports"]["pageBootId"] == before["browserReports"]["pageBootId"],
                    "hot reload restarted the preview page")
            require(len(dialogs) == previous, "retired prompt reached the file chooser")

        def choose(name, content, expected, *, keyboard=False):
            if keyboard:
                expect(button).to_be_enabled()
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
        check_picker(True)
        project.check_map("pick-feed", reverse=True)
        project.control("acquire", "--ttl-secs", "60")
        project.control("act", "pick-feed", "--action", "click")
        status("DENIED")
        require(not modal.is_visible() and not dialogs, "CLI input authorized a document")
        project.pointer("pick-feed")
        confirm()
        check_picker(True)
        page.screenshot(path=project.output / "consent.png")
        activate.evaluate("el => el.click()")
        require(modal.is_visible() and not dialogs, "synthetic consent reached the chooser")
        page.keyboard.press("Escape")
        status("CANCELLED")
        # Use the accessible button reflected from Rune, then actual key
        # events. No synthetic HTMLElement.click() can approve this prompt.
        project.expect_state("pick-feed", "enabled", True)
        expect(button).to_be_enabled()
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
        # Replace the owner with the same declaration before removing it.
        project.pointer("pick-feed")
        confirm()
        reload_app(pending=True)
        choose("fresh.atom", SAMPLE.encode(), "Selected")
        require(project.node("pick-details")["name"] == details, "new worker did not receive the document")
        require(MARKER not in project.log.read_text() and "private.ATOM" not in project.log.read_text(),
                "host emitted private selection details")
        project.record("retired", reload=True, dialogs=len(dialogs))

        # A new click after a manifest-only change needs a new decision.
        project.pointer("pick-feed")
        confirm()
        reload_app(pending=True, permission=False)
        previous = len(dialogs)
        project.pointer("pick-feed")
        status("DENIED")
        require(not modal.is_visible() and len(dialogs) == previous, "revoked permission prompted")
        revoked = project_artifact(project, "debug", guide=True)
        require(revoked["source_sha256"] == debug["source_sha256"], "source changed during revocation")
        page.screenshot(path=project.output / "revoked.png")
        project.record("revoked", generation=project.state()["generation"], **revoked)

        # A working pointer gesture after restoring the declaration rules out
        # a permanently broken trigger masquerading as a permission denial.
        reload_app(pending=False, permission=True)
        choose("restored.atom", SAMPLE.encode(), "Selected")
        require(project.node("pick-details")["name"] == details, "restored selection was not delivered")
        project.record("restored", generation=project.state()["generation"])

    declare_picker(False)
    with project.start(False, control="pick-feed"):
        check_picker(False)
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
