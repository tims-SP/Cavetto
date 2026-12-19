#!/usr/bin/env python3
"""FTR-ECO-002. Drive the actual Web Rune canvas with browser pointer events.

Run from a built workspace or a Web Preview package. The CLI only locates
nodes and observes committed state. Test data enters through the host's Home
API, never through the provider's business index.
"""
import base64
from pathlib import Path
import subprocess
import tempfile

from PIL import Image

from media_scenario import check_preview, exercise_libraries, start_playlist, trim_playlist, verify_libraries
from web_canvas import Canvas, canvas_parser, run_canvas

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
    const hashes = {};
    try {
        for (const [key, source] of Object.entries(originals)) {
            hashes[key] = Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", source)),
                                     n => n.toString(16).padStart(2, "0")).join("");
            await library.writeHome(key, source);
        }
    } finally { library.close?.(); }
    return hashes;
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
    canvas = Canvas(options, browser, cli, boots)
    read, node, click, snapshot = canvas.read, canvas.node, canvas.click, canvas.snapshot

    def preview(name):
        bounds = node("image-preview")[0]["bounds"]
        rect = page.locator("canvas[data-rune-canvas]").bounding_box()
        snapshot(name, {**bounds, "x": rect["x"] + bounds["x"], "y": rect["y"] + bounds["y"]})
        with Image.open(options.out / (name + ".png")) as image:
            check_preview(image, name)

    def read_home(name):
        return page.evaluate(READ, name)

    with host():
        page = browser.pages[-1]
        assert len(page.workers) == 8
        assert boots[-1]["storage"] == options.storage
        originals = page.evaluate(SEED, clip)
        assert set(originals) == {"a.jpg", "b.png", "a.txt", "b.txt", "a.mp4", "b.mp4"}
        exports = exercise_libraries(canvas, read_home, preview)
        start_playlist(canvas)
        node("video-position", "Playback unavailable")
        assert not read("video-play"), "Unsupported playback must not be actionable"
        click("video-forward", "video-position", "10.0s")
        trim_playlist(canvas)

    # Reopen the same origin with a fresh bridge and fresh Workers.
    with host():
        page = browser.pages[-1]
        assert len(page.workers) == 8
        assert boots[-1]["storage"] == options.storage
        verify_libraries(canvas, read_home, preview, exports)
        click("nav-video", "video-position", "10.0s")
        node("video-current", "a.mp4")
        for name, expected in originals.items():
            assert read_home(name)["sha"] == expected, f"Original Home file changed: {name}"
        canvas.report["originals"] = originals
    canvas.finish("WEB_MEDIA_PASS")


def main():
    parser = canvas_parser(__doc__)
    parser.add_argument("--video", type=Path, help="Small local MP4. Defaults to an ffmpeg test clip.")
    options = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="cavetto-web-media-") as temporary:
        video = options.video
        if not video:
            video = Path(temporary) / "fixture.mp4"
            subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=s=160x90:r=10",
                            "-t", "1", "-c:v", "mpeg4", str(video)], check=True)
        if not 0 < video.stat().st_size <= 2 * 1024 * 1024:
            parser.error("Supply a 1 B to 2 MiB MP4 fixture")
        clip = base64.b64encode(video.read_bytes()).decode("ascii")
        run_canvas(options, drive, clip)


if __name__ == "__main__":
    main()
