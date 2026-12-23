#!/usr/bin/env python3
"""Verify two same-title, same-link exports survive Board removal and two cold opens.

Use a trusted packaged Web site from the candidate commit. Each storage backend
uses its own disposable Chromium profile and loopback origin. All user actions
go through the painted Rune canvas.
"""
import argparse
from dataclasses import dataclass
import hashlib
import importlib
import json
from pathlib import Path
import shutil
import tempfile
from urllib.parse import urljoin, urlsplit
from xml.etree import ElementTree

from playwright.sync_api import sync_playwright

pair = importlib.import_module("run-web-article-pair")
product = pair.product
offer = importlib.import_module("run-web-board-offer")
BACKENDS = ("OPFS", "IndexedDB")
TITLE = "Autumn"
LINK = "https://example.invalid/reading/autumn"


@dataclass(frozen=True)
class Article:
    key: str
    body: str

    @property
    def export(self):
        return f"{TITLE}\n{LINK}\n\n{self.body}\n".encode("utf-8")

    @property
    def digest(self):
        return hashlib.sha256(self.export).hexdigest()

    @property
    def file(self):
        return "Documents/article-" + self.digest[:16] + ".txt"

    @property
    def receipt(self):
        return {"status": "saved", "file": self.file, "bytes": len(self.export), "sha256": self.digest}


ARTICLES = (
    Article("autumn-a", "Leaves in the river."),
    Article("autumn-b", "Leaves along the bank."),
)


def paired_feed():
    feed = ElementTree.fromstring(product.RSS)
    channel = feed.find("channel")
    assert channel is not None
    for item in channel.findall("item"):
        channel.remove(item)
    for article in ARTICLES:
        item = ElementTree.SubElement(channel, "item")
        ElementTree.SubElement(item, "title").text = TITLE
        ElementTree.SubElement(item, "link").text = LINK
        ElementTree.SubElement(item, "guid", {"isPermaLink": "false"}).text = article.key
        ElementTree.SubElement(item, "description").text = article.body
    return ElementTree.tostring(feed, encoding="utf-8", xml_declaration=True)


def site_identity(site):
    required = ("_headers", "index.html", "offline.js", "cavetto-foundation.js", "apps/releases.js",
                "pkg/cavetto_rune_web_host.js", "pkg/cavetto_rune_web_host_bg.wasm",
                "pkg/cavetto_spidermonkey.wasm", "pkg/cavetto_web_verify_app.wasm")
    for path in required:
        assert (site / path).is_file(), f"missing packaged Web input: {path}"
    for app in pair.APPS:
        path = f"apps/{app}.js.json"
        bundle = json.loads((site / path).read_text(encoding="utf-8"))
        manifest = json.loads(bundle["manifest"])
        assert manifest["artifact_id"] == app + ":release" and manifest["build_profile"] == "release", path
        assert hashlib.sha256(bundle["source"].encode()).hexdigest() == manifest["artifact_digest"], path
    digests = {}
    for path in sorted(site.rglob("*")):
        if path.is_file():
            with path.open("rb") as stream:
                digests[path.relative_to(site).as_posix()] = hashlib.file_digest(stream, "sha256").hexdigest()
    return digests


# Use the same artifact reads and export/journal write-attempt observer as
# the other formal Web runners. The Board index itself is allowed to change.
OBSERVE = """async ([module, files]) => {
  const {openLibrary} = await import(module);
  const library = await openLibrary();
  try {
    const contents = {};
    for (const path of files) {
      contents[path] = Array.from(new Uint8Array(await library.readHome(path, 262144)));
    }
    return {files:await library.list(), contents, writes:window.offerWrites,
      journal:await library.read("last-save.json", null),
      board:await library.read("board.json", null, 512 * 1024)};
  } finally {
    library.close?.();
  }
}"""


def business_page(context, origin):
    pages = context.pages
    matching = [page for page in pages if page.url == origin]
    assert pages and len(matching) <= 1 and all(
        page.url in (origin, "about:blank") for page in pages
    ), "expected one isolated business page or a blank startup page"
    return matching[0] if matching else pages[0]


class ArticlePairCanvas(pair.StaticCanvas):
    """Keep all Rune snapshots and input on the page checked at startup."""

    def __init__(self, page, report):
        self._page, self.report = page, report
        self.snapshot_fn = page.evaluate_handle(
            "async url => (await import(url)).cavetto_web_snapshot",
            urljoin(page.url, "/pkg/cavetto_rune_web_host.js"))

    @property
    def page(self):
        return self._page


def observe_storage(page):
    return page.evaluate(OBSERVE, [urljoin(page.url, "/cavetto-foundation.js"),
                                   [item.file for item in ARTICLES]])


def check_exports(observed, baseline=None):
    paths = sorted(article.file for article in ARTICLES)
    assert sorted(observed["files"]) == paths, "unexpected Cavetto Home file set"
    for article in ARTICLES:
        assert bytes(observed["contents"][article.file]) == article.export, (
            f"export bytes differ: {article.file}")
    journal = observed["journal"]
    assert journal is not None and journal["result"] == ARTICLES[1].receipt, "second save receipt was replaced"
    if baseline is None:
        expected = {Path(path).name for path in paths} | {"last-save.json"}
        assert expected.issubset(observed["writes"]), "export or save-journal writer was not observed"
    else:
        assert observed["writes"] == [], "unexpected export or save-journal write"
        assert journal == baseline["journal"], "save journal changed after reopening"


def check_snapshot(observed, articles, baseline=None):
    check_exports(observed, baseline)
    expected = {"version": 2, "entries": [{"kind": "article", "id": article.digest} for article in articles]}
    assert observed["board"] == expected, "unexpected durable Board references"


def save_both(view):
    view.node("home")
    view.click("nav-reader", "article-title")
    view.click("reader-source-menu", "reader-open-feed")
    view.click("reader-open-feed", "reader-feed-status", "Local feed saved",
               files={"name": "article-pair.xml", "mimeType": "application/xml", "buffer": paired_feed()})
    view.click("reader-source-menu", "article-body", ARTICLES[0].body)
    for index, article in enumerate(ARTICLES):
        if index:
            view.click("nav-reader", "article-body", ARTICLES[0].body)
            view.click("article-next", "article-body", article.body)
        view.click("collect", "board-title", TITLE)
        view.click("save-as", "picker-title", TITLE)
        result = view.click("save-documents", "file-receipt", f"Verified · {len(article.export)} bytes")
        assert json.loads(result["value"]) == article.receipt


def remove_second(view):
    second = ARTICLES[1]
    label = f"{second.digest[:16]} · {TITLE}"
    current = view.click("nav-board", "board-title", TITLE)
    assert view.node("board-count", "2")[0]["name"].split("·")[-1].strip() == "2"
    if current["name"] != label:
        view.click("board-titles", "board-pick-" + second.digest, label)
        view.click("board-pick-" + second.digest, "board-title", label)
    assert view.node("board-title", label)[0]["name"] == label, "wrong article selected for removal"
    count = view.click("board-remove", "board-count", "1")
    assert count["name"].split("·")[-1].strip() == "1"


def read_survivor(view):
    # The other row had the same title and link. Only the original body
    # proves that the durable removal selected B rather than A.
    count = view.click("nav-board", "board-count", "1")
    assert count["name"].split("·")[-1].strip() == "1"
    assert view.node("board-title")[0]["name"] == TITLE
    view.click("board-read", "article-body", ARTICLES[0].body)


def run_backend(engine, args, backend, profile, out, origin_report):
    report = {"backend": backend, "clicks": [], "sessions": []}
    requests = []
    origin_report[backend] = report

    def visit(phase, action, after_board, *, baseline=None, before_board=None):
        offline = baseline is not None
        context = engine.launch_persistent_context(
            profile, executable_path=args.executable, offline=offline, viewport={"width": 1152, "height": 1040})
        errors = []
        unexpected = []
        page = None

        def record(request):
            url = urlsplit(request.url)
            if url.scheme in ("http", "https") and (not request.url.startswith(origin)
                    or request.method != "GET" or url.path.startswith("/bridge") or url.query):
                unexpected.append([request.method, url.path])

        context.on("request", record)
        if backend == "IndexedDB":
            context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
        context.add_init_script(offer.WATCH)
        try:
            page = business_page(context, origin)
            page.on("pageerror", lambda error: errors.append(str(error)))
            response = page.goto(origin, wait_until="domcontentloaded")
            assert response and response.ok and response.from_service_worker == offline
            assert page.url == origin, "business page left the isolated origin"
            page.wait_for_function("() => startup.hidden || !retry.hidden", timeout=70000)
            assert page.locator("#startup").is_hidden(), page.locator("#status").inner_text()
            assert page.evaluate("() => crossOriginIsolated && !document.querySelector('#cavetto-preview-hud')")
            view = ArticlePairCanvas(page, report)
            if before_board is not None:
                observed = observe_storage(page)
                check_snapshot(observed, before_board, baseline)
            action(view)
            if offline:
                view.click("nav-files", "file-storage", backend)
            else:
                view.node("file-storage", backend)
            observed = observe_storage(page)
            check_snapshot(observed, after_board, baseline)
            if not offline:
                page.wait_for_function("() => navigator.serviceWorker.controller?.state === 'activated'", timeout=45000)
            assert not errors and not unexpected, (errors, unexpected)
            report["browser"] = context.browser.version
            report["sessions"].append({"phase": phase, "offline": offline, "files": observed["files"],
                                       "journal": observed["journal"], "writes": observed["writes"],
                                       "board": observed["board"]})
            page.screenshot(path=out / (phase + ".png"))
            return observed
        except Exception:
            report["failed"] = {"phase": phase, "pageErrors": errors, "unexpectedRequests": unexpected}
            if page is not None and not page.is_closed():
                page.screenshot(path=out / (phase + "-failure.png"))
            raise
        finally:
            try:
                # Follow the other offline runners: do not restore a live writer tab.
                for opened in context.pages:
                    opened.close()
            finally:
                context.close()

    first, second = ARTICLES
    collected, remaining = (second, first), (first,)
    with product.serve(args.site, requests) as origin:
        baseline = visit("saved", save_both, collected)
    visit("removed-b", remove_second, remaining, baseline=baseline, before_board=collected)
    visit("reopened-a", read_survivor, remaining, baseline=baseline, before_board=remaining)
    assert not any(path.startswith("/bridge") for path in requests)


def main():
    if not __debug__:
        raise RuntimeError("Use Python with assertions enabled")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--site", required=True, type=Path, help="trusted packaged Web candidate")
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--executable", default=shutil.which("chromium"))
    args = parser.parse_args()
    args.site = args.site.resolve(strict=True)
    args.out = args.out.resolve()
    if args.out.is_relative_to(args.site):
        parser.error("Use a new evidence directory outside the site")
    inputs = site_identity(args.site)
    args.out.mkdir(parents=True, mode=0o700)
    report = {"siteInputs": inputs, "rssSha256": hashlib.sha256(paired_feed()).hexdigest(),
              "articles": [article.receipt for article in ARTICLES], "storage": {}}
    try:
        with sync_playwright() as playwright:
            for backend in BACKENDS:
                out = args.out / backend
                out.mkdir()
                with tempfile.TemporaryDirectory(prefix="cavetto-article-pair-") as profile:
                    run_backend(playwright.chromium, args, backend, profile, out, report["storage"])
        assert site_identity(args.site) == inputs, "site changed during verification"
        report["passed"] = True
    finally:
        (args.out / "article-pair-removal.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
