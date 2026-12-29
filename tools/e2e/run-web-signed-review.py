#!/usr/bin/env python3
"""Exercise a signed SDK review without approving, installing or executing the candidate."""
import argparse
import hashlib
import importlib
import json
from pathlib import Path
import shutil
import sys
from urllib.parse import urlsplit

from playwright.sync_api import sync_playwright

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from build_han import CHARS

product = importlib.import_module("run-web-product")


def digest(data):
    return hashlib.sha256(data).hexdigest()


def expected_release(args, path):
    """Use only an explicitly selected CLI, never a path supplied by the package."""
    if not args.cli:
        return None
    from dev_credentials import control_env
    from manager_publisher import package

    info = package(args.cli.resolve(strict=True), args.out, control_env(), "verify",
                   "--package", path.resolve(strict=True), "--public", args.public.resolve(strict=True))
    return [info["name"], info["id"], str(info["version"]), info["publisher"], info["digest"],
            ", ".join(info["capabilities"])]


def watch_name(page):
    # The earliest DOM publication and a later rendered sample are separate observations.
    return page.evaluate_handle("""() => {
      const dialog = document.querySelector("#package-review"), start = performance.now();
      const sample = () => {
        const row = dialog.querySelector("dd");
        const actions = ["approve", "deny-storage"].map(id =>
          !!dialog.querySelector("#package-" + id).getClientRects().length);
        if (!row?.getClientRects().length) return {actions};
        const range = document.createRange();
        range.selectNodeContents(row);
        const box = range.getBoundingClientRect(), panel = dialog.getBoundingClientRect();
        const visible = box.top >= Math.max(0, panel.top) && box.bottom <= Math.min(innerHeight, panel.bottom);
        return {actions, name:row.textContent, width:box.width, visible,
          elapsed:performance.now() - start, family:getComputedStyle(row).fontFamily,
          loaded:[...document.fonts].some(face => face.family.includes("Cavetto Han") && face.status === "loaded")};
      };
      const state = {sample};
      const observer = new MutationObserver(() => {
        const first = sample();
        if (first.name || first.actions.some(Boolean)) {
          state.first = first;
          observer.disconnect();
        }
      });
      observer.observe(dialog, {subtree:true, childList:true, attributes:true, attributeFilter:["hidden"]});
      return state;
    }""")


def read_name(page, watch, name):
    samples = watch.evaluate("""s => new Promise(resolve => requestAnimationFrame(() =>
      requestAnimationFrame(() => resolve({first:s.first, later:s.sample()}))))""")
    watch.dispose()
    first, later = samples["first"], samples["later"]
    assert first["name"] == later["name"] == name and first["width"] == later["width"] > 0
    assert first["family"] == later["family"]
    assert first["visible"] and later["visible"], "Signed app name scrolled out of the review"
    session = page.context.new_cdp_session(page)
    try:
        session.send("DOM.enable")
        session.send("CSS.enable")
        root = session.send("DOM.getDocument")["root"]
        row = session.send("DOM.querySelector", {"nodeId":root["nodeId"], "selector":"#package-review dd"})
        fonts = session.send("CSS.getPlatformFontsForNode", row)["fonts"]
        samples["fonts"] = fonts
    finally:
        session.detach()
    required = sum(ord(c) in CHARS and c.isalnum() for c in name)
    if required:
        assert first["loaded"] and "Cavetto Han" in first["family"]
        assert sum(font["glyphCount"] for font in fonts
                   if font["isCustomFont"] and font["familyName"] == "Cavetto Han") >= required
    else:
        assert first["family"] == "monospace" and not any(font["isCustomFont"] for font in fonts)
    return samples


def exercise(page, origin, report, args):
    errors = report["errors"]
    requests = report["unexpectedRequests"]
    workers = report["workers"]
    page.on("pageerror", lambda err: errors.append(str(err)))

    def check(req):
        url = urlsplit(req.url)
        if (req.method != "GET" or not req.url.startswith(origin) or url.query
                or url.path.startswith(("/bridge", "/mcp", "/rpc", "/dist/"))):
            requests.append([req.method, url.path])

    page.on("request", check)
    page.on("worker", lambda worker: workers.append(urlsplit(worker.url).path))
    page.goto(origin)
    page.wait_for_function("() => startup.hidden || !retry.hidden", timeout=60000)
    assert page.is_hidden("#startup"), page.inner_text("#status")
    snap = page.evaluate_handle("async () => (await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")

    def click(key):
        node = page.wait_for_function(product.LOOKUP, arg=dict(snapshot=snap, id=key, text="", after=0))
        bounds = node.json_value()["bounds"]
        node.dispose()
        point = [bounds["x"] + bounds["width"]/2, bounds["y"] + bounds["height"]/2]
        assert page.evaluate("([x,y]) => document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')", point)
        page.mouse.click(*point)

    def choose(control, name, data):
        with page.expect_file_chooser() as picker:
            page.locator(control).click()
        picker.value.set_files({"name": name, "mimeType": "application/octet-stream", "buffer": data})

    dialog = page.locator("#package-review")
    approve = dialog.locator("#package-approve")
    status = dialog.locator("[role=status]")
    details = dialog.locator("dd")
    public = args.public.read_bytes()
    assert len(public) == 32
    click("nav-apps")
    click("apps-manage")
    dialog.wait_for()
    baseline = list(page.workers)
    assert len(baseline) == 8 and approve.is_hidden()
    for index, path in enumerate(args.package):
        expected = expected_release(args, path)
        data = path.read_bytes()
        assert 65 <= len(data) <= (32 << 20) + 64
        if index:
            click("apps-manage")
            dialog.wait_for()
        if not index:
            changed = bytearray(data)
            changed[-65] ^= 1
            for case, package, pin in (
                ("modified", bytes(changed), public), ("truncated", data[:-1], public),
                ("wrong-key", data, bytes(32)), ("unsigned", b"x"*256, public),
            ):
                choose("#package-file", "release.cavetto", package)
                choose("#package-key", "publisher.pub", pin)
                status.filter(has_text="Could not verify").wait_for(timeout=20000)
                assert approve.is_hidden() and not details.count()
                report["rejected"].append(case)
        choose("#package-file", "release.cavetto", data)
        watch = watch_name(page)
        choose("#package-key", "publisher.pub", public)
        details.first.wait_for(timeout=20000)
        page.screenshot(path=args.out / f"review-{index}-first.png")
        fields = details.all_text_contents()
        assert fields[3:5] == [digest(public), digest(data)] and len(fields) == 6
        assert fields[1] == "org.example.notes" and fields[5] == "storage.app"
        assert fields[0].strip() and fields[2].isascii() and fields[2].isdecimal() and int(fields[2]) > 0
        if expected is not None:
            assert fields == expected, "Review differs from the independently verified release"
        assert approve.is_hidden() or "Check the fingerprint" in status.inner_text()
        report["reviews"].append({"fields": fields, "status": status.inner_text(), "name": read_name(page, watch, fields[0]),
                                  "cliVerified": expected is not None})
        page.screenshot(path=args.out / f"review-{index}.png")
        viewport = page.viewport_size
        page.set_viewport_size({"width": 390, "height": 640})
        assert details.all_text_contents() == fields
        assert details.evaluate_all("rows => rows.every(row => row.clientWidth > 0 && row.scrollWidth <= row.clientWidth)")
        page.screenshot(path=args.out / f"review-{index}-compact.png")
        page.set_viewport_size(viewport)
        dialog.locator("#package-close").click()
        dialog.wait_for(state="hidden")
        assert page.workers == baseline
    assert workers.count("/cavetto-spidermonkey-worker.js") == 8
    assert workers.count("/verify-app.js") == len(args.package) + len(report["rejected"])
    assert not errors and not requests


def main():
    if not __debug__:
        raise RuntimeError("Run with assertions enabled")
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("site", "out", "public"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--package", action="append", type=Path, required=True, help="signed Notes fixture")
    parser.add_argument("--cli", type=Path, help="Explicit cavetto-dev binary for independent metadata checks")
    parser.add_argument("--executable", default=shutil.which("chromium"))
    args = parser.parse_args()
    args.out.mkdir(parents=True)
    report = dict(errors=[], unexpectedRequests=[], workers=[], rejected=[], reviews=[])
    report["verifier"] = digest((args.site / "pkg/cavetto_web_verify_app.wasm").read_bytes())
    report["reviewFont"] = digest((args.site / "fonts/CavettoHan-Regular.otf").read_bytes())
    with product.serve(args.site, []) as origin, sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=args.executable)
        report["browser"] = browser.version
        page = browser.new_page(viewport={"width":1170, "height":960})
        try:
            exercise(page, origin, report, args)
            report["passed"] = True
        except Exception:
            page.screenshot(path=args.out / "failure.png")
            print(page.locator("#package-review").inner_text()[:350])
            raise
        finally:
            browser.close()
            (args.out / "review.json").write_text(json.dumps(report, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
