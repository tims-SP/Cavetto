#!/usr/bin/env python3
"""Keep separate pages for all saves and issues in Activity.

Spec: FTR-ECO-002. Use real Board requests in a disposable local Home. Each
duplicate must leave the original file unchanged and create its own task.
"""
import hashlib
import json
from xml.etree import ElementTree

from foundation_x11 import FoundationWindow, run_linux_check
from project_sdk import require


def drive(options, env, *, host, cli, storage, read_file, **_):
    view = FoundationWindow(options, env, host, cli)
    article = ElementTree.parse(options.feed).find("./channel/item")
    title = article.findtext("title")
    expected = f"{title}\n\n{article.findtext('description')}\n".encode()
    digest = hashlib.sha256(expected).hexdigest()
    destination = f"Documents/article-{digest[:16]}.txt"
    tasks = view.report["tasks"] = []

    def history(name, count, page):
        observed = view.node("activity-count")[0]["name"]
        position = view.node("activity-page")[0]["name"]
        view.report.setdefault("history", {})[name] = {"tasks": observed, "page": position}
        view.snapshot(name)
        require(observed == f"{count} tasks" and position == f"{page} / 2",
                f"Wrong history at {name}: {observed}, {position}")

    try:
        with view.session():
            view.click("nav-reader", "article-title", title)
            view.click("collect", "board-title", title)
            for index in range(10):
                if index:
                    view.click("nav-board", "board-title", title)
                view.click("save-as", "picker-title", title)
                result = view.click("save-documents", "file-receipt", "already exists" if index else "Verified")
                receipt = json.loads(result["value"])
                task = json.loads(view.node("file-task")[0]["value"])
                require(task["phase"] == "finished" and task["id"] not in tasks, "Missing distinct task")
                tasks.append(task["id"])
                require(receipt["status"] == ("conflict" if index else "saved")
                        and receipt["file"] == destination and read_file(storage / destination) == expected,
                        "Unexpected export or destination changed")

            view.click("nav-activity", "activity-count", "10 tasks")
            view.click("activity-next", "activity-page", "2 / 2")
            history("all-older", 10, 2)
            view.click("activity-filter", "activity-count", "9 tasks")
            history("issues", 9, 1)
            view.click("activity-filter", "activity-count", "10 tasks")
            history("all-restored", 10, 2)
            view.click("activity-prev", "activity-page", "1 / 2")
            view.click("activity-filter", "activity-count", "9 tasks")
            view.click("activity-next", "activity-page", "2 / 2")
            history("issues-older", 9, 2)
            view.click("activity-filter", "activity-count", "10 tasks")
            history("all-newer", 10, 1)
            view.click("activity-filter", "activity-count", "9 tasks")
            history("issues-restored", 9, 2)
            view.click("activity-open-files", "file-list", destination)
            require(json.loads(view.node("file-receipt")[0]["value"]) == receipt
                    and read_file(storage / destination) == expected, "History changed the latest save")
            view.report["receipt"] = receipt
            view.snapshot("preserved")
    except Exception:
        (options.out / "failure.json").write_text(json.dumps(view.report, indent=2) + "\n")
        raise
    (options.out / "report.json").write_text(json.dumps(view.report, indent=2) + "\n")
    print("LINUX_ACTIVITY_RECOVERY_PASS", len(view.report["clicks"]), "clicks")


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 960, 1080)
