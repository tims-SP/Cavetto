#!/usr/bin/env python3
"""FTR-ECO-002: Web Books export must negotiate independently of Scene metadata.

Build books.debug.js with node tools/build.mjs --target=books --profile=debug
in this checkout and separately at 4097cbe3 (before book_export_excerpt).
Pass the latter dist directory as --legacy-dist. Uses the receipt harness's
real foundation dispatcher and storage, not a Worker or Rune input test.
"""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import unittest

from playwright.sync_api import sync_playwright

COMPAT = runpy.run_path(str(Path(__file__).with_name("run-web-books-excerpt-compat.py")))
HOST = COMPAT["RECEIPT"]
ROOT = HOST["ROOT"]

# Keep both verified artifacts intact. At the frame boundary, model a renderer
# that omits custom data attributes. Observe attempts BEFORE an old VM throws.
FRAME = """
if (window !== top) {
  Object.defineProperty(window, "cavettoEmit", {
    set(emit) {
      window.emitBatch = raw => {
        const ops = JSON.parse(raw).filter(op =>
          !(op[0] === "attr" && op[2].startsWith("data-")));
        if (ops.some(op => op[0] === "attr" && op[2] === "id" && op[3] === "books"))
          parent.sawBooks = true;
        emit(JSON.stringify(ops));
      };
    },
    get() { return window.emitBatch; }
  });
}
"""

# Check the supplied app's public operation separately from the host click.
# The calibration uses only public data and is excluded from the click trace.
OBSERVE = """
() => {
  const app = window.frames[0];
  const receive = app.__cavettoReceive;
  const type = "book_export_excerpt";
  const value = {title:"", chapter:"", text:"Cavetto Books export probe",
                 passage:"1", revision:"0".repeat(64)};
  let supported;
  try {
    supported = JSON.parse(receive({type, value})).startsWith(value.text + "\\n");
  } catch (error) {
    if (error.message !== "Invalid message") throw error;
    supported = false;
  }
  window.attempts = [];
  app.__cavettoReceive = message => {
    if (message.type === type) attempts.push(structuredClone(message.value));
    return receive(message);
  };
  return supported;
}
"""


def library():
    fixture = json.loads((ROOT / "tests/fixtures/book-context.json").read_text(encoding="utf-8"))
    raw, revision = fixture["expectedRawRevision"], fixture["expectedContext"]
    book = dict(fixture["projection"], name=fixture["name"], id=raw[:16], revision=raw, context=revision)
    excerpt = dict(title=book["title"], chapter=book["chapters"][0][1], passage=2,
                   revision=revision, text=book["passages"][1])
    return dict(shelf=[book], current=book["id"], positions={book["id"]: 1}, bookmarks={},
                annotations={revision: {"1": {"highlight": True, "note": "private annotation canary"}}},
                excerpts=[excerpt], status="", receipt=None)


def open_books(context, backend, bundle, index):
    context.route("**/*", HOST["serve"])
    if backend == "IndexedDB":
        context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
    context.add_init_script(FRAME)
    page = context.new_page()
    page.goto(HOST["ORIGIN"])
    page.evaluate("""async index => {
      const {openLibrary} = await import('/cavetto-foundation.js');
      const library = await openLibrary();
      try { await library.store('books.json', index); }
      finally { library.close?.(); }
    }""", index)
    state = page.evaluate(HOST["OPEN"], dict(bundle=bundle, backend=backend, deny=""))
    return page, state


class PublicFormatter(unittest.TestCase):
    def test_export(self):
        for backend in ("OPFS", "IndexedDB"):
            for public, bundle in self.bundles.items():
                with self.subTest(backend=backend, public=public), self.browser.new_context() as context:
                    self.check_export(context, backend, public, bundle)

    def check_export(self, context, backend, public, bundle):
        index = library()
        page, state = open_books(context, backend, bundle, index)
        self.assertTrue(page.evaluate("window.sawBooks"))
        self.assertEqual(state["current"]["annotation"]["note"], "private annotation canary")
        self.assertIs(page.evaluate(OBSERVE), public)
        self.assertEqual(page.evaluate("audit.bookExports"), [])
        row = index["excerpts"][0]
        snapshot = dict(row, passage=str(row["passage"]))
        text = (f'{row["text"]}\n\n— {row["title"]} · {row["chapter"]} · passage {row["passage"]}'
                f' · SHA-256 {row["revision"]}\n')
        data = text.encode()
        digest = hashlib.sha256(data).hexdigest()
        path = f"Documents/books/excerpt-{digest[:12]}.md"
        page.evaluate("click('book-export')")
        result = page.evaluate("""async path => ({
          attempts, replies:audit.bookExports, receipt:booksState.receipt,
          saved:await lib.read('books.json'), bytes:[...new Uint8Array(await lib.readHome(path))]
        })""", path)
        self.assertEqual(result["receipt"], dict(status="saved", file=path, bytes=len(data), sha256=digest))
        self.assertEqual(result["saved"]["receipt"], result["receipt"])
        self.assertEqual(bytes(result["bytes"]), data)
        for field in ("annotations", "excerpts"):
            self.assertEqual(result["saved"][field], index[field])

        # An unavailable operation may see a public probe, never the quotation.
        probe = dict(title="", chapter="", passage="1", revision="0" * 64, text="Cavetto Books export probe")
        attempts = [value for value in result["attempts"] if value != probe]
        self.assertEqual(attempts, [snapshot] if public else [],
                         "Wrong formatter call after a verified file and receipt")
        replies = [reply for reply in result["replies"] if reply["snapshot"] != probe]
        self.assertEqual(replies, [dict(snapshot=snapshot, text=text)] if public else [])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, default=ROOT / "dist")
    parser.add_argument("--legacy-dist", type=Path, required=True)
    parser.add_argument("--executable")
    args = parser.parse_args()
    PublicFormatter.bundles = {False: COMPAT["bundle_from"](args.legacy_dist),
                               True: COMPAT["bundle_from"](args.dist)}
    with sync_playwright() as pw, pw.chromium.launch(executable_path=args.executable) as browser:
        PublicFormatter.browser = browser
        unittest.main(argv=[__file__], verbosity=2)
