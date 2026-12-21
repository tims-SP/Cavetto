#!/usr/bin/env python3
"""FTR-ECO-002. Drive the actual Web Rune canvas with browser pointer events.

Run from a built workspace or a Web Preview package. The CLI locates nodes
and verifies a replay cannot authorize playback. Test data enters through
the host's Home API or the real Files chooser.
"""
import base64
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile
import time

from PIL import Image, ImageChops, ImageStat

from media_scenario import check_preview, exercise_libraries, start_playlist, trim_playlist, verify_libraries
from video_window import check_clock, check_still, make_clip, surface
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


def responsive_size(rect):
    return abs(rect["height"] - min(360, max(144, rect["width"] * 9 / 16))) < 1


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
            view.node("video-audio-unavailable", "No audio output available. Reconnect your audio device")
        else:
            assert info["samples"] > 0 and info["peak"] > .001, info
            assert not view.read("video-audio-unavailable")
        assert any(w.url.endswith("cavetto-video-worker.js") for w in page.workers)
    else:
        assert info["decodedAudio"] > 0 and not info["muted"] and info["volume"] > 0 and info["inline"], info
    view.report["playback"] = info
    rect = video.bounding_box()
    assert responsive_size(rect) and abs(rect["height"] - 360) < 1, rect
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
        # The slot can hit its height cap. Check the movie's actual colour
        # extent, including dark side bars, instead of trusting object-fit.
        if view.options.video is None:
            assert info["width"] * 9 == info["height"] * 16
            colours_by_x = [0] * image.width
            for index, pixel in enumerate(colours):
                if max(pixel) - min(pixel) > 80:
                    colours_by_x[index % image.width] += 1
            edge = next(i for i,n in enumerate(colours_by_x) if n > image.height / 20)
            right = next(i for i,n in enumerate(reversed(colours_by_x)) if n > image.height / 20)
            expected = (rect["width"] - rect["height"] * 16 / 9) / 2
            assert abs(edge - expected) < 3 and abs(right - expected) < 3, (edge, right, expected)
            info["sideBars"] = [edge, right]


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
    page.set_viewport_size({"width": 820, "height": 490})

    def compact():
        rect = video.bounding_box()
        return rect if rect and 144 < rect["height"] < 360 and responsive_size(rect) else None

    before = foundation.until(compact, 12)
    assert before["width"] < initial["width"]
    view.snapshot("movie-compact")
    page.mouse.move(before["x"] + 40, before["y"] + 30)
    page.mouse.wheel(0, 218)

    def clipped():
        rect = video.bounding_box()
        if not rect or rect["y"] >= before["y"] - 100:
            return None
        clip = video.evaluate("c => getComputedStyle(c.parentElement).clipPath")
        return (rect, clip) if clip.startswith("inset(") and not clip.startswith("inset(0px") else None

    after, clip = foundation.until(clipped, 15)
    for key in ("x", "width", "height"):
        assert abs(after[key] - before[key]) < 1, (before, after)
    view.snapshot("movie-clipped")
    # Compare identical picture rows at their new page coordinates. Sample
    # only the overlap of the two actual viewports, away from clip edges.
    clipped = video.evaluate("""async v => {
        const {cavetto_web_snapshot} = await import("/pkg/cavetto_rune_web_host.js");
        const slots = JSON.parse(cavetto_web_snapshot(false)).mediaSlots;
        const origin = document.querySelector('canvas[data-rune-canvas]').getBoundingClientRect();
        return slots.length === 1 ? {top:origin.y + slots[0].clip.y, height:slots[0].clip.height} : null;
    }""")
    assert clipped and clipped["top"] - after["y"] > 4, clipped
    assert 0 < clipped["height"] < after["height"] - 4
    dx = int(after["x"]) + 4
    x2 = int(after["x"] + after["width"]) - 4
    shift = round(before["y"] - after["y"])
    dy = int(clipped["top"]) + 4
    end = min(dy + 30, int(clipped["top"] + clipped["height"]) - 4)
    assert end - dy >= 16 and end + shift < 460
    with Image.open(view.options.out / "movie-compact.png") as image:
        first = image.convert("RGB").crop((dx, dy + shift, x2, end + shift))
    with Image.open(view.options.out / "movie-clipped.png") as image:
        second = image.convert("RGB").crop((dx, dy, x2, end))
    assert max(ImageStat.Stat(first).stddev) > 10, "No picture detail in the common rows"
    difference = max(ImageStat.Stat(ImageChops.difference(first, second)).mean)
    assert difference < 6, (before, after, clipped, difference)
    view.report["playback"]["plane"] = {"initial": initial, "compact": before, "scrolled": after,
                                       "clip": clip, "matchingRows": end - dy, "rasterError":difference,
                                       "coveredByDialog": True}
    page.mouse.wheel(0, -400)
    foundation.until(lambda: (r := video.bounding_box()) and abs(r["y"] - before["y"]) < 1, 10)
    page.set_viewport_size({"width": view.options.width, "height": view.options.height})
    foundation.until(lambda: video.bounding_box() == initial, 10)


def exercise_video(view):
    page, click = view.page, view.click
    view.node("video-output")
    assert not view.read("video-device"), "inline playback should not advertise an external window"
    click("video-subtitle", "video-clear-subtitle")
    if view.options.replace_captions:
        view.node("video-caption-file", "File to load")
        click("video-caption-next", "video-caption-file", "b.vtt")
        click("video-subtitle", "video-status", "Subtitles loaded")
        click("video-caption-next", "video-caption-file", "broken.srt")
        click("video-subtitle", "video-status", "Choose UTF-8 SRT or WebVTT")
        view.node("video-subtitle-state", "Subtitles loaded")
        view.node("video-subtitle-target", "a.mp4")
        view.node("video-caption-file", "File to load · Imports/broken.srt")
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
    if view.options.replace_captions:
        # The failed replacement must preserve the previous timeline. The
        # second cue should appear even though the player is still paused.
        assert video.evaluate("v => v.parentElement.querySelector('[data-cavetto-captions]').textContent") == "After seek"
        view.report["captions"] = {"replacedSrt": True, "preservedVtt": True, "pausedCue": "After seek"}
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
    if view.options.reload_playing:
        # The host swaps all eight application VMs as a single generation.
        # The decoder belongs to the old player, not to the retained library.
        retired = set(page.workers)
        assert len(retired) == (9 if view.options.engine == "static" else 8)
        result = view.cli("app", "reload")
        assert result["new_generation"] == "gen-2"
        stopped(page, handle)

        def replaced():
            page.evaluate("0")
            return len(page.workers) == 8 and retired.isdisjoint(page.workers)

        foundation.until(replaced, 10)
        stale = page.evaluate("async () => (await (await fetch('/bridge/state')).json()).browserReports.videoPlayback")
        assert not stale, "New generation retained stale playback telemetry"
        click("nav-video", "video-position", "Paused")
        restored = float(view.node("video-position")[0]["name"].split("s")[0])
        assert restored >= resumed - .3 and not view.read("video-pause")
        assert not page.locator("canvas[data-cavetto-video],video").count()
        view.report["playback"]["reload"] = {
            "generation":result["new_generation"], "retiredWorkers":len(retired),
            "retainedPosition":restored, "resumedBeforeReload":resumed,
        }
        click("video-play", "video-pause")
        handle = player_handle(page)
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


def media_canvas(options, browser, cli, boots):
    canvas = Canvas(options, browser, cli, boots)
    if options.packaged_start:
        canvas.report["launcher"] = "start"
        canvas.report["inputs"]["start"] = hashlib.sha256(options.packaged_start.read_bytes()).hexdigest()
    return canvas


def seek_limits(options, browser, fixtures, *, host, cli, boots, **_):
    """Check actual end-of-stream, obsolete progress and audio-only tails."""
    canvas = media_canvas(options, browser, cli, boots)
    click, node = canvas.click, canvas.node

    def playback():
        return canvas.page.evaluate("async () => (await (await fetch('/bridge/state')).json()).browserReports.videoPlayback")

    def position():
        return float(node("video-position", "Paused")[0]["name"].split("s")[0])

    with host():
        assert boots[-1]["storage"] == options.storage and len(canvas.page.workers) == 8
        click("nav-files", "files-import")
        for name, data in fixtures.items():
            click("files-import", "files-import-status", "Imported", files={
                "name":name, "mimeType":"video/mp4" if name.endswith(".mp4") else "video/x-matroska",
                "buffer":data,
            })
            node("file-list", "Imports/" + name)
            canvas.report.setdefault("originals", {})[name] = hashlib.sha256(data).hexdigest()
        click("nav-video", "video-candidate", "Imports/tail.mkv")
        node("video-origin", "Latest from Files")
        click("video-file-prev", "video-candidate", "Imports/a.mp4")
        click("video-import", "video-current", "a.mp4")
        # The library may contain a position from a longer version of the file.
        click("video-forward", "video-position", "10.0s")
        click("video-play", "video-pause")
        handle = player_handle(canvas.page)
        click("video-pause", "video-play")
        resumed = position()
        assert 0 <= resumed < 6
        # A real seek on the open item is clamped to the final microsecond.
        click("video-forward", "video-position", "6.0s")
        final = foundation.until(lambda: (frame := playback()) and frame["phase"] == "paused"
                                 and frame["position"] == 5.999999 and frame, 10)
        assert final["engine"] == "static" and final["presented"] >= 2
        canvas.snapshot("paused-last-frame")
        click("video-play", "video-status", "Video finished")
        assert position() == 0
        stopped(canvas.page, handle)
        # The second file contains a longer sound track. Seeking into it
        # must not restart the movie or erase a prior confirmed position.
        click("video-import", "video-current", "tail.mkv")
        click("video-play", "video-pause")
        handle = player_handle(canvas.page)
        node("video-back")
        click("video-pause", "video-play")
        before = position()
        assert 0 < before < 6, before
        click("video-forward", "video-status", "No playable video frame at this position")
        assert position() == before
        stopped(canvas.page, handle)
        canvas.snapshot("no-picture")
        # Opening directly on the audio-only tail must give the same error.
        click("video-forward", "video-status", "Seek ")
        progress = position()
        assert abs(progress - before - 10) < .15
        click("video-play", "video-status", "No playable video frame at this position")
        assert position() == progress and not canvas.read("video-pause")
        canvas.report["limits"] = {"obsoleteStart":resumed, "lastFrame":final, "eofPosition":0,
                                   "preservedAfterSeek":before, "preservedAfterOpen":progress}
    canvas.finish("WEB_MEDIA_SEEK_PASS")


def drive(options, browser, clip, *, host, cli, boots, **_):
    canvas = media_canvas(options, browser, cli, boots)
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
        if options.replace_captions:
            uploads["b.vtt"] = ("text/vtt", (
                "WEBVTT\n\n00:00:00.000 --> 00:00:10.000\n<i>Cavetto · 字幕</i>\n\n"
                "00:00:10.000 --> 00:00:55.000\nAfter seek\n"
            ).encode())
            uploads["broken.srt"] = ("application/x-subrip", b"1\ninvalid --> cue\nInvalid replacement\n")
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
        start_playlist(canvas, from_files=options.video_only)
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


def desktop_window(options, browser, clip, *, host, cli, boots, **_):
    """Repeat the installed desktop's no-scroll transport check on Web Preview."""
    view = media_canvas(options, browser, cli, boots)
    view.report["clip_sha256"] = hashlib.sha256(clip).hexdigest()

    def observe(name, color):
        def visible():
            view.snapshot(name, rect)
            with Image.open(options.out / (name + ".png")) as image:
                assert image.size == (960, 680), image.size
                return surface(image, color)

        return foundation.until(visible, 20)

    with host():
        canvas = view.page.locator("canvas[data-rune-canvas]").bounding_box()
        hud = view.page.locator("#cavetto-preview-hud").bounding_box()
        assert canvas and hud and hud["y"] == canvas["y"], (canvas, hud)
        rect = dict(canvas, y=canvas["y"] + hud["height"], height=canvas["height"] - hud["height"])
        assert (rect["width"], rect["height"]) == (960, 680), rect
        view.report.update(canvas=canvas, toolbar=hud, content=rect)
        view.click("nav-files", "files-import")
        view.click("files-import", "files-import-status", "Imported", files={
            "name": "colors.mp4", "mimeType": "video/mp4", "buffer": clip,
        })
        view.click("nav-video", "video-candidate", "colors.mp4")
        view.click("video-import", "video-current", "colors.mp4")
        view.snapshot("ready", rect)
        view.click("video-play", "video-pause")
        red = observe("red", "red")
        blue = observe("blue", "blue")
        assert red == blue, (red, blue)
        view.click("video-pause", "video-play")
        label, revision = view.node("video-position", "Paused")
        paused = float(label["name"].split("s")[0])
        assert paused > 0
        bounds = label.get("bounds")
        assert bounds, "Paused clock is outside the visible player"
        view.report["pausedClock"] = {"bounds": bounds, "revision": revision}
        # A clipped label may retain a narrow strip of bounds. Require the 18px clock and painted text.
        assert (0 < bounds["width"] <= rect["width"] and 18 <= bounds["height"] <= rect["height"]
                and rect["x"] <= bounds["x"] <= rect["x"] + rect["width"] - bounds["width"]
                and rect["y"] <= bounds["y"] <= rect["y"] + rect["height"] - bounds["height"]), bounds
        view.snapshot("paused", rect)
        with Image.open(options.out / "paused.png") as image:
            color = next(c for c in ("red", "blue") if surface(image, c) == red)
            x, y = bounds["x"] - rect["x"], bounds["y"] - rect["y"]
            assert y >= red[3], "Paused clock overlaps the movie"
            clock_image = image.crop((x, y, x + bounds["width"], y + bounds["height"])).convert("L")
            assert ImageStat.Stat(clock_image).stddev[0] > 10, "No text in paused clock region"
        started = time.monotonic()
        view.page.wait_for_timeout(2100)  # Longer than one color interval.
        held = float(view.node("video-position", "Paused")[0]["name"].split("s")[0])
        held_seconds = time.monotonic() - started
        view.snapshot("resume", rect)
        check_still(options.out, red)
        started = time.monotonic()
        first = float(view.click("video-play", "video-position", "Playing")["name"].split("s")[0])
        first_elapsed = time.monotonic() - started
        view.node("video-pause")
        assert observe("resumed", "blue" if color == "red" else "red") == red

        def progressed():
            position = float(view.node("video-position", "Playing")[0]["name"].split("s")[0])
            return position if position > max(first, paused) else None

        clock = dict(paused=paused, held=held, held_seconds=held_seconds, first=first,
                     first_elapsed=first_elapsed, advanced=foundation.until(progressed, 15))
        check_clock(**clock)
        view.report.update(clock)
        assert any(w.url.endswith("/cavetto-video-worker.js") for w in view.page.workers)
        view.report.update(bounds=red)
    view.finish("WEB_DESKTOP_VIDEO_PASS")


def main():
    parser = canvas_parser(__doc__)
    parser.add_argument("--packaged-start", action="store_true",
                        help="Launch the extracted release preview via ./start from an unrelated directory.")
    parser.add_argument("--video", type=Path, help="Small local MP4. Defaults to an ffmpeg test clip.")
    parser.add_argument("--video-only", action="store_true", help="Import both movies through Files and run only video checks.")
    parser.add_argument("--require-static", action="store_true", help="Require the shipped decoder and both notices.")
    parser.add_argument("--without-audio-output", action="store_true",
                        help="Disable AudioContext. Require a visible warning and advancing video.")
    parser.add_argument("--replace-captions", action="store_true",
                        help="Replace SRT with WebVTT, reject a malformed file and verify a paused seek.")
    parser.add_argument("--reload-playing", action="store_true",
                        help="Retire the playing generation with app reload, restore progress and resume explicitly.")
    parser.add_argument("--desktop-window", action="store_true",
                        help="Match the installed Linux player at 960 by 680 without scrolling.")
    parser.add_argument("--seek-limits", action="store_true",
                        help="Run an isolated static decoder regression with short and audio-tail movies.")
    parser.add_argument("--expect-unsupported", action="store_true", help="Require a genuinely unsupported video host.")
    parser.add_argument("--without-frame-callback", action="store_true", help="Disable native browser frame callbacks. Only the static decoder can still play.")
    options = parser.parse_args()
    if options.packaged_start:
        if options.profile != "release" or options.feed != Path("apps/foundation/welcome.xml"):
            parser.error("--packaged-start uses the release package and its default feed")
        options.default_feed = True
        options.packaged_start = Path.cwd() / "start"
        options.web_bridge = Path.cwd() / "bin/cavetto-web-bridge"
        options.cli = Path.cwd() / "bin/cavetto-dev"
        for exe in (options.packaged_start, options.web_bridge, options.cli):
            if exe.is_symlink() or not exe.is_file() or not os.access(exe, os.X_OK):
                parser.error(f"Missing packaged executable: {exe}")
    options.engine = "static" if Path("pkg/cavetto_video.wasm").is_file() else "browser"
    if options.require_static or options.without_audio_output or options.seek_limits or options.desktop_window:
        if options.expect_unsupported:
            parser.error("Static playback cannot be combined with --expect-unsupported")
        for suffix in (".wasm", ".LICENSE.txt", ".RELINK.txt"):
            asset = Path("pkg/cavetto_video" + suffix)
            if asset.is_symlink() or not asset.is_file() or not asset.stat().st_size:
                parser.error(f"Missing Web video asset: {asset}")
    options.expect_unsupported |= options.without_frame_callback and options.engine == "browser"
    if options.reload_playing and (options.expect_unsupported or options.seek_limits):
        parser.error("--reload-playing needs the main playback scenario")
    if options.replace_captions and options.expect_unsupported:
        parser.error("Subtitle replacement needs playback support")
    with tempfile.TemporaryDirectory(prefix="cavetto-web-media-") as temporary:
        if options.desktop_window:
            if (options.video or options.seek_limits or options.without_audio_output or options.video_only
                    or options.reload_playing or options.replace_captions or options.without_frame_callback):
                parser.error("--desktop-window uses its own fixture and playback scenario")
            clip = Path(temporary) / "colors.mp4"
            make_clip(clip)
            # Rune reserves a top inset within the canvas for the preview toolbar.
            run_canvas(options, desktop_window, clip.read_bytes(), viewport=(960, 720))
            return
        if options.seek_limits:
            if options.video or options.replace_captions or options.without_audio_output or options.without_frame_callback:
                parser.error("--seek-limits generates its own inputs and requires normal browser APIs")
            fixtures = {}
            for name, seconds in (("a.mp4", 6), ("tail.mkv", 17)):
                output = Path(temporary) / name
                subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i",
                                "testsrc2=s=96x64:r=10:duration=6", "-f", "lavfi", "-i",
                                f"sine=frequency=440:sample_rate=48000:duration={seconds}",
                                "-threads", "1", "-c:v", "mpeg4", "-pix_fmt", "yuv420p",
                                "-c:a", "aac", "-b:a", "48k", str(output)], check=True)
                fixtures[name] = output.read_bytes()
            run_canvas(options, seek_limits, fixtures)
            return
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
