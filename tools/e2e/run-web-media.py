#!/usr/bin/env python3
"""FTR-ECO-002. Drive the actual Web Rune canvas with browser pointer events.

Run from a built workspace or a Web Preview package. The CLI locates nodes
and verifies a replay cannot authorize playback. Test data enters through
the host's Home API or the real Files chooser.
"""
import base64
import hashlib
from pathlib import Path
import subprocess
import tempfile

from PIL import Image

from media_scenario import check_preview, exercise_libraries, start_playlist, trim_playlist, verify_libraries
from web_canvas import Canvas, canvas_parser, foundation, run_canvas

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


def player_handle(page):
    plane = page.locator("canvas[data-cavetto-video]")
    plane.wait_for(state="visible", timeout=15000)
    return plane.evaluate_handle("""canvas => {
      const v = canvas.parentElement.querySelector('video');
      return {canvas,v,src:v?.currentSrc};
    }""")


def stopped(page, handle):
    # No URL leaves the browser. Test actual revocation, not an invocation count.
    assert handle.evaluate("""async ({canvas,v,src}) => {
        if (canvas.isConnected) return false;
        if (!v) return canvas.dataset.cavettoVideo === "static";
        if (v.isConnected || !v.paused || v.getAttribute("src") || !src.startsWith("blob:")) return false;
        try { await fetch(src); return false; } catch { return true; }
    }"""), "retired playback still owns a live source"
    handle.dispose()

    def closed():
        page.evaluate("0")
        return all(not worker.url.endswith("cavetto-video-worker.js") for worker in page.workers)

    foundation.until(closed, 5)


def check_movie(view):
    page = view.page
    video = page.locator("canvas[data-cavetto-video]")
    info = foundation.until(lambda: page.evaluate("""async () => {
      const result = (await (await fetch('/bridge/state')).json()).browserReports?.videoPlayback;
      const canvas = document.querySelector('canvas[data-cavetto-video]');
      const cue = canvas?.parentElement.querySelector('[data-cavetto-captions]')?.textContent;
      if (cue !== "Cavetto · 字幕" || result?.phase !== "playing" || !(result.presented > 2)) return;
      const v = canvas.parentElement.querySelector("video");
      return {...result,cue,width:canvas.width,height:canvas.height,
              adapter:canvas.dataset.cavettoVideo,muted:v?.muted,volume:v?.volume,inline:v?.playsInline};
    }"""), 25)
    print("Presented movie", info, flush=True)
    assert info["presented"] >= 3 and info["width"] and info["height"], info
    assert info["adapter"] == info["engine"] == view.options.engine, info
    if info["engine"] == "static":
        assert info["hasAudio"], info
        if view.options.without_audio_output:
            assert info["samples"] == info["peak"] == 0 and info["audioMissing"], info
            view.node("video-audio-unavailable", "Playing without sound")
        else:
            assert info["samples"] > 0 and info["peak"] > .001, info
            assert not view.read("video-audio-unavailable")
        assert any(w.url.endswith("cavetto-video-worker.js") for w in page.workers)
    else:
        assert info["decodedAudio"] > 0 and not info["muted"] and info["volume"] > 0 and info["inline"], info
    view.report["playback"] = info
    rect = video.bounding_box()
    slot = view.node("video-output")[0]["bounds"]
    canvas = page.locator("canvas[data-rune-canvas]").bounding_box()
    for axis in ("x", "y", "width", "height"):
        offset = canvas[axis] if axis in ("x", "y") else 0
        assert abs(rect[axis] - slot[axis] - offset) < 1, (rect, slot, canvas)
    view.snapshot("movie-page")
    with Image.open(view.options.out / "movie-page.png") as full:
        # A Chromium compositor regression can punch a mirrored hole into
        # the opaque Rune UI outside the movie, hiding controls below it.
        assert full.convert("RGBA").getchannel("A").getextrema() == (255, 255)
    view.snapshot("browser-movie", rect)
    with Image.open(view.options.out / "browser-movie.png") as image:
        # The moving fixture contains several saturated test fields. A black
        # plane with a subtitle is not a decoded and composited movie.
        pixels = image.convert("RGB")
        colours = list(pixels.get_flattened_data() if hasattr(pixels, "get_flattened_data") else pixels.getdata())
        saturated = sum(max(c) - min(c) > 80 for c in colours)
        assert saturated > len(colours) * .12, (image.size, saturated)
        info["saturatedPixels"] = saturated


def inspect_plane(view, video):
    page = view.page
    initial = video.bounding_box()
    view.click("workspace-find", "find-close")
    video.wait_for(state="hidden")
    assert video.count() == 1, "A modal hides the movie, not the session"
    view.snapshot("movie-modal")
    view.click("find-close", "workspace-find")
    video.wait_for(state="visible")
    assert video.bounding_box() == initial

    # The plane follows the entire content rectangle. A partial scroll may
    # shrink the painted clip, never the original movie's aspect or height.
    page.set_viewport_size({"width": 940, "height": 490})
    foundation.until(lambda: (rect := video.bounding_box()) and rect["width"] < initial["width"], 10)
    before = video.bounding_box()
    page.mouse.move(before["x"] + 40, before["y"] + 30)
    page.mouse.wheel(0, 218)

    def clipped():
        rect = video.bounding_box()
        if not rect or rect["y"] >= before["y"] - 100:
            return None
        clip = video.evaluate("c => getComputedStyle(c.parentElement).clipPath")
        return (rect, clip) if clip.startswith("inset(") and not clip.startswith("inset(0px") else None

    after, clip = foundation.until(clipped, 15)
    assert abs(after["height"] - initial["height"]) < 1, (initial, after)
    view.snapshot("movie-clipped")
    view.report["playback"]["plane"] = {"initial": initial, "compact": before, "scrolled": after,
                                       "clip": clip, "coveredByDialog": True}
    page.mouse.wheel(0, -400)
    foundation.until(lambda: (r := video.bounding_box()) and abs(r["y"] - before["y"]) < 1, 10)
    page.set_viewport_size({"width": view.options.width, "height": view.options.height})
    foundation.until(lambda: video.bounding_box() == initial, 10)


def exercise_video(view):
    page, click = view.page, view.click
    view.node("video-output")
    assert not view.read("video-device"), "inline playback should not advertise an external window"
    click("video-subtitle", "video-clear-subtitle")
    _, before = view.node("video-play")
    view.cli("act", "video-play", "--action", "click")
    view.node("video-status", "Select Play directly", before + 1)
    assert not page.locator("canvas[data-cavetto-video]").count()
    view.report["deniedReplay"] = True
    if view.options.engine == "static":
        # This one response deliberately lacks the decoder. The host must
        # report a broken package, never silently start HTMLMediaElement.
        page.route("**/pkg/cavetto_video.wasm", lambda r: r.fulfill(
            content_type="application/wasm", body=b"\0asm\1\0\0\0"), times=1)
        with page.expect_response(lambda r: r.url.endswith("/pkg/cavetto_video.wasm"), timeout=15000):
            click("video-play", "video-output")
        view.node("video-status", "Repair the Web package")
        assert not page.locator("canvas[data-cavetto-video],video").count()
        assert not view.read("video-pause")
        view.report["rejectedIncompatibleReactor"] = True
    click("video-play", "video-pause")
    handle = player_handle(page)
    check_movie(view)
    click("video-pause", "video-play")
    video = page.locator("canvas[data-cavetto-video]")
    paused = float(view.node("video-position", "Paused")[0]["name"].split("s")[0])
    assert paused > 0
    inspect_plane(view, video)
    click("video-forward", "video-position", "Paused")

    def moved():
        value = view.read("video-position")
        return value and abs(float(value[0]["name"].split("s")[0]) - paused - 10) < .35

    foundation.until(moved, 15)
    click("video-clear-subtitle", "video-subtitle", "Load subtitles")
    assert video.evaluate("v => !v.parentElement.querySelector('[data-cavetto-captions]').textContent")
    click("video-play", "video-pause")
    trim_playlist(view)
    stopped(page, handle)
    position = float(view.node("video-position", "Paused")[0]["name"].split("s")[0])
    assert position >= paused + 9.8, (position, paused)
    view.report["playback"].update(paused=paused, saved=position, releasedOnSwitch=True)
    return position


def verify_video(view, position):
    page, click = view.page, view.click
    click("video-play", "video-pause")
    handle = player_handle(page)
    resumed = float(view.node("video-position", "Playing")[0]["name"].split("s")[0])
    assert resumed >= position - .3, (resumed, position)
    # Switch real tabs with Chromium's own visibility policy.
    page.evaluate("""() => {
        window.observedHidden = false;
        document.addEventListener("visibilitychange", e => {
            if (e.isTrusted && document.hidden) window.observedHidden = true;
        });
    }""")
    other = page.context.new_page()
    try:
        other.bring_to_front()
        assert page.evaluate("document.hidden && window.observedHidden"), "no actual background transition"
        page.bring_to_front()
    finally:
        other.close()
    view.node("video-play")
    stopped(page, handle)
    click("video-play", "video-pause")
    handle = player_handle(page)
    # Inject a rejected preview session only on the controller poll. The
    # decoder must release its real Blob and no longer expose a Play action.
    with page.expect_response(lambda r: r.status == 403 and r.url.endswith("/bridge/poll"), timeout=15000):
        page.route("**/bridge/poll", lambda r: r.fulfill(status=403, body="session ended"), times=1)
    view.node("video-position", "Playback unavailable")
    assert not view.read("video-play") and not view.read("video-output")
    stopped(page, handle)
    view.report["playback"].update(resumed=True, background=True, injectedRevocation=True)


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

    if options.without_audio_output:
        browser.add_init_script("Object.defineProperty(window, 'AudioContext', { value:undefined });")
        canvas.report["faults"] = ["AudioContext unavailable"]
    if options.without_frame_callback:
        browser.add_init_script("Object.defineProperty(HTMLVideoElement.prototype,'requestVideoFrameCallback',{value:undefined});")
        canvas.report.setdefault("faults", []).append("HTMLVideoElement.requestVideoFrameCallback unavailable")
    with host():
        page = browser.pages[-1]
        assert len(page.workers) == 8
        assert boots[-1]["storage"] == options.storage
        originals = {}
        if not options.video_only:
            originals = page.evaluate(SEED, clip)
            assert set(originals) == {"a.jpg", "b.png", "a.txt", "b.txt", "a.mp4", "b.mp4"}
            exports = exercise_libraries(canvas, read_home, preview)
        uploads = {"a.srt":("application/x-subrip", "1\n00:00:00,000 --> 00:00:55,000\nCavetto · 字幕\n".encode())}
        if options.video_only:
            for name in ("a.mp4", "b.mp4"):
                uploads[name] = ("video/mp4", base64.b64decode(clip))
        if options.video_only or not options.expect_unsupported:
            click("nav-files", "files-import")
            for name, (mime, data) in uploads.items():
                click("files-import", "files-import-status", "Imported",
                      files={"name":name, "mimeType":mime, "buffer":data})
                node("file-list", "Imports/" + name)
                originals["Imports/" + name] = hashlib.sha256(data).hexdigest()
        start_playlist(canvas)
        if options.expect_unsupported:
            node("video-position", "Playback unavailable")
            assert not read("video-play"), "Unsupported playback must not be actionable"
            assert not read("video-output")
            click("video-forward", "video-position", "10.0s")
            trim_playlist(canvas)
            position = 10.0
        else:
            position = exercise_video(canvas)

    # Reopen the same origin with a fresh bridge and fresh Workers.
    with host():
        page = browser.pages[-1]
        assert len(page.workers) == 8
        assert boots[-1]["storage"] == options.storage
        if not options.video_only:
            verify_libraries(canvas, read_home, preview, exports)
        click("nav-video", "video-position", f"{position:.1f}s")
        node("video-current", "a.mp4")
        if not options.expect_unsupported:
            verify_video(canvas, position)
        for name, expected in originals.items():
            assert read_home(name)["sha"] == expected, f"Original Home file changed: {name}"
        canvas.report["originals"] = originals
    canvas.finish("WEB_MEDIA_PASS")


def main():
    parser = canvas_parser(__doc__)
    parser.add_argument("--video", type=Path, help="Small local MP4. Defaults to an ffmpeg test clip.")
    parser.add_argument("--video-only", action="store_true", help="Import both movies through Files and run only video checks.")
    parser.add_argument("--require-static", action="store_true", help="Require the shipped decoder and both notices.")
    parser.add_argument("--without-audio-output", action="store_true",
                        help="Disable AudioContext. Require a visible warning and advancing video.")
    parser.add_argument("--expect-unsupported", action="store_true", help="Require a genuinely unsupported video host.")
    parser.add_argument("--without-frame-callback", action="store_true", help="Disable native browser frame callbacks. Only the static decoder can still play.")
    options = parser.parse_args()
    options.engine = "static" if Path("pkg/cavetto_video.wasm").is_file() else "browser"
    if options.require_static or options.without_audio_output:
        if options.expect_unsupported:
            parser.error("Static playback cannot be combined with --expect-unsupported")
        for suffix in (".wasm", ".LICENSE.txt", ".RELINK.txt"):
            asset = Path("pkg/cavetto_video" + suffix)
            if asset.is_symlink() or not asset.is_file() or not asset.stat().st_size:
                parser.error(f"Missing Web video asset: {asset}")
    options.expect_unsupported |= options.without_frame_callback and options.engine == "browser"
    with tempfile.TemporaryDirectory(prefix="cavetto-web-media-") as temporary:
        video = options.video
        if not video:
            video = Path(temporary) / "fixture.mp4"
            subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=s=160x90:r=10",
                            "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=44100",
                            "-threads", "1", "-t", "40", "-c:v", "libx264", "-preset", "veryfast",
                            "-crf", "32", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "48k",
                            "-movflags", "+faststart", str(video)], check=True)
        if not 0 < video.stat().st_size <= 2 * 1024 * 1024:
            parser.error("Supply a 1 B to 2 MiB MP4 fixture")
        clip = base64.b64encode(video.read_bytes()).decode("ascii")
        run_canvas(options, drive, clip, real_visibility=not options.expect_unsupported)


if __name__ == "__main__":
    main()
