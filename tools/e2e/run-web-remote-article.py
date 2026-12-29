#!/usr/bin/env python3
"""Exercise an already enabled /dav/ release site on an ephemeral loopback origin."""
import argparse
from contextlib import closing, contextmanager, suppress
from http.client import HTTPConnection, RemoteDisconnected
from http.server import ThreadingHTTPServer
import hashlib
import importlib
import json
from pathlib import Path
import re
import shutil
import socket
from tempfile import TemporaryDirectory
from unittest.mock import patch

from playwright.sync_api import sync_playwright

product = importlib.import_module("run-web-product")
StaticCanvas = importlib.import_module("run-web-article-pair").StaticCanvas
STATUS = {"cancel": "cancelled", "201": "saved", "409": "conflict", "412": "conflict", "drop": "unknown"}
EXISTING = b"Keep the original.\n"


class Destination:
    """One in-memory object per run. Never turn an HTTP path into a local filename."""

    def __init__(self, case):
        self.case = case
        self.data = EXISTING if case in ("409", "412") else None
        self.confirming = False
        self.rechecking = False
        self.calls = []

    def handle(self, request):
        method, path, headers = request.command, request.path, request.headers
        match = headers.get_all("If-None-Match", [])
        entry = {"method": method, "conditional": match == ["*"], "status": 400}
        self.calls.append(entry)
        if not self.confirming or not re.fullmatch(r"/dav/[A-Za-z0-9_-][A-Za-z0-9._-]*", path):
            return request.send_error(400)
        body = b""
        if (method == "PUT" and len(self.calls) == 1 and entry["conditional"]
                and headers.get_all("Content-Length") == [str(len(product.EXPORT))]
                and "Transfer-Encoding" not in headers):
            request.connection.settimeout(5)
            payload = request.rfile.read(len(product.EXPORT))
            if payload != product.EXPORT:
                return request.send_error(400)
            self.path = path
            entry["bytes"] = len(product.EXPORT)
            if self.data is None:
                self.data = payload
            if self.case == "drop":
                # Commit before breaking the connection. A blind retry would be unsafe.
                entry["status"] = "drop"
                request.close_connection = True
                return request.connection.shutdown(socket.SHUT_RDWR)
            entry["status"] = int(self.case)
        elif (method == "GET" and path == self.path and
              ((self.case == "201" and self.calls[0]["status"] == 201 and
                len(self.calls) == (3 if self.rechecking else 2)) or
               (self.case == "drop" and self.rechecking and self.calls[0]["status"] == "drop" and
                len(self.calls) == 2))):
            body = self.data
            entry.update(status=200, bytes=len(body))
        else:
            return request.send_error(400)
        request.send_response(entry["status"])
        request.send_header("Content-Type", "text/plain; charset=utf-8")
        request.send_header("Content-Length", str(len(body)))
        request.end_headers()
        request.wfile.write(body)

    def verify(self):
        expected = {"cancel": [], "201": [201, 200], "409": [409], "412": [412], "drop": ["drop"]}
        if self.rechecking:
            assert self.case in ("201", "drop")
            expected[self.case].append(200)
            reads = 2 if self.case == "201" else 1
            assert [call["method"] for call in self.calls] == ["PUT"] + ["GET"] * reads
        assert [call["status"] for call in self.calls] == expected[self.case], self.calls
        if self.case in ("409", "412"):
            assert self.data == EXISTING
        else:
            assert self.data == (None if self.case == "cancel" else product.EXPORT)


@contextmanager
def serve(site, dav):
    # Extend the product's exact asset allowlist and deployment headers for this run only.
    assert not any(p.is_symlink() for p in site.rglob("*"))
    rejected = []

    def factory(address, static):
        class Handler(static):
            def parse_request(self):
                if not super().parse_request():
                    return False
                host = f"127.0.0.1:{self.server.server_port}"
                if (self.headers.get("Host") != host or self.headers.get("Origin", "http://" + host) != "http://" + host
                        or any(h in self.headers for h in ("Authorization", "Proxy-Authorization", "Cookie"))):
                    rejected.append(self.command)
                    self.send_error(403)
                elif self.path == "/dav" or self.path.startswith("/dav/"):
                    dav.handle(self)
                elif self.command == "GET" and self.path.startswith("/") and not self.path.startswith("/bridge"):
                    return True
                else:
                    rejected.append(self.command)
                    self.send_error(405)
                return False

        return ThreadingHTTPServer(address, Handler)

    with patch.object(product, "ThreadingHTTPServer", factory), product.serve(site, []) as origin:
        yield origin
    assert not rejected, rejected


def open_picker(view):
    click = view.click
    click("nav-reader", "article-title", "Save a story")
    click("reader-source-menu", "reader-open-feed")
    click("reader-open-feed", "reader-feed-status", "Local feed saved",
          files={"name": "private.xml", "mimeType": "application/xml", "buffer": product.RSS})
    click("reader-source-menu", "article-title", "Spring")
    click("article-next", "article-title", "Autumn")
    view.node("article-body", "Leaves in the river.")
    click("collect", "board-title", "Autumn")
    click("save-as", "picker-title", "Autumn")


def cancel_picker(view):
    # The standard layout returns to Board. Reopen Files to inspect the receipt.
    view.click("save-cancel", "shell-status", "Save cancelled")
    return view.click("nav-files", "file-receipt", "cancel")


def cancel_recheck(view, dav, report):
    # Keep the real writer lock busy. Stopping a queued GET must not turn an
    # unconfirmed PUT into a claim that the remote file was never created.
    release = view.page.evaluate_handle("""async () => {
      const {openLibrary} = await import("/cavetto-foundation.js");
      const {lock} = await openLibrary();
      const held = Promise.withResolvers();
      const unlock = Promise.withResolvers();
      const done = navigator.locks.request(lock, () => {
        held.resolve();
        return unlock.promise;
      });
      await Promise.race([held.promise, done]);
      return async () => { unlock.resolve(); await done; };
    }""")
    try:
        view.click("file-check-remote", "save-stop")
        task = view.click("save-stop", "file-task")
        if json.loads(task["value"])["phase"] == "cancelling":
            task, _ = view.node("file-task", minimum=task["revision"] + 1)
        assert json.loads(task["value"])["phase"] == "finished", task
        item, _ = view.node("file-receipt", minimum=task["revision"])
        report["cancelledRecheck"] = json.loads(item["value"])
        assert report["cancelledRecheck"] == {"status": "unknown"}, item
        assert "No file was created" not in task["name"], task
        view.node("file-check-remote")
        dav.verify()
    finally:
        release.evaluate("unlock => unlock()")
        release.dispose()


def confirm(view, dav, report):
    # Compare browser timestamps, not the time Python started locating the button.
    # A lost response leaves Playwright request.timing.startTime at zero.
    # Record Chromium's request dispatch even when no headers ever arrive.
    network = view.page.context.new_cdp_session(view.page)
    starts = []
    network.on("Network.requestWillBeSent", lambda event: starts.append(event["wallTime"] * 1000)
               if event["request"]["method"] == "PUT" else None)
    network.send("Network.enable")
    puts = []
    view.page.on("request", lambda req: puts.append(req) if req.method == "PUT" else None)
    release = view.page.evaluate_handle("""() => {
      const mark = {};
      addEventListener("pointerup", e => {
        if (e.isTrusted && e.target.matches("canvas[data-rune-canvas]"))
          mark.at = performance.timeOrigin + e.timeStamp;
      }, {once:true, capture:true, passive:true});
      return mark;
    }""")
    dav.confirming = True
    try:
        item = view.click("save-remote-confirm", "file-receipt")
        assert len(puts) == 1, len(puts)
        assert len(starts) == 1
        delta = starts[0] - release.json_value()["at"]
        if puts[0].timing["startTime"] > 0:
            assert puts[0].timing["startTime"] >= release.json_value()["at"]
        report["putAfterReleaseMs"] = delta
        assert delta >= 0, delta
        return item
    finally:
        dav.confirming = False
        network.detach()
        release.dispose()


def consent(view):
    page = view.page
    target, before = view.node("file-webdav-access", "Choose WebDAV folder")
    bounds = target["bounds"]
    rect = page.locator("canvas[data-rune-canvas]").bounding_box()
    point = [rect[k] + bounds[k] + bounds[size] / 2 for k, size in (("x", "width"), ("y", "height"))]
    assert page.evaluate("([x,y]) => document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')", point)
    page.mouse.click(*point)
    dialog = page.get_by_role("dialog", name="WebDAV save location")
    assert page.url.rstrip("/") + "/dav/" in dialog.inner_text()
    dialog.get_by_role("button", name="Allow for this tab", exact=True).click()
    _, after = view.node("file-webdav-access", "Revoke WebDAV access", before + 1)
    view.report["clicks"].append({"id":"file-webdav-access", "point":point, "before":before,
                                  "committed":after, "observed":"Revoke WebDAV access"})


def article(view, dav, report):
    open_picker(view)
    consent(view)
    click = view.click
    click("save-remote", "save-remote-confirm")
    if dav.case == "201" and not report["detachOnRead"]:
        # Shift-click reaches Files but cannot authorize a transfer. Require a
        # fresh choice and confirmation without leaving the article picker.
        view.page.keyboard.down("Shift")
        try:
            click("save-remote-confirm", "save-remote")
        finally:
            view.page.keyboard.up("Shift")
        assert_absent(view, "save-remote-confirm")
        view.node("save-cancel")
        click("save-remote", "save-remote-confirm")
    assert not dav.calls, dav.calls
    if dav.case == "cancel":
        click("save-remote-back", "save-remote")
        item = cancel_picker(view)
    else:
        item = confirm(view, dav, report)
    report["receiptFrame"] = item["frame"]
    receipt = report["receipt"] = json.loads(item["value"])
    if dav.case == "201" and report["detachOnRead"]:
        assert report.get("detached") and receipt == {"status": "unknown"}, receipt
    else:
        assert receipt["status"] == STATUS[dav.case], receipt
    if dav.case == "201" and not report["detachOnRead"]:
        assert receipt["bytes"] == len(product.EXPORT) and receipt["sha256"] == product.DIGEST, receipt
    dav.verify()


def assert_absent(view, key):
    assert not view.page.evaluate(product.LOOKUP, dict(snapshot=view.snapshot_fn, id=key, text="", after=-1)), key


def cancel_another_destination(view, dav, report):
    # A new session must recheck Autumn, even after a successful write.
    # A second article never reaches the writer.
    journal = importlib.import_module("run-web-save-recovery").JOURNAL
    before = view.page.evaluate(journal)
    assert before == dict(webdav=1, bytes=len(product.EXPORT), sha256=product.DIGEST,
                          result={"status": STATUS[dav.case]}), before
    view.click("nav-reader", "article-title", "Spring")
    view.click("collect", "board-title", "Spring")
    view.click("save-as", "picker-title", "Spring")
    view.node("save-remote")
    assert_absent(view, "file-check-remote")
    view.click("save-cancel", "shell-status", "Save cancelled")
    view.click("nav-files", "file-check-remote", "Check remote copy")
    item, _ = view.node("file-receipt", "Save unconfirmed")
    report["afterChooserCancel"] = json.loads(item["value"])
    assert report["afterChooserCancel"] == {"status": "unknown"}
    assert view.page.evaluate(journal) == before
    view.click("file-webdav-access", "file-webdav-access", "Choose WebDAV folder")
    assert_absent(view, "file-check-remote")
    consent(view)
    view.node("file-check-remote")
    dav.verify()


def local_after_recheck(view, report):
    # The completed read supersedes the unknown result, even though it was
    # read-only and left the original upload journal unchanged.
    view.click("nav-board", "board-title", "Spring")
    view.click("save-as", "picker-title", "Spring")
    assert json.loads(cancel_picker(view)["value"]) == {"status": "cancelled"}
    assert_absent(view, "file-check-remote")
    # A later local write with failed read-back must not offer the old GET.
    recovery = importlib.import_module("run-web-save-recovery")
    page = view.page
    page.evaluate(recovery.PROBE % Path(product.SAVED).name)
    view.click("nav-board", "board-title", "Spring")
    view.click("board-next", "board-title", "Autumn")
    view.click("save-as", "picker-title", "Autumn")
    view.node("save-remote")
    page.evaluate("window.saveProbe.armed = true")
    item = view.click("save-documents", "file-receipt", "Save unconfirmed")
    receipt = report["localReadback"] = json.loads(item["value"])
    assert receipt == {"status": "unknown"} and page.evaluate("window.saveProbe.faults") == 1
    record = page.evaluate(recovery.JOURNAL)
    assert record == recovery.INTENT, record
    view.node("file-webdav-access", "Revoke WebDAV access")
    assert_absent(view, "file-check-remote")


def local_excerpt(view, report):
    # Keep the tab's real WebDAV grant after cancelling an article upload.
    recovery = importlib.import_module("run-web-save-recovery")
    page = view.page
    page.set_viewport_size({"width": 1400, "height": 1500})
    view.click("nav-board", "board-title", "Autumn")
    recovery.collect_excerpt(view)
    view.click("save-as", "picker-title", recovery.BOOK)
    view.node("file-webdav-access", "Revoke WebDAV access")
    for key in ("save-remote", "save-remote-confirm", "file-check-remote"):
        assert_absent(view, key)
    item = view.click("save-archive", "file-receipt")
    receipt = report["localExcerpt"] = json.loads(item["value"])
    digest = hashlib.sha256(recovery.EXCERPT).hexdigest()
    path = f"Archive/excerpt-{digest[:16]}.txt"
    assert receipt == dict(status="saved", file=path, bytes=len(recovery.EXCERPT), sha256=digest), receipt
    record = page.evaluate(recovery.JOURNAL)
    assert record == dict(folder="Archive", kind="excerpt", bytes=len(recovery.EXCERPT),
                          sha256=digest, result=receipt), record
    assert recovery.read_export(page, path) == list(recovery.EXCERPT)


def launch(browser, profile, origin, executable):
    # The loopback server refuses to proxy. Only this origin bypasses it.
    host = origin.split("/")[2]
    return browser.launch_persistent_context(
        profile, executable_path=executable, viewport={"width": 1152, "height": 1040},
        args=[f"--proxy-server={origin}", f"--proxy-bypass-list=<-loopback>;{host}"])


def exercise(options, browser, case):
    out = options.out / case
    out.mkdir()
    dav = Destination(case)
    report = {"case": case, "calls": dav.calls, "clicks": [], "blocked": [], "errors": [],
              "detachOnRead": options.detach_on_read}

    def guard(route, page):
        req = route.request
        if (req.url.startswith(origin) and "?" not in req.url and req.method in ("GET", "PUT")
                and (dav.confirming or not req.url.startswith(origin + "dav/"))):
            if (options.detach_on_read and req.method == "GET" and req.url.startswith(origin + "dav/")
                    and not report.get("detached")):
                # Lose the host slot after authorizing GET, before accepting its bytes.
                page.locator("#files-location").evaluate("slot => slot.remove()")
                report["detached"] = True
            return route.continue_()
        report["blocked"].append(req.method)
        route.abort()

    def session(reopen):
        context = launch(browser, profile, origin, options.executable)
        try:
            page = context.pages[0]
            context.route("**/*", lambda route: guard(route, page))
            context.route_web_socket("**/*", lambda ws: (report["blocked"].append("WS"), ws.close()))
            page.on("pageerror", lambda err: report["errors"].append(err.name))
            report["browser"] = context.browser.version
            response = page.goto(origin, wait_until="domcontentloaded")
            assert response and response.ok
            page.wait_for_function("() => startup.hidden || !retry.hidden", timeout=70000)
            assert page.locator("#startup").is_hidden(), page.locator("#status").inner_text()
            assert page.evaluate("crossOriginIsolated && !document.querySelector('#cavetto-preview-hud')")
            assert len([w for w in page.workers if w.url.endswith("/cavetto-spidermonkey-worker.js")]) == 8
            view = StaticCanvas(context, report)
            view.node("home")
            if reopen:
                view.click("nav-board", "board-title", "Autumn")
                view.click("nav-files", "file-storage")
                report["reopened"] = True
                assert json.loads(view.node("file-receipt")[0]["value"]) == {"status":"unknown"}
                dav.verify()
                consent(view)
                view.node("file-check-remote")
                dav.verify()
                cancel_another_destination(view, dav, report)
                cancel_recheck(view, dav, report)
                dav.rechecking = dav.confirming = True
                try:
                    # A recheck starts with an unknown receipt already visible.
                    task = view.click("file-check-remote", "file-task", "Save request")
                    assert json.loads(task["value"])["phase"] == "finished"
                    text = "Save unconfirmed." if options.detach_on_read else "Original save unconfirmed"
                    verified, _ = view.node("file-receipt", text, task["revision"])
                    report["rechecked"] = json.loads(verified["value"])
                    if options.detach_on_read:
                        assert report.get("detached") and report["rechecked"] == {"status": "unknown"}
                    else:
                        assert report["rechecked"] == {"status":"recovered", "bytes":len(product.EXPORT),
                                                       "sha256":product.DIGEST}
                finally:
                    dav.confirming = False
            else:
                article(view, dav, report)
            page.screenshot(path=out / ("reopened.png" if reopen else "receipt.png"))
            if case == "cancel":
                local_excerpt(view, report)
                page.screenshot(path=out / "local-excerpt.png")
            elif reopen and not options.detach_on_read:
                local_after_recheck(view, report)
                page.screenshot(path=out / "local-readback.png")
            dav.verify()
            assert not report["errors"] and not report["blocked"], report
            page.close()
        except Exception as error:
            report["failure"] = type(error).__name__
            with suppress(Exception):
                page.screenshot(path=out / "first-failure.png", timeout=5000)
            raise
        finally:
            context.close()

    try:
        with TemporaryDirectory() as profile, serve(options.site, dav) as origin:
            session(False)
            if case == "drop" or (case == "201" and not options.detach_on_read):
                session(True)
        dav.verify()
        assert not report["errors"] and not report["blocked"], report
        print("PASS", case, report["receipt"]["status"], "detached" if options.detach_on_read else "")
    finally:
        (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")


def self_test():
    site = Path(__file__).resolve().parents[2] / "platforms/web/site"
    path = "/dav/" + Path(product.SAVED).name

    def send(method, guarded=True, body=None):
        with closing(HTTPConnection(origin.split("/")[2], timeout=5)) as client:
            client.request(method, path, body, {"If-None-Match": "*"} if guarded else {})
            reply = client.getresponse()
            return reply.status, reply.read()

    for case in STATUS:
        dav = Destination(case)
        with serve(site, dav) as origin:
            if case != "cancel":
                dav.confirming = True
                if case == "drop":
                    try:
                        send("PUT", body=product.EXPORT)
                    except RemoteDisconnected:
                        pass
                    else:
                        raise AssertionError("Expected disconnect")
                else:
                    assert send("PUT", body=product.EXPORT) == (int(case), b"")
                    if case == "201":
                        assert send("GET", False) == (200, product.EXPORT)
            dav.verify()
            assert send("PUT", body=product.EXPORT)[0] == 400
        print("PASS fixture", case, "including unsolicited or duplicate PUT rejection")
    for guarded, data in [(False, product.EXPORT), (True, b"x" * len(product.EXPORT))]:
        dav = Destination("201")
        with serve(site, dav) as origin:
            dav.confirming = True
            assert send("PUT", guarded, data)[0] == 400 and dav.data is None
    print("PASS fixture missing condition and wrong bytes")


def main():
    if not __debug__:
        raise RuntimeError("Use Python with assertions enabled")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true", help="HTTP fixture only, no product acceptance")
    parser.add_argument("--site", type=Path)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--case", choices=STATUS)
    parser.add_argument("--detach-on-read", action="store_true",
                        help="Inject loss of the consent panel in a 201 read-back or a drop recheck")
    parser.add_argument("--executable", default=shutil.which("chromium"))
    options = parser.parse_args()
    if options.self_test:
        return self_test()
    if not options.site or not options.out:
        parser.error("--site and --out are required for a browser run")
    if options.out.resolve().is_relative_to(options.site.resolve()):
        parser.error("Keep evidence outside the public site directory")
    cases = ("201", "drop") if options.detach_on_read else STATUS
    if options.case and options.case not in cases:
        parser.error("--detach-on-read requires a case with a GET")
    options.out.mkdir(parents=True)
    with sync_playwright() as playwright:
        for case in ([options.case] if options.case else cases):
            exercise(options, playwright.chromium, case)


if __name__ == "__main__":
    main()
