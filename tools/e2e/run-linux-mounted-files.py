#!/usr/bin/env python3
"""Exercise the selected Files receiver with real Linux window input (FTR-ECO-003).

Use an isolated Host containing the dual registration from save/tests/selected.rs.
Set CAVETTO_TEST_BUNDLED_CONTROL=1 only for a separate ordinary Host control run.
Only XTEST presses controls. The Dev CLI observes the committed Scene.
"""
from importlib import import_module
import json
import os
from xml.etree import ElementTree

from foundation_x11 import FoundationWindow, run_linux_check
from project_sdk import require

access = import_module("run-linux-connections")


def recipient(view):
    label = view.node("provider-save-recipient", "file-manager")[0]
    name = label["name"]
    require("Save v1" in name and label.get("bounds"), "Missing Save provider identity")
    return name


def files_runtime(view):
    identity = view.click("builtin-info-files", "builtin-identity-files", "Generation ")["name"]
    view.click("builtin-info-files", "provider-save-recipient", "file-manager")
    return identity


def check_profile(system, control):
    # These are test inputs, not evidence that an installed provider is running.
    records = [json.loads(path.read_text()) for path in (system / "installs").glob("*/record.json")]
    manifests = {row["app"]: row["active"]["manifest"] for row in records}
    save = {"operation": "Save", "version": 1}
    edges = [edge for edge in manifests["staging-board"]["dependencies"] if edge["feature"] == save]
    require(len(edges) == 1, "Expected one Board save dependency")
    edge = edges[0]
    expected = ["file-manager"] if control else ["fixture-a", "file-manager"]
    require([edge["provider"], *edge.get("alternatives", [])] == expected,
            "Expected the F9 fixture with preferred A and alternative Files, or use the bundled control")
    for app in expected:
        require(save in manifests[app]["provides"], f"{app} does not declare Save v1")


def saved_task(system):
    entries = list((system / "tasks").glob("*.json"))
    require(len(entries) == 1, "Expected exactly one task across all providers")
    task = json.loads(entries[0].read_text())
    require(task["caller"]["app"] == "staging-board" and task["provider"]["app"] == "file-manager",
            "Save was not admitted for Board and Files")
    return task["snapshot"]["id"]


def drive(options, env, *, host, cli, storage, read_file, no_files, **_):
    view = FoundationWindow(options, env, host, cli)
    system = storage.parents[1] / "system"
    control = os.environ.get("CAVETTO_TEST_BUNDLED_CONTROL") == "1"
    view.report["mode"] = "bundled-control" if control else "selected-files-fixture"
    title = ElementTree.parse(options.feed).findtext("./channel/item/title")
    require(title, "Expected the welcome RSS fixture")
    try:
        with view.session():
            view.click("nav-apps", "provider-save-status")
            initial = view.node("provider-save-status")[0]["name"]
            view.report["initial"] = initial
            check_profile(system, control)
            if control:
                access.connections(view, "bundled", collect=True, save=True)
                view.click("provider-save-revoke", "provider-save-allow")
                view.click("provider-collect-revoke", "provider-collect-allow")
            access.connections(view, "before", collect=False, save=False)
            before = recipient(view)
            view.report["recipientGeneration"] = files_runtime(view)
            view.click("provider-save-allow", "provider-save-confirm")
            require(recipient(view) == before, "Review changed receiver")
            view.click("provider-save-cancel", "provider-save-allow")
            access.connections(view, "cancelled", collect=False, save=False)
            access.confirm(view, "save")
            require(recipient(view) == before, "Confirmation changed receiver")
            access.connections(view, "selected", collect=False, save=True)
            require(not cli("query", "--id", "provider-save-board")["matches"],
                    "Return to Board offered while Reader sharing is off")
            access.confirm(view, "collect")
            require(no_files(), "Permission change wrote to Home")
            view.click("nav-reader", "article-title", title)
            text = view.node("article-body")[0]["name"]
            view.click("collect", "board-title", title)
            view.click("nav-apps", "provider-save-board")
            require(recipient(view) == before, "Receiver changed before returning")
            view.click("provider-save-board", "board-title", title)
            require(no_files(), "Return to Board started a save")
            relative, content = access.verify_save(view, storage, read_file, title, text)
            view.report["recipient"] = before
            task = saved_task(system)
        with view.session():
            view.click("nav-apps", "provider-save-revoke")
            access.connections(view, "reopened", collect=True, save=True)
            view.report["reopened"] = recipient(view)
            require(view.report["reopened"] == before, "Restart changed the selected provider")
            view.report["reopenedGeneration"] = files_runtime(view)
            require(view.report["reopenedGeneration"] != view.report["recipientGeneration"],
                    "Expected a new Files VM after restart")
            require(saved_task(system) == task, "Restart replayed the task")
            view.click("provider-save-revoke", "provider-save-allow")
            access.connections(view, "revoked", collect=True, save=False)
            view.click("nav-board", "board-title", title)
            access.blocked(view, "save-as", "save-blocked")
        with view.session():
            view.click("nav-apps", "provider-save-allow")
            access.connections(view, "still-revoked", collect=True, save=False)
            view.click("nav-board", "board-title", title)
            access.blocked(view, "save-as", "save-blocked")
            result = view.click("nav-files", "file-receipt", "Verified")
            require(json.loads(result["value"]) == view.report["receipt"], "Receipt changed")
            require(read_file(storage / relative) == content, "File changed")
            require(list(storage.rglob("*.txt")) == [storage / relative], "Unexpected extra file")
            require(saved_task(system) == task, "Revocation replayed the task")
            view.report["verifiedTask"] = "one staging-board to file-manager task across three launches"
            view.snapshot("verified")
    except Exception:
        (options.out / "failure.json").write_text(json.dumps(view.report, indent=2) + "\n")
        raise
    (options.out / "report.json").write_text(json.dumps(view.report, indent=2) + "\n")
    print("MOUNTED_FILES_WINDOW", view.report["mode"], len(view.report["clicks"]), "clicks")


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 1080, 860)
