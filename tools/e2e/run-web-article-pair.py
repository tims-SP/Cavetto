#!/usr/bin/env python3
"""Compare a static Web site and a running Web Preview build on one release article flow."""
import hashlib
import importlib
import json
import os
from pathlib import Path
import tempfile
from unittest.mock import patch
from urllib.parse import urlsplit

from playwright.sync_api import sync_playwright

from web_canvas import Canvas, canvas_parser, run_canvas

product = importlib.import_module("run-web-product")
APPS = "shell shell-deck feed-reader staging-board file-manager home images books video".split()
SHA = "fa8671d572d8eaa3a7b6b8e2b3c91ade94b2bb79fb22cc71850724aea1419023"
FILE = "Documents/article-" + SHA[:16] + ".txt"


def identity(options):
    result = {}
    for app in APPS:
        bundle = json.loads((options.site / "apps" / (app + ".js.json")).read_text())
        source = Path("dist", app + ".js").read_bytes()
        manifest = json.loads(Path("dist", app + ".js.manifest.json").read_text())
        digest = hashlib.sha256(source).hexdigest()
        assert manifest["build_profile"] == "release" and manifest["artifact_digest"] == digest, app
        assert bundle["source"].encode() == source and json.loads(bundle["manifest"]) == manifest, (
            f"Web and Preview release bundles differ: {app}")
        result[app] = digest
    for name, path in (("offline", options.site / "offline.js"), ("bridge", options.web_bridge),
                       ("cli", options.cli)):
        with Path(path).open("rb") as stream:
            result[name] = hashlib.file_digest(stream, "sha256").hexdigest()
    return result


class StaticCanvas(Canvas):
    """Use the public snapshot for bounds in the product without a Dev CLI."""
    def __init__(self, context, report):
        self.browser, self.report = context, report
        self.snapshot_fn = self.page.evaluate_handle(
            "async () => (await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")

    def node(self, name, text="", minimum=0):
        query = {"snapshot": self.snapshot_fn, "id": name, "text": text, "after": minimum - 1}
        handle = self.page.wait_for_function(product.LOOKUP, arg=query, timeout=20000)
        try:
            item = handle.json_value()
            return item, item["revision"]
        finally:
            handle.dispose()


def verify_file(page, module, report, phase):
    data = page.evaluate("""async ([module, file]) => {
        const {openLibrary} = await import(module);
        const library = await openLibrary();
        try {
            return Array.from(new Uint8Array(await library.readHome(file, 262144)));
        } finally { library.close?.(); }
    }""", [module, FILE])
    contents = bytes(data)
    report[phase] = {"bytes": len(contents), "sha256": hashlib.sha256(contents).hexdigest()}
    assert contents == product.EXPORT and report[phase] == {"bytes": 29, "sha256": SHA}, report[phase]


def article(view, report, module, reopened, out):
    click, node = view.click, view.node
    try:
        node("home")
        click("nav-reader", "article-title")
        if reopened:
            node("article-title", "Spring")
            click("article-resume", "article-title", "Autumn")
            click("nav-board", "board-title", "Autumn")
            click("board-read", "article-title", "Autumn")
            node("article-body", "Leaves in the river.")
            click("nav-files", "file-receipt-toggle")
        else:
            click("reader-source-menu", "reader-open-feed")
            click("reader-open-feed", "reader-feed-status", "Local feed saved",
                  files={"name": "autumn.xml", "mimeType": "application/xml", "buffer": product.RSS})
            click("reader-source-menu", "article-title", "Spring")
            click("article-next", "article-title", "Autumn")
            node("article-body", "Leaves in the river.")
            click("collect", "board-title", "Autumn")
            click("save-as", "picker-title", "Autumn")
            click("save-documents", "file-receipt-toggle")
        node("file-storage", "OPFS")
        saved = json.loads(node("file-receipt")[0]["value"])
        assert (saved["status"], saved["file"], saved["bytes"], saved["sha256"]) == ("saved", FILE, 29, SHA)
        assert click("file-receipt-toggle", "file-digest")["name"].replace(" ", "") == SHA
        verify_file(view.page, module, report, "reopened" if reopened else "saved")
        if reopened:
            click("nav-board", "board-title", "Autumn")
            click("save-as", "picker-title", "Autumn")
            conflict = click("save-documents", "file-receipt", "exists")
            report["receipt"] = json.loads(conflict["value"])
            assert report["receipt"] == {"status": "conflict", "file": FILE}
            verify_file(view.page, module, report, "afterConflict")
    except Exception:
        view.page.screenshot(path=out / "first-failure.png")
        raise


def standalone(options, report):
    requests, bridges = [], []
    with tempfile.TemporaryDirectory() as profile, sync_playwright() as pw:
        def session(offline):
            context = pw.chromium.launch_persistent_context(
                profile, executable_path=options.executable, offline=offline,
                viewport={"width": 1152, "height": 1040})
            context.on("request", lambda req: bridges.append(req.method)
                       if urlsplit(req.url).path.startswith("/bridge") else None)
            try:
                page = context.pages[0]
                response = page.goto(origin, wait_until="domcontentloaded")
                assert response.ok and response.from_service_worker == offline
                page.wait_for_function("() => startup.hidden || !retry.hidden", timeout=70000)
                assert page.locator("#startup").is_hidden(), page.locator("#status").inner_text()
                article(StaticCanvas(context, report), report, "/cavetto-foundation.js", offline, options.out)
                if not offline:
                    page.wait_for_function("() => Boolean(navigator.serviceWorker.controller)", timeout=45000)
            finally:
                for page in context.pages:
                    page.close()
                context.close()

        with product.serve(options.site, requests) as origin:
            session(False)
        session(True)
    assert not bridges and not any(path.startswith("/bridge") for path in requests)
    report.update(offline=True, bridgeRequests=0)


def preview(options, browser, report, *, host, cli, boots, **_):
    view = Canvas(options, browser, cli, boots)
    report["clicks"] = view.report["clicks"]
    origins = []
    for reopened in (False, True):
        with host():
            origins.append(urlsplit(view.page.url).netloc)
            assert origins[0] == origins[-1] and boots[-1]["storage"] == options.storage
            article(view, report, "/platforms/web/cavetto-foundation.js", reopened, options.out)
    report["bridgeStarts"] = len(boots)
    assert len(boots) == 2


def main():
    parser = canvas_parser(__doc__)
    parser.add_argument("--site", required=True, type=Path)
    options = parser.parse_args()
    if not __debug__ or options.profile != "release" or options.storage != "OPFS":
        parser.error("Run with assertions enabled, release bundles and OPFS")
    options.default_feed = True
    options.out.mkdir(parents=True, exist_ok=True)
    if any(options.out.iterdir()):
        parser.error("Use an empty output directory")
    report = {"inputs": identity(options), "web": {"clicks": []}, "preview": {}}
    try:
        standalone(options, report["web"])
        # Keep Preview discovery and profile data out of the operator's home.
        with tempfile.TemporaryDirectory() as home, patch.dict(os.environ, HOME=home, XDG_STATE_HOME=home):
            run_canvas(options, preview, report["preview"])
        assert identity(options) == report["inputs"], "Build changed during comparison"
        report["matched"] = True
    finally:
        (options.out / "article-pair.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
