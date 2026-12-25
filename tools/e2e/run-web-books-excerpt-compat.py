#!/usr/bin/env python3
"""FTR-ECO-002: preserve legacy Books excerpts, keys and direct export bytes."""
import argparse
import hashlib
import json
from pathlib import Path
import runpy

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[2]
RECEIPT = runpy.run_path(str(Path(__file__).with_name("run-web-books-receipt.py")))
SNAPSHOT_FIELDS = ("title", "chapter", "passage", "revision", "text")


def snapshot_key(snapshot):
    canonical = {key: snapshot[key] for key in SNAPSHOT_FIELDS}
    return hashlib.sha256(json.dumps(canonical, ensure_ascii=False, separators=(",", ":")).encode()).hexdigest()


def assert_snapshot(row, snapshot, matches):
    assert {key: row[key] for key in SNAPSHOT_FIELDS} == snapshot, row
    assert row["key"] == snapshot_key(snapshot) and row["matchesCurrent"] is matches, row


def exercise(browser, bundle, backend, app_formatter):
    fixture = json.loads((ROOT / "tests/fixtures/book-context.json").read_text(encoding="utf-8"))
    raw = fixture["expectedRawRevision"]
    rendered = fixture["expectedContext"]
    book_id = raw[:16]
    old = {"title": '旧书 "原题" 🙂', "text": "第一行\r\n第二行 e\u0301 🙂", "chapter": "旧章",
           "revision": raw, "passage": 1}
    legacy_note = {"highlight": True, "note": "Legacy private note 🙂"}
    current_note = {"highlight": False, "note": "Current private note 🙂"}
    book = {"id": book_id, "name": fixture["name"], "revision": raw, **fixture["projection"]}
    del book["author"]  # Older Web records can omit the empty author and rendered context.
    legacy = {"shelf": [book], "current": book_id, "positions": {book_id: 1}, "bookmarks": {book_id: [0]},
              "annotations": {book_id: {"1": legacy_note}}, "excerpts": [old], "status": "", "receipt": None}
    new = {"title": book["title"], "chapter": book["chapters"][0][1], "passage": 2,
           "revision": rendered, "text": book["passages"][1]}
    expected = (f'{old["text"]}\n\n— {old["title"]} · {old["chapter"]} · passage {old["passage"]}'
                f' · SHA-256 {raw}\n').encode("utf-8")
    digest = hashlib.sha256(expected).hexdigest()
    path = f"Documents/books/excerpt-{digest[:12]}.md"

    with browser.new_context() as context:
        context.route("**/*", RECEIPT["serve"])
        if backend == "IndexedDB":
            context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
        page = context.new_page()
        page.goto(RECEIPT["ORIGIN"])
        page.evaluate("""async index => {
          const {openLibrary} = await import('/cavetto-foundation.js');
          const library = await openLibrary();
          try { await library.store('books.json', index); }
          finally { library.close?.(); }
        }""", legacy)

        def published():
            return page.evaluate("booksState")

        def indexes():
            return page.evaluate("Promise.all([lib.read('books.json'), lib.read('books.previous.json')])")

        def contents():
            return bytes(page.evaluate("async path => [...new Uint8Array(await lib.readHome(path))]", path))

        args = dict(bundle=bundle, backend=backend, deny="")
        opened = page.evaluate(RECEIPT["OPEN"], args)
        assert opened["current"]["revision"] == rendered and opened["current"]["position"] == 1, opened
        assert opened["current"]["text"] == new["text"] and opened["current"]["annotationLegacy"] is True, opened
        assert opened["current"]["annotation"] == {"legacyContextUnavailable": True}, opened
        assert_snapshot(opened["excerpts"][0], old, None)
        assert "Source unavailable. You can still export this excerpt." in page.evaluate("labels")
        assert indexes() == [legacy, None] and page.evaluate("audit.writes") == []
        assert page.evaluate("audit.bookExports") == []

        page.evaluate("click('book-export')")
        assert published()["receipt"] == {"status": "saved", "file": path, "sha256": digest, "bytes": len(expected)}
        formatted = {"snapshot": dict(old, passage=str(old["passage"])), "text": expected.decode("utf-8")}
        assert page.evaluate("audit.bookExports") == ([formatted] if app_formatter else [])
        assert contents() == expected
        page.evaluate("click('book-export')")
        expected_conflict = {"status": "conflict", "file": path, "reason": "The destination could not be written."}
        assert published()["receipt"] == expected_conflict, published()["receipt"]
        conflict = indexes()
        assert conflict[0]["receipt"] == expected_conflict, conflict[0]["receipt"]
        assert conflict[1]["index"] == conflict[0]
        page.evaluate("audit.writes.length = 0")
        page.evaluate("click('book-export')")
        assert indexes() == conflict and contents() == expected
        assert not {"books.json", "books.previous.json"}.intersection(page.evaluate("audit.writes"))

        page.evaluate("click('book-excerpt')")
        assert_snapshot(published()["excerpts"][1], new, True)
        page.evaluate("click('book-excerpt')")
        saved = indexes()[0]
        assert saved["excerpts"] == [old, new]
        assert saved["annotations"] == legacy["annotations"]

        # Simulate an already saved context-bound private note in this disposable library.
        saved["annotations"][rendered] = {"1": current_note}
        page.evaluate("index => lib.store('books.json', index)", saved)

        page.reload()
        reopened = page.evaluate(RECEIPT["OPEN"], args)
        assert reopened["current"]["text"] == new["text"] and reopened["current"]["annotation"] == current_note
        assert reopened["current"]["annotationLegacy"] is False
        assert indexes()[0] == saved
        assert_snapshot(reopened["excerpts"][0], old, None)
        assert_snapshot(reopened["excerpts"][1], new, True)
        assert contents() == expected and page.evaluate("audit.writes") == []
    interface = "Books formatter" if app_formatter else "legacy Books bundle"
    print(backend, interface, "PASS legacy index, private notes, exact bytes, stable keys and repeat export")


def exercise_selection(browser, bundle, backend):
    # Independently composed substitute, not the original 51-byte report.
    source = "# A heading\n\nShared body with **bold** words here.\n"
    assert len(source.encode()) == 51
    with browser.new_context() as context:
        context.route("**/*", RECEIPT["serve"])
        if backend == "IndexedDB":
            context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
        page = context.new_page()
        page.goto(RECEIPT["ORIGIN"])
        args = dict(bundle=bundle, backend=backend, deny="")
        page.evaluate(RECEIPT["OPEN"], args)
        page.evaluate("""async files => {
          for (const [name, text] of Object.entries(files))
            await lib.writeHome(name, new TextEncoder().encode(text));
        }""", {"same.txt": source, "same.md": source, "other.txt": "Other book"})

        def save(name):
            state = page.evaluate("name => requestImport(name)", name)
            assert state["status"] == "Book imported", state
            page.evaluate("click('book-excerpt')")
            return state["current"]

        def export(book):
            snapshot = {key: book[key] for key in ("title", "chapter", "text", "revision")}
            expected = (f'{book["text"]}\n\n— {book["title"]} · {book["chapter"]} · passage 1'
                        f' · SHA-256 {book["revision"]}\n').encode()
            page.evaluate("click('book-export')")
            assert page.evaluate("audit.bookExports.at(-1)") == {
                "snapshot": dict(snapshot, passage="1"), "text": expected.decode()}
            receipt = page.evaluate("booksState.receipt")
            assert receipt["status"] == "saved" and receipt["bytes"] == len(expected)
            assert receipt["sha256"] == hashlib.sha256(expected).hexdigest()
            assert bytes(page.evaluate("async path => [...new Uint8Array(await lib.readHome(path))]", receipt["file"])) == expected

        txt = save("same.txt")
        page.evaluate("click('book-remove')")
        page.evaluate("click('book-remove-confirm')")
        md = save("same.md")
        assert txt["id"] == md["id"] and txt["revision"] != md["revision"]
        assert (txt["text"], md["text"]) == ("# A heading", "A heading")
        other = save("other.txt")
        export(other)
        page.evaluate("click('book-prev')")
        page.evaluate("click('book-select')")
        assert page.evaluate("booksState.current") == md
        saved = page.evaluate("lib.read('books.json')")
        assert [row["revision"] for row in saved["excerpts"]] == [txt["revision"], md["revision"], other["revision"]]
        saved["annotations"][md["revision"]] = {"0": {"highlight": False, "note": "private note"}}
        page.evaluate("index => lib.store('books.json', index)", saved)
        page.reload()
        reopened = page.evaluate(RECEIPT["OPEN"], args)
        assert reopened["current"]["annotation"]["note"] == "private note"
        assert page.evaluate("audit.bookExports") == []
        export(md)
        assert len(page.evaluate("audit.bookExports")) == 1
        after = page.evaluate("lib.read('books.json')")
        assert after["excerpts"] == saved["excerpts"] and after["annotations"] == saved["annotations"]
        page.reload()
        denied = page.evaluate(RECEIPT["OPEN"], dict(args, deny="books.json"))
        assert not denied["current"] and not denied.get("excerpts")
        assert page.evaluate("audit.denied.includes('books.json') && !audit.bookExports.length && !audit.writes.length")
    print(backend, "PASS synthetic 51-byte TXT/MD, second book, reopen and exact current export")


def bundle_from(dist):
    bundle = dict(source=(dist / "books.debug.js").read_text(encoding="utf-8"),
                  manifest=(dist / "books.debug.js.manifest.json").read_text(encoding="utf-8"))
    assert hashlib.sha256(bundle["source"].encode()).hexdigest() == json.loads(bundle["manifest"])["artifact_digest"]
    return bundle


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, default=ROOT / "dist")
    parser.add_argument("--legacy-dist", type=Path, help="Optional verified Books build predating the app formatter")
    parser.add_argument("--executable")
    args = parser.parse_args()
    bundle = bundle_from(args.dist)
    legacy = bundle_from(args.legacy_dist) if args.legacy_dist else None
    with sync_playwright() as pw, pw.chromium.launch(executable_path=args.executable) as browser:
        for backend in ("OPFS", "IndexedDB"):
            exercise(browser, bundle, backend, app_formatter=True)
            exercise_selection(browser, bundle, backend)
            if legacy:
                exercise(browser, legacy, backend, app_formatter=False)


if __name__ == "__main__":
    main()
