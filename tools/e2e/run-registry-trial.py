#!/usr/bin/env python3
"""FTR-ECO-005. Isolate signed trial recovery using the run-registry.py prerequisites."""

import argparse
from importlib import import_module
from pathlib import Path
import tempfile

from project_sdk import NotesProject, require, sha256
from project_x11 import desktop

registry = import_module("run-registry")


def must_reject(check, *args, **kwargs):
    # A wrong argument or a broken fixture must fail this run, too.
    try:
        check(*args, **kwargs)
    except AssertionError:
        return
    raise AssertionError("trial verification accepted mismatched evidence")


def negative_controls(driver):
    """Check the verifier separately from the real window and installation."""
    app = registry.APP
    cause = registry.TRIAL_FAILURE
    text = (f"Cavetto: {app} version 2 failed to start or closed unexpectedly.\n"
            f"Version 1 is selected. Open it again from Apps.: Could not open the installed application: Error: {cause}")
    registry.check_trial_diagnostic(text, app, 2, 1, cause)
    invalid = [text.replace("version 2", "version 99"), text.replace(app, registry.JOURNAL),
               text.replace("Version 1", "Version 2"), text.replace(cause, "disabled") + "\n" + text]
    for message in invalid:
        must_reject(registry.check_trial_diagnostic, message, app, 2, 1, cause)
    state = driver.manage("status")
    stable = driver.receipts[1]
    registry.check_notes_selection(state, stable, pending=False)
    changes = dict(version=True, highest=1, enabled=False, installed=False, previous=2,
                   needs_confirmation=True, publisher="other", digest=driver.receipts[2]["digest"],
                   id=registry.JOURNAL, capabilities=[])
    for field, value in changes.items():
        must_reject(registry.check_notes_selection, {**state, field: value}, stable, pending=False)
    driver.project.record("negative-controls", diagnostics=len(invalid), selections=len(changes))


def exercise(driver):
    driver.exercise_trial()
    negative_controls(driver)
    # The restored release must still be writable, and another process must
    # see the edit with the original identity and the failed version pin.
    driver.window("restored-edit", 1, registry.FIRST, edit=registry.SECOND)
    driver.window("restored-reopened", 1, registry.SECOND)
    registry.check_notes_selection(driver.manage("status"), driver.receipts[1], pending=False)
    name, info = driver.build(4, app_id=registry.JOURNAL)
    result = driver.cli(driver.reader, "package", "install", "--package", driver.publisher / name,
                        "--public", "trusted.pub", "--data-dir", driver.user)
    require(result == info, "journal installation changed in transit")
    driver.window("journal", 4, edit=registry.SEPARATE, app_id=registry.JOURNAL)
    driver.check_blank_trial(close_early=True)
    restored = driver.manage("status", app_id=registry.JOURNAL)
    require(all(restored[key] == value for key, value in info.items()),
            "early close selected another signed release")
    driver.project.record("trial-complete", notes_version=1, notes_highest=2,
                          journal_version=4, journal_highest=5, journal_sha256=info["digest"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ("dev-home", "sdk", "desktop", "out"):
        parser.add_argument("--" + flag, type=Path, required=True)
    parser.add_argument("--offline", action="store_true")
    args = parser.parse_args()
    executable = args.desktop.resolve(strict=True)
    args.out.mkdir(parents=True, exist_ok=False, mode=0o700)
    with tempfile.TemporaryDirectory(prefix="cavetto-trial-") as folder:
        temp = Path(folder)
        project = NotesProject(args, temp, "registry", ["bin/cavetto-dev"],
                               report={"desktop_sha256": sha256(executable), "display": "Linux Xvfb"})
        with desktop(temp, project.env) as env:
            exercise(registry.Distribution(project, executable, env))


if __name__ == "__main__":
    main()
