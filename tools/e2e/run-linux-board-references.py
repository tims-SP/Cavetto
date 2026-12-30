#!/usr/bin/env python3
"""FTR-ECO-003: distinguish two same-title, same-link references after losing both grants.

Run from the repo root with existing Foundation bundles. Uses a synthetic local
feed and a disposable profile. Only XTEST performs actions, including approval.
"""
import hashlib
from importlib import import_module
import json

from foundation_x11 import FoundationWindow, run_linux_check
from project_sdk import require

recovery = import_module("run-linux-board-recovery")
access = import_module("run-linux-connections")


def read_reference_ids(raw, expected, stage):
    """Validate the complete article-only index before projecting IDs for the report."""
    def unique_fields(pairs):
        fields = dict(pairs)
        require(len(fields) == len(pairs), f"{stage}: duplicate Board index field")
        return fields

    actual = json.loads(raw.decode("utf-8"), object_pairs_hook=unique_fields)
    if isinstance(actual, dict):
        # The fixture owns exactly these articles. Do not filter out other
        # entry kinds or fields before checking identity and order.
        document = {"version": 2, "entries": [{"kind": "article", "id": digest} for digest in expected]}
        require(type(actual.get("version")) is int and actual == document,
                f"{stage}: unexpected Board references, expected ordered article IDs {expected}")
        return [entry["id"] for entry in actual["entries"]]
    require(actual == expected, f"{stage}: unexpected Board references, expected ordered article IDs {expected}")
    return actual


def check_file_list(listing, expected):
    # Files joins paths with LF. Preserve whitespace, empty rows and duplicates.
    require(sorted(listing["name"].split("\n")) == sorted(expected), "Wrong Files list")


def drive(options, env, *, host, cli, storage, read_file, **_):
    title, link = "Project log", "https://example.org/issue"
    bodies = ("First entry. Original text.", "First entry. Revised text.")
    # RSS falls back to the link for identity without a GUID. Board hashes
    # the exported bytes independently, excluding the feed-specific GUID.
    items = "".join(f'<item><guid isPermaLink="false">log-{i}</guid>'
                    f"<title>{title}</title><link>{link}</link><description>{body}</description></item>"
                    for i, body in enumerate(bodies))
    options.feed = options.out / "pair.xml"
    options.feed.write_text(f"<rss><channel>{items}</channel></rss>", encoding="utf-8")
    view = FoundationWindow(options, env, host, cli)
    contents = [f"{title}\n{link}\n\n{body}\n".encode() for body in bodies]
    ids = [hashlib.sha256(data).hexdigest() for data in contents]
    files = [f"Documents/article-{digest[:16]}.txt" for digest in ids]
    key = hashlib.sha256(b"staging-board").hexdigest()
    index = storage.parents[1] / "sandboxes" / key / "business" / "board.json"

    def check(stage, expected, exports):
        actual = read_reference_ids(index.read_bytes(), expected, stage)
        require(sorted(p.relative_to(storage).as_posix() for p in storage.rglob("*.txt"))
                == sorted(files[:exports]), f"{stage}: unexpected exports")
        for i in range(exports):
            require(read_file(storage / files[i]) == contents[i], f"{stage}: changed {files[i]}")
        view.report.setdefault("references", {})[stage] = actual

    def save(i):
        view.click("save-as", "picker-title")
        view.click("save-documents", "file-receipt", "Verified")
        receipt = json.loads(view.node("file-receipt")[0]["value"])
        view.report.setdefault("receipts", []).append(receipt)
        require(receipt == {"file": files[i], "bytes": len(contents[i]),
                            "status": "saved", "sha256": ids[i]}, f"Wrong receipt {receipt}")
        listing, _ = view.node("file-list", files[i])
        check_file_list(listing, files[:i + 1])

    def read(i):
        article = view.click("board-read", "article-body")
        require(article["name"] == bodies[i], f"Wrong body for {ids[i]}")
        view.report.setdefault("opened", []).append(article["name"])

    try:
        with view.session():
            view.click("nav-reader", "article-body", bodies[0])
            view.click("collect", "board-count", "·  1")
            save(0)
            check("original", ids[:1], 1)
            view.click("nav-reader", "article-body", bodies[0])
            view.click("article-next", "article-body", bodies[1])
            view.click("collect", "board-position", "1 / 2")
            check("pair", ids[::-1], 1)
            view.click("nav-apps", "provider-collect-revoke")
            for capability in ("collect", "save"):
                prefix = f"provider-{capability}-"
                view.click(prefix + "revoke", prefix + "allow")
            access.connections(view, "revoked", collect=False, save=False)

        with view.session():
            view.click("nav-board", "save-blocked")
            recovery.enabled(view, "board-read", False)
            access.blocked(view, "save-as", "save-blocked")
            recovery.absent(view, "picker-title", "save-documents")
            check("blocked", ids[::-1], 1)
            view.click("shell-connections", "provider-collect-allow")
            access.connections(view, "reopened", collect=False, save=False)
            access.confirm(view, "collect")
            access.connections(view, "sharing", collect=True, save=False)
            view.click("nav-board", "save-blocked")
            access.blocked(view, "save-as", "save-blocked")
            recovery.enabled(view, "board-read", True)
            read(1)
            view.click("nav-apps", "provider-save-allow")
            access.confirm(view, "save")
            access.connections(view, "restored", collect=True, save=True)
            view.click("nav-board", "board-position", "1 / 2")
            recovery.absent(view, "save-blocked", "picker-title")
            check("before-save", ids[::-1], 1)
            save(1)
            check("saved", ids[::-1], 2)
            view.snapshot("saved")
            view.click("nav-board", "board-position", "1 / 2")
            view.click("board-remove", "board-count", "·  1")
            check("removed", ids[:1], 2)
            read(0)
            view.snapshot("retained")

        with view.session():
            view.click("nav-board", "board-count", "·  1")
            read(0)
            check("restart", ids[:1], 2)
            view.snapshot("original")
            listing = view.click("nav-files", "file-list", files[0])
            check_file_list(listing, files)
    except Exception:
        (options.out / "failure.json").write_text(json.dumps(view.report, indent=2) + "\n")
        raise
    (options.out / "report.json").write_text(json.dumps(view.report, indent=2) + "\n")
    print("LINUX_BOARD_REFERENCES_PASS", len(view.report["clicks"]), "clicks")


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 960, 760)
