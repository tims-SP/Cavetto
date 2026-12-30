#!/usr/bin/env python3
"""Keep one SDK notes window live while the other host closes and reopens twice.

Use a local unpacked Linux/Web development kit, its packed SDK and a new output
directory. The X11 display, Chromium contexts and shared project are disposable.
Only the two real input devices edit notes. No changes are saved to storage.
"""

import argparse
from contextlib import contextmanager
from importlib import import_module
from pathlib import Path
import tempfile

from project_sdk import engine_version, project_artifact, require, until


def identity(project):
    """Return ephemeral witnesses only. Keep window and page identifiers out of reports."""
    info = project.ready.stat()
    descriptor = (info.st_dev, info.st_ino, info.st_mtime_ns)
    if project.target == "native":
        window = project.window
        window.active()
        owner = window.command("getwindowpid", window.wid)
        require(owner.isdecimal() and int(owner) > 0, "missing X11 window owner")
        return owner, window.wid, project.engine_observation()["generation"], descriptor

    state = project.state()
    boot = state["browserReports"]["pageBootId"]
    require(boot and project.page.workers == [project.worker], "preview Worker changed")
    return boot, project.worker, state["generation"], descriptor


class Session:
    def __init__(self, project):
        self.project = project
        self.original = identity(project)
        self.text = ""
        self.check()

    def check(self):
        require(identity(self.project) == self.original, "surviving host or ready file changed")
        require(self.project.node("note-input").get("value") == self.text, "unexpected change to unsaved note")

    def edit(self, marker):
        self.check()
        project = self.project
        before = self.text
        require(marker != before, "input must change the previous value")
        shot = project.output / (marker.replace(" ", "-") + ".png")
        if project.target == "native":
            project.click("note-input")
            project.focus("note-input")
            project.window.key("ctrl+a")
            project.window.type(marker)
            project.value(marker)
            project.window.screenshot(shot)
        else:
            frame = project.state()["frameSeq"]
            project.pointer("note-input")
            project.page.keyboard.press("Control+a")
            project.page.keyboard.type(marker, delay=15)
            project.expect_value(marker)
            until(lambda: project.state()["frameSeq"] > frame, "paint after Web input")
            project.page.screenshot(path=shot)
        project.status("Unsaved changes")
        self.text = marker
        self.check()
        project.record("session-input", before=before, value=marker, screenshot=shot.name, same_host=True)


@contextmanager
def web_window(web, stage):
    with web.preview_host(False) as process:
        web.page.goto(web.url, wait_until="domcontentloaded", timeout=90000)
        state = web.wait_page()
        web.record("started", stage=stage, watch=False, **web.engine_observation(state))
        yield
        require(process.poll() is None, "Web Preview exited before shutdown")
    require(process.returncode == 0 and web.page.is_closed(), "abnormal Web Preview shutdown")
    web.record("closed", stage=stage)


@contextmanager
def opened(project, stage):
    require(not project.ready.exists(), "previous host still registered")
    host = (project.start(stage, scale=1, watch=False) if project.target == "native"
            else web_window(project, stage))
    with host:
        project.status("No saved note")
        session = Session(project)
        yield session
        session.check()
    require(not project.ready.exists(), "closed host left a ready file")
    project.record("session-cleaned", stage=stage)


def exercise(survivor, peer, build=None):
    """Close the inner host after each overlap. Never navigate or reopen the survivor."""
    with opened(survivor, survivor.target + "-continuous") as live:
        if build is None:
            build = project_artifact(survivor, "debug")
        previous = None
        for attempt in range(3):
            stage = f"{peer.target}-{attempt}"
            with opened(peer, stage) as other:
                require(previous != other.original[0], "peer did not start a fresh host")
                previous = other.original[0]
                require(project_artifact(peer, "debug") == build, "project changed across starts")
                for project in (survivor, peer):
                    require(project.check_map("save-note", reverse=True) == build["revision"],
                            "hosts are running different builds")
                    if project.target == "web":
                        project.check_boundaries()
                live.check()
                other.edit(f"{peer.target} {attempt} fresh")
                live.edit(f"{survivor.target} {attempt} paired")
                other.check()
                survivor.record("session-paired", peer=peer.target, attempt=attempt,
                                revision=build["revision"], reopened=attempt > 0)
            live.edit(f"{survivor.target} {attempt} alone")
            require(not peer.ready.exists(), "closed peer became ready again")
            survivor.record("session-alone", peer=peer.target, attempt=attempt)
    require(not peer.ready.exists(), "peer descriptor reappeared during cleanup")
    return build


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ("dev-home", "sdk", "out"):
        parser.add_argument("--" + flag, type=Path, required=True)
    parser.add_argument("--executable", help="installed Chromium executable")
    parser.add_argument("--offline", action="store_true", help="require cached npm packages")
    parser.set_defaults(ime=False)
    args = parser.parse_args()
    from playwright.sync_api import sync_playwright
    from project_x11 import desktop

    args.out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix="cavetto-sessions-") as scratch:
        temp = Path(scratch)
        native = import_module("run-native-project").NativeNotes(args, temp)
        with desktop(temp, native.env) as env, sync_playwright() as playwright:
            native.env = env
            with playwright.chromium.launch(executable_path=args.executable) as browser:
                web = import_module("run-web-project").Project(args, temp, browser, existing=native)
                build = exercise(web, native)
                exercise(native, web, build)
        events = native.report["events"]
        require(not any(event["event"] == "browser-error" for event in events), "browser errors in SDK sessions")
        native.record("sessions-passed", engine=engine_version(events, paired=True), **build)


if __name__ == "__main__":
    main()
