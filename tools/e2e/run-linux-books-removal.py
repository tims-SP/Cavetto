#!/usr/bin/env python3
"""Check Books candidate changes and explicit removal on a private Linux desktop.

Spec: FTR-ECO-002, M1-SELECTION. Use a fresh Home with four ordinary text files.
"""
import hashlib
import json

from book_fixture import plain_text_revision
from foundation_x11 import FoundationWindow, run_linux_check
from project_sdk import require


def drive(options, env, *, host, cli, storage, read_file, **_):
    view = FoundationWindow(options, env, host, cli)
    sources = {f"{letter}.txt": f"Story {letter}\nPassage {letter}\n".encode() for letter in "abcd"}
    storage.mkdir(parents=True, exist_ok=True)
    for name, data in sources.items():
        with (storage / name).open("xb") as handle:
            handle.write(data)

    def absent(name):
        require(not cli("query", "--id", name)["matches"], f"Unexpected {name}")

    def intact():
        for name, data in sources.items():
            require(read_file(storage / name) == data, f"Modified original {name}")

    try:
        with view.session():
            view.click("nav-books", "book-candidate", "a.txt")
            for letter in "ab":
                view.click("book-import", "book-passage", "Story " + letter)
                view.click("book-page-next", "book-passage", "Passage " + letter)
                view.click("book-bookmark", "book-bookmark", "Remove bookmark")
            view.click("book-excerpt", "book-excerpt-text", "Passage b")
            view.node("book-candidate", "c.txt")
            view.click("book-remove", "book-warning", "b.txt")
            view.snapshot("pending")
            view.click("book-file-next", "book-candidate", "d.txt")
            absent("book-remove-confirm")
            view.click("book-file-prev", "book-candidate", "c.txt")
            absent("book-remove-confirm")
            view.click("book-remove", "book-warning", "b.txt")
            view.click("book-browse", "book-source-pick-1", "d.txt")
            view.click("book-source-pick-1", "book-candidate", "d.txt")
            absent("book-remove-confirm")
            view.node("book-count", "Books · 2")
            view.node("book-passage", "Passage b")
            view.snapshot("cancelled")

            # Open the other book, then deliberately return to the second
            # book and confirm only its removal.
            view.click("book-prev", "book-selection", "a.txt")
            view.click("book-select", "book-passage", "Passage a")
            view.click("book-next", "book-selection", "b.txt")
            view.click("book-select", "book-passage", "Passage b")
            view.click("book-remove", "book-warning", "b.txt")
            view.click("book-remove-confirm", "book-count", "Books · 1")
            view.node("book-selection", "a.txt")
            view.node("book-bookmark", "Remove bookmark")
            # Opening a different book must not silently switch its export target.
            absent("book-export")
            view.click("excerpt-pick-0", "book-excerpt-missing", "Source unavailable")
            view.node("book-excerpt-text", "Passage b")
            intact()
            view.snapshot("removed")

        with view.session():
            view.click("nav-books", "book-passage", "Passage a")
            view.node("book-selection", "a.txt")
            view.node("book-bookmark", "Remove bookmark")
            # Opening a different book must not silently switch its export target.
            absent("book-export")
            view.click("excerpt-pick-0", "book-excerpt-missing", "Source unavailable")
            view.node("book-excerpt-text", "Passage b")
            view.click("book-export", "book-status", "Excerpt exported")
            receipt = json.loads(view.node("book-receipt")[0]["value"])
            quote = f"Passage b\n\n— b.txt · b.txt · passage 2 · SHA-256 {plain_text_revision('b.txt', sources['b.txt'])}\n".encode()
            digest = hashlib.sha256(quote).hexdigest()
            path = f"Documents/books/excerpt-{digest[:12]}.md"
            require(receipt["status"] == "saved" and receipt["sha256"] == digest
                    and receipt["file"] == path and read_file(storage / path) == quote,
                    "Exported the wrong excerpt")
            view.report["receipt"] = receipt
            view.snapshot("reopened")

            # Reimport must start at the first passage without the old mark.
            view.node("book-candidate", path)
            view.click("book-file-next", "book-candidate", "b.txt")
            view.click("book-import", "book-passage", "Story b")
            view.click("book-excerpt-return", "book-passage", "Passage b")
            require(view.node("book-bookmark")[0]["name"] == "Bookmark", "Removed bookmark returned")
            view.node("book-excerpts", "Excerpts · 1")
            intact()
            view.snapshot("reimported")
    except Exception:
        (options.out / "failure.json").write_text(json.dumps(view.report, indent=2) + "\n")
        raise
    (options.out / "report.json").write_text(json.dumps(view.report, indent=2) + "\n")
    print("LINUX_BOOKS_REMOVAL_PASS", len(view.report["clicks"]), "clicks")


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 1080, 1080)
