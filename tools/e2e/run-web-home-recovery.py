#!/usr/bin/env python3
"""Recover a damaged Home layout on a packaged Web site across Chromium restarts."""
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

# Only damage disposable storage. IndexedDB holds structured values, not JSON files.
INVENTORY = """async damage => {
  const current = "home.json", backup = "home.previous.json";
  if (navigator.storage.getDirectory) {
    let dir = await navigator.storage.getDirectory();
    for (const part of ["cavetto-foundation", "sandboxes", "home", "business"])
      dir = await dir.getDirectoryHandle(part);
    const file = await dir.getFileHandle(current);
    if (damage) {
      const writer = await file.createWritable({keepExistingData:true});
      await writer.truncate(12);
      await writer.close();
    }
    const previous = await dir.getFileHandle(backup);
    return [await (await file.getFile()).text(), await (await previous.getFile()).text()];
  }
  const library = await (await import("/cavetto-foundation.js")).openLibrary();
  try {
    if (damage) await library.store(current, '{"version":1');
    return [JSON.stringify(await library.read(current)), JSON.stringify(await library.read(backup))];
  } finally { library.close(); }
}"""

# Observe Home writes from navigation. Abort only the first attempted repair,
# after the write was staged but before the browser commits it.
PROBE = """(() => {
  const probe = window.homeProbe = {writes:[], aborted:0};
  function abort(name) {
    if (name === "home.json" || name === "home.previous.json") probe.writes.push(name);
    if (name !== "home.json" || !probe.armed) return false;
    probe.armed = false;
    probe.aborted++;
    return true;
  }
  const create = FileSystemFileHandle.prototype.createWritable;
  FileSystemFileHandle.prototype.createWritable = async function(...args) {
    const stream = await create.apply(this, args);
    if (abort(this.name)) stream.close = async () => {
      await stream.abort();
      throw new DOMException("Home write interrupted", "AbortError");
    };
    return stream;
  };
  const put = IDBObjectStore.prototype.put;
  IDBObjectStore.prototype.put = function(value, key) {
    const req = put.apply(this, arguments);
    if (abort(String(key).split("/").pop())) this.transaction.abort();
    return req;
  };
})();"""


def check(pw, args, origin, backend, profile):
    out = args.out / backend
    out.mkdir()
    report = {"backend": backend, "clicks": [], "checks": {},
              "sha256": hashlib.sha256((args.site / "cavetto-foundation.js").read_bytes()).hexdigest()}
    for phase in ("save", "interrupt", "repair", "reopen"):
        context = pw.chromium.launch_persistent_context(
            profile, executable_path=args.executable, viewport={"width": 1440, "height": 1120})
        report["browser"] = context.browser.version
        if backend == "IndexedDB":
            context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
        context.add_init_script(PROBE)
        page = context.pages[0]
        try:
            page.goto(origin)
            page.wait_for_function("() => startup.hidden || !retry.hidden", timeout=70000)
            assert page.is_hidden("#startup"), page.inner_text("#status")
            view = StaticCanvas(context, report)
            count, _ = view.node("home-count")

            def visible(name):
                return page.evaluate(product.LOOKUP, {"snapshot": view.snapshot_fn, "id": name,
                                                      "text": "", "after": 0})

            record = report["checks"][phase] = {"count": count, "notice": visible("home-notice")}
            assert not page.evaluate("homeProbe.writes")
            if phase == "save":
                assert not record["notice"] and "2 of 2" in count["name"]
                view.click("home-edit", "home-add-news")
                view.click("home-add-news", "home-count", "3 of 3")
                view.click("home-add-files", "home-count", "4 of 4")
                current, backup = page.evaluate(INVENTORY, False)
                assert len(json.loads(current)["placements"]) == 4
                assert len(json.loads(backup)["placements"]) == 3
                record["backupSHA256"] = hashlib.sha256(backup.encode()).hexdigest()
                damaged = page.evaluate(INVENTORY, True)
                assert damaged[1] == backup and damaged[0] != current
                if backend == "OPFS":
                    assert damaged[0] == current[:12]
                page.wait_for_function("() => Boolean(navigator.serviceWorker.controller)", timeout=45000)
                continue
            assert "3 of 3" in count["name"], record
            if phase == "reopen":
                assert not record["notice"] and not visible("home-status")
                assert page.evaluate(INVENTORY, False) == repaired
                record["placement"] = view.click("home-edit", "home-placement", "Files · Wide")
                continue
            assert "Showing the previous one" in record["notice"]["name"], record
            assert page.evaluate(INVENTORY, False) == damaged
            view.click("home-edit", "home-placement", "Files · Standard")
            if phase == "interrupt":
                # An aborted edit has no successful revision to wait for.
                rect = page.locator("canvas[data-rune-canvas]").bounding_box()
                bounds = view.node("home-resize")[0]["bounds"]
                page.evaluate("homeProbe.armed = true")
                page.mouse.click(rect["x"] + bounds["x"] + bounds["width"] / 2,
                                 rect["y"] + bounds["y"] + bounds["height"] / 2)
                page.locator("#notice span", has_text="The action could not finish").wait_for()
                assert page.evaluate("homeProbe.aborted") == 1
                assert page.evaluate(INVENTORY, False) == damaged and visible("home-notice")
                record["placement"] = view.node("home-placement", "Files · Standard")[0]
            else:
                record["placement"] = view.click("home-resize", "home-placement", "Files · Wide")
                view.node("home-status", "Home · Layout · resize")
                assert not visible("home-notice")
                repaired = page.evaluate(INVENTORY, False)
                expected = json.loads(backup)
                expected["placements"][0]["size"] = "Wide"
                assert json.loads(repaired[0]) == expected and repaired[1] == backup
            assert page.evaluate("homeProbe.writes") == ["home.json"]
        finally:
            report[phase] = page.evaluate("homeProbe")
            page.screenshot(path=out / (phase + ".png"))
            (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
            page.close()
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
            with tempfile.TemporaryDirectory() as profile:
                check(pw, args, origin, backend, profile)
                print(backend, "verified")
