#!/usr/bin/env python3
"""FTR-ECO-002: import an actual EPUB on the static site, then reopen it offline.

Uses the packaged Worker, WASM parser, file chooser and native browser dialog.
Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
"""
import argparse
import hashlib
import importlib
import json
from pathlib import Path
import shutil
import tempfile

from playwright.sync_api import sync_playwright

product = importlib.import_module("run-web-product")
StaticCanvas = importlib.import_module("run-web-article-pair").StaticCanvas
epub_bytes = importlib.import_module("run-web-books-epub-app").epub_bytes
NOTE = "Return to this island."


def check_index(page, digest):
    index = page.evaluate("""async () => {
      const library = await (await import('/cavetto-foundation.js')).openLibrary();
      try { return await library.read("books.json"); }
      finally { library.close?.(); }
    }""")
    book_id = digest[:16]
    assert index["current"] == book_id and len(index["shelf"]) == 1
    saved = index["shelf"][0]
    assert saved["id"] == book_id and saved["revision"] == digest
    assert saved["passages"] == ["First", "Last"]
    assert saved["chapters"] == [[0, "Section 1"], [1, "Section 2"]]
    assert index["positions"][book_id] == 1
    return {"title": saved["title"], "chapters": saved["chapters"], "position": index["positions"][book_id]}


def edit_note(view):
    field = view.click("book-edit-note", "book-note-draft")
    rect = view.page.locator("canvas[data-rune-canvas]").bounding_box()
    box = field["bounds"]
    view.page.mouse.click(rect["x"] + box["x"] + box["width"] / 2,
                          rect["y"] + box["y"] + box["height"] / 2)
    view.page.keyboard.insert_text(NOTE)
    assert view.node("book-note-draft", "", field["revision"] + 1)[0]["value"] == NOTE
    view.click("book-save-note", "book-note", NOTE)


def exercise(engine, options, storage, site, profile, out):
    out.mkdir()
    epub = epub_bytes()
    digest = hashlib.sha256(epub).hexdigest()
    report = {"storage": storage, "clicks": [], "errors": [], "epubSHA256": digest,
              "hostSHA256": hashlib.sha256((options.site / "cavetto-foundation.js").read_bytes()).hexdigest()}
    for restart in (False, True):
        context = engine.chromium.launch_persistent_context(
            profile, executable_path=options.executable, viewport={"width": 1400, "height": 1760})
        if storage == "IndexedDB":
            context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
        if restart:
            context.set_offline(True)
        page = context.pages[0]
        page.on("pageerror", lambda e: report["errors"].append(str(e)))
        try:
            page.goto(site)
            page.wait_for_function("() => startup.hidden || !retry.hidden", timeout=70000)
            assert page.is_hidden("#startup"), page.inner_text("#status")
            view = StaticCanvas(context, report)
            view.node("home")
            if not restart:
                view.click("nav-files", "file-storage", storage)
                view.click("files-import", "files-import-status", "Imported", files={
                    "name": "Islands.EPUB", "mimeType": "application/epub+zip", "buffer": epub})
                view.click("nav-books", "book-candidate", "Islands.EPUB")
                prompt = page.get_by_role("dialog", name="Allow Books to read this file?")
                for allow in (False, True):
                    view.click("book-import", "book-cancel-import")
                    prompt.wait_for(state="visible")
                    assert "Islands.EPUB" in prompt.inner_text()
                    if not allow:
                        page.screenshot(path=out / "review.png")
                        prompt.get_by_role("button", name="Don’t allow").click()
                        view.node("book-status", "EPUB access was not allowed.")
                        view.node("book-count", "Books · 0")
                    else:
                        prompt.get_by_role("button", name="Allow once").click()
                view.node("book-title", "Islands")
                view.node("book-author", "Unknown")
                view.node("book-chapter", "Section 1 · 1 / 2")
                view.node("book-passage", "First")
                view.click("book-larger", "book-size", "20 px")
                view.click("book-theme", "book-theme", "Page · Paper")
                view.click("book-bookmark", "book-bookmark", "Remove bookmark")
                view.click("book-page-next", "book-passage", "Last")
                view.click("book-chapter-prev", "book-passage", "First")
                view.click("book-chapter-next", "book-passage", "Last")
                view.click("book-highlight", "book-highlight", "Clear highlight")
                edit_note(view)
                view.click("book-excerpt", "book-excerpt-text", "Last")
                page.wait_for_function("() => !!navigator.serviceWorker.controller", timeout=45000)
            else:
                view.click("nav-files", "file-storage", storage)
                view.click("nav-books", "book-passage", "Last")
                assert not page.locator("dialog[open]").count()
            view.node("book-chapter", "Section 2 · 2 / 2")
            view.node("book-size", "20 px")
            view.node("book-theme", "Page · Paper")
            view.node("book-note", NOTE)
            view.node("book-highlight", "Clear highlight")
            view.node("book-excerpt-text", "Last")
            phase = "offline" if restart else "imported"
            report[phase] = check_index(page, digest)
            report[phase]["readingSize"] = view.node("book-size")[0]["name"]
            page.screenshot(path=out / (phase + ".png"))
            if restart:
                view.click("book-bookmark-prev", "book-passage", "First")
                view.node("book-chapter", "Section 1 · 1 / 2")
                view.node("book-bookmark", "Remove bookmark")
                view.click("book-chapter-next", "book-passage", "Last")
                view.node("book-note", NOTE)
            assert not report["errors"], report["errors"]
        except Exception:
            page.screenshot(path=out / "first-failure.png")
            raise
        finally:
            (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
            context.close()


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Use Python with assertions enabled")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--site", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--storage", choices=["OPFS", "IndexedDB"])
    parser.add_argument("--executable", default=shutil.which("chromium"))
    args = parser.parse_args()
    args.out.mkdir(parents=True)
    with sync_playwright() as pw, product.serve(args.site, []) as origin:
        for backend in ([args.storage] if args.storage else ["OPFS", "IndexedDB"]):
            with tempfile.TemporaryDirectory() as work:
                exercise(pw, args, backend, origin, Path(work), args.out / backend)
                print(backend, "verified")
