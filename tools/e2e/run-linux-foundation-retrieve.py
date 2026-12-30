#!/usr/bin/env python3
"""Read a welcome article in Books, retrieve its excerpt, then edit and reopen an image.

Spec: FTR-ECO-002 and FTR-ECO-003. Run from the workspace root with the Linux
Foundation bundles, development Host and CLI. Use the bundled welcome.xml feed.
Each launch uses the same disposable profile on a private X11 desktop.
"""
import hashlib
import json
from xml.etree import ElementTree

from PIL import Image

from book_fixture import plain_text_revision
from foundation_task import hold_writer
from media_scenario import check_preview
from foundation_x11 import FoundationWindow, run_linux_check
from project_sdk import require


def expected_exports(feed):
    story = ElementTree.parse(feed).find("./channel/item")
    require(story is not None and not story.findtext("link"), "Use apps/foundation/welcome.xml")
    title = story.findtext("title")
    body = story.findtext("description")
    require(title and body and len(body) <= 320 and "\n" not in body, "Expected a single-page welcome article")
    article = f"{title}\n\n{body}\n".encode()
    name = f"Documents/article-{hashlib.sha256(article).hexdigest()[:16]}.txt"
    # Books treats each nonempty line as a passage. A plain-text book without
    # chapter headings uses the source name as both title and chapter.
    excerpt = f"{body}\n\n— {name} · {name} · passage 2 · SHA-256 {plain_text_revision(name, article)}\n".encode()
    quote = f"Documents/books/excerpt-{hashlib.sha256(excerpt).hexdigest()[:12]}.md"
    return title, body, {name: article, quote: excerpt}


def check_receipt(receipt, name, data, *, reopened=False):
    allowed = ("saved", "recovered") if reopened else ("saved",)
    require(receipt["status"] in allowed, "Save did not complete")
    require(receipt["file"] == name, "Unexpected export path")
    require(receipt["bytes"] == len(data) and receipt["sha256"] == hashlib.sha256(data).hexdigest(),
            f"Receipt disagrees with the expected bytes of {name}")


def check_files(view, storage, read_file, expected, stage):
    article, quote = expected
    view.click("nav-files", "file-list", quote)
    listing = view.node("file-list", article)[0]["name"].splitlines()
    require(sorted(listing) == sorted(expected), "Files must list the article and its excerpt exactly once")
    for path, data in expected.items():
        require(read_file(storage / path) == data, f"Unexpected bytes in {path} at {stage}")
    view.report[stage] = listing
    view.snapshot(stage)


def image_roundtrip(view, storage, read_file):
    source = "Imports/color.png"
    path = storage / source
    path.parent.mkdir(exist_ok=True)
    fixture = Image.new("RGB", (3, 2))
    fixture.putdata([(255, 0, 0), (0, 255, 0), (0, 0, 255),
                     (128, 128, 128), (5, 125, 245), (255, 255, 255)])
    fixture.save(path)
    original = read_file(path)
    destination = f"Documents/images/image-{hashlib.sha256(original).hexdigest()[:16]}.png"

    def check_picture(name, stage):
        x, y, width, height = view.bounds(view.node("image-preview")[0])
        with Image.open(view.snapshot(name)) as shot:
            check_preview(shot.crop((x, y, x + width, y + height)), stage)

    view.click("nav-images", "image-candidate", source)
    view.click("image-import", "image-name", source)
    check_picture("original-image", "original")
    target = view.click("image-tags", "image-tag-input")
    x, y, width, height = view.bounds(target)
    point = [x + width // 2, y + height // 2]
    view.window.click(*point)
    view.window.type("journey")
    view.report["tagInput"] = {"focusClick": point, "text": "journey"}
    view.node("image-tag-input")
    view.click("image-tag-add", "image-labels", "Tag · journey")
    view.click("image-rotate", "image-status", "Image updated")
    view.click("image-mono", "image-mono", "Color")
    view.click("image-brighter", "image-brightness", "15")
    check_picture("edited-image", "edited")
    view.click("image-export", "image-status", "Exported")
    receipt = json.loads(view.node("image-receipt")[0]["value"])
    data = read_file(storage / destination)
    check_receipt(receipt, destination, data)
    with Image.open(storage / destination) as saved:
        require(saved.format == "PNG" and saved.size == (2, 3), "Expected a rotated PNG")
        pixels = saved.convert("RGB").tobytes()
        require(pixels == bytes(grey for grey in (143, 69, 123, 197, 255, 33) for _ in range(3)),
                "Saved pixels differ from the displayed edits")
    view.report["imageReceipt"] = receipt
    view.click("nav-files", "file-list", destination)
    view.node("file-list", source)
    view.snapshot("image-files")
    return {source: original, destination: data}


def reopen_image(view, storage, read_file, images):
    source, destination = images
    view.click("nav-images", "image-name", source)
    view.node("image-labels", "Tag · journey")
    view.node("image-brightness", "15")
    view.click("image-exports", "image-source-pick-0", destination)
    view.click("image-source-pick-0", "image-import")
    view.node("image-candidate", destination)
    view.click("image-import", "image-name", destination)
    view.node("image-meta", "2 × 3")
    view.node("image-brightness", "0")
    view.snapshot("reopened-image")
    view.click("image-prev", "image-name", source)
    view.click("image-tags", "image-tag-remove-0", "journey")
    view.click("image-tag-remove-0", "image-status", "Image tags updated")
    require(not view.cli("query", "--id", "image-labels")["matches"], "Removed tag is still displayed")
    for name, data in images.items():
        require(read_file(storage / name) == data, f"Reopening and untagging changed {name}")


def drive(options, env, *, host, cli, storage, read_file, no_files, **_):
    view = FoundationWindow(options, env, host, cli)
    try:
        title, body, expected = expected_exports(options.feed)
        article, quote = expected
        with view.session():
            view.click("nav-reader", "article-title", title)
            view.node("article-body", body)
            view.snapshot("reader")
            view.click("collect", "board-title", title)
            view.click("nav-reader", "article-title", title)
            other = view.click("article-next", "article-title")
            require(other["name"] != title, "Reader did not move to another article")
            view.click("nav-board", "board-title", title)
            view.click("board-read", "article-title", title)
            view.node("article-body", body)
            view.click("nav-board", "board-title", title)
            view.click("save-as", "picker-title", title)
            view.click("save-cancel", "shell-status", "Save cancelled")
            require(no_files(), "Cancelling the destination picker published a file")
            view.node("board-title", title)
            view.click("save-as", "picker-title", title)
            with hold_writer(storage, None, None):
                view.click("save-documents", "save-stop")
                waiting = view.node("file-task", f"0 / {len(expected[article])} bytes prepared")[0]
                task = json.loads(waiting["value"])
                require(task["phase"] == "waiting", "Save did not wait for the real writer")
                view.report["waiting"] = task
                view.snapshot("waiting")
                view.click("nav-reader", "article-title", title)
                view.click("nav-files", "save-stop")
                require(json.loads(view.node("file-task")[0]["value"]) == task, "Task changed after navigation")
                view.click("save-stop", "file-task", "No file was created.")
                cancelled = json.loads(view.node("file-task")[0]["value"])
                require(cancelled["id"] == task["id"] and cancelled["revision"] > task["revision"]
                        and cancelled["phase"] == "finished" and no_files(), "Cancelled task published a file")
                view.report["cancelled"] = cancelled
                view.snapshot("cancelled")
            view.click("nav-board", "board-title", title)
            view.click("save-as", "picker-title", title)
            view.click("save-documents", "file-receipt-toggle")
            retry = json.loads(view.node("file-task")[0]["value"])
            require(retry["id"] != task["id"] and retry["phase"] == "finished", "Retry reused the old task")
            view.report["retry"] = retry
            saved = json.loads(view.node("file-receipt")[0]["value"])
            view.report["articleReceipt"] = saved
            check_receipt(saved, article, expected[article])
            require(read_file(storage / article) == expected[article], "Documents copy differs from Reader")
            view.node("file-list", article)
            view.snapshot("saved")

            view.click("nav-books", "book-exports")
            view.click("book-exports", "book-source-pick-0", article)
            view.click("book-source-pick-0", "book-import")
            view.node("book-candidate", article)
            view.node("book-empty")
            view.snapshot("selected")
            view.click("book-import", "book-passage", title)
            view.node("book-title", article)
            view.click("book-page-next", "book-passage", body)
            view.click("book-bookmark", "book-bookmark", "Remove bookmark")
            view.click("book-excerpt", "book-excerpt-text", body)
            view.click("book-export", "book-status", "Excerpt exported")
            exported = json.loads(view.node("book-receipt")[0]["value"])
            view.report["excerptReceipt"] = exported
            check_receipt(exported, quote, expected[quote])
            view.snapshot("excerpt")
            check_files(view, storage, read_file, expected, "files")

        with view.session():
            view.node("board-title", title)
            view.click("nav-books", "book-passage", body)
            view.node("book-title", article)
            view.node("book-bookmark", "Remove bookmark")
            view.node("book-excerpt-text", body)
            view.node("book-excerpts", "Excerpts · 1")
            view.snapshot("reopened")
            view.click("book-export", "book-status", "Already exists")
            conflict = json.loads(view.node("book-receipt")[0]["value"])
            view.report["duplicateReceipt"] = conflict
            require(conflict["status"] == "conflict" and conflict["file"] == quote,
                    "Duplicate export must preserve the original excerpt")
            check_files(view, storage, read_file, expected, "preserved")
            reopened = json.loads(view.node("file-receipt")[0]["value"])
            view.report["reopenedReceipt"] = reopened
            check_receipt(reopened, article, expected[article], reopened=True)
            view.click("file-receipt-toggle", "file-receipt-locate")
            view.node("file-receipt-path", article)
            digest = view.node("file-digest")[0]["name"].replace(" ", "")
            require(digest == reopened["sha256"], "Displayed receipt digest differs from the article")
            matches = view.click("file-receipt-locate", "file-matches", "Matches · 1")
            require(matches["value"] == "1", "Locate returned a different match count to the CLI")
            require(view.node("file-list")[0]["name"] == article, "Locate did not isolate the article")
            view.snapshot("located")
            view.click("file-clear", "file-list", quote)
            view.node("file-list", article)

            # Keep the source on a different page, then read the Markdown copy.
            # Opening the source must restore its own checkpoint before the jump.
            view.click("nav-books", "book-passage", body)
            view.click("book-page-prev", "book-passage", title)
            view.click("book-exports", "book-source-pick-0", quote)
            view.click("book-source-pick-0", "book-import")
            view.node("book-candidate", quote)
            view.click("book-import", "book-selection", quote)
            require(not cli("query", "--id", "book-export")["matches"],
                    "Imported Markdown implicitly selected a different source's excerpt")
            view.click("excerpt-pick-0", "book-excerpt-text", body)
            view.snapshot("markdown")
            view.click("book-excerpt-open", "book-passage", title)
            view.node("book-selection", article)
            view.click("book-excerpt-return", "book-passage", body)
            view.node("book-bookmark", "Remove bookmark")
            view.snapshot("source-passage")
            view.click("nav-board", "board-title", title)
            view.click("save-as", "picker-title", title)
            view.click("save-documents", "file-receipt", "This file already exists")
            duplicate = json.loads(view.node("file-receipt")[0]["value"])
            require(duplicate == {"status": "conflict", "file": article}, "Expected an unverified conflict path")
            view.report["articleConflict"] = duplicate
            view.click("file-receipt-toggle", "file-receipt-locate")
            require(not view.cli("query", "--id", "file-digest")["matches"], "Conflict claimed a digest")
            view.click("file-receipt-locate", "file-matches", "Matches · 1")
            require(view.node("file-list")[0]["name"] == article, "Conflict located the wrong file")
            view.snapshot("conflict")
            view.click("file-clear", "file-list", quote)
            view.click("nav-board", "board-title", title)
            view.click("save-as", "picker-title", title)
            view.click("save-archive", "file-receipt", "Verified")
            archive = article.replace("Documents/", "Archive/")
            archived = json.loads(view.node("file-receipt")[0]["value"])
            view.report["archiveReceipt"] = archived
            check_receipt(archived, archive, expected[article])
            expected[archive] = expected[article]
            view.click("nav-board", "board-title", title)
            view.click("board-remove", "board-empty")
            view.click("nav-files", "file-list", archive)
            for name, data in expected.items():
                view.node("file-list", name)
                require(read_file(storage / name) == data, f"Removing the reference changed {name}")
            view.snapshot("archive")
        with view.session():
            images = image_roundtrip(view, storage, read_file)
        with view.session():
            reopen_image(view, storage, read_file, images)
    except Exception:
        (options.out / "failure.json").write_text(json.dumps(view.report, indent=2) + "\n")
        raise
    (options.out / "report.json").write_text(json.dumps(view.report, indent=2) + "\n")
    print("LINUX_FOUNDATION_RETRIEVE_PASS", len(view.report["clicks"]), "clicks,", len(expected) + len(images), "verified files")


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 1280, 1080)
