#!/usr/bin/env python3
"""Keep the chosen quotation when another excerpt cannot be saved.

Spec: FTR-ECO-002. Use a temporary Books profile and the same unavailable-index
fixture as the native provider tests. Do not change access grants.
"""
import hashlib
import json

from foundation_x11 import FoundationWindow, run_linux_check
from project_sdk import require


def drive(options, env, *, host, cli, storage, read_file, **_):
    view = FoundationWindow(options, env, host, cli)
    passages = ["North path", "South path", "West path"]
    source = ("\n".join(passages) + "\n").encode()
    storage.mkdir(parents=True, exist_ok=True)
    with (storage / "walks.txt").open("xb") as book:
        book.write(source)
    key = hashlib.sha256(b"books").hexdigest()
    index = storage.parents[1] / "sandboxes" / key / "business" / "books.json"
    parked = index.with_suffix(".backup")

    def check_excerpt(number):
        passage = passages[number - 1]
        text = view.node("book-excerpt-text")[0]["name"]
        view.report.setdefault("selections", []).append(text)
        require(text == passage, f"Expected {passage}, selected {text}")

    try:
        with view.session():
            view.click("nav-books", "book-candidate", "walks.txt")
            view.click("book-import", "book-passage", passages[0])
            view.click("book-excerpt", "book-excerpts", "Excerpts · 1")
            view.click("book-page-next", "book-passage", passages[1])
            view.click("book-excerpt", "book-excerpts", "Excerpts · 2")
            view.click("book-excerpt-prev", "book-excerpt-text", passages[0])
            view.click("book-page-next", "book-passage", passages[2])
            before = index.read_bytes()
            require(not parked.exists(), "Unexpected backup in fresh profile")
            index.rename(parked)
            index.mkdir()
            try:
                view.click("book-excerpt", "book-status", "Cannot update this book")
                view.node("book-excerpts", "Excerpts · 2")
                view.snapshot("failed-save")
                check_excerpt(1)
            finally:
                index.rmdir()
                parked.rename(index)
            require(index.read_bytes() == before, "Failed save changed the shelf")

            view.click("book-export", "book-status", "Excerpt exported")
            receipt = json.loads(view.node("book-receipt")[0]["value"])
            saved = json.loads(before)
            revision = saved["shelf"][0]["context"]
            require(saved["excerpts"][0]["revision"] == revision, "Wrong parsed source")
            quote = f"{passages[0]}\n\n— walks.txt · walks.txt · passage 1 · SHA-256 {revision}\n".encode()
            digest = hashlib.sha256(quote).hexdigest()
            path = f"Documents/books/excerpt-{digest[:12]}.md"
            require(receipt["status"] == "saved" and receipt["sha256"] == digest
                    and receipt["file"] == path and read_file(storage / path) == quote,
                    "Export did not match the selected excerpt")
            view.report["receipt"] = receipt
            view.snapshot("exported")
            view.click("book-excerpt", "book-excerpts", "Excerpts · 3")
            check_excerpt(3)
            newest = json.loads(index.read_bytes())["excerpts"][-1]
            require(newest["revision"] == revision and newest["passage"] == 3
                    and newest["text"] == passages[2], "Saved excerpt does not match the current passage")
            view.snapshot("saved")

        with view.session():
            view.click("nav-books", "book-passage", passages[2])
            view.node("book-excerpts", "Excerpts · 3")
            check_excerpt(3)
            require([item["text"] for item in json.loads(index.read_bytes())["excerpts"]] == passages,
                    "Wrong persisted excerpts")
            require(read_file(storage / path) == quote and read_file(storage / "walks.txt") == source,
                    "Source or exported excerpt changed")
            view.snapshot("reopened")
    except Exception:
        (options.out / "failure.json").write_text(json.dumps(view.report, indent=2) + "\n")
        raise
    (options.out / "report.json").write_text(json.dumps(view.report, indent=2) + "\n")
    print("LINUX_BOOKS_EXCERPT_RETRY_PASS", len(view.report["clicks"]), "clicks")


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 1080, 1080)
