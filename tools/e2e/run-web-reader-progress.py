#!/usr/bin/env python3
"""Retry and restore independent Reader checkpoints through the static Web canvas and OPFS (FTR-ECO-003)."""
import argparse
import hashlib
import importlib
import json
from pathlib import Path
import shutil
import tempfile

from playwright.sync_api import sync_playwright

product = importlib.import_module("run-web-product")
BODY = "Northern river. " * 20 + "Southern river. " * 20 + "Harbour lights."
RIVERS = ("Rivers", BODY)
STORIES = [RIVERS, *((f"Station {i:02}", f"Platform {i}.") for i in range(1, 12))]
# Keep twelve rows and the reading checkpoint, but remove the remembered title.
REPLACEMENT = [("New reach", "High tide."), *STORIES[:7], *STORIES[8:]]


def feed(stories):
    items = "".join(f"<item><title>{title}</title><description>{body}</description></item>"
                    for title, body in stories)
    return ("<rss><channel>" + items + "</channel></rss>").encode()


def digest(story):
    title, body = story
    return hashlib.sha256(f"{title}\n\n{body}\n".encode()).hexdigest()


def drive(page, out, report, phase):
    restart = phase != "seed"
    page.wait_for_function("() => startup.hidden || !retry.hidden", timeout=70000)
    assert page.locator("#startup").is_hidden(), page.locator("#status").inner_text()
    assert page.evaluate("crossOriginIsolated && !document.querySelector('#cavetto-preview-hud')")
    snapshot = page.evaluate_handle("async () => (await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")

    def wait(predicate, params):
        result = page.wait_for_function(predicate, arg=params, timeout=15000)
        try:
            return result.json_value()
        finally:
            result.dispose()

    def node(key, text="", after=0):
        return wait(product.LOOKUP, {"snapshot": snapshot, "id": key, "text": text, "after": after})

    def centre(control):
        box = control["bounds"]
        x, y = box["x"] + box["width"] / 2, box["y"] + box["height"] / 2
        assert page.evaluate("([x,y]) => !!document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')", [x, y])
        return x, y

    def click(key, target, text="", *, stories=None, wheel=0):
        before = node(key)
        x, y = centre(before)
        if wheel:
            # Keep the button's painted coordinates. Neither wait for an OPFS
            # write nor fetch new geometry between the wheel burst and the click.
            page.mouse.move(*centre(node("article-viewport")))
            page.mouse.wheel(0, wheel)
            page.mouse.wheel(0, wheel)
        if stories is not None:
            with page.expect_file_chooser() as chooser:
                page.mouse.click(x, y)
            chooser.value.set_files({"name": "rivers.xml", "mimeType": "application/xml", "buffer": feed(stories)})
        else:
            page.mouse.click(x, y)
        result = node(target, text, before["revision"])
        assert result["frame"] > before["frame"]
        report["steps"].append([key, target, result["name"], result["revision"]])

    def choose(stories, target, text):
        click("reader-source-menu", "reader-open-feed")
        click("reader-open-feed", "reader-feed-status", "Local feed saved", stories=stories)
        click("reader-source-menu", target, text)

    def check(label, expected, position=None):
        status = node("shell-status")["name"]
        report[label] = status
        page.screenshot(path=out / (label + ".png"))
        if position is not None:
            saved = page.evaluate("""async () => {
              const {openLibrary} = await import('/cavetto-foundation.js');
              const lib = await openLibrary();
              try { return await lib.read('reader-progress.json', null, 4096); }
              finally { lib.close?.(); }
            }""")
            report[label + "Checkpoint"] = saved
            assert saved == {"id": digest(RIVERS), "page": position}, saved
        assert status == expected, (label, status)

    stats = page.evaluate_handle("async () => (await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_render_stats")

    def titles(label, start, body, position, *, action="article-titles", stories=STORIES, wheel=0):
        # Bounds of individual rows alone cannot distinguish a painted range
        # from overscan. Synchronise on Rune's current draw and the OPFS write.
        last = start + 3
        if wheel:
            click(action, "article-body", body, wheel=wheel)
            node(f"article-pick-{last}", stories[last][0])
        else:
            click(action, f"article-pick-{last}", stories[last][0])
        view = wait("""({stats, start}) => {
          const draw = JSON.parse(stats());
          const [list] = draw.virtual_lists;
          if (draw.virtual_lists.length !== 1 || list.rows_bound !== 4 ||
              list.visible.start !== start || list.visible.end !== start + 4) return false;
          return {frame:draw.drawn_frames, revision:draw.revision, visible:list.visible};
        }""", {"stats": stats, "start": start})
        assert node("article-title")["name"] == stories[0][0]
        node("article-body", body)
        ids = [digest(story) for story in stories]
        # Returning to the top explicitly remembers the first title.
        anchor = ids[last if start else 0] if start or wheel else None
        saved = page.evaluate("""async anchor => {
          const {openLibrary} = await import('/cavetto-foundation.js');
          const lib = await openLibrary();
          try {
            const deadline = performance.now() + 15000;
            let title = await lib.read('reader-titles.json', null, 4096);
            while (anchor && title !== anchor && performance.now() < deadline) {
              await new Promise(requestAnimationFrame);
              title = await lib.read('reader-titles.json', null, 4096);
            }
            const source = await lib.read('reader-source.json', null);
            return {backend:lib.backend, title, entries:source.records.map(r => r.reader.id),
                    progress:await lib.read('reader-progress.json', null, 4096)};
          } finally { lib.close?.(); }
        }""", anchor)
        report[label] = {**view, **saved, "body": body}
        page.screenshot(path=out / (label + ".png"))
        assert saved["backend"] == "OPFS" and saved["entries"] == ids, saved
        if anchor:
            assert saved["title"] == anchor, saved
        assert saved["progress"] == {"id": digest(RIVERS), "page": position}, saved

    def close_titles():
        click("article-titles", "article-titles", "Titles")
        assert not stats.evaluate("read => JSON.parse(read()).virtual_lists")

    first = "New reach" if phase == "restart-replaced" else "Rivers"
    click("nav-reader", "article-title", first if restart else "Save a story")
    if phase == "resume-second":
        click("article-resume", "article-body", "Southern river")
        check("resumed", "Ready", 1)
        choose(STORIES, "article-body", "Northern river")
        click("article-resume", "article-body", "Southern river")
        titles("initial", 0, "Southern river", 1)
        titles("middle", 4, "Southern river", 1, action="article-later")
        titles("end", 8, "Southern river", 1, action="article-later")
        titles("earlier", 4, "Southern river", 1, action="article-earlier")
        close_titles()
        titles("reopened", 4, "Southern river", 1)
        # Two 54 px rows per wheel. A lost final range would leave Station 05
        # as the checkpoint. The following restart must reopen Station 04–07.
        titles("wheel-back", 0, "Harbour lights", 2, action="article-page", wheel=-108)
        titles("wheel-forward", 4, "Southern river", 1, action="article-page-prev", wheel=108)
        return
    if phase == "restart-titles":
        titles("restarted", 4, "Northern river", 1)
        close_titles()
        click("article-resume", "article-body", "Southern river")
        click("article-page", "article-body", "Harbour lights")
        titles("after-page", 4, "Harbour lights", 2)
        close_titles()
        choose(REPLACEMENT, "article-title", "New reach")
        titles("replaced", 0, "High tide", 2, stories=REPLACEMENT)
        return
    if phase == "restart-replaced":
        titles("replaced-restart", 0, "High tide", 2, stories=REPLACEMENT)
        close_titles()
        click("article-resume", "article-body", "Harbour lights")
        check("moved-article", "Ready", 2)
        return
    if phase == "seed":
        choose([RIVERS], "article-body", "Northern river")
        private = page.evaluate_handle("""async () => {
          let dir = await navigator.storage.getDirectory();
          for (const part of ['cavetto-foundation', 'sandboxes', 'feed-reader', 'business'])
            dir = await dir.getDirectoryHandle(part);
          return dir;
        }""")
        private.evaluate("async dir => { await dir.getDirectoryHandle('reader-progress.json', {create:true}); }")
        click("article-page", "article-body", "Southern river")
        check("blocked", "Could not save the reading position.")
        private.evaluate("dir => dir.removeEntry('reader-progress.json')")
        click("article-page", "article-body", "Harbour lights")
        check("saved", "Ready", 2)
        return
    assert phase == "resume-third"
    click("article-resume", "article-body", "Harbour lights")
    check("resumed-third", "Ready", 2)

    click("collect", "board-title", "Rivers")
    click("save-as", "picker-title", "Rivers")
    click("save-documents", "file-receipt-toggle")
    click("nav-board", "board-title", "Rivers")
    click("save-as", "picker-title", "Rivers")
    click("save-documents", "file-receipt", "exists")
    assert json.loads(node("file-receipt")["value"])["status"] == "conflict"
    click("nav-reader", "article-body", "Harbour lights")
    click("article-page-prev", "article-body", "Southern river")
    check("unrelated", "Already exists. Existing file unchanged.", 1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--site", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--executable", default=shutil.which("chromium"))
    args = parser.parse_args()
    if not __debug__:
        raise RuntimeError("Use Python with assertions enabled")
    args.out.mkdir(parents=True)
    report = {"steps": [], "errors": []}
    with sync_playwright() as pw, tempfile.TemporaryDirectory() as profile, product.serve(args.site, []) as origin:
        for phase in ("seed", "resume-third", "resume-second", "restart-titles", "restart-replaced"):
            context = pw.chromium.launch_persistent_context(
                profile, executable_path=args.executable, viewport={"width": 1152, "height": 1040})
            report["browser"] = context.browser.version
            page = context.pages[0]
            page.on("pageerror", lambda error: report["errors"].append(str(error)))
            try:
                page.goto(origin, wait_until="domcontentloaded")
                drive(page, args.out, report, phase)
                assert not report["errors"], report["errors"]
                page.close()
            except Exception as error:
                report["failure"] = {"phase": phase, "error": str(error)}
                if not page.is_closed():
                    page.screenshot(path=args.out / "failure.png")
                raise
            finally:
                context.close()
                (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
