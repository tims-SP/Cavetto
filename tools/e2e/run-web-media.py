#!/usr/bin/env python3
"""FTR-ECO-002. Drive the actual Web GPUI canvas with browser pointer events.

Run from a built workspace or a Web Preview package. The CLI only locates
nodes and observes committed state. Test data enters through the host's Home
API, never through the provider's business index.
"""
import argparse
import base64
import hashlib
import importlib
import json
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import tempfile

from PIL import Image, ImageChops
from playwright.sync_api import sync_playwright

foundation = importlib.import_module("run-foundation-cli")

SEED = r"""
async clip => {
    const {openLibrary} = await import("/platforms/web/cavetto-foundation.js");
    const library = await openLibrary();
    const canvas = new OffscreenCanvas(3, 2);
    const ctx = canvas.getContext("2d");
    const pixels = new Uint8ClampedArray([
        255,0,0,255, 0,255,0,255, 0,0,255,255,
        128,128,128,255, 5,125,245,255, 255,255,255,255,
    ]);
    ctx.putImageData(new ImageData(pixels, 3, 2), 0, 0);
    const encode = async type => (await canvas.convertToBlob({type})).arrayBuffer();
    const text = value => new TextEncoder().encode(value).buffer;
    const media = Uint8Array.from(atob(clip), c => c.charCodeAt(0)).buffer;
    const originals = {
        "a.jpg": await encode("image/jpeg"), "b.png": await encode("image/png"),
        "a.txt": text("Chapter 1\nAnother story"), "b.txt": text("第1章\n江上有清风。\n第三段"),
        "a.mp4": media, "b.mp4": media,
    };
    try {
        for (const [key, source] of Object.entries(originals)) await library.writeHome(key, source);
    } finally { library.close?.(); }
}
"""

READ = r"""
async path => {
    const {openLibrary} = await import("/platforms/web/cavetto-foundation.js");
    const library = await openLibrary();
    try {
        const bytes = await library.readHome(path);
        const data = new Uint8Array(bytes);
        const sha = Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)),
                               n => n.toString(16).padStart(2, "0")).join("");
        const value = {sha, bytes:data.length};
        if (path.endsWith(".png")) {
            const image = await createImageBitmap(new Blob([bytes]));
            const canvas = new OffscreenCanvas(image.width, image.height);
            const ctx = canvas.getContext("2d");
            ctx.drawImage(image, 0, 0);
            image.close();
            value.signature = Array.from(data.slice(0, 8));
            value.size = [canvas.width, canvas.height];
            value.pixels = Array.from(ctx.getImageData(0, 0, canvas.width, canvas.height).data);
        } else if (path.endsWith(".md")) value.text = new TextDecoder().decode(bytes);
        return value;
    } finally { library.close?.(); }
}
"""


def drive(options, browser, clip, *, host, cli, boots, **_):
    report = {"profile": options.profile, "browser": browser.browser.version,
              "boots": boots, "clicks": [], "captures": {}, "inputs": {}}
    suffix = ".js" if options.profile == "release" else ".debug.js"
    for path in [Path(options.web_bridge), Path(options.cli),
                 Path("platforms/web/cavetto-foundation.js"), Path("pkg/cavetto_spidermonkey.wasm"),
                 Path("pkg/cavetto_gpui_web_host.js"), Path("pkg/cavetto_gpui_web_host_bg.wasm"),
                 *(Path("dist") / (app + suffix) for app in ("images", "books", "video"))]:
        with path.open("rb") as source:
            report["inputs"][path.name] = hashlib.file_digest(source, "sha256").hexdigest()

    def read(name, minimum=0):
        data = cli("query", "--id", name)
        if not data["boundsConsistent"] or data["sceneRevision"] < minimum:
            return None
        matches = data.get("matches", [])
        if len(matches) != 1:
            return None
        return matches[0], data["sceneRevision"]

    def node(name, text="", minimum=0):
        def find():
            result = read(name, minimum)
            return result if result and text in result[0].get("name", "") else None

        try:
            return foundation.until(find, 20)
        except TimeoutError as error:
            raise AssertionError(f"Expected visible {name!r} containing {text!r}") from error

    def click(name, expected, text=""):
        target, before = node(name)
        bounds = target["bounds"]
        rect = page.locator("canvas").first.bounding_box()
        x = rect["x"] + bounds["x"] + bounds["width"] / 2
        y = rect["y"] + bounds["y"] + bounds["height"] / 2
        actual = page.evaluate("([x,y]) => document.elementFromPoint(x,y)?.tagName", [x, y])
        assert actual == "CANVAS", (name, actual, x, y)
        page.mouse.click(x, y)
        item, committed = node(expected, text, before + 1)
        report["clicks"].append({"id": name, "point": [x, y], "before": before,
                                 "committed": committed, "observed": expected})
        print(f"{name} → {expected} at {committed}", flush=True)
        return item

    def snapshot(name, clip=None):
        data = page.screenshot(path=options.out / (name + ".png"), clip=clip, timeout=30000)
        digest = hashlib.sha256(data).hexdigest()
        report["captures"][name] = digest
        return digest

    def preview(name):
        bounds = node("image-preview")[0]["bounds"]
        rect = page.locator("canvas").first.bounding_box()
        snapshot(name, {**bounds, "x": rect["x"] + bounds["x"], "y": rect["y"] + bounds["y"]})
        with Image.open(options.out / (name + ".png")) as image:
            red, green, blue = image.convert("RGB").split()
            colors = max(ImageChops.difference(red, channel).getextrema()[1] for channel in (green, blue))
            dim, bright = red.getextrema()
            assert bright - dim > 100, "Missing or blank GPUI image"
            if name == "original":
                assert colors > 120, "Missing color preview"
            elif name == "edited":
                assert colors <= 3, "Monochrome edit did not reach the canvas"

    def receipt(name):
        result = json.loads(node(name)[0]["value"])
        assert result["status"] == "saved", result
        data = page.evaluate(READ, result["file"])
        assert data["bytes"] == result["bytes"]
        assert data["sha"] == result["sha256"]
        report[name] = result
        return result, data

    with host():
        page = browser.pages[-1]
        assert len(page.workers) == 8
        assert boots[-1]["storage"] == options.storage
        page.evaluate(SEED, clip)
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
        assert page.evaluate(READ, image["file"]) == png
        click("image-remove", "image-remove-confirm")
        click("image-remove-confirm", "image-name", "a.jpg")
        click("nav-books", "book-candidate", "a.txt")
        click("book-file-next", "book-candidate", "b.txt")
        click("book-import", "book-selection", "b.txt")
        click("book-page-next", "book-passage", "江上有清风。")
        click("book-bookmark", "book-bookmark", "Remove bookmark")
        click("book-excerpt", "book-excerpts", "1")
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
        snapshot("book")
        click("nav-video", "video-candidate", "a.mp4")
        click("video-file-next", "video-candidate", "b.mp4")
        click("video-import", "video-current", "b.mp4")
        click("video-import", "video-current", "a.mp4")
        node("video-position", "Playback unavailable")
        assert not read("video-play"), "Unsupported playback must not be actionable"
        click("video-forward", "video-position", "10.0s")
        click("video-playlist-previous", "video-current", "b.mp4")
        click("video-select", "video-current", "a.mp4")
        click("video-prev", "video-title", "b.mp4")
        click("video-remove", "video-remove-confirm")
        click("video-remove-confirm", "video-count", "1")
        snapshot("playlist")

    # Reopen the same origin with a fresh bridge and fresh Workers.
    with host():
        page = browser.pages[-1]
        assert len(page.workers) == 8
        click("nav-images", "image-name", "a.jpg")
        preview("restored")
        click("nav-books", "book-passage", "江上有清风。")
        node("book-bookmark", "Remove bookmark")
        node("book-excerpts", "2")
        click("nav-video", "video-position", "10.0s")
        node("video-current", "a.mp4")
        assert page.evaluate(READ, image["file"]) == png
        assert page.evaluate(READ, book["file"]) == excerpt
        for source in ["b.png", "a.txt", "b.mp4"]:
            assert page.evaluate(READ, source)["bytes"] > 0, source
    (options.out / "report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    print("WEB_MEDIA_PASS", options.storage, len(report["clicks"]))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--web-bridge", default="target/debug/cavetto-web-bridge")
    parser.add_argument("--cli", default="target/debug/cavetto-dev")
    parser.add_argument("--feed", type=Path, default=Path("apps/foundation/welcome.xml"))
    parser.add_argument("--profile", choices=["debug", "release"], default="release")
    parser.add_argument("--storage", choices=["OPFS", "IndexedDB"], default="OPFS")
    parser.add_argument("--executable", default=shutil.which("chromium"))
    parser.add_argument("--video", type=Path, help="Small local MP4. Defaults to an ffmpeg test clip.")
    options = parser.parse_args()
    options.android_serial = options.ios_udid = None
    options.signed = False
    options.width, options.height = 1152, 1040
    with tempfile.TemporaryDirectory(prefix="cavetto-web-media-") as temporary:
        video = options.video
        if not video:
            video = Path(temporary) / "fixture.mp4"
            subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=s=160x90:r=10",
                            "-t", "1", "-c:v", "mpeg4", str(video)], check=True)
        if not 0 < video.stat().st_size <= 2 * 1024 * 1024:
            parser.error("Supply a 1 B to 2 MiB MP4 fixture")
        clip = base64.b64encode(video.read_bytes()).decode("ascii")
        env = dict(os.environ, CAVETTO_DEV_RUNTIME_TOKEN=secrets.token_urlsafe(32))
        with sync_playwright() as playwright:
            browser = playwright.chromium.launch(executable_path=options.executable,
                                                 args=["--enable-unsafe-swiftshader"])
            try:
                context = browser.new_context(viewport={"width": options.width, "height": options.height})
                if options.storage == "IndexedDB":
                    context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
                foundation.verify(options, env, Path(temporary), context,
                                  driver=lambda **kw: drive(options, context, clip, **kw))
            finally:
                browser.close()


if __name__ == "__main__":
    main()
