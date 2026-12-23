#!/usr/bin/env python3
"""FTR-ECO-002: check the Books adapter against the pure EPUB result contract.

The test EPUB is derived from the parser's spine-order fixture. The product
uses the injected host API here. This does not exercise the WebAssembly parser.
"""
import argparse
import hashlib
from io import BytesIO
import json
from pathlib import Path
import runpy
from zipfile import ZipFile

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[2]
RECEIPT = runpy.run_path(str(Path(__file__).with_name("run-web-books-receipt.py")))
EPUB_PATH = "Imports/Islands.EPUB"
PROJECTION = {"title": "Islands", "author": "Unknown",
              "chapters": [[0, "Section 1"], [1, "Section 2"]], "passages": ["First", "Last"]}


def epub_bytes():
    source = BytesIO()
    with ZipFile(source, "w") as archive:
        archive.writestr("mimetype", "application/epub+zip")
        archive.writestr("META-INF/container.xml", '<container><rootfile full-path="Book/text.opf"/></container>')
        archive.writestr("Book/text.opf", """
          <package version="3.0" xmlns:dc="example">
            <metadata><dc:title>Islands</dc:title><dc:creator>Unknown</dc:creator></metadata>
            <manifest>
              <item id="a" href="Ch%201.html" media-type="application/xhtml+xml"/>
              <item id="b" href="Ch2.xhtml" media-type="application/xhtml+xml"/>
            </manifest>
            <spine><itemref idref="b"/><itemref idref="a"/></spine>
          </package>""")
        archive.writestr("Book/Ch 1.html", "<p>Last</p>")
        archive.writestr("Book/Ch2.xhtml", "<p>First</p>")
    return source.getvalue()


SETUP = r"""async ({path, bytes, projection}) => {
  window.epubCalls = [];
  window.fixtureEpubParser = (name, input, signal) => {
    if (name !== path.split('/').at(-1) || !(input instanceof Uint8Array) ||
        input.length !== bytes.length || input.some((byte, index) => byte !== bytes[index])) {
      throw Error("Books did not deliver the original EPUB bytes");
    }
    signal.throwIfAborted();
    epubCalls.push(name);
    if (window.epubMode === "error") throw Error("fixture decoder failed");
    if (window.epubMode === "invalid") return {...projection, chapters:[[0,"One"], [0,"Two"]]};
    return structuredClone(projection);
  };
}"""


def choose_epub(page, archive):
    page.evaluate("navigate('files')")
    page.evaluate("click('files-import', 3)")
    page.wait_for_function("filesState.importStatus.startsWith('Select Import a file directly')")
    assert page.evaluate("lib.list()") == []
    page.evaluate("""() => {
      const button = document.createElement('button');
      button.id = 'test-files-import';
      button.dataset.runeA11y = '';
      button.textContent = 'Import a file';
      button.onclick = () => click('files-import', 3, true);
      document.body.append(button);
    }""")
    with page.expect_file_chooser() as pending:
        page.locator("#test-files-import").click()
    chooser = pending.value
    assert ".epub" in chooser.element.evaluate("input => input.accept").split(",")
    chooser.set_files({"name": Path(EPUB_PATH).name, "mimeType": "application/epub+zip", "buffer": archive})
    page.wait_for_function("path => filesState.importStatus === 'Imported · ' + path", arg=EPUB_PATH)
    assert page.evaluate("epubCalls") == []
    page.evaluate("audit.homeReads.length = 0")
    page.evaluate("navigate('books')")


def exercise_adapter(browser, bundle, files_bundle, backend):
    archive = epub_bytes()
    revision = hashlib.sha256(archive).hexdigest()
    book_id = revision[:16]
    context_input = ["cavetto-book-rendered-v1", revision, "epub", *PROJECTION.values()]
    rendered = hashlib.sha256(json.dumps(context_input, ensure_ascii=False, separators=(",", ":")).encode()).hexdigest()

    with browser.new_context() as context:
        context.route("**/*", RECEIPT["serve"])
        if backend == "IndexedDB":
            context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
        page = context.new_page()
        page.goto(RECEIPT["ORIGIN"])
        page.evaluate(SETUP, {"path": EPUB_PATH, "bytes": list(archive), "projection": PROJECTION})
        private_note = {"highlight": True, "note": "Private EPUB test note 🙂"}
        args = dict(bundle=bundle, filesBundle=files_bundle, backend=backend)
        page.evaluate(RECEIPT["OPEN"], dict(args, importFormats={}, withEpubParser=True, initialAnnotation=private_note))
        choose_epub(page, archive)
        opened = page.evaluate("booksState")
        assert "epub" in opened["importFormats"] and EPUB_PATH in opened["available"], opened
        assert opened["current"]["annotation"] == private_note and not opened["canCollect"], opened
        assert not [path for path in page.evaluate("audit.homeReads") if path.lower().endswith(".epub")]
        assert page.evaluate("epubCalls") == []

        def index():
            return page.evaluate("lib.read('books.json')")

        saved = index()
        missing = page.evaluate("requestImport", "Imports/Missing.epub")
        assert missing["status"] == "Choose an available file in Home" and page.evaluate("epubCalls") == []
        for mode, status in (("error", "Could not parse this EPUB."),
                             ("invalid", "Invalid EPUB reading projection.")):
            page.evaluate("mode => { window.epubMode = mode; }", mode)
            page.evaluate("click('book-import')")
            rejected = page.evaluate("booksState")
            assert rejected["status"] == status and rejected["current"] == opened["current"], rejected
            assert rejected["shelf"] == opened["shelf"] and index() == saved
            assert page.evaluate("audit.writes") == []

        page.evaluate("window.epubMode = 'valid'")
        page.evaluate("click('book-import')")
        imported = page.evaluate("booksState")
        current = imported["current"]
        assert imported["status"] == "Book imported", imported
        assert (current["id"], current["author"], current["chapter"], current["text"], current["revision"]) == (
            book_id, "Unknown", "Section 1", "First", rendered), current
        assert page.evaluate("epubCalls") == [Path(EPUB_PATH).name] * 3
        assert imported["shelf"][0] == opened["shelf"][0]
        assert current["annotation"] is None and index()["annotations"] == saved["annotations"], imported
        assert index()["shelf"][1] == dict(PROJECTION, id=book_id, name=EPUB_PATH, revision=revision, context=rendered)
        assert "Unknown" in page.evaluate("labels")

        page.evaluate("click('book-page-next')")
        second = page.evaluate("booksState.current")
        assert (second["chapter"], second["text"], second["position"]) == ("Section 2", "Last", 1), second
        assert "Section 2 · 2 / 2" in page.evaluate("labels")
        assert index()["positions"][book_id] == 1
        page.evaluate("click('book-excerpt')")
        assert index()["excerpts"] == [{"title": "Islands", "chapter": "Section 2", "passage": 2,
                                         "revision": rendered, "text": "Last"}]
        page.reload()
        reopened = page.evaluate(RECEIPT["OPEN"], dict(args, deny=""))
        assert reopened["current"] == second and "epub" not in reopened["importFormats"], reopened
        assert page.evaluate("audit.writes") == []
        assert not [path for path in page.evaluate("audit.homeReads") if path.lower().endswith(".epub")]
    print(backend, "PASS authorized EPUB selection, host projection, private notes, chapter and reopen")


def bundle_from(dist, name):
    bundle = dict(source=(dist / f"{name}.debug.js").read_text(encoding="utf-8"),
                  manifest=(dist / f"{name}.debug.js.manifest.json").read_text(encoding="utf-8"))
    assert hashlib.sha256(bundle["source"].encode()).hexdigest() == json.loads(bundle["manifest"])["artifact_digest"]
    return bundle


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, default=ROOT / "dist")
    parser.add_argument("--executable")
    args = parser.parse_args()
    bundle = bundle_from(args.dist, "books")
    files_bundle = bundle_from(args.dist, "file-manager")
    with sync_playwright() as pw, pw.chromium.launch(executable_path=args.executable) as browser:
        for backend in ("OPFS", "IndexedDB"):
            RECEIPT["exercise_import_formats"](browser, bundle, backend)
            exercise_adapter(browser, bundle, files_bundle, backend)


if __name__ == "__main__":
    main()
