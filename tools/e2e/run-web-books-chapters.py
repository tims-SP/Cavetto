#!/usr/bin/env python3
"""FTR-ECO-002: cross a chapter boundary and restore the exact Books passage.

Uses the compiled Books controls, Web adapter and real Chromium storage.
Routes are fulfilled locally and all browser data belongs to this test.
"""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
from tempfile import TemporaryDirectory

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[2]
RECEIPT = runpy.run_path(str(Path(__file__).with_name("run-web-books-receipt.py")))
BOOK_PATH = "Imports/Two chapters.md"
PASSAGES = ["North Gate", "Morning light on the courtyard.",
            "South Gate", "Evening light by the river."]
SOURCE = f"# {PASSAGES[0]}\n{PASSAGES[1]}\n\n# {PASSAGES[2]}\n{PASSAGES[3]}\n"


def open_books(context, bundle, backend, seed=False):
    context.route("**/*", RECEIPT["serve"])
    if backend == "IndexedDB":
        context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
    page = context.new_page()
    page.goto(RECEIPT["ORIGIN"])
    if seed:
        page.evaluate("""async ([path, source]) => {
          const {openLibrary} = await import('/cavetto-foundation.js');
          const library = await openLibrary();
          try { await library.writeHome(path, new TextEncoder().encode(source)); }
          finally { library.close?.(); }
        }""", [BOOK_PATH, SOURCE])
    page.evaluate(RECEIPT["OPEN"], dict(bundle=bundle, backend=backend, deny=""))
    return page


def current_at(page, book_id, position):
    current = page.evaluate("booksState.current")
    chapter = PASSAGES[0 if position < 2 else 2]
    assert current and (current["id"], current["chapter"], current["position"],
                        current["passages"], current["text"]) == (
        book_id, chapter, position, len(PASSAGES), PASSAGES[position]), current
    labels = page.evaluate("labels.splice(0)")
    assert f"{chapter} · {position + 1} / {len(PASSAGES)}" in labels and PASSAGES[position] in labels, labels
    return current


def read_index(page):
    return page.evaluate("lib.read('books.json')")


def exercise(chromium, executable, bundle, backend, profile):
    raw = hashlib.sha256(SOURCE.encode()).hexdigest()
    book_id = raw[:16]
    with chromium.launch_persistent_context(profile, executable_path=executable) as context:
        page = open_books(context, bundle, backend, seed=True)
        assert page.evaluate("booksState.available") == [BOOK_PATH]
        page.evaluate("click('book-import')")
        current_at(page, book_id, 0)
        for position in (1, 2, 3):
            page.evaluate("click('book-page-next')")
            current_at(page, book_id, position)
            if position in (1, 3):
                page.evaluate("click('book-bookmark')")
        page.evaluate("click('book-bookmark-prev')")
        current_at(page, book_id, 1)
        page.evaluate("click('book-bookmark-next')")
        current = current_at(page, book_id, 3)
        saved = read_index(page)
        assert saved["current"] == book_id and saved["positions"] == {book_id: 3}, saved
        assert saved["bookmarks"] == {book_id: [1, 3]}, saved
        record, = saved["shelf"]
        assert record["revision"] == raw and record["context"] == current["revision"], record
        assert current["revision"] != raw, current
        assert record["chapters"] == [[0, PASSAGES[0]], [2, PASSAGES[2]]], record
        assert record["passages"] == PASSAGES, record
        page.evaluate("click('book-chapter-prev')")
        current_at(page, book_id, 0)
        page.evaluate("click('book-chapter-next')")
        current_at(page, book_id, 2)
        page.evaluate("click('book-page-next')")
        current_at(page, book_id, 3)
        page.evaluate("click('book-theme')")
        settings = page.evaluate("lib.read('books.view.json')")
        assert json.loads(settings)["tone"] == "paper"
        assert read_index(page) == saved

    # End the Chromium process, then reopen the same disposable profile and origin.
    with chromium.launch_persistent_context(profile, executable_path=executable) as context:
        page = open_books(context, bundle, backend)
        assert current_at(page, book_id, 3) == current
        assert read_index(page) == saved
        assert page.evaluate("audit.writes") == []
        assert page.evaluate("booksState.viewPreferences.value") == settings
        # Another window updated the same document. A stale click cannot
        # overwrite it, and the next gesture must start from the stored value.
        other = json.dumps(dict(version=1, size=24, tone="night"))
        page.evaluate("([old, value]) => lib.compareAndStore('books.view.json', old, value)", [settings, other])
        page.evaluate("click('book-larger')")
        assert page.evaluate("lib.read('books.view.json')") == other
        assert page.evaluate("booksState.viewPreferences.value") == other
        page.evaluate("click('book-smaller')")
        latest = page.evaluate("lib.read('books.view.json')")
        assert json.loads(latest)["size"] == 22
        assert json.loads(latest)["tone"] == "night"
        assert page.evaluate("booksState.viewPreferences.value") == latest
        assert read_index(page) == saved
        # An unreadable document must not be overwritten by session-only
        # changes. A repaired file is visible without restarting the VM.
        page.evaluate("old => lib.compareAndStore('books.view.json', old, 'x'.repeat(5000))", latest)
        page.evaluate("click('book-page-prev')")
        assert page.evaluate("booksState.viewPreferences === undefined")
        page.evaluate("click('book-larger')")
        assert page.evaluate("lib.read('books.view.json')") == "x" * 5000
        page.evaluate("value => lib.compareAndStore('books.view.json', 'x'.repeat(5000), value)", latest)
        page.evaluate("click('book-page-next')")
        assert page.evaluate("booksState.viewPreferences.value") == latest
        page.evaluate("click('book-bookmark-prev')")
        current_at(page, book_id, 1)
        assert read_index(page)["positions"] == {book_id: 1}
    print(backend, "PASS chapters, bookmarks, cold reopen, settings conflict and recovery")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, default=ROOT / "dist")
    parser.add_argument("--executable")
    args = parser.parse_args()
    bundle = dict(source=(args.dist / "books.debug.js").read_text(encoding="utf-8"),
                  manifest=(args.dist / "books.debug.js.manifest.json").read_text(encoding="utf-8"))
    assert hashlib.sha256(bundle["source"].encode()).hexdigest() == json.loads(bundle["manifest"])["artifact_digest"]
    with sync_playwright() as pw, TemporaryDirectory(prefix="cavetto-books-chapters-") as directory:
        for backend in ("OPFS", "IndexedDB"):
            exercise(pw.chromium, args.executable, bundle, backend, Path(directory) / backend)


if __name__ == "__main__":
    main()
