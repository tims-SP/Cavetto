#!/usr/bin/env python3
"""Drive browser file import, split Shell switching and recovery in Web Preview.

The file picker imports --feed as a local feed with at least two articles.
The test uses a disposable browser context. Fault injection is isolated and
repairs restore only the original bytes or objects captured from the running app.
"""
import hashlib
import time

from web_canvas import Canvas, canvas_parser, run_canvas
from project_sdk import until


# Home fixtures are added after recovery checks. The saved board and book index
# come from real actions. They are never synthesized by the test.
LIBRARY = """
async ({action, value}) => {
    const {openLibrary} = await import("/platforms/web/cavetto-foundation.js");
    const library = await openLibrary();
    try {
        if (action === "read") {
            const path = "Imports/笔记.txt";
            const bytes = await library.readHome(path);
            const candidates = await library.scanHome(["txt"], 32 * 1024 * 1024);
            const digest = await crypto.subtle.digest("SHA-256", bytes);
            return {files:await library.list(), candidates,
                    sha256:Array.from(new Uint8Array(digest), n=>n.toString(16).padStart(2,"0")).join("")};
        }
        if (action === "seed-files") {
            for (const name of value) await library.writeHome(name, new Uint8Array([1]).buffer);
            return library.list();
        }
        if (action === "indexes") return {
            board:await library.read("board.json", null), books:await library.read("books.json", null)
        };
        if (action === "checkpoint") {
            const source = await library.read("reader-source.json", null);
            const saved = await library.read("reader-progress.json", null, 4096);
            const id = source?.records?.[1]?.reader?.id;
            return typeof id === "string" && /^[0-9a-f]{64}$/.test(id)
                && saved?.id === id && saved.page === 0 ? saved : null;
        }
        if (action === "appearance") return library.read("workspace.json", null);
        if (action === "set-appearance") return library.store("workspace.json", value);
        if (action === "write") {
            await library.store("board.json", value.board);
            await library.store("books.json", value.books);
        }
    } finally {
        library.close?.();
    }
}
"""


def drive(options, browser, *, host, cli, boots, **_):
    # An explicit bridge --feed is session-only. It must never read or write
    # a persistent checkpoint, even if the article IDs match a local feed.
    options.default_feed = True
    canvas = Canvas(options, browser, cli, boots)
    node, click = canvas.node, canvas.click
    invalid = {"board": ["not-an-article-id"], "books": {"shelf": "damaged"}}
    contents = "Cavetto\n这是一次真实文件导入。".encode()
    file = {"name": "笔记.txt", "mimeType": "text/plain", "buffer": contents}

    def library(action, value=None):
        return canvas.page.evaluate(LIBRARY, {"action": action, "value": value})

    def check_boot():
        assert boots[-1]["storage"] == options.storage
        assert len(canvas.page.workers) == 8
        assert canvas.page.evaluate("crossOriginIsolated")
        node("home")
        node("board")
        node("aux-surface")
        assert not canvas.read("home-recent"), "Preloads and previous sessions must not enter history"
        canvas.check_frame()
        buttons = [node("nav-" + name)[0]["bounds"] for name in ("home", "apps", "activity", "control", "settings")]
        assert canvas.page.evaluate("""buttons => {
            const hud = document.querySelector("#cavetto-preview-hud").getBoundingClientRect();
            const app = document.querySelector("canvas[data-rune-canvas]").getBoundingClientRect();
            return app.bottom <= innerHeight + 1 && buttons.every(b =>
              b.height > 0 && b.width > 0 && hud.bottom <= app.top + b.y &&
              document.elementFromPoint(app.left+b.x+b.width/2, app.top+b.y+b.height/2)
                ?.matches("canvas[data-rune-canvas]"));
        }""", buttons), "Preview controls overlap application navigation"
        assert canvas.page.evaluate("""async () => {
            const reload = await fetch("/bridge/reload", {
                method:"POST", headers:{"Content-Type":"application/json"}, body:"{}"
            });
            return [reload.status, (await fetch("/bridge/poll")).status,
                    (await fetch("/bridge/preview-inspector")).status];
        }""") == [403, 403, 403]
        # A GCP public id and a geometry key are different. Check that a real
        # keyboard selection in the Inspector finds the same painted bounds.
        inspector = canvas.page.locator("#cavetto-hud-inspector-btn")
        inspector.click()
        row = canvas.page.locator(".cavetto-tree-row").filter(has_text="#nav-apps")
        row.wait_for(state="visible", timeout=15000)
        row.focus()
        canvas.page.keyboard.press("Enter")
        overlay = canvas.page.locator("#cavetto-bounds-overlay.selected")
        overlay.wait_for(state="visible", timeout=3000)
        assert "#nav-apps " in overlay.inner_text()
        assert row.get_attribute("aria-pressed") == "true"
        assert row.evaluate("(element) => element === document.activeElement")
        box = overlay.bounding_box()
        for field in ("x", "y", "width", "height"):
            assert abs(box[field] - buttons[1][field]) < 1, (box, buttons[1])
        canvas.snapshot("inspector")
        canvas.page.keyboard.press("Escape")
        assert inspector.get_attribute("aria-expanded") == "false"
        assert inspector.evaluate("(element) => element === document.activeElement")
        assert not overlay.is_visible()

    def find_at_narrow_width():
        page = canvas.page
        original = page.viewport_size

        def resize(size):
            page.set_viewport_size(size)
            until(lambda: abs(node("cavetto-shell")[0]["bounds"]["width"] - size["width"]) <= 1,
                  "Rune Shell resize", timeout=20)

        def absent_at(name):
            data = canvas.cli("query", "--id", name)
            if data["boundsConsistent"] and not data["matches"]:
                return data["sceneRevision"]
            return None

        def focused(name, minimum=0):
            result = canvas.read(name, minimum)
            if result and result[0].get("bounds") and result[0]["states"].get("focused"):
                return result
            return None

        def filtered(value, visible, hidden, label):
            # The local editor can paint ahead of the application. Even a
            # prefix can yield the expected results. Use one committed revision.
            field = focused("find-input")
            if not field or field[0].get("value") != value:
                return None
            revision = field[1]
            item = canvas.read(visible, revision)
            if (item and item[1] == revision and label in item[0].get("name", "")
                    and absent_at(hidden) == revision):
                return revision
            return None

        resize({"width": 320, "height": 568})
        canvas.snapshot("narrow")
        assert page.locator("#cavetto-hud-summary").evaluate("el => el.scrollWidth <= el.clientWidth")
        click("workspace-find", "find-input")
        node("find-board")
        node("find-reader")
        page.keyboard.type("zzz", delay=45)
        empty = until(lambda: filtered("zzz", "find-empty", "find-reader", "No matching"),
                      "complete query with no matches", timeout=20)
        canvas.snapshot("find-empty")
        page.keyboard.press("Escape")
        until(lambda: (absent_at("find-input") or 0) > empty, "Escape dismisses search", timeout=20)
        _, dismissed = node("home", minimum=empty + 1)
        click("workspace-find", "find-reader")
        page.keyboard.type("s")
        multiple = until(lambda: filtered("s", "find-apps", "find-home", "Apps"),
                         "more than one matching page", timeout=20)
        page.keyboard.press("Tab")
        until(lambda: focused("find-apps", multiple), "first result focus", timeout=20)
        page.keyboard.press("Tab")

        def highlighted():
            current = focused("find-settings", multiple + 1)
            if not current or not current[0]["states"].get("selected"):
                return None
            other = canvas.read("find-apps", current[1])
            if other and other[1] == current[1] and other[0]["states"].get("selected") is False:
                return current[1]
            return None

        tabbed = until(highlighted, "highlight follows Tab without opening a page", timeout=20)
        canvas.snapshot("find-tab")
        click("find-close", "home")
        assert not canvas.read("find-input")
        click("workspace-find", "find-input")
        page.keyboard.type("Sett", delay=45)
        deadline = time.monotonic() + 20
        settings = until(lambda: filtered("Sett", "find-settings", "find-board", "Settings"),
                         "complete Settings search", timeout=20)
        canvas.snapshot("find-filtered")
        page.keyboard.press("Tab")
        _, selected = until(lambda: focused("find-settings", settings), "Settings result focus",
                            timeout=deadline - time.monotonic())
        page.keyboard.press("Enter")
        _, opened = node("workspace-settings", minimum=selected + 1)
        assert not canvas.read("find-input") and not canvas.read("home")
        canvas.snapshot("find-opened")
        resize(original)
        click("nav-home", "home")
        assert not canvas.read("home-recent")
        canvas.report["find"] = {"viewport": [320, 568], "empty": True, "escape": True,
                                 "close": True, "keyboard": ["Tab", "Enter"], "opened": "settings",
                                 "revisions": {"empty": empty, "dismissed": dismissed, "tabbed": tabbed,
                                               "filtered": settings,
                                               "focused": selected, "opened": opened}}

    def settings_routes():
        click("settings-open-services", "settings-view-services")
        node("settings-control-status", "Developer control is available.")
        node("settings-manager-status", "Package manager unavailable.")
        assert not canvas.read("settings-services-apps")
        canvas.snapshot("settings-services")
        click("settings-back", "settings-open-runtime")
        assert not canvas.read("settings-manager-status")
        click("settings-open-runtime", "settings-view-runtime")
        click("settings-runtime-control", "control-runtime", boots[-1]["engine"])
        assert not canvas.read("settings-view-runtime")
        click("nav-settings", "settings-open-privacy")
        click("settings-open-privacy", "settings-view-privacy")
        click("settings-privacy-apps", "apps-manager-unavailable")
        assert not canvas.read("apps-manage")
        click("nav-settings", "settings-open-about")
        click("settings-open-about", "settings-platform", "Web · " + boots[-1]["engine"])
        click("settings-recovery-activity", "workspace-activity")
        assert not canvas.read("settings-platform")
        click("nav-settings", "appearance-summary", "Dark theme")

    with host():
        check_boot()
        started = time.monotonic()
        canvas.snapshot("home")
        try:
            find_at_narrow_width()
        except TimeoutError:
            canvas.snapshot("find-timeout")
            raise
        for name in ("apps", "activity", "control", "settings"):
            click("nav-" + name, "workspace-" + name)
            for hidden in ("home", "board", "app-surface", "aux-surface"):
                assert not canvas.read(hidden), (name, hidden)
            if name == "apps":
                node("apps-manager-unavailable")
                assert not canvas.read("apps-manage")
                reader = click("builtin-info-reader", "builtin-identity-reader", "Code revision rev-")["name"]
                click("builtin-info-reader", "nav-reader")
            elif name == "control":
                node("control-runtime", boots[-1]["engine"])
                node("control-availability", "is available")
                previous = node("control-revision")[0]["name"]
                assert click("control-refresh", "control-revision")["name"] != previous
                assert node("control-identity-reader")[0]["name"] == reader
                assert not canvas.read("control-open-shell") and not canvas.read("control-open-home")
            canvas.snapshot("workspace-" + name)
        settings_routes()
        node("appearance-summary", "Dark theme")
        click("theme-light", "appearance-summary", "Light theme")
        assert library("appearance") == {"theme": "light"}
        canvas.snapshot("light")
        click("nav-home", "home")
        click("nav-reader", "article-title")
        click("reader-source-menu", "reader-open-feed")
        click("reader-open-feed", "reader-feed-status", "Local feed saved",
              files={"name": "reading.xml", "mimeType": "application/xml", "buffer": options.feed.read_bytes()})
        node("reader-feed-source", "Local feed")
        first = click("reader-source-menu", "article-title")["name"]
        second = click("article-next", "article-title")["name"]
        assert first and second and first != second, "Use a feed with two distinct titles"
        assert click("nav-control", "control-identity-reader")["name"] == reader
        click("control-open-reader", "article-title", second)
        click("collect", "board-title", second)
        click("nav-reader", "article-title", second)
        click("article-prev", "article-title", first)
        click("nav-board", "board-title", second)
        click("board-read", "article-title", second)
        # Deliberately checkpoint via explicit reader navigation, not openArticle.
        click("article-prev", "article-title", first)
        click("article-next", "article-title", second)
        checkpoint = until(lambda: library("checkpoint"), "second article checkpoint", timeout=20)
        click("nav-files", "files-import")
        assert not canvas.read("files-open-home")
        # Intercept the native dialog without resolving its selection. A
        # second real canvas click must get through the serial Worker queue.
        with canvas.page.expect_file_chooser(timeout=15000) as pending:
            click("files-import", "files-cancel-import")
        assert not pending.value.is_multiple()
        click("files-cancel-import", "files-import-status", "cancelled")
        assert not canvas.read("files-cancel-import")
        click("files-import", "files-import-status", "Imported", files=file)
        node("file-list", "Imports/笔记.txt")
        click("files-import", "files-import-status", "Already exists", files={**file, "buffer": b"changed"})
        click("files-import", "files-import-status", "Unsupported", files={**file, "name": "ignored.exe"})
        click("files-import", "files-import-status", "nonempty", files={**file, "buffer": b""})
        click("files-import", "files-import-status", "cancelled", files=[])
        observed = library("read")
        assert observed["files"] == observed["candidates"] == ["Imports/笔记.txt"], observed
        assert observed["sha256"] == hashlib.sha256(contents).hexdigest()
        canvas.report["import"] = observed
        canvas.snapshot("files")
        click("nav-books", "book-candidate", "笔记.txt")
        node("book-origin", "From Home")
        assert not canvas.read("book-latest"), "Cancelled selection retained a stale hint"
        click("book-import", "book-passage", "Cavetto")
        click("book-page-next", "book-passage", "真实文件导入")
        click("book-bookmark", "book-bookmark", "Remove bookmark")
        click("nav-reader", "article-title", second)
        click("nav-home", "home-recent")
        recent = ["reader", "books", "files"]
        order = [node("home-recent-" + name)[0]["bounds"]["x"] for name in recent]
        assert order[0] < order[1] < order[2] and not canvas.read("home-recent-board")
        canvas.report["recent"] = recent
        canvas.snapshot("recent")
        click("home-recent-reader", "article-title", second)
        # Exercise the separate skin's own deadline after the original boot
        # deadline has elapsed, even on a fast machine.
        remaining_ms = 31000 - int(1000 * (time.monotonic() - started))
        if remaining_ms > 0:
            canvas.page.wait_for_timeout(remaining_ms)
        canvas.report["firstSwitchAfterMs"] = round(1000 * (time.monotonic() - started))
        click("skin-deck", "skin-badge", "Cavetto Deck")
        node("aux-surface")
        node("board-title", second)
        node("article-title", second)
        canvas.snapshot("split")
        click("skin-switch", "skin-deck", "Split deck")
        assert not canvas.read("aux-surface")
        node("article-title", second)
        click("skin-deck", "skin-badge", "Cavetto Deck")
        node("aux-surface")

    with host():
        check_boot()
        node("skin-badge", "Cavetto Deck")
        node("aux-surface")
        node("board-title", second)
        click("nav-settings", "appearance-summary", "Light theme")
        # Simulate external damage in this isolated test profile. A change
        # must protect those bytes and report a recoverable write failure.
        library("set-appearance", {"theme": "broken"})
        click("theme-dark", "appearance-error")
        assert library("appearance") == {"theme": "broken"}
        node("appearance-summary", "Light theme")
        library("set-appearance", {"theme": "light"})
        click("theme-dark", "appearance-summary", "Dark theme")
        assert not canvas.read("appearance-error")
        click("nav-home", "home")
        click("nav-reader", "article-title", first)
        assert library("checkpoint") == checkpoint
        click("article-resume", "article-title", second)
        canvas.report["readerCheckpoint"] = {"source": "local", "article": 2, "page": checkpoint["page"]}
        click("skin-switch", "skin-deck", "Split deck")
        click("nav-books", "book-passage", "真实文件导入")
        node("book-bookmark", "Remove bookmark")
        assert library("read") == observed
        saved = library("indexes")
        assert saved["board"] == {"version": 2, "entries": [{"kind": "article", "id": checkpoint["id"]}]}
        assert len(saved["books"]["shelf"]) == 1
        canvas.snapshot("restored")
        library("write", invalid)

    with host():
        check_boot()
        click("nav-books", "workspace-apps")
        node("nav-books", "Retry Books")
        click("nav-books", "shell-status", "Books needs attention")
        node("book-recovery-status", "damaged index will be kept")
        node("book-restore", "Restore previous version")
        assert not canvas.read("book-passage") and library("indexes") == invalid
        canvas.snapshot("books-recovery-offer")
        click("nav-board", "board-unavailable")
        click("board-retry", "shell-status", "Board unavailable")
        click("nav-reader", "article-title", first)
        click("collect", "board-unavailable")
        assert library("indexes") == invalid
        assert library("read") == observed
        canvas.snapshot("isolated")
        library("write", saved)
        click("board-retry", "board-title", second)
        click("nav-books", "book-passage", "真实文件导入")
        node("book-bookmark", "Remove bookmark")
        assert library("indexes") == saved
        assert library("read") == observed
        canvas.snapshot("repaired")
        canvas.report["recovery"] = {"preservedMalformed": True, "restored": ["board", "books"]}
        assert not canvas.page.evaluate("async () => (await (await fetch('/bridge/state')).json()).hostErrors")

        # Only approved managed article, image, and excerpt exports are asserted, never the whole inventory.
        # Direct imports are expected to reach Files; nested and unknown paths are left out of the check.
        pair = ["Imports/笔记-Café.txt", "Imports/笔记-Cafe\u0301.txt"]
        exports = [
            "Documents/article-0123456789abcdef.txt",
            "Archive/article-aaaaaaaaaaaaaaaa.txt",
            "Documents/books/excerpt-0123456789ab.md",
            "Documents/images/image-0123456789abcdef.png",
        ]

        other = [
            "private.txt",
            "Documents/notes.txt",
            "Archive/article-invalid.txt",
            "Imports/nested/photo.png",
            "Imports/unknown.js",
            "Imports/ padded.txt",
            "Documents/books/excerpt-0123456789aB.md",
            "Documents/images/image-0123456789abcde.png",
            "Documents/misc/image-0123456789abcdef.png",
        ]

        click("nav-files", "files-import")
        for path in pair:
            click("files-import", "file-list", path, files={**file, "name": path.removeprefix("Imports/")})
        click("nav-reader", "article-title")
        inventory = library("seed-files", exports + other)
        expected = sorted(observed["files"] + pair + exports)
        assert sorted(inventory) == sorted(expected + other)
        listing = click("nav-files", "file-list", pair[0])
        assert sorted(listing["name"].splitlines()) == expected
        action = cli("act", "file-search", "--action", "input", "--value", "笔记-CAFÉ")["outcome"]
        assert action["route"] == "host_input" and action["routedPublicId"] == "file-search"
        assert action["listenerInvoked"] and action["sceneCommitted"]
        count, revision = node("file-matches", "Matches · 2", action["sceneRevision"])
        assert count.get("bounds") and count.get("value") == "2", count
        assert sorted(node("file-list", pair[1], revision)[0]["name"].splitlines()) == sorted(pair)
        canvas.snapshot("file-search")
        restored = click("file-clear", "file-list", exports[0])
        assert sorted(restored["name"].splitlines()) == expected
        assert not canvas.read("file-clear") and not canvas.read("file-matches")
        canvas.report["fileSearch"] = {"input": action, "resultRevision": revision, "restored": expected}

        if options.storage == "IndexedDB":
            # Populate the disposable origin in one transaction. All names fit
            # the per-file limit and the count fits, but the UTF-8 list does not.
            click("nav-reader", "article-title")
            canvas.report["largeListBytes"] = canvas.page.evaluate("""async count => {
                const db = await new Promise((resolve, reject) => {
                    const request = indexedDB.open("cavetto-foundation");
                    request.onsuccess = () => resolve(request.result);
                    request.onerror = () => reject(request.error);
                });
                try {
                    const names = Array.from({length: count}, (_, i) =>
                        "Imports/" + String(i).padStart(4, "0") + "好".repeat(82) + ".srt");
                    const tx = db.transaction("files", "readwrite");
                    const store = tx.objectStore("files");
                    for (const name of names) store.add(new Uint8Array([1]).buffer, name);
                    await new Promise((resolve, reject) => {
                        tx.oncomplete = resolve;
                        tx.onabort = () => reject(tx.error);
                    });
                    return new TextEncoder().encode(JSON.stringify(names)).length;
                } finally { db.close(); }
            }""", 4096 - len(expected))
            assert canvas.report["largeListBytes"] > 1 << 20
            click("nav-files", "file-list", "too large")
            assert not canvas.read("file-search")
            canvas.snapshot("file-limit")
            click("nav-reader", "article-title")
    canvas.finish("WEB_FOUNDATION_PASS")


if __name__ == "__main__":
    run_canvas(canvas_parser(__doc__, "tests/fixtures/foundation.xml").parse_args(), drive)
