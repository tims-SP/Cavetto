#!/usr/bin/env python3
"""Spec: FTR-ECO-002. Reading must retire pending removal without losing either book."""
import hashlib
import json

from foundation_x11 import FoundationWindow, run_linux_check
from project_sdk import require


def drive(options, env, *, host, cli, storage, **_):
    view = FoundationWindow(options, env, host, cli)
    storage.mkdir(parents=True, exist_ok=True)
    for title in ("Alpha", "Bravo"):
        with (storage / f"{title}.txt").open("x") as source:
            source.writelines(f"{title} {page}\n" for page in ("first", "second", "third", "fourth"))
            if title == "Bravo":
                source.write("Chapter Two\nOn the water.\nChapter Three\nThe last page.\n")

    def absent(name):
        require(not cli("query", "--id", name)["matches"], f"Unexpected {name}")

    def reading(action, expected, text):
        view.click("book-remove", "book-warning", "Alpha.txt")
        view.click(action, expected, text)
        absent("book-remove-confirm")
        view.node("book-count", "Books · 2")

    with view.session():
        view.click("nav-books", "book-candidate", "Alpha.txt")
        for title in ("Alpha", "Bravo"):
            view.click("book-import", "book-passage", title + " first")
            view.click("book-page-next", "book-passage", title + " second")
        view.click("book-page-next", "book-passage", "Bravo third")
        view.click("book-bookmark", "book-bookmark", "Remove bookmark")
        view.click("book-prev", "book-selection", "Alpha.txt")
        view.node("book-passage", "Bravo third")
        reading("book-select", "book-passage", "Alpha second")
        reading("book-larger", "book-size", "20 px")
        reading("book-theme", "book-theme", "Page · Paper")
        reading("book-page-next", "book-passage", "Alpha third")
        reading("book-page-prev", "book-passage", "Alpha second")
        reading("book-bookmark", "book-bookmark", "Remove bookmark")
        reading("book-excerpt", "book-excerpt-text", "Alpha second")
        view.click("book-next", "book-selection", "Bravo.txt")
        view.click("book-select", "book-passage", "Bravo third")
        view.node("book-size", "20 px")
        view.snapshot("before-close")

    # Removing the Home original must not break the imported reading copy.
    original = storage / "Bravo.txt"
    original.rename(storage / "parked")
    with view.session():
        view.click("nav-books", "book-passage", "Bravo third")
        view.node("book-bookmark", "Remove bookmark")
        view.node("book-size", "20 px")
        view.node("book-theme", "Page · Paper")
        absent("book-remove-confirm")
        view.click("book-chapter-next", "book-passage", "Chapter Two")
        view.click("book-page-next", "book-passage", "On the water.")
        view.click("book-chapter-start", "book-passage", "Chapter Two")
        view.click("book-chapter-next", "book-passage", "Chapter Three")
        absent("book-chapter-next")
        view.click("book-chapter-prev", "book-passage", "Chapter Two")
        view.click("book-chapter-prev", "book-passage", "Bravo first")
        absent("book-chapter-prev")
        view.click("book-bookmark-next", "book-passage", "Bravo third")
        view.snapshot("without-original")
    (storage / "parked").rename(original)

    # Exercise a missing private copy only in the temporary test profile.
    business = storage.parents[1] / "sandboxes" / hashlib.sha256(b"books").hexdigest() / "business"
    index = business / "books.json"
    saved = index.read_bytes()
    key = json.loads(saved)["current"]
    copy = business / "books" / (key + ".bin")
    require(copy.read_bytes() == original.read_bytes(), "Wrong active copy")
    parked = copy.with_suffix(".parked")
    copy.rename(parked)
    with view.session():
        view.click("nav-books", "book-status", "Book unavailable")
        absent("book-passage")
        absent("book-page-next")
        absent("book-selection")
        absent("book-remove")
        absent("book-select")
        view.node("book-empty", "Choose a book")
        view.snapshot("without-copy")
        view.click("book-pick-1", "book-selection", "Bravo.txt")
        view.click("book-remove", "book-warning", "Bravo.txt")
        view.click("book-select", "book-remove", "Remove from shelf")
        absent("book-remove-confirm")
        absent("book-passage")
        require(index.read_bytes() == saved, "Unavailable copy changed progress")
        view.click("book-restore-copy", "book-passage", "Bravo third")
        require(index.read_bytes() == saved, "Restore replaced the saved checkpoint")
        require(copy.read_bytes() == parked.read_bytes() == original.read_bytes(), "Wrong restored copy")
        view.node("book-count", "Books · 2")
        parked = copy.with_suffix(".interrupted")
        view.node("book-bookmark", "Remove bookmark")
        # A temporary interruption can also occur within one Books realm.
        # A prompt hidden by the missing copy must not revive on its return.
        view.click("book-remove", "book-warning", "Bravo.txt")
        view.click("nav-home", "nav-reader")
        copy.rename(parked)
        view.click("nav-books", "book-status", "Book unavailable")
        absent("book-remove-confirm")
        view.click("nav-home", "nav-reader")
        parked.rename(copy)
        view.click("nav-books", "book-passage", "Bravo third")
        absent("book-remove-confirm")
        view.node("book-bookmark", "Remove bookmark")
        view.click("book-prev", "book-selection", "Alpha.txt")
        view.click("book-select", "book-passage", "Alpha second")
        view.snapshot("recovered")

    (options.out / "report.json").write_text(json.dumps(view.report, indent=2) + "\n")
    print("LINUX_BOOKS_READING_PASS", len(view.report["clicks"]), "clicks")


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 1152, 1030)
