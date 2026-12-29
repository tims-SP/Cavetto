"""Export edited PNG copies through production Web and reopen the same profile offline."""
import argparse
import hashlib
from io import BytesIO
import json
from pathlib import Path
import runpy
import shutil
import tempfile

from PIL import Image
from playwright.sync_api import sync_playwright

fixtures = runpy.run_path(str(Path(__file__).with_name("run-web-media-receipts.py")))
product = fixtures["product"]

FILES = """async () => {
  const {openLibrary} = await import("/cavetto-foundation.js");
  const library = await openLibrary();
  try {
    const entries = {};
    for (const path of await library.scanHome(["png"], 48 * 1024 * 1024)) {
      entries[path] = Array.from(new Uint8Array(await library.readHome(path, 4096)));
    }
    return {backend:library.backend, entries};
  } finally { library.close?.(); }
}"""

INDEX = """async () => {
  const library = await (await import("/cavetto-foundation.js")).openLibrary();
  try { return await library.read("images.json", null); }
  finally { library.close?.(); }
}"""

# Fault only the disposable profile. Leave the PNG write and its verification
# intact, then refuse the index commit or a later read of the target.
DENY = """({backend, target, operation}) => {
  const opfs = backend === "OPFS";
  const read = operation === "read";
  const proto = opfs ? FileSystemFileHandle.prototype : IDBObjectStore.prototype;
  const method = opfs ? (read ? "getFile" : "createWritable") : (read ? "get" : "put");
  const original = proto[method];
  window.imageDenials = 0;
  proto[method] = function(...args) {
    const name = opfs ? this.name : String(args[read ? 0 : 1]).split("/").pop();
    if (name === target) {
      window.imageDenials++;
      throw new DOMException("Isolated storage refusal", "NotAllowedError");
    }
    return original.apply(this, args);
  };
}"""


def sha(data):
    return hashlib.sha256(data).hexdigest()


def exercise(pw, executable, profile, site, storage, out):
    out.mkdir(parents=True)
    report = dict(storage=storage, steps=[], errors=[])
    page = snapshot = None

    def node(key, text="", after=0):
        handle = page.wait_for_function(product["LOOKUP"], timeout=9000,
            arg=dict(snapshot=snapshot, id=key, text=text, after=after))
        try:
            return handle.json_value()
        finally:
            handle.dispose()

    def launch(offline, deny_read=None):
        nonlocal page, snapshot
        context = pw.chromium.launch_persistent_context(profile, executable_path=executable,
            viewport={"width": 1220, "height": 1020}, offline=offline)
        report["browser"] = context.browser.version
        page = context.new_page()
        for other in context.pages:
            if other != page:
                other.close()
        if storage == "IndexedDB":
            page.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
        if deny_read:
            fault = dict(backend=storage, target=Path(deny_read).name, operation="read")
            page.add_init_script(f"({DENY})({json.dumps(fault)})")
        page.on("pageerror", lambda err: report["errors"].append(str(err)))
        response = page.goto(origin)
        if offline:
            assert response.from_service_worker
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

        def import_png(name, data):
            click("nav-files", "files-import")
            click("files-import", "files-import-status", "Imported",
                  dict(name=name, mimeType="image/png", buffer=data))
            click("nav-images", "image-candidate", name)
            click("image-import", "image-name", name)

    def files():
        result = page.evaluate(FILES)
        assert result["backend"] == storage
        return {key: bytes(value) for key, value in result["entries"].items()}

    def copy_button():
        return page.evaluate("s => !!(" + product["LOOKUP"] + ")({snapshot:s,id:'image-export-copy',after:0})", snapshot)

    def check_png(receipt, contents, expected):
        data = contents[receipt["file"]]
        assert receipt["status"] == "saved" and receipt["sha256"] == sha(data) and receipt["bytes"] == len(data)
        with Image.open(BytesIO(data)) as decoded:
            assert decoded.format == "PNG" and decoded.size == expected.size
            assert decoded.convert("RGBA").tobytes() == expected.convert("RGBA").tobytes()

    def restart(deny_read=None):
        page.close()
        page.context.close()
        launch(True, deny_read)
        return click("nav-images", "image-receipt")

    requests = []
    with product["serve"](site, requests) as origin:
        try:
            launch(False)
            source = Image.new("RGB", (3, 2))
            source.putdata([(20 * n, 30 * n, 40 * n) for n in range(1, 7)])
            stream = BytesIO()
            source.save(stream, "PNG")
            original = stream.getvalue()
            # Return from a narrower list with the second image still selected.
            other = BytesIO()
            Image.new("RGB", (1, 1), "white").save(other, "PNG")
            import_png("Anchor.png", other.getvalue())
            import_png("Grid.png", original)
            click("image-favorite", "image-favorite", "Unfavorite")
            click("image-favorites", "image-favorites", "All images")
            click("image-favorites", "image-favorites", "Favorites")
            node("image-name", "Grid.png")
            first = json.loads(click("image-export", "image-receipt", "Saved to")["value"])
            old = files()
            assert first["file"] == "Documents/images/image-" + sha(original)[:16] + ".png"
            assert set(old) == {"Imports/Anchor.png", "Imports/Grid.png", first["file"]}
            assert old["Imports/Anchor.png"] == other.getvalue()
            assert old["Imports/Grid.png"] == original
            check_png(first, old, source)
            page.evaluate("async () => !!await navigator.serviceWorker.ready")
            assert json.loads(restart()["value"]) == first
            click("image-export", "image-status", "Already exists")
            assert not copy_button() and files() == old
            click("image-rotate", "image-status", "Image updated")
            click("image-brighter", "image-brightness", "15")
            click("image-export", "image-status", "Already exists")
            assert files() == old
            report["afterConflict"] = node("image-receipt")
            assert json.loads(report["afterConflict"]["value"])["status"] == "conflict"
            assert copy_button(), "No Save a copy action"
            node("image-export-copy", "Save a copy")
            click("image-darker", "image-brightness", "0")
            assert not copy_button() and files() == old
            click("image-brighter", "image-brightness", "15")
            click("image-export", "image-status", "Already exists")
            assert json.loads(restart()["value"])["status"] == "conflict"
            assert files() == old
            page.screenshot(path=out / "offer.png")
            copy = json.loads(click("image-export-copy", "image-receipt", "Saved to")["value"])
            path = copy["file"]
            assert path == "Documents/images/image-" + copy["sha256"][:16] + ".png"
            assert path not in old and not copy_button()
            edited = source.transpose(Image.Transpose.ROTATE_270).point(lambda channel: channel + 15)
            both = files()
            assert both == {**old, path: both[path]}
            check_png(copy, both, edited)
            listing = click("nav-files", "file-list", path)["name"]
            assert sorted(listing.splitlines()) == sorted(both)
            assert json.loads(restart()["value"]) == copy
            reopened = files()
            assert reopened == both
            check_png(first, reopened, source)
            check_png(copy, reopened, edited)
            report["reopened"] = {name: sha(data) for name, data in reopened.items()}
            click("image-export", "image-status", "Already exists")
            click("image-export-copy", "image-status", "Copy already saved")
            assert json.loads(node("image-receipt")["value"]) == copy and files() == both

            # Replace the copy in the isolated profile. Its short name cannot prove success.
            changed = bytes([both[path][0] ^ 1]) + both[path][1:]
            page.evaluate(fixtures["HOME"], dict(file=path, data=list(changed)))
            assert json.loads(restart()["value"]) == {"status": "unknown"}
            click("image-export", "image-status", "Already exists")
            click("image-export-copy", "image-status", "Already exists")
            assert json.loads(node("image-receipt")["value"])["status"] == "conflict"
            assert not copy_button() and files() == {**old, path: changed}

            # A committed write must be read back even when there was no conflict.
            page.evaluate(fixtures["HOME"], dict(file=path, data=None))
            click("image-export", "image-status", "Already exists")
            page.evaluate(fixtures["CORRUPT"], dict(backend=storage, file=path))
            click("image-export-copy", "image-status", "Export unconfirmed")
            assert json.loads(node("image-receipt")["value"]) == {"status": "unknown"}
            assert files() == {**old, path: changed}

            # A committed copy and a failed index write are independent.
            page.evaluate(fixtures["HOME"], dict(file=path, data=None))
            click("image-export", "image-status", "Already exists")
            index = page.evaluate(INDEX)
            assert index["receipt"]["status"] == "conflict"
            page.evaluate(DENY, dict(backend=storage, target="images.json", operation="write"))
            click("image-export-copy", "image-status", "Could not update the library index")
            assert page.evaluate("window.imageDenials") == 1 and files() == both
            assert page.evaluate(INDEX) == index
            recovered = dict(copy, status="recovered", warning="index_update_failed")
            assert json.loads(restart()["value"]) == recovered
            node("image-status", "Original export unconfirmed")
            assert not copy_button() and files() == both
            assert json.loads(restart(path)["value"]) == {"status": "unknown"}
            assert page.evaluate("window.imageDenials") > 0
            assert json.loads(restart()["value"]) == recovered and files() == both
            assert page.evaluate(INDEX) == index
            for data in (changed, changed[:-1], None):
                page.evaluate(fixtures["HOME"], dict(file=path, data=None if data is None else list(data)))
                assert json.loads(restart()["value"]) == {"status": "unknown"}
                assert page.evaluate(INDEX) == index
                assert files() == (old if data is None else {**old, path: data})
            report["recoveredCopy"] = recovered
            assert not report["errors"] and not any(path.startswith("/bridge") for path in requests)
            report["passed"] = True
        finally:
            if page and not page.is_closed():
                if not report.get("passed"):
                    page.screenshot(path=out / "failure.png")
                page.context.close()
            (out / "report.json").write_text(json.dumps(report, indent=2))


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
