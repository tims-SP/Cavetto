#!/usr/bin/env python3
"""FTR-ECO-002: Browser Books Home authorization with real browser storage.

The optional consent source supplies the official site's actual dialog and gate.
The test decoder verifies the admitted bytes and supplies a fixed projection.
"""
import argparse
from base64 import b64encode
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


SETUP = r"""async ({paths, bytes, projection}) => {
  window.epubCalls = [];
  window.epubFinished = 0;
  window.fixtureEpubParser = async (name, input, signal) => {
    epubCalls.push(name);
    if (!paths.some(path => name === path.split('/').at(-1)) || !(input instanceof Uint8Array) ||
        input.length !== bytes.length || input.some((byte, index) => byte !== bytes[index])) {
      throw Error("Books did not deliver the original EPUB bytes");
    }
    signal.throwIfAborted();
    if (window.deferEpub) await new Promise(resolve => { window.releaseEpub = resolve; });
    window.epubFinished++;
    return structuredClone(projection);
  };
}"""


def choose_epub(page, archive, path=EPUB_PATH):
    page.evaluate("navigate('files')")
    prior = page.evaluate("lib.list()")
    calls = page.evaluate("epubCalls")
    page.evaluate("click('files-import', 3)")
    page.wait_for_function("filesState.importStatus.startsWith('Select Import a file directly')")
    assert page.evaluate("lib.list()") == prior
    page.evaluate("""() => {
      const button = document.createElement('button');
      document.getElementById('test-files-import')?.remove();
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
    chooser.set_files({"name": Path(path).name, "mimeType": "application/epub+zip", "buffer": archive})
    page.wait_for_function("path => filesState.importStatus === 'Imported · ' + path", arg=path)
    assert page.evaluate("epubCalls") == calls
    page.evaluate("navigate('books')")


def exercise_ungranted_home_read(browser, bundle, files_bundle, backend):
    archive = epub_bytes()
    with browser.new_context() as context:
        context.route("**/*", RECEIPT["serve"])
        if backend == "IndexedDB":
            context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
        page = context.new_page()
        page.goto(RECEIPT["ORIGIN"])
        page.evaluate(SETUP, {"paths": [EPUB_PATH], "bytes": list(archive), "projection": PROJECTION})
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


def exercise_consent(browser, bundle, files_bundle, backend, consent):
    archive = epub_bytes()
    duplicate = "Imports/Islands copy.EPUB"
    with browser.new_context() as context:
        context.route("**/*", RECEIPT["serve"])
        if backend == "IndexedDB":
            context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
        page = context.new_page()
        page.goto(RECEIPT["ORIGIN"])
        page.evaluate(consent)
        page.evaluate(SETUP, {"paths": [EPUB_PATH, duplicate], "bytes": list(archive), "projection": PROJECTION})
        args = dict(bundle=bundle, filesBundle=files_bundle, backend=backend)
        page.evaluate(RECEIPT["OPEN"], dict(args, importFormats={}, withEpubParser=True, withConsent=True))
        choose_epub(page, archive)
        page.wait_for_function("path => Boolean(booksState.epubVersions?.[path])", arg=EPUB_PATH)
        page.evaluate("""() => {
          const button = document.createElement('button');
          button.dataset.runeA11y = '';
          button.textContent = 'Import selected EPUB';
          button.onclick = () => click('book-import', 6, true);
          document.body.append(button);
        }""")
        click_import = page.get_by_role("button", name="Import selected EPUB")
        dialog = page.get_by_role("dialog", name="Allow Books to read this file?")
        allow = dialog.get_by_role("button", name="Allow once")
        deny = dialog.get_by_role("button", name="Don’t allow")
        check_indexes = """async () => Promise.all(['books.json','books.previous.json'].map(key => lib.read(key)))"""
        saved = page.evaluate(check_indexes)
        page.evaluate("audit.homeReads.length = audit.epubWrites.length = 0")
        click_import.click()
        assert dialog.get_by_text("Islands.EPUB", exact=True).is_visible()
        allow.evaluate("button => button.click()")
        assert dialog.is_visible() and page.evaluate("epubCalls") == []
        deny.click()
        page.wait_for_function("booksState.status === 'EPUB access was not allowed.'")
        audit = page.evaluate("audit")
        assert not [path for path in audit["homeReads"] if path.lower().endswith(".epub")], audit
        assert audit["epubWrites"] == [] and audit["writes"] == [], audit
        assert page.evaluate(check_indexes) == saved

        page.evaluate("window.deferEpub = true")
        click_import.click()
        allow.click()
        page.wait_for_function("typeof window.releaseEpub === 'function'")
        await_state = "booksState.status === 'EPUB import cancelled.'"
        page.evaluate("click('book-cancel-import')")
        page.wait_for_function(await_state)
        page.evaluate("releaseEpub()")
        page.wait_for_function("epubFinished === 1")
        assert page.evaluate(check_indexes) == saved
        assert page.evaluate("audit.writes") == []
        page.evaluate("window.deferEpub = false")

        click_import.click()
        allow.click()
        page.wait_for_function("booksState.current?.title === 'Islands' && !booksState.epubImportBusy")
        assert page.evaluate("booksState.current.text") == "First"
        assert page.evaluate("booksState.current.chapter") == "Section 1"
        assert page.evaluate("audit.writes") == ["books.json", "books.previous.json"]
        committed = page.evaluate(check_indexes)

        # Books hides already-imported paths. Choose a distinct Home object
        # with the same EPUB bytes and authorize that visible candidate.
        choose_epub(page, archive, duplicate)
        page.wait_for_function("path => Boolean(booksState.epubVersions?.[path])", arg=duplicate)
        page.evaluate("audit.writes.length = 0")
        click_import.click()
        allow.click()
        page.wait_for_function("booksState.status === 'Book already imported'")
        assert page.evaluate("audit.writes") == []
        assert page.evaluate(check_indexes) == committed

        page.evaluate("window.deferEpub = true; window.releaseEpub = undefined")
        click_import.click()
        allow.click()
        page.wait_for_function("typeof window.releaseEpub === 'function'")
        page.evaluate("retireBooks(); releaseEpub()")
        page.wait_for_function("epubFinished === 4")
        assert page.evaluate("audit.writes") == []
        assert page.evaluate(check_indexes) == committed
    print(backend, "PASS explicit consent, cancelled and retired results, one import, duplicate zero index writes")


def bundle_from(dist, name, release=False):
    suffix = ".js" if release else ".debug.js"
    bundle = dict(source=(dist / f"{name}{suffix}").read_text(encoding="utf-8"),
                  manifest=(dist / f"{name}{suffix}.manifest.json").read_text(encoding="utf-8"))
    assert hashlib.sha256(bundle["source"].encode()).hexdigest() == json.loads(bundle["manifest"])["artifact_digest"]
    if release:
        integrity = hashlib.sha256(json.dumps(bundle, separators=(",", ":")).encode()).digest()
        bundle["builtinIntegrity"] = "sha256-" + b64encode(integrity).decode()
    return bundle


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, default=ROOT / "dist")
    parser.add_argument("--executable")
    parser.add_argument("--consent-host", type=Path, help="official static application.js with homeFileReadGate")
    args = parser.parse_args()
    bundle = bundle_from(args.dist, "books", release=bool(args.consent_host))
    files_bundle = bundle_from(args.dist, "file-manager", release=bool(args.consent_host))
    with sync_playwright() as pw, pw.chromium.launch(executable_path=args.executable) as browser:
        for backend in ("OPFS", "IndexedDB"):
            if args.consent_host:
                source = args.consent_host.read_text(encoding="utf-8")
                start = source.index("const LOCAL_DOCUMENT_LIMIT")
                end = source.index("const epubUnavailable", start)
                gate = source[start:end].replace("export function homeFileReadGate", "function homeFileReadGate")
                consent = "() => {\n" + gate + "\nwindow.bindHomeFileRead = homeFileReadGate(new AbortController().signal);\n}"
                exercise_consent(browser, bundle, files_bundle, backend, consent)
            else:
                RECEIPT["exercise_import_formats"](browser, bundle, backend)
                exercise_ungranted_home_read(browser, bundle, files_bundle, backend)


if __name__ == "__main__":
    main()
