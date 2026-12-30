#!/usr/bin/env python3
"""Open real browser RSS/Atom files, cancel and restart Web Preview on one local origin."""

import hashlib
from pathlib import Path
import tempfile
from urllib.parse import urlsplit

from web_canvas import Canvas, canvas_parser, run_canvas


RSS = b"""<rss version="2.0"><channel><title>Local</title>
<item><title>Rain</title><description>Thunder</description></item>
</channel></rss>"""
AUTUMN = "秋" * 320 + "茶叶采摘"
ATOM = f"""\ufeff<feed xmlns="http://www.w3.org/2005/Atom">
<title>Season</title>
<entry><id>spring</id><title>春天</title><content>茶叶发芽</content></entry>
<entry><id>fall</id><title>秋天</title><content>{AUTUMN}</content></entry>
</feed>""".encode()


def drive(options, browser, *, host, cli, boots, **_):
    canvas = Canvas(options, browser, cli, boots)
    click, node = canvas.click, canvas.node
    calls, dialogs, foreign = [], [], []

    def request(req):
        # Track only non-secret metadata. Never copy request bodies or page tokens to evidence.
        url = urlsplit(req.url)
        if url.scheme in ("http", "https") and url.hostname != "127.0.0.1":
            foreign.append(url.hostname)
        if url.path == "/bridge/feed/parse":
            calls.append(req.method)

    browser.on("request", request)

    def source():
        assert boots[-1]["storage"] == options.storage and len(canvas.page.workers) == 8
        canvas.page.on("filechooser", lambda _: dialogs.append(True))
        click("nav-reader", "article-title")
        click("reader-source-menu", "reader-feed-source")

    def session_without(control):
        # Canvas.read also returns None for an unpainted or ambiguous query.
        _, revision = node("reader-feed-source", "Session feed")
        result = cli("query", "--id", control)
        assert result["boundsConsistent"] is True and (
            result["sceneRevision"] == result["renderedSceneRevision"] == revision), control
        assert result["truncated"] is False and result["totalMatches"] == 0 and result["matches"] == [], control

    def choose(name, data, status, *, parsed=False):
        files = [] if name is None else {"name": name, "buffer": data, "mimeType": "application/xml"}
        before = len(calls)
        count = len(dialogs)
        click("reader-open-feed", "reader-feed-status", status, files=files)
        # Canvas.click observes the committed frame through the external CLI.
        # Synchronize Playwright's event queue before reading browser callbacks.
        assert canvas.page.evaluate("() => document.visibilityState") == "visible"
        assert calls[before:] == (["POST"] if parsed else []), (calls, before, parsed)
        assert len(dialogs) == count + 1

    def saved():
        return canvas.page.evaluate("""async () => {
            const {openLibrary} = await import('/platforms/web/cavetto-foundation.js');
            const library = await openLibrary();
            try {
                const saved = await library.read('reader-source.json', null);
                if (!saved) return null;
                const raw = JSON.stringify(saved);
                if (raw.includes('private.xml') || raw.includes('<rss') || raw.includes('<feed')) {
                    throw Error('A private filename or original document entered browser storage');
                }
                return saved.records.map(r => r.reader.id);
            } finally {
                library.close?.();
            }
        }""")

    def article(title, contents):
        node("article-title", title)
        node("article-body", contents)

    options.default_feed = True
    with host():
        source()
        node("reader-feed-source", "Welcome feed")
        node("reader-feed-notice", "locally")
        assert not calls and not saved()
        # Neither a synthetic CLI action nor a browser without the page key can open a file.
        _, before = node("reader-open-feed")
        cli("act", "reader-open-feed", "--action", "click")
        node("reader-feed-status", "directly in the browser", before + 1)
        assert not dialogs and not calls
        assert canvas.page.evaluate("""async () => {
            const response = await fetch('/bridge/feed/parse', {
                method:'POST', headers:{'Content-Type':'application/xml'}, body:'<feed/>'
            });
            return response.status;
        }""") == 403
        choose("private.xml", RSS, "Local feed saved", parsed=True)
        article("Rain", "Thunder")
        node("reader-feed-source", "Local feed")
        original = saved()
        assert original == [hashlib.sha256(b"Rain\n\nThunder\n").hexdigest()]
        canvas.snapshot("rss")
        choose(None, None, "Selection cancelled.")
        choose("wrong.txt", RSS, "Could not load")
        choose("large.xml", b"x" * (2 * 1024 * 1024 + 1), "2 MiB")
        choose("invalid.xml", b"\xff", "Could not load")
        choose("private.xml", b'<!DOCTYPE rss SYSTEM "https://invalid.invalid"><rss/>',
               "Could not load", parsed=True)
        article("Rain", "Thunder")
        assert saved() == original
        canvas.snapshot("rejected")
        choose("local.ATOM", ATOM, "Local feed saved", parsed=True)
        article("春天", "茶叶发芽")
        expected = [hashlib.sha256(text.encode()).hexdigest()
                    for text in ("春天\n\n茶叶发芽\n", f"秋天\n\n{AUTUMN}\n")]
        assert saved() == expected
        click("reader-source-menu", "article-title", "春天")
        click("article-next", "article-title", "秋天")
        click("article-page", "article-body", "茶叶采摘")
        node("article-page", "2 / 2")
        canvas.snapshot("atom")

    # An explicit --feed overrides this session only. It may not modify the default.
    options.default_feed = False
    with host():
        source()
        session_without("reader-open-feed")
        assert saved() == expected
        canvas.snapshot("override")

    # Share the second article to expose checkpoint reads, then page through
    # a different first article to expose writes even with a one-page --feed.
    session = ATOM.replace("茶叶发芽".encode(), ("春" * 320 + "临时第二页").encode())
    with tempfile.TemporaryDirectory() as directory:
        original_feed = options.feed
        options.feed = Path(directory) / "session.xml"
        options.feed.write_bytes(session)
        canvas.report["inputs"]["session.xml"] = hashlib.sha256(session).hexdigest()
        with host():
            source()
            session_without("article-resume")
            click("reader-source-menu", "article-page", "1 / 2")
            click("article-page", "article-body", "临时第二页")
            node("article-page", "2 / 2")
            assert saved() == expected
            canvas.snapshot("session-page")
        options.feed = original_feed

    options.default_feed = True
    with host():
        source()
        node("reader-feed-source", "Local feed")
        article("春天", "茶叶发芽")
        assert saved() == expected
        click("reader-source-menu", "article-resume")
        click("article-resume", "article-title", "秋天")
        node("article-body", "茶叶采摘")
        node("article-page", "2 / 2")
        canvas.snapshot("resumed")

    # One anonymous probe, two valid selections, one rejected XML. No silent
    # retransmission from storage, no external feed or linked source access.
    assert not foreign and calls == ["POST"] * 4 and len(dialogs) == 7
    canvas.report["reader"] = {"choices": len(dialogs), "parseRequests": len(calls),
                               "externalRequests": len(foreign), "resumed": expected[1]}
    canvas.finish("WEB_READER_PASS")


if __name__ == "__main__":
    run_canvas(canvas_parser(__doc__).parse_args(), drive)
