#!/usr/bin/env python3
"""Exercise explicit app connection revocation, recovery and saving in a private Linux window.

All permissions are changed by XTEST input. The Dev CLI only observes the painted
controls. Run from the workspace root after building the Foundation JS bundles.
"""
import hashlib
import json
from pathlib import Path
from xml.etree import ElementTree

from foundation_x11 import FoundationWindow, run_linux_check
from project_sdk import require


def connections(view, step, *, collect, save):
    state = {}
    for link, expected in (("collect", collect), ("save", save)):
        status = view.node(f"provider-{link}-status")[0]
        require(status.get("bounds"), f"Missing visible {link} decision")
        value = status.get("name")
        require(value == ("Allowed" if expected else "Not allowed"), f"Unexpected {link} decision")
        state[link] = value
    view.report.setdefault("connections", {})[step] = state
    view.snapshot(step)


def blocked(view, control, warning):
    button = view.node(control)[0]
    require(button["states"]["enabled"] is False and button.get("bounds"), f"{control} should be disabled")
    explanation = "Reader to Board and Board to Files" if control == "save-as" else "Article sharing is off"
    require(view.node(warning, explanation)[0].get("bounds"), f"No visible explanation for {control}")
    view.report.setdefault("blocked", []).append(control)


def confirm(view, link):
    prefix = f"provider-{link}-"
    view.click(prefix + "allow", prefix + "confirm")
    require(view.node(prefix + "status")[0]["name"] == "Not allowed", "Opening review granted access")
    view.snapshot("review-" + link)
    view.click(prefix + "confirm", prefix + "revoke")


def verify_save(view, storage, read_file, title, text):
    view.click("nav-board", "board-title", title)
    view.click("save-as", "picker-title", title)
    view.click("save-documents", "file-receipt-toggle")
    receipt = json.loads(view.node("file-receipt")[0]["value"])
    relative = Path(receipt["file"])
    require(receipt["status"] == "saved" and relative.parent == Path("Documents")
            and relative.suffix == ".txt", "Invalid Documents receipt")
    content = read_file(storage / relative)
    digest = hashlib.sha256(content).hexdigest()
    require(content.decode().startswith(title + "\n") and text in content.decode(), "Lost article data")
    require(receipt["sha256"] == digest and receipt["bytes"] == len(content), "Receipt disagrees with file")
    view.click("file-receipt-toggle", "file-digest")
    require(view.node("file-digest")[0]["name"].replace(" ", "") == digest, "Displayed digest is different")
    storage_info = view.node("storage-spaces-summary")[0]
    home = json.loads(storage_info["value"])["cavetto_home"]
    require(home["file_count"] == 1 and home["total_bytes"] == len(content), "Home inventory disagrees with save")
    require(storage_info["name"].endswith("across 1 file"), "Home summary should show exactly one file")
    view.report["homeSummary"] = storage_info["name"].splitlines()[-1]
    view.report["receipt"] = receipt
    view.snapshot("saved")
    return relative, content


def drive(options, env, *, host, cli, storage, read_file, no_files, **_):
    view = FoundationWindow(options, env, host, cli)
    article = ElementTree.parse(options.feed).find("./channel/item")
    require(article is not None and article.findtext("title"), "Missing first RSS article")
    title = article.findtext("title")
    try:
        with view.session():
            view.click("nav-reader", "article-title", title)
            text = view.node("article-body")[0]["name"]
            require(text.strip(), "Missing article content")
            view.click("collect", "board-title", title)
            view.click("nav-apps", "provider-collect-revoke")
            require(view.node("apps-manager-unavailable")[0].get("bounds"), "Missing developer session notice")
            message = view.node("apps-empty")[0]["name"]
            require(message == "Open the Cavetto desktop app to check installed packages.",
                    "Developer session must direct users to the desktop instead of reporting an empty catalog")
            view.report["catalogGuidance"] = message
            connections(view, "initial", collect=True, save=True)
            view.click("provider-collect-revoke", "provider-collect-allow")
            connections(view, "sharing-off", collect=False, save=True)
            view.click("nav-home", "board-title", "Article unavailable")
            blocked(view, "save-as", "save-blocked")
            view.snapshot("hidden")
            view.click("nav-reader", "collect-blocked")
            blocked(view, "collect", "collect-blocked")
            view.snapshot("reader-blocked")
            view.click("nav-apps", "provider-save-revoke")
            view.click("provider-save-revoke", "provider-save-allow")
            view.click("provider-collect-allow", "provider-collect-cancel")
            # A shortcut cannot confirm or cover a pending disclosure. A real
            # Cancel click must still hit the same review, and leave it denied.
            view.window.key("ctrl+k")
            view.click("provider-collect-cancel", "provider-collect-allow")
            require(not cli("query", "--id", "find-input")["matches"], "Search displaced the review")
            view.report["reviewShortcut"] = "Ctrl+k followed by Cancel"
            connections(view, "cancelled-review", collect=False, save=False)
            require(no_files(), "Permission review wrote to Home")
        with view.session():
            view.node("board-title", "Article unavailable")
            view.click("nav-apps", "provider-collect-allow")
            connections(view, "restarted", collect=False, save=False)
            confirm(view, "collect")
            connections(view, "sharing-on", collect=True, save=False)
            view.click("nav-home", "board-title", title)
            blocked(view, "save-as", "save-blocked")
            view.snapshot("saving-blocked")
            view.click("nav-apps", "provider-save-allow")
            confirm(view, "save")
            connections(view, "both-on", collect=True, save=True)
            require(no_files(), "Re-granting permission wrote to Home")
            view.click("nav-home", "board-title", title)
            relative, content = verify_save(view, storage, read_file, title, text)
        with view.session():
            view.click("nav-apps", "provider-save-revoke")
            connections(view, "reopened", collect=True, save=True)
            view.click("provider-save-revoke", "provider-save-allow")
            view.click("nav-home", "board-title", title)
            blocked(view, "save-as", "save-blocked")
            reopened = view.click("nav-files", "file-receipt")
            receipt = json.loads(reopened["value"])
            require(receipt["status"] in ("saved", "recovered"), "Previously confirmed receipt became unknown")
            for key in ("file", "sha256", "bytes"):
                require(receipt[key] == view.report["receipt"][key], f"Receipt {key} changed on restart")
            view.report["reopenedReceipt"] = receipt
            require(read_file(storage / relative) == content, "Revocation changed the confirmed file")
            view.snapshot("preserved")
    except Exception:
        (options.out / "failure.json").write_text(json.dumps(view.report, indent=2) + "\n")
        raise
    (options.out / "report.json").write_text(json.dumps(view.report, indent=2) + "\n")
    print("LINUX_CONNECTIONS_PASS", len(view.report["clicks"]), "controls,", len(content), "bytes")


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 960, 680)
