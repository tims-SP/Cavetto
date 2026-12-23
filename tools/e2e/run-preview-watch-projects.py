"""Check failed-save guidance and last-good sources in two same-ID Preview projects."""
import argparse
from contextlib import ExitStack
from copy import copy
from dataclasses import dataclass
import importlib
import json
from pathlib import Path
import subprocess
import tempfile
from urllib.parse import urlsplit

from playwright.sync_api import sync_playwright

from project_sdk import require, until

web = importlib.import_module("run-web-rendering")
Project = importlib.import_module("run-web-project").Project


@dataclass
class Session:
    project: Project
    text: str
    revision: str
    generation: int
    cursor: str


def start(args, stack, context, root, name, offset):
    home, output = root / name, args.out / name
    home.mkdir()
    output.mkdir()
    options = copy(args)
    options.out = output
    project = Project(options, home, context.browser)
    project.env.update(XDG_RUNTIME_DIR=str(root), XDG_STATE_HOME=str(root / "state"))
    text = "\n" * offset + project.source.read_text().replace("No saved note", name)
    project.source.write_text(text)
    project.log = home / "launch.log"
    command = [project.root / "node_modules/.bin/cavetto-app", "dev", "--web"]
    log = stack.enter_context(project.log.open("w"))
    proc = stack.enter_context(web.running(command, cwd=project.root, env=project.env,
                                           stdout=log, stderr=subprocess.STDOUT))
    until(lambda: proc.poll() is not None or project.ready.exists(), "Preview descriptor")
    require(proc.poll() is None, "Preview exited before startup")
    project.url = json.loads(project.ready.read_text())["preview_url"]
    port = urlsplit(project.url).port
    require(port and project.url == f"http://127.0.0.1:{port}/", "Unexpected Preview URL")
    until(lambda: f"Web Preview {project.url}" in project.log.read_text().splitlines(), "SDK terminal address")
    project.page = context.new_page()
    project.page.goto(project.url + "?probe=private#fragment", wait_until="domcontentloaded")
    project.wait_page()
    project.status(name)
    revision = project.check_map(reverse=True)
    frame = project.inspect_saved_build(revision)
    project.record("initial", port=port, revision=revision, generation=frame["generation"])
    return Session(project, text, revision, frame["generation"], project.watch_result("idle"))


def failure(active, other, stage="build"):
    project, text, revision = active.project, active.text, active.revision
    # Move the on-disk declaration away from the rendered build's line.
    invalid = text + "\nconst broken: = ;\n" if stage == "build" else text.replace(
        "mount(Notes);", 'throw new Error("Rejected candidate");')
    require(text != invalid, "Notes entry changed")
    project.source.write_text("\n\n" + invalid)
    failed = project.watch_result(stage + "_failed", after=active.cursor, revision=revision)
    project.page.bring_to_front()
    project.check_watch_feedback(stage)
    help_text = project.page.locator("#cavetto-hud-watch-help").text_content()
    require(project.url in help_text and other.url not in help_text and "private" not in help_text
            and "fragment" not in help_text and str(project.root) not in help_text,
            "Failed save does not identify only its own SDK terminal")
    require(project.state()["generation"] == active.generation, "Failed candidate changed generation")
    project.status(project.output.name)
    source = project.control("source", "--id", "save-note")
    inspected, = project.mcp(("ui.inspect_node", {"publicId": "save-note"}))
    require(inspected["ok"] and inspected["data"]["source"] == source, "MCP and CLI sources differ")
    line = text[:text.index('id="save-note"')].count("\n") + 1
    owner = source["matches"][0]["projectSource"]
    require(source["status"] == "resolved" and not source.get("stale")
            and source["activeCodeRevision"] == source["sourcemapRevision"] == revision
            and owner["path"] == "src/main.tsx" and owner["line"] == line, "Wrong last-good source")
    page = project.page
    page.locator("#cavetto-hud-inspector-btn").click()
    page.locator(".cavetto-tree-row").filter(has_text="#save-note").click()
    panel = page.locator("#cavetto-insp-source")
    require(panel.locator("code").inner_text() == f"src/main.tsx:{line}" and revision in panel.inner_text(),
            "Inspector left the last-good build")
    page.screenshot(path=project.output / f"{stage}-source.png")
    page.keyboard.press("Escape")
    project.record("rejected", stage=stage, revision=revision, line=line, terminal=project.url)
    active.cursor = failed


def recover(active):
    project, text, revision = active.project, active.text, active.revision
    project.source.write_text(text.replace(project.output.name, "Recovered"))
    project.watch_result("reloaded", after=active.cursor)
    project.status("Recovered")
    project.check_watch_feedback()
    require(not project.page.locator("#cavetto-hud-watch-help").text_content(), "Stale project guidance")
    current = project.check_map(reverse=True)
    frame = project.inspect_saved_build(current)
    require(current != revision and frame["generation"] == active.generation + 1,
            "Repair did not activate its own frame")
    project.record("repaired", revision=current, generation=frame["generation"])


def run(args):
    args.out.mkdir(mode=0o700, parents=True)
    with tempfile.TemporaryDirectory() as home, sync_playwright() as pw, ExitStack() as stack:
        browser = stack.enter_context(pw.chromium.launch(executable_path=args.chromium))
        context = browser.new_context(viewport={"width": 1120, "height": 720})
        a = start(args, stack, context, Path(home), "Alpha", 1)
        b = start(args, stack, context, Path(home), "Beta", 4)
        require(a.project.url != b.project.url and a.revision != b.revision, "Expected different Preview targets")
        navigations = []
        for tab in context.pages:
            tab.on("framenavigated", lambda frame: navigations.append(frame))
        try:
            failure(a, b.project)
            b.project.check_watch_feedback()
            require(b.project.watch_result("idle") == b.cursor, "Another project's failure moved the cursor")
            failure(b, a.project)
            error = b.project.control("watch", "--after", a.cursor, "--timeout-ms", "1500", rejected=True)
            require(error["code"] == "WATCH_STALE_CURSOR", "Accepted a foreign project cursor")
            failure(a, b.project, "reload")
            recover(b)
            a.project.check_watch_feedback("reload")
            watch = a.project.control("watch")
            require(watch["cursor"] == a.cursor and watch["outcome"] == "reload_failed"
                    and watch["active_code_revision"] == a.revision, "Foreign repair changed failed project")
            recover(a)
            require(not navigations and context.pages == [a.project.page, b.project.page],
                    "Unexpected Preview navigation")
            a.project.record("isolated", foreign_cursor=error["code"])
        except Exception:
            for page, name in zip(context.pages, ("Alpha", "Beta")):
                page.screenshot(path=args.out / f"{name}-failure.png")
            raise


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ("--dev-home", "--sdk", "--out"):
        parser.add_argument(flag, type=Path, required=True)
    parser.add_argument("--chromium")
    parser.add_argument("--offline", action="store_true")
    run(parser.parse_args())
