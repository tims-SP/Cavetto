#!/usr/bin/env python3
"""Exercise the public SDK picker on an isolated native Rune window and GTK portal."""

import argparse
from contextlib import suppress
from importlib import import_module
import json
import os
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
    seen = None

    def matches():
        nonlocal seen
        node = app.query("pick-status")
        seen = node and node["name"]
        return seen == expected

    try:
        until(matches, f"picker status {expected}", timeout=40)
    except TimeoutError as error:
        raise AssertionError(f"expected picker status {expected}, observed {seen!r}") from error


def current_chooser(app):
    with suppress(subprocess.CalledProcessError):
        window = app.window
        wid = window.command("getactivewindow")
        return wid != window.wid and window.command("getwindowname", wid).startswith(TITLE)


def chooser_closed(app):
    # Window activation alone cannot distinguish a cancelled request from
    # an abandoned chooser hidden behind the restored application.
    search = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", TITLE],
                            env=app.env, capture_output=True, timeout=10)
    return search.returncode == 1 and not search.stdout


def no_chooser(app):
    def active():
        with suppress(subprocess.CalledProcessError):
            return app.window.command("getactivewindow") == app.window.wid and chooser_closed(app)
    until(active, "picker relinquished focus", timeout=35)


def select(app, name, path, expected, *, cancel_button=False, key=None):
    if key:
        app.focus(BUTTON)
        app.window.key(key)
    else:
        app.click(BUTTON)
    until(lambda: current_chooser(app), "GTK picker with verified application identity", timeout=40)
    status(app, "Choosing")
    app.expect_state(BUTTON, "enabled", False)
    app.expect_state(BUTTON, "busy", True)
    app.record("chooser", scenario=name, recipient="org.example.notes", pending=True)
    choose(app.window, TITLE, path, cancel_button=cancel_button)
    status(app, expected)
    no_chooser(app)
    app.expect_state(BUTTON, "busy", False)
    app.expect_state(BUTTON, "enabled", True)
    # No synthetic focus or extra Tab is permitted after selecting or cancelling.
    app.focus(BUTTON)
    details = {}
    if expected == "Selected":
        expected_detail = f"{len(DOCUMENT)} 个字符 · 2 行"
        until(lambda: (app.query("pick-details") or {}).get("name") == expected_detail,
              "single BOM removed, UTF-8 text and CRLF preserved")
        details["verified_detail"] = expected_detail
    app.window.screenshot(app.output / (name + ".png"))
    app.record(name, result=expected, trigger=key or "pointer", focus_returned=True, **details)


def reload_app(app, generation):
    lease = app.control("acquire", "--ttl-secs", "30")
    result = app.control("--lease-epoch", str(lease["lease_epoch"]), "app", "reload")
    require(result["new_generation"] == generation, "expected " + generation)
    no_chooser(app)
    status(app, "Ready")


def action_rejected(app, action, route):
    lease = app.control("acquire", "--ttl-secs", "30")
    reply = app.control("--lease-epoch", str(lease["lease_epoch"]), action, BUTTON, "--action", "click")
    outcome = reply["outcome"]
    require(outcome["route"] == route and outcome["listenerInvoked"] and outcome["routedPublicId"] == BUTTON,
            "expected a delivered " + route + " click")
    status(app, "DENIED")
    no_chooser(app)
    app.record("control-rejected", action=action, route=route, delivered=True)


def exercise(app, temp):
    # No chooser screenshot, private system path, or document in the report.
    good = temp / "green.atom"
    good.write_bytes(DOCUMENT.encode("utf-8-sig"))
    with app.start("enabled", 1, False, controls=(BUTTON,)):
        debug = project_artifact(app, "debug", guide=True)
        app.record("picker-build", **debug)
        status(app, "Ready")
        app.window.key("Tab")
        select(app, "keyboard", good, "Selected", key="Return")
        select(app, "space", None, "CANCELLED", cancel_button=True, key="space")
        action_rejected(app, "invoke", "framework_invoke")
        select(app, "cancel", None, "CANCELLED", cancel_button=True)
        action_rejected(app, "act", "host_input")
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
        for name in ("symlink", "hard-link", "pipe"):
            path = temp / (name + ".xml")
            if name == "symlink":
                path.symlink_to(good)
            elif name == "hard-link":
                os.link(good, path)
            else:
                os.mkfifo(path, mode=0o600)
            select(app, name, path, "INVALID_FILE")
            if name == "hard-link":
                # Both names refer to the same ineligible inode. Verify both
                # before restoring the original single-link fixture for reload.
                select(app, "linked-original", good, "INVALID_FILE")
            path.unlink()
        require(good.stat().st_nlink == 1, "expected a single-link feed after negative cases")

        app.click(BUTTON)
        until(lambda: current_chooser(app), "pending chooser before reload")
        status(app, "Choosing")
        reload_app(app, "gen-2")
        app.record("stale-selection-discarded", generation="gen-2")
        select(app, "fresh", good, "Selected")

        # Same project and app ID. An older chooser must not survive removal
        # of the declaration, nor may its result reach the new generation.
        app.click(BUTTON)
        until(lambda: current_chooser(app), "pending chooser before revocation")
        status(app, "Choosing")
        set_permissions(app, [])
        app.run(["npm", "run", "build", "--", "--profile=debug"])
        reload_app(app, "gen-3")
        app.check_capabilities([])
        app.click(BUTTON)
        status(app, "DENIED")
        no_chooser(app)
        app.record("revoked", generation="gen-3", **project_artifact(app, "debug", guide=True))

        set_permissions(app, ["file.picker"])
        app.run(["npm", "run", "build", "--", "--profile=debug"])
        reload_app(app, "gen-4")
        restored = project_artifact(app, "debug", guide=True)
        active = app.check_capabilities(["file.picker"])
        require(restored == debug and active["code_revision"] == debug["revision"],
                "permission restoration changed the running example")
        app.record("permission-restored", generation="gen-4", **restored)
        select(app, "restored", good, "Selected")

        # A second request must still be cancelled when this same generation exits.
        app.click(BUTTON)
        until(lambda: current_chooser(app), "pending chooser before application exit")
        status(app, "Choosing")
        app.window.command("windowactivate", "--sync", app.window.wid)
        app.window.active()
    until(lambda: chooser_closed(app), "picker closed with its application")
    app.record("closed-with-pending", generation="gen-4", closed=True)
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
