#!/usr/bin/env python3
"""Exercise the public SDK picker on an isolated native Rune window and GTK portal."""

import argparse
from contextlib import suppress
from importlib import import_module
import json
from pathlib import Path
import subprocess
import tempfile

from manager_x11 import choose, portal_desktop, portal_services
from project_sdk import project_artifact, require, sha256, until


BUTTON = "pick-feed"
TITLE = "Open one document for org.example.notes"
MARKER = "test-content-5591"
DOCUMENT = ('<feed xmlns="http://www.w3.org/2005/Atom"><title>本地</title>\r\n'
            f'<entry><id>1</id><content>{MARKER} 🙂</content></entry></feed>')


def status(app, expected):
    def matches():
        node = app.query("pick-status")
        return node and node["name"] == expected
    until(matches, f"picker status {expected}", timeout=40)


def current_chooser(app):
    with suppress(subprocess.CalledProcessError):
        window = app.window
        wid = window.command("getactivewindow")
        return wid != window.wid and window.command("getwindowname", wid).startswith(TITLE)


def no_chooser(app):
    def active():
        with suppress(subprocess.CalledProcessError):
            return app.window.command("getactivewindow") == app.window.wid
    until(active, "picker relinquished focus", timeout=35)


def select(app, name, path, expected, *, cancel_button=False, keyboard=False):
    if keyboard:
        app.window.key("Tab")
        app.focus(BUTTON)
        app.window.key("Return")
    else:
        app.click(BUTTON)
    until(lambda: current_chooser(app), "GTK picker with verified application identity", timeout=40)
    status(app, "Choosing")
    app.expect_state(BUTTON, "enabled", False)
    app.record("chooser", scenario=name, recipient="org.example.notes", pending=True)
    choose(app.window, TITLE, path, cancel_button=cancel_button)
    status(app, expected)
    if expected == "Selected":
        expected_detail = f"{len(DOCUMENT)} 个字符 · 2 行"
        until(lambda: (app.query("pick-details") or {}).get("name") == expected_detail,
              "single BOM removed, UTF-8 text and CRLF preserved")
    app.window.screenshot(app.output / (name + ".png"))
    app.record(name, result=expected, trigger="keyboard" if keyboard else "pointer")


def exercise(app, temp):
    # No chooser screenshot, private system path, or document in the report.
    good = temp / "green.atom"
    good.write_bytes(DOCUMENT.encode("utf-8-sig"))
    with app.start("enabled", 1, False, controls=(BUTTON,)):
        debug = project_artifact(app, "debug", guide=True)
        app.record("picker-build", **debug)
        status(app, "Ready")
        select(app, "keyboard", good, "Selected", keyboard=True)
        for action in ("invoke", "act"):
            lease = app.control("acquire", "--ttl-secs", "30")
            app.control("--lease-epoch", str(lease["lease_epoch"]), action, BUTTON, "--action", "click")
            status(app, "DENIED")
            no_chooser(app)
            app.record("control-rejected", action=action)

        select(app, "cancel", None, "CANCELLED", cancel_button=True)
        select(app, "escape", None, "IO_ERROR")
        for name, data, code in [
            ("encoding", b"\xff\xfe\xaf", "INVALID_ENCODING"),
            ("content", b"<not-a-feed>bad</not-a-feed>", "INVALID_CONTENT"),
            ("large", b" " * (2 * 1024 * 1024 + 1), "TOO_LARGE"),
            ("extension", DOCUMENT.encode(), "INVALID_FILE"),
            ("sibling", DOCUMENT.encode(), "DENIED"),
        ]:
            folder = temp / "state/cavetto-dev" if name == "sibling" else temp
            path = folder / (name + (".txt" if name == "extension" else ".xml"))
            path.write_bytes(data)
            select(app, name, path, code)
        app.click(BUTTON)
        until(lambda: current_chooser(app), "pending chooser before reload")
        status(app, "Choosing")
        app.control("acquire", "--ttl-secs", "30")
        new = app.control("app", "reload")
        require(new["new_generation"] == "gen-2", "expected a new generation")
        no_chooser(app)
        status(app, "Ready")
        app.record("stale-selection-discarded", generation=new["new_generation"])
        select(app, "fresh", good, "Selected")
    require(MARKER not in app.log.read_text() and str(good) not in app.log.read_text(),
            "private picker input in the application log")


def set_permissions(app, permissions):
    path = app.root / "cavetto.json"
    config = json.loads(path.read_text())
    config["permissions"] = permissions
    path.write_text(json.dumps(config, ensure_ascii=False, indent=2) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ("dev-home", "sdk", "out"):
        parser.add_argument("--" + flag, type=Path, required=True)
    parser.add_argument("--offline", action="store_true")
    parser.add_argument("--portal-prefix", type=Path, default=Path("/usr"))
    parser.set_defaults(ime=False)
    args = parser.parse_args()
    prefix = args.portal_prefix.resolve(strict=True)
    portal_services(prefix)
    args.out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix="feed-") as scratch:
        temp = Path(scratch)
        app = import_module("run-native-project").NativeNotes(args, temp)
        app.example(BUTTON)
        set_permissions(app, ["file.picker"])
        app.run(["npm", "run", "build"])
        release = project_artifact(app, "release", guide=True)
        app.record("picker-release", **release)
        with portal_desktop(temp, app.env, prefix) as env:
            app.env = dict(env, CAVETTO_DEV_HOME=str(app.home))
            exercise(app, temp)
            set_permissions(app, [])
            with app.start("disabled", 1, False, controls=(BUTTON,)):
                app.click(BUTTON)
                status(app, "DENIED")
                no_chooser(app)
                require(sha256(app.source) == release["source_sha256"], "guide changed during test")
                app.record("undeclared-denied", **project_artifact(app, "debug", guide=True))
        app.record("verified")


if __name__ == "__main__":
    main()
