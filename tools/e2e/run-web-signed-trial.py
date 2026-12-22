"""Verified Notes first frame, interrupted upgrade and offline selection recovery."""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import shutil
import tempfile
from urllib.parse import urlsplit

from playwright.sync_api import sync_playwright

import signed_notes

product = runpy.run_path(str(Path(__file__).with_name("run-web-product.py")))

RECORD = """async () => {
  let dir = await navigator.storage.getDirectory();
  for (const name of ["cavetto-foundation", "system", "packages", "org.example.notes"]) {
    dir = await dir.getDirectoryHandle(name);
  }
  const d = JSON.parse(await (await (await dir.getFileHandle("selection.json")).getFile()).text());
  return {state:d.state, highest:d.highest, active:d.active, publisher:d.publisher,
    candidate:d.candidate && {epoch:d.candidate.epoch, version:d.candidate.version}};
}"""


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def check_access(page, click, report):
    """Delay just the OPFS selection write after a real signed install."""
    click("nav-settings")
    click("settings-open-privacy")
    click("settings-private-storage")
    dialog = page.locator("#installed-app")
    confirm = dialog.locator("#installed-permission")
    cancel = dialog.locator("#installed-cancel")
    close = dialog.locator("#installed-close")
    status = dialog.locator("[role=status]")
    initial = page.evaluate(RECORD)
    report["changes"] = []
    def check_status(granted):
        report.setdefault("accessFrames", []).append(page.evaluate("""async () => {
          const {cavetto_web_snapshot} = await import("/pkg/cavetto_rune_web_host.js");
          const nodes = [JSON.parse(cavetto_web_snapshot(true)).gcp.root], labels = [];
          while (nodes.length) {
            const n = nodes.pop();
            if (n.bounds?.width && /storage|verify access|access/i.test(n.name)) labels.push(n.name);
            nodes.push(...(n.children || []));
          }
          return labels;
        }"""))
        page.wait_for_function("""async granted => {
          const {cavetto_web_snapshot} = await import("/pkg/cavetto_rune_web_host.js");
          const scene = JSON.parse(cavetto_web_snapshot(true)).gcp;
          const labels = [], nodes = [scene.root];
          while (nodes.length) {
            const node = nodes.pop();
            if (node.bounds?.width > 0) labels.push(node.name);
            nodes.push(...(node.children || []));
          }
          return granted ? labels.includes("Storage allowed") : labels.includes("Could not verify access. Close the app and try again.")
            && !labels.includes("Storage allowed");
        }""", arg=granted, timeout=8000)

    # Verify a live grant, then interrupt a refresh without changing any policy.
    click("access-storage-0")
    confirm.wait_for()
    assert confirm.inner_text() == "Block private storage"
    close.click()
    dialog.wait_for(state="hidden")
    check_status(True)
    page.evaluate("""() => {
      const proto = FileSystemFileHandle.prototype;
      const read = proto.getFile;
      proto.getFile = function(...args) {
        if (this.name === "selection.json") {
          proto.getFile = read;
          throw new DOMException("Read blocked", "NotReadableError");
        }
        return read.apply(this, args);
      };
    }""")
    click("access-storage-0")
    status.filter(has_text="Could not verify access").wait_for()
    assert confirm.is_hidden() and cancel.is_hidden()
    close.click()
    dialog.wait_for(state="hidden")
    check_status(False)
    page.wait_for_function("() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))))")
    check_status(False)
    assert page.evaluate(RECORD) == initial
    report["failedRefreshKeptPolicy"] = True
    for before, after, fail in (("granted", "denied", True), ("granted", "denied", False),
                                ("denied", "granted", False)):
        click("access-storage-0")
        confirm.wait_for()
        label = "Block" if before == "granted" else "Allow"
        assert confirm.inner_text() == label + " private storage"
        confirm.click()
        cancel.click()
        assert confirm.inner_text() == label + " private storage"
        assert page.evaluate(RECORD)["active"]["storage"] == before
        # A one-shot barrier on the browser API, with no changes to product code.
        gate = page.evaluate_handle("""() => {
          const proto = FileSystemFileHandle.prototype;
          const create = proto.createWritable;
          const entered = Promise.withResolvers(), resume = Promise.withResolvers();
          proto.createWritable = async function(...args) {
            if (this.name === "selection.json") {
              proto.createWritable = create;
              entered.resolve();
              if (await resume.promise) throw new DOMException("Test write failure", "QuotaExceededError");
            }
            return create.apply(this, args);
          };
          return {entered:entered.promise, resume:resume.resolve};
        }""")
        confirm.click()
        confirm.click()
        gate.evaluate("gate => Promise.race([gate.entered, new Promise((_, reject) => "
                      "setTimeout(() => reject(Error('No selection write')), 5000))])")
        try:
            page.keyboard.press("Escape")
            assert dialog.is_visible() and close.is_disabled()
            assert cancel.is_hidden() and confirm.is_hidden()
            pending = status.inner_text()
            assert label + "ing private storage…" in pending
            # A click already queued when the confirmation was accepted must
            # not bring the previous controls or the previous grant back.
            cancel.dispatch_event("click")
            assert cancel.is_hidden() and confirm.is_hidden() and status.inner_text() == pending
            assert page.evaluate(RECORD)["active"]["storage"] == before
        finally:
            gate.evaluate("(gate, fail) => gate.resume(fail)", fail)
            gate.dispose()
        if fail:
            status.filter(has_text="Could not confirm the change").wait_for()
            assert close.is_enabled() and cancel.is_hidden() and confirm.is_hidden()
            close.click()
        dialog.wait_for(state="hidden")
        result = page.evaluate(RECORD)
        expected = before if fail else after
        assert result == {**initial, "active": {**initial["active"], "storage": expected}}
        report["changes"].append(dict(before=before, pending=pending, failed=fail, stored=expected))


def run(args, pw, profile, origin, mode, report):
    offline = mode != "install"
    with pw.chromium.launch_persistent_context(profile, executable_path=args.executable,
            offline=offline, viewport={"width":1170, "height":960}) as context:
        page = context.new_page()
        for tab in context.pages:
            if tab != page:
                tab.close()
        report["browser"] = context.browser.version
        page.on("pageerror", lambda error: report["errors"].append(str(error)))
        page.on("worker", lambda worker: report["workers"].append(urlsplit(worker.url).path))
        response = page.goto(origin, wait_until="domcontentloaded")
        assert response.ok and response.from_service_worker == offline
        page.wait_for_function("() => startup.hidden || !retry.hidden", timeout=60000)
        assert page.is_hidden("#startup") and not page.locator("#cavetto-preview-hud").count()
        page.wait_for_function("() => !!navigator.serviceWorker.controller")
        snapshot = page.evaluate_handle("async () => (await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")
        original = set(page.workers)
        assert len(original) == 8

        def node(key, text=""):
            handle = page.wait_for_function(product["LOOKUP"], arg=dict(snapshot=snapshot, id=key, text=text, after=0))
            try:
                return handle.json_value()
            finally:
                handle.dispose()

        def click(key):
            b = node(key)["bounds"]
            xy = [b["x"] + b["width"]/2, b["y"] + b["height"]/2]
            assert page.evaluate("([x,y]) => document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')", xy)
            page.evaluate("() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))")
            page.mouse.click(*xy)

        def check(label, version, highest, state="stable"):
            item = page.evaluate(RECORD)
            report[label] = item
            assert item["publisher"] == sha(args.public)
            assert (item["state"], item["highest"]) == (state, highest)
            active = item["active"]
            assert active["version"] == version and active["digest"] == sha(args.first if version == 1 else args.update)
            assert min(active[k] for k in ("frame", "epoch", "revision")) > 0
            assert (item["candidate"] is None) == (state == "stable")
            return active

        def select(version, interrupt=False):
            click("apps-manage")
            package = args.first if version == 1 else args.update
            for selector, path in [("#package-file", package), ("#package-key", args.public)]:
                with page.expect_file_chooser() as picker:
                    page.locator(selector).click()
                picker.value.set_files(path)
            page.locator("#package-approve").wait_for(timeout=20000)
            fields = page.locator("#package-review dd").all_text_contents()
            assert fields[1:] == ["org.example.notes", str(version), sha(args.public), sha(package), "storage.app"]
            page.screenshot(path=args.out / f"consent-{mode}-{version}.png")
            with page.expect_worker(predicate=lambda w: w.url.endswith("/cavetto-spidermonkey-worker.js")):
                page.locator("#package-approve").click()
            if interrupt:
                prior = check("interrupted", 1, 3, "activating")
                assert prior == report["first"]["active"] and len(page.workers) == 9
                candidate = report["interrupted"]["candidate"]
                assert candidate["version"] == 3 and candidate["epoch"] != prior["epoch"]
                return
            page.locator("#package-review [role=status]").filter(has_text="Installed.").wait_for(timeout=35000)
            active = check("first" if version == 1 else "updated", version, version)
            for tick in range(400):
                if set(page.workers) == original:
                    break
                page.wait_for_timeout(25)
            report[f"workers{version}"] = dict(waitedMs=tick*25, remaining=len(page.workers),
                lost=[w.url for w in original - set(page.workers)],
                extra=[w.url for w in set(page.workers) - original])
            assert set(page.workers) == original, report[f"workers{version}"]
            frame = page.locator("#package-review iframe").element_handle().content_frame()
            data = frame.evaluate("async () => JSON.parse((await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot(true))")
            assert data["generation"] == active["epoch"] and data["sceneRevision"] == active["revision"]
            assert data["frameSeq"] >= active["frame"] and data["nodeCount"] > 0
            controls = {}
            stack = [data["gcp"]["root"]]
            while stack:
                current = stack.pop()
                if current.get("bounds") and current.get("name"):
                    controls[current["id"]] = current["name"]
                stack.extend(current.get("children", []))
            assert f"Notebook release {version}" in controls.values() and "note-input" in controls
            report[f"frame{version}"] = dict(controls=controls, frame=data["frameSeq"], nodes=data["nodeCount"])
            page.screenshot(path=args.out / f"painted-{version}.png")
            page.locator("#package-close").click()
            node("apps-info-0")

        try:
            click("nav-apps")
            if mode == "install":
                select(1)
                if args.access_only:
                    check_access(page, click, report)
                    assert set(page.workers) == original
                    return
                select(3, interrupt=True)
            elif mode == "recover":
                assert check("recovered", 1, 3) == report["first"]["active"]
                node("apps-info-0")
                page.screenshot(path=args.out / "offline-recovery.png")
                select(3)
                assert report["updated"]["active"]["epoch"] != report["interrupted"]["candidate"]["epoch"]
            else:
                assert check("reopened", 3, 3) == report["updated"]["active"]
                node("apps-info-0")
                click("nav-home")
                node("home")
                click("nav-reader")
                node("article-title", "Save a story")
                assert set(page.workers) == original
                page.screenshot(path=args.out / "reader.png")
        except Exception:
            page.screenshot(path=args.out / f"failure-{mode}.png")
            raise
        page.close()


def main():
    if not __debug__:
        raise RuntimeError("Enable Python assertions")
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("site", "out"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--update", type=Path)
    parser.add_argument("--executable", default=shutil.which("chromium"))
    parser.add_argument("--access-only", action="store_true", help="Exercise storage changes after v1 install")
    signed_notes.arguments(parser)
    args = parser.parse_args()
    signed_notes.verified(parser, args, upgrade=not args.access_only)
    args.out.mkdir(parents=True)
    report = dict(errors=[], workers=[], requests=[], reviewSHA256=sha(args.site / "package-review.js"))
    try:
        with tempfile.TemporaryDirectory() as profile, sync_playwright() as pw:
            with product["serve"](args.site, report["requests"]) as origin:
                run(args, pw, profile, origin, "install", report)
            if not args.access_only:
                run(args, pw, profile, origin, "recover", report)
                run(args, pw, profile, origin, "reopen", report)
        assert not report["errors"] and not any(r.startswith("/bridge") for r in report["requests"])
        report["passed"] = True
    finally:
        (args.out / "trial.json").write_text(json.dumps(report, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
