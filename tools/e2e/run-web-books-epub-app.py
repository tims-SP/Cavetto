#!/usr/bin/env python3
"""FTR-ECO-002: Files can select one EPUB without granting Books access to its Home copy.

A callable test decoder represents a host with parsing but no Home read grant.
The browser exercises its real storage backend and single-file chooser.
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
    epubCalls.push(name);
    if (name !== path.split('/').at(-1) || !(input instanceof Uint8Array) ||
        input.length !== bytes.length || input.some((byte, index) => byte !== bytes[index])) {
      throw Error("Books did not deliver the original EPUB bytes");
    }
    signal.throwIfAborted();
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
    page.evaluate("navigate('books')")


def exercise_ungranted_home_read(browser, bundle, files_bundle, backend):
    archive = epub_bytes()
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
        assert EPUB_PATH in opened["available"], opened
        assert opened["current"]["annotation"] == private_note and not opened["canCollect"], opened

        # The verified Files copy proves this backend counts I/O for the same key.
        # Reset only those counters before exercising Books' independent old action.
        audit = page.evaluate("audit")
        assert any(Path(path).name == Path(EPUB_PATH).name for path in audit["homeReads"]), audit
        assert any(Path(path).name == Path(EPUB_PATH).name for path in audit["epubWrites"]), audit
        page.evaluate("audit.homeReads.length = audit.epubWrites.length = 0")
        saved = page.evaluate("lib.read('books.json')")
        rejected = page.evaluate("requestImport", EPUB_PATH)
        audit = page.evaluate("audit")
        assert not [path for path in audit["homeReads"] if path.lower().endswith(".epub")], audit
        assert audit["epubWrites"] == [] and audit["writes"] == [], audit
        assert page.evaluate("epubCalls") == []
        assert rejected["status"] == "EPUB import is unavailable in this browser", rejected
        assert "epub" not in opened["importFormats"]
        assert rejected["shelf"] == opened["shelf"] and rejected["current"] == opened["current"]
        assert page.evaluate("lib.read('books.json')") == saved

    print(backend, "PASS Files selection does not grant Books a Home read; zero EPUB reads and writes")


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
            exercise_ungranted_home_read(browser, bundle, files_bundle, backend)


if __name__ == "__main__":
    main()
