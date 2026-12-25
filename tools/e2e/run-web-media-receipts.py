"""Verify actual Images and Books exports in an isolated production Web profile."""
import argparse
from copy import deepcopy
import hashlib
from io import BytesIO
import json
from pathlib import Path
import runpy
import shutil
import tempfile

from PIL import Image
from playwright.sync_api import sync_playwright

product = runpy.run_path(str(Path(__file__).with_name("run-web-product.py")))

# Only the disposable test profile is modified. No production control endpoint.
HOME = """async ({file, data, indexes}) => {
  const {openLibrary} = await import("/cavetto-foundation.js");
  const library = await openLibrary();
  try {
    if (!file) {
      const result = {};
      for (const key of ["images.json", "books.json"]) {
        if (indexes) await library.store(key, indexes[key]);
        result[key] = await library.read(key);
      }
      return result;
    }
    if (data !== undefined) {
      if (library.backend === "OPFS") {
        let dir = await navigator.storage.getDirectory();
        const parts = file.split("/");
        for (const part of ["cavetto-foundation", "home", ...parts.slice(0, -1)]) {
          dir = await dir.getDirectoryHandle(part);
        }
        await dir.removeEntry(parts.at(-1));
      } else {
        await new Promise((resolve, reject) => {
          const request = indexedDB.open("cavetto-foundation");
          request.onerror = () => reject(request.error);
          request.onsuccess = () => {
            const db = request.result;
            const tx = db.transaction("files", "readwrite");
            tx.objectStore("files").delete(file);
            tx.oncomplete = () => resolve();
            tx.onabort = () => reject(tx.error);
            db.close();
          };
        });
      }
      if (data !== null) await library.writeHome(file, new Uint8Array(data));
    }
    const entries = await library.scanHome(["png", "md"], 48 * 1024 * 1024);
    const bytes = entries.includes(file) ? Array.from(new Uint8Array(await library.readHome(file, 4096))) : null;
    return {backend:library.backend, bytes};
  } finally { library.close?.(); }
}"""


# Fault injection at the storage boundary. The browser commits different
# bytes of the same length, without modifying Cavetto or its read methods.
CORRUPT = """({backend, file}) => {
  function flip(bytes) {
    const changed = new Uint8Array(bytes).slice();
    changed[0] ^= 1;
    return changed;
  }
  if (backend === "OPFS") {
    const proto = FileSystemFileHandle.prototype;
    const create = proto.createWritable;
    proto.createWritable = async function(...args) {
      const stream = await create.apply(this, args);
      if (this.name === file.split("/").at(-1)) {
        proto.createWritable = create;
        const write = stream.write.bind(stream);
        stream.write = bytes => write(flip(bytes));
      }
      return stream;
    };
  } else {
    const proto = IDBObjectStore.prototype;
    const add = proto.add;
    proto.add = function(bytes, key) {
      if (this.name === "files" && key === file) {
        proto.add = add;
        return add.call(this, flip(bytes), key);
      }
      return add.call(this, bytes, key);
    };
  }
}"""


def exercise(pw, executable, profile, site, storage, out):
    out.mkdir(parents=True)
    report = dict(storage=storage, steps=[], errors=[])
    page = snapshot = None

    def launch(offline):
        nonlocal page
        context = pw.chromium.launch_persistent_context(profile, executable_path=executable,
            viewport={"width": 1280, "height": 1080}, offline=offline)
        report["browser"] = context.browser.version
        page = context.new_page()
        for other in context.pages:
            if other != page:
                other.close()
        if storage == "IndexedDB":
            page.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
        page.on("pageerror", lambda err: report["errors"].append(str(err)))
        response = page.goto(origin)
        if offline:
            assert response.from_service_worker
        ready()

    def node(key, text="", after=0):
        result = page.wait_for_function(product["LOOKUP"], timeout=9000,
                                        arg=dict(snapshot=snapshot, id=key, text=text, after=after))
        try:
            return result.json_value()
        finally:
            result.dispose()

    def ready():
        nonlocal snapshot
        page.wait_for_function("() => startup.hidden || !retry.hidden", timeout=60000)
        assert page.is_hidden("#startup"), page.inner_text("#status")
        snapshot = page.evaluate_handle(
            "async () => (await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")
        node("home")
        assert len(page.workers) == 8

    def click(key, dest, text="", file=None):
        start = node(key)
        box = start["bounds"]
        point = [box["x"] + box["width"] / 2, box["y"] + box["height"] / 2]
        assert page.evaluate("([x,y]) => document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')", point)
        if file:
            with page.expect_file_chooser() as chooser:
                page.mouse.click(*point)
            chooser.value.set_files(file)
        else:
            page.mouse.click(*point)
        result = node(dest, text, start["revision"])
        assert result["frame"] > start["frame"]
        report["steps"].append(dict(click=key, target=dest, result=result))
        return result

    def home(file, **options):
        result = page.evaluate(HOME, dict(file=file, **options))
        assert result["backend"] == storage
        return result["bytes"]

    def export(kind):
        result = click(kind + "-export", kind + "-receipt", "Saved to")
        receipt = json.loads(result["value"])
        assert receipt["status"] == "saved"
        data = bytes(home(receipt["file"]))
        assert len(data) == receipt["bytes"] and hashlib.sha256(data).hexdigest() == receipt["sha256"]
        return receipt["file"], data

    def unconfirmed(kind, result):
        assert json.loads(result["value"]) == {"status": "unknown"}, result
        assert "Check Files" in result["name"] and "Saved" not in result["name"]
        assert node(kind + "-status")["name"] == "Export unconfirmed."

    def reopen(label, saved=False):
        before = page.evaluate(HOME, {})
        page.close()
        page.context.close()
        launch(True)
        for kind in ("image", "book"):
            result = click("nav-" + kind + "s", kind + "-receipt")
            if saved:
                assert "Saved to" in result["name"]
                assert json.loads(result["value"]) == before[kind + "s.json"]["receipt"]
            else:
                unconfirmed(kind, result)
            node("image-preview" if kind == "image" else "book-excerpt-text")
        assert page.evaluate(HOME, {}) == before
        assert len(page.workers) == 8
        report["steps"].append(label)
        print(storage, label, flush=True)

    requests = []
    with product["serve"](site, requests) as origin:
        try:
            launch(False)
            png = BytesIO()
            Image.new("RGB", (5, 3), "red").save(png, "PNG")
            click("nav-files", "files-import")
            click("files-import", "files-import-status", "Imported",
                  dict(name="Red.png", mimeType="image/png", buffer=png.getvalue()))
            click("nav-images", "image-candidate", "Red.png")
            click("image-import", "image-name", "Red.png")
            click("image-rotate", "image-status", "Image updated")
            image, pixels = export("image")
            assert Image.open(BytesIO(pixels)).size == (3, 5)
            click("nav-files", "files-import")
            click("files-import", "files-import-status", "Pages.txt",
                  dict(name="Pages.txt", mimeType="text/plain", buffer=b"One\nTwo"))
            click("nav-books", "book-candidate", "Pages.txt")
            click("book-import", "book-passage", "One")
            click("book-excerpt", "book-excerpts", "1")
            book, text = export("book")
            assert text.startswith(b"One\n\n")
            # Real storage conflict: preserve the pre-existing different bytes,
            # expose only the Home-relative destination, and keep the index intact.
            for kind, file, data in (("image", image, pixels), ("book", book, text)):
                prior = page.evaluate(HOME, {})
                changed = [data[0] ^ 1, *data[1:]]
                assert home(file, data=changed) == changed
                click("nav-images" if kind == "image" else "nav-books",
                      "image-preview" if kind == "image" else "book-excerpt-text")
                result = click(kind + "-export", kind + "-receipt")
                receipt = json.loads(result["value"])
                assert receipt["status"] == "conflict" and receipt["file"] == file
                assert file in result["name"]
                assert home(file) == changed
                assert home(file, data=list(data)) == list(data)
                page.evaluate(HOME, dict(indexes=prior))
                report["steps"].append(dict(conflict=kind, file=file, unchanged=True))
            page.evaluate("async () => !!await navigator.serviceWorker.ready")
            reopen("valid exports", saved=True)
            original = page.evaluate(HOME, {})
            swapped = dict(original)
            for name, other in (("images", "books"), ("books", "images")):
                swapped[name + ".json"] = dict(original[name + ".json"], receipt=original[other + ".json"]["receipt"])
            page.evaluate(HOME, dict(indexes=swapped))
            reopen("cross-folder receipts rejected")
            sizes = deepcopy(original)
            sizes["images.json"]["receipt"]["bytes"] += 1
            sizes["books.json"]["receipt"]["bytes"] -= 1
            page.evaluate(HOME, dict(indexes=sizes))
            reopen("wrong sizes with correct paths and digests")
            malformed = deepcopy(original)
            malformed["images.json"]["receipt"] = "saved"
            malformed["books.json"]["receipt"]["sha256"] = "bad"
            page.evaluate(HOME, dict(indexes=malformed))
            reopen("invalid receipts leave both libraries usable")
            page.evaluate(HOME, dict(indexes=original))
            assert home(image) == list(pixels) and home(book) == list(text)
            assert home(image, data=None) is None
            changed = list(b"X" + text[1:])
            assert home(book, data=changed) == changed
            reopen("missing PNG and same-length replacement Markdown")
            assert home(image) is None and home(book) == changed
            click("book-export", "book-status", "Already exists")
            assert home(book) == changed
            assert home(book, data=None) is None
            for kind, file, data in (("book", book, text), ("image", image, pixels)):
                if kind == "image":
                    click("nav-images", "image-preview")
                page.evaluate(CORRUPT, dict(backend=storage, file=file))
                unconfirmed(kind, click(kind + "-export", kind + "-receipt", "Check Files"))
                assert home(file) == [data[0] ^ 1, *data[1:]]
            reopen("committed writes differ from source")
            assert home(image) == [pixels[0] ^ 1, *pixels[1:]]
            assert home(book) == [text[0] ^ 1, *text[1:]]
            click("book-page-next", "book-passage", "Two")
            click("nav-images", "image-preview")
            click("image-favorite", "image-favorite", "Unfavorite")
            assert len(page.workers) == 8
            assert not report["errors"] and not any(path.startswith("/bridge") for path in requests)
            report["passed"] = True
        finally:
            if not report.get("passed") and page and not page.is_closed():
                page.screenshot(path=out / "failure.png")
            (out / "report.json").write_text(json.dumps(report, indent=2))
            if page and not page.is_closed():
                page.context.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--site", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--storage", choices=["OPFS", "IndexedDB"])
    parser.add_argument("--executable", default=shutil.which("chromium"))
    args = parser.parse_args()
    with sync_playwright() as pw:
        for backend in ([args.storage] if args.storage else ["OPFS", "IndexedDB"]):
            with tempfile.TemporaryDirectory() as root:
                exercise(pw, args.executable, root, args.site.resolve(), backend, args.out / backend)
            print(backend, "passed")
