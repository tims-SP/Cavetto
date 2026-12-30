#!/usr/bin/env python3
"""Recheck the latest Files receipt independently of Activity history (FTR-ECO-002/003)."""
import argparse
import hashlib
import importlib
import json
from pathlib import Path
import shutil
import tempfile

from playwright.sync_api import sync_playwright

product = importlib.import_module("run-web-product")
pair = importlib.import_module("run-web-article-pair")
REPLACEMENT = product.EXPORT.replace(b"river", b"creek")
SAVED = {"status": "saved", "file": pair.FILE, "sha256": pair.SHA, "bytes": len(product.EXPORT)}

# A separate static document edits only the exported file in a disposable profile.
# Read the actual journal and bytes without invoking application code or creating folders.
STORAGE = """async ([path, change, replacement]) => {
  const name = "cavetto-foundation";
  const journal = "sandboxes/file-manager/business/last-save.json";
  if (navigator.storage.getDirectory) {
    const root = await (await navigator.storage.getDirectory()).getDirectoryHandle(name);
    let dir = root;
    for (const part of journal.split("/").slice(0,-1)) dir = await dir.getDirectoryHandle(part);
    const record = JSON.parse(await (await (await dir.getFileHandle("last-save.json")).getFile()).text());
    const [folder, file] = path.split("/");
    dir = await (await root.getDirectoryHandle("home")).getDirectoryHandle(folder);
    if (change === "delete") await dir.removeEntry(file);
    if (change === "replace") {
      const writer = await (await dir.getFileHandle(file)).createWritable();
      await writer.write(new Uint8Array(replacement));
      await writer.close();
    }
    const names = [];
    for await (const entry of dir.keys()) names.push(entry);
    const data = names.includes(file) ? await (await (await dir.getFileHandle(file)).getFile()).arrayBuffer() : null;
    return {record, names, data:data && Array.from(new Uint8Array(data))};
  }
  const db = await new Promise((resolve, reject) => {
    const req = indexedDB.open(name);
    req.onupgradeneeded = () => req.transaction.abort();
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
  try {
    return await new Promise((resolve, reject) => {
      const tx = db.transaction(["files","state"], change ? "readwrite" : "readonly");
      const files = tx.objectStore("files");
      if (change === "delete") files.delete(path);
      if (change === "replace") files.put(new Uint8Array(replacement).buffer, path);
      const content = files.get(path), names = files.getAllKeys(), record = tx.objectStore("state").get(journal);
      tx.onabort = () => reject(tx.error);
      tx.oncomplete = () => resolve({record:record.result, names:names.result,
        data:content.result === undefined ? null : Array.from(new Uint8Array(content.result))});
    });
  } finally { db.close(); }
}"""


def storage(page, change=None):
    tab = page.context.new_page()
    try:
        response = tab.goto(page.url + "welcome.xml")
        assert response.ok and not tab.workers
        return tab.evaluate(STORAGE, [pair.FILE, change, list(REPLACEMENT)])
    finally:
        tab.close()
        page.bring_to_front()


def save(view, report):
    click = view.click
    click("nav-reader", "article-title")
    click("reader-source-menu", "reader-open-feed")
    click("reader-open-feed", "reader-feed-status", "Local feed saved",
          files={"name": "local.xml", "mimeType": "application/xml", "buffer": product.RSS})
    click("reader-source-menu", "article-title", "Spring")
    click("article-next", "article-title", "Autumn")
    click("collect", "board-title", "Autumn")
    click("save-as", "picker-title", "Autumn")
    click("save-documents", "file-receipt-toggle")
    assert json.loads(view.node("file-receipt")[0]["value"]) == SAVED
    report["before"] = click("nav-activity", "activity-result", f"Saved · {SAVED['bytes']} bytes")
    view.node("activity-count", "1 task")
    assert json.loads(click("activity-open-files", "file-receipt")["value"]) == SAVED
    click("nav-board", "board-title", "Autumn")


def inspect(view, out, phase, expected, report):
    result = view.click("nav-activity", "activity-result")
    page = view.page
    view.node("activity-count", "1 task")
    # Select the actual historical row. The independent latest receipt
    # must keep its current status even when the task originally succeeded.
    labels = view.snapshot_fn.evaluate("""snapshot => {
      const pending = [JSON.parse(snapshot(true)).gcp.root], labels = [];
      while (pending.length) {
        const {id, name, bounds, children} = pending.pop();
        if (bounds && name) labels.push({id,name,bounds});
        pending.push(...children || []);
      }
      return labels;
    }""")
    # The label is passive. Hit it independently before selecting the row,
    # deriving the expected button from the painted task, not vice versa.
    label, = [item for item in labels if item["name"].startswith("Save · ")]
    row = label["name"].removeprefix("Save · ")
    assert len(row) == 8 and row.startswith("h") and row.isascii() and row.isalnum()
    bounds = label["bounds"]
    canvas = page.locator("canvas[data-rune-canvas]").bounding_box()
    point = [canvas["x"] + bounds["x"] + bounds["width"] / 2,
             canvas["y"] + bounds["y"] + bounds["height"] / 2]
    assert page.evaluate("([x,y]) => document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')", point)
    page.mouse.click(*point)
    after_label = view.node("activity-result")[0]
    control, = [item for item in labels if str(item.get("id", "")).startswith("activity-follow-")]
    assert control["id"] == "activity-follow-" + row and control["name"] == "Select"
    assert view.node(control["id"])[0]["name"] == "Select"
    selection = view.click(control["id"], "activity-watch-selected", f"Selected · {row} ·")
    select_point = report["clicks"][-1]["point"]
    page.screenshot(path=out / f"{phase}-activity.png")
    after = view.node("activity-result")[0]
    receipt = view.click("activity-open-files", "file-receipt")
    page.screenshot(path=out / f"{phase}-files.png")
    observed = json.loads(receipt["value"])
    report[phase] = {"activity": result, "rowClick": point, "afterLabel": after_label,
                     "selectClick": select_point, "selection": selection, "afterClick": after,
                     "labels": [item["name"] for item in labels],
                     "files": receipt, "receipt": observed, "status": view.node("shell-status")[0]["name"]}
    # Preserve both observations even if the first one is stale. Do not
    # discard the offline recovery evidence by stopping at a live mismatch.
    errors = report["failures"]
    if expected != SAVED and report[phase]["status"].startswith("Saved."):
        errors.append(f"{phase}: stale Shell success")
    if phase == "live" and not any(item["name"] == "Saved" for item in labels):
        errors.append("live: historical task lost its saved result")
    latest = "Check Files" if expected != SAVED else f"Saved · {SAVED['bytes']} bytes"
    readings = [item["name"] for item in (result, after_label, after)]
    if any(name != latest for name in readings):
        errors.append(f"{phase}: expected {latest}, saw {' / '.join(readings)}")
    if observed != expected or (expected != SAVED and "unconfirmed" not in receipt["name"]):
        errors.append(f"{phase}: unexpected Files receipt {observed}")


def exercise(pw, args, backend, change, out):
    report = {"clicks": [], "failures": [], "errors": [], "storage": backend, "change": change,
              "site": hashlib.sha256((args.site / "offline.js").read_bytes()).hexdigest()}
    expected = SAVED if change == "unchanged" else {"status": "unknown"}
    requests = []
    with tempfile.TemporaryDirectory() as profile:
        def session(offline, baseline=None):
            context = pw.chromium.launch_persistent_context(
                profile, executable_path=args.executable, offline=offline, viewport={"width": 1152, "height": 1040})
            report["browser"] = context.browser.version
            if backend == "IndexedDB":
                context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
            page = context.pages[0]
            page.on("pageerror", lambda e: report["errors"].append(str(e)))
            try:
                response = page.goto(origin, wait_until="domcontentloaded")
                assert response.ok and response.from_service_worker == offline
                page.wait_for_function("() => startup.hidden || !retry.hidden", timeout=70000)
                assert page.locator("#startup").is_hidden(), page.locator("#status").inner_text()
                assert page.evaluate("crossOriginIsolated && !document.querySelector('#cavetto-preview-hud')")
                view = pair.StaticCanvas(context, report)
                view.node("home")
                if not offline:
                    save(view, report)
                    page.wait_for_function("() => Boolean(navigator.serviceWorker.controller)", timeout=45000)
                    original = report["original"] = storage(page)
                    assert bytes(original["data"]) == product.EXPORT and original["record"]["result"] == SAVED
                    baseline = report["external"] = storage(page, change if change != "unchanged" else None)
                    assert baseline["record"] == original["record"]
                    if change == "delete":
                        assert baseline["data"] is None and not baseline["names"]
                    else:
                        assert len(REPLACEMENT) == len(product.EXPORT) and REPLACEMENT != product.EXPORT
                        assert bytes(baseline["data"]) == (REPLACEMENT if change == "replace" else product.EXPORT)
                inspect(view, out, "restart" if offline else "live", expected, report)
                view.node("file-storage", backend)
                current = storage(page)
                report["restartStorage" if offline else "liveStorage"] = current
                assert current == baseline, "Rechecking changed the journal or destination"
                assert not report["errors"], report["errors"]
                page.close()
                return baseline
            except Exception:
                page.screenshot(path=out / ("restart-error.png" if offline else "live-error.png"))
                raise
            finally:
                context.close()
                (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")

        with product.serve(args.site, requests) as origin:
            baseline = session(False)
        session(True, baseline)
    assert not any(path.startswith("/bridge") for path in requests)
    return report["failures"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--site", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--storage", choices=["OPFS", "IndexedDB"])
    parser.add_argument("--executable", default=shutil.which("chromium"))
    args = parser.parse_args()
    if not __debug__:
        parser.error("Run with assertions enabled")
    args.out.mkdir(parents=True)
    failures = {}
    with sync_playwright() as pw:
        for backend in ([args.storage] if args.storage else ["OPFS", "IndexedDB"]):
            for change in ("replace", "delete", "unchanged"):
                out = args.out / f"{backend}-{change}"
                out.mkdir()
                errors = exercise(pw, args, backend, change, out)
                print(out.name, errors or "PASS", flush=True)
                if errors:
                    failures[out.name] = errors
    assert not failures, failures


if __name__ == "__main__":
    main()
