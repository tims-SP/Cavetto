"""FTR-ECO-002. Shared input and output expectations for the Foundation media apps."""

import json

from PIL import ImageChops


def check_preview(image, name):
    red, green, blue = image.convert("RGB").split()
    colors = max(ImageChops.difference(red, channel).getextrema()[1] for channel in (green, blue))
    dim, bright = red.getextrema()
    assert bright - dim > 100, "Missing or blank Rune image"
    if name == "original":
        assert colors > 120, "Missing color preview"
    elif name == "edited":
        assert colors <= 3, "Monochrome edit did not reach the canvas"


def exercise_libraries(view, read_home, preview):
    """Exercise both native and Web through the same visible application controls."""
    click, node = view.click, view.node

    def receipt(name):
        result = json.loads(node(name)[0]["value"])
        assert result["status"] == "saved", result
        data = read_home(result["file"])
        assert data["bytes"] == result["bytes"]
        assert data["sha"] == result["sha256"]
        view.report[name] = result
        return result, data

    click("nav-images", "image-candidate", "a.jpg")
    click("image-file-next", "image-candidate", "b.png")
    click("image-import", "image-name", "b.png")
    click("image-import", "image-name", "a.jpg")
    click("image-prev", "image-name", "b.png")
    preview("original")
    click("image-rotate", "image-status", "Image updated")
    click("image-mirror", "image-mirror", "Undo mirror")
    click("image-mono", "image-mono", "Color")
    click("image-brighter", "image-brightness", "15")
    preview("edited")
    click("image-export", "image-status", "Exported")
    image, png = receipt("image-receipt")
    assert png["signature"] == [137, 80, 78, 71, 13, 10, 26, 10]
    assert png["size"] == [2, 3]
    assert png["pixels"] == [component for grey in (69, 143, 197, 123, 33, 255)
                             for component in (grey, grey, grey, 255)]
    click("image-export", "image-status", "Already exists")
    assert read_home(image["file"]) == png
    click("image-remove", "image-remove-confirm")
    click("image-remove-confirm", "image-name", "a.jpg")
    click("nav-books", "book-candidate", "a.txt")
    click("book-file-next", "book-candidate", "b.txt")
    click("book-import", "book-selection", "b.txt")
    click("book-page-next", "book-passage", "江上有清风。")
    click("book-bookmark", "book-bookmark", "Remove bookmark")
    click("book-excerpt", "book-excerpts", "1")
    click("book-page-next", "book-passage", "第三段")
    click("book-bookmark-prev", "book-passage", "江上有清风。")
    click("book-page-prev", "book-passage", "第1章")
    click("book-bookmark-next", "book-passage", "江上有清风。")
    click("book-page-next", "book-passage", "第三段")
    click("book-excerpt-return", "book-passage", "江上有清风。")
    click("book-import", "book-selection", "a.txt")
    click("book-excerpt", "book-excerpts", "2")
    click("book-excerpt-prev", "book-excerpt-text", "江上有清风。")
    click("book-export", "book-status", "Excerpt exported")
    book, excerpt = receipt("book-receipt")
    assert excerpt["text"].startswith("江上有清风。\n\n")
    click("book-prev", "book-selection", "b.txt")
    click("book-select", "book-bookmark", "Remove bookmark")
    click("book-excerpt-next", "book-excerpt-text", "Chapter 1")
    click("book-excerpt", "book-excerpt-text", "江上有清风。")
    node("book-excerpts", "2")
    click("book-export", "book-status", "Already exists")
    click("book-next", "book-selection", "a.txt")
    click("book-remove", "book-remove-confirm")
    click("book-remove-confirm", "book-count", "1")
    assert read_home(book["file"]) == excerpt
    view.snapshot("book")
    return {image["file"]: png, book["file"]: excerpt}


def start_playlist(view, *, from_files=False):
    click = view.click
    if from_files:
        click("nav-video", "video-candidate", "Imports/b.mp4")
        view.node("video-origin", "Latest from Files")
        click("video-file-prev", "video-candidate", "Imports/a.mp4")
        click("video-latest", "video-candidate", "Imports/b.mp4")
    else:
        click("nav-video", "video-candidate", "a.mp4")
        click("video-file-next", "video-candidate", "b.mp4")
    click("video-import", "video-current", "b.mp4")
    click("video-import", "video-current", "a.mp4")


def trim_playlist(view):
    click = view.click
    click("video-playlist-previous", "video-current", "b.mp4")
    click("video-select", "video-current", "a.mp4")
    click("video-prev", "video-title", "b.mp4")
    click("video-remove", "video-remove-confirm")
    click("video-remove-confirm", "video-count", "1")
    view.snapshot("playlist")


def verify_libraries(view, read_home, preview, exports):
    view.click("nav-images", "image-name", "a.jpg")
    preview("restored")
    view.click("nav-books", "book-passage", "江上有清风。")
    view.node("book-bookmark", "Remove bookmark")
    view.node("book-excerpts", "2")
    for name, contents in exports.items():
        assert read_home(name) == contents, name
    for name in ("b.png", "a.txt", "b.mp4"):
        assert read_home(name)["bytes"] > 0, name
