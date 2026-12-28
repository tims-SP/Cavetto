#!/usr/bin/env python3
"""Check the public Notes SDK on Linux X11 and Chromium Web Preview.

Use the same disposable project and state root for both identities and both
hosts. Only change app IDs between launches. Declaration removal is a project
test, separate from changing permissions on an installed signed release.
"""

import argparse
from contextlib import contextmanager
from hashlib import sha256 as digest
from importlib import import_module
import json
from pathlib import Path
import tempfile

from project_sdk import engine_version, project_artifact, require, sha256

sessions = import_module("run-project-sessions")
A = "org.example.notes"
B = "org.example.other"
STORAGE = ["storage.app"]


def configure(project, app, version, permissions):
    path = project.root / "cavetto.json"
    config = {**json.loads(path.read_text()), "id": app, "version": version, "permissions": permissions}
    path.write_text(json.dumps(config, ensure_ascii=False, indent=2) + "\n")


@contextmanager
def opened(project, stage):
    require(not project.ready.exists(), "previous host still registered")
    host = (project.start(stage, scale=1, watch=False) if project.target == "native"
            else sessions.web_window(project, stage))
    with host:
        yield
    require(not project.ready.exists(), "host left a ready descriptor")


def note(project, stage, status, expected, *, enabled=True):
    project.status(status)
    project.expect_state("save-note", "enabled", enabled)
    require(project.node("note-status").get("name") == status, "unexpected Notes status")
    value = project.node("note-input").get("value")
    require(value == expected, "wrong private note at " + stage)
    shot = project.output / f"{project.target}-{stage}.png"
    if project.target == "native":
        project.window.screenshot(shot)
    else:
        project.page.screenshot(path=shot)
    project.record("storage-note", stage=stage, status=status, enabled=enabled,
                   value_sha256=digest(value.encode()).hexdigest(), screenshot=shot.name, screenshot_sha256=sha256(shot))


def save(project, stage, value):
    if project.target == "native":
        project.click("note-input")
        project.focus("note-input")
        project.window.key("ctrl+a")
        project.window.type(value)
        project.value(value)
    else:
        project.pointer("note-input")
        project.page.keyboard.press("Control+a")
        project.page.keyboard.type(value, delay=15)
        project.expect_value(value)
    project.status("Unsaved changes")
    if project.target == "native":
        project.click("save-note")
    else:
        project.pointer("save-note")
    note(project, stage, "Saved", value)


def active(project, stage, app, version, permissions=STORAGE):
    artifact = project_artifact(project, "debug", app, guide=True, version=version)
    current = project.check_capabilities(permissions)
    require(current["app_id"] == app and current["code_revision"] == artifact["revision"]
            and project.check_map("save-note", reverse=True) == artifact["revision"],
            "project, declaration and source disagree")
    project.record("storage-build", stage=stage, app_id=app, version=version, declared=permissions, **artifact)
    return artifact


def reload_project(project, permissions, stage):
    configure(project, A, 2, permissions)
    project.run(["npm", "run", "build", "--", "--profile=debug"])
    generation = sessions.identity(project)[2]
    project.control("acquire", "--ttl-secs", "60")
    receipt = project.control("app", "reload")
    require(receipt["old_generation"] == f"gen-{generation}"
            and receipt["new_generation"] == f"gen-{generation + 1}", "wrong reload generation")
    if project.target == "web":
        project.next_generation(generation)
    else:
        project.record("reloaded", **project.engine_observation())
    require(sessions.identity(project)[2] == generation + 1, "unexpected active generation")
    return active(project, stage, A, 2, permissions)


def reject_candidate(project, initial, expected):
    # The public SDK refuses writes before activation. A failed candidate
    # must leave both the live app and the next successful read unchanged.
    original = project.source.read_text()
    require(original.count("mount(Notes);") == 1, "unknown Notes template")
    # Two identical reads could both belong to B. Reject deliberately only
    # for A's seed value on both sides of a denied write.
    trial = f"""const expected = {json.dumps(expected)};
const before = storage.get("note");
const attempt = storage.set("note", "uncommitted");
const after = storage.get("note");
if (before.ok === true && typeof before.value === "string" && before.value === expected
    && after.ok === true && after.value === expected
    && attempt.ok === false && attempt.code === "DENIED") throw new Error("Reject storage trial");
mount(Notes);"""
    previous = sessions.identity(project)
    project.source.write_text(original.replace("mount(Notes);", trial))
    project.run(["npm", "run", "build", "--", "--profile=debug"])
    candidate = project_artifact(project, "debug", A, guide=True)
    require(candidate["revision"] != initial["revision"] and candidate["config_sha256"] == initial["config_sha256"],
            "expected a different candidate with the original declaration")
    project.control("acquire", "--ttl-secs", "60")
    error = project.control("app", "reload", rejected=True)
    if project.target == "web":
        project.check_worker(replaced=False)
    # An unrelated startup failure can also leave the original host intact.
    message = error.get("message") if isinstance(error, dict) else None
    require(isinstance(message, str) and "Error: Reject storage trial" in message
            and error.get("code") == "HOST_ERROR" and error.get("retryable") is False,
            "missing deliberate storage trial rejection")
    require(sessions.identity(project) == previous, "failed candidate replaced the live host")
    require(project.check_capabilities(STORAGE)["code_revision"] == initial["revision"],
            "failed candidate changed the active build")
    note(project, "after-rejection", "Restored", expected)
    project.record("storage-rejected", code=error["code"], candidate=candidate["revision"],
                   revision=initial["revision"], generation=previous[2])
    project.source.write_text(original)


def exercise(project):
    first, second, updated = (project.target + suffix for suffix in (" alpha", " beta", " updated"))
    builds = {}
    for app, key, value in [(A, "a", first), (B, "b", second)]:
        configure(project, app, 1, STORAGE)
        with opened(project, "seed-" + key):
            builds[key] = active(project, "seed-" + key, app, 1)
            note(project, key + "-empty", "No saved note", "")
            save(project, key + "-saved", value)

    configure(project, A, 1, STORAGE)
    with opened(project, "upgrade"):
        require(active(project, "before-update", A, 1) == builds["a"], "initial build changed on restart")
        note(project, "before-update", "Restored", first)
        reject_candidate(project, builds["a"], first)
        builds["updated"] = reload_project(project, STORAGE, "updated")
        note(project, "updated", "Restored", first)
        builds["undeclared"] = reload_project(project, [], "undeclared")
        note(project, "undeclared", "Storage unavailable · DENIED", "", enabled=False)
        require(reload_project(project, STORAGE, "restored") == builds["updated"],
                "restoring the declaration changed the build")
        note(project, "restored", "Restored", first)
        save(project, "updated-saved", updated)

    for app, key, version, value in [(B, "b", 1, second), (A, "updated", 2, updated)]:
        configure(project, app, version, STORAGE)
        with opened(project, "restart-" + key):
            require(active(project, "restart-" + key, app, version) == builds[key], "restarted a different build")
            note(project, "reopened-" + key, "Restored", value)
    return builds


def main():
    from playwright.sync_api import sync_playwright
    from project_x11 import desktop

    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ("dev-home", "sdk", "out"):
        parser.add_argument("--" + flag, type=Path, required=True)
    parser.add_argument("--executable", help="installed Chromium executable")
    parser.add_argument("--offline", action="store_true", help="require cached npm packages")
    parser.set_defaults(ime=False)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix="project-storage-") as scratch:
        temp = Path(scratch)
        native = import_module("run-native-project").NativeNotes(args, temp)
        env = native.env
        with desktop(temp, env) as isolated:
            native.env = isolated
            builds = exercise(native)
        native.env = env
        with sync_playwright() as pw, pw.chromium.launch(executable_path=args.executable) as browser:
            web = import_module("run-web-project").Project(args, temp, browser, existing=native)
            require(exercise(web) == builds, "hosts used different storage builds")
        events = native.report["events"]
        require(not any(e["event"] == "browser-error" for e in events), "browser errors during storage checks")
        native.record("storage-passed", engine=engine_version(events, paired=True))


if __name__ == "__main__":
    main()
