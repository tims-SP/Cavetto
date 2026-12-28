#!/usr/bin/env python3
"""Race a real Web decoder with transport commands before a seek is painted.

Adapter test only. Use run-web-media.py for the full Rune and Worker application.
Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
"""
import argparse
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from package_web import MODULES

SETUP = """
async engine => {
  const {createBrowserPlayer} = await import("/platforms/web/cavetto-video.js");
  const {openLibrary} = await import("/platforms/web/cavetto-foundation.js");
  const library = await openLibrary("checkpoint");
  const path = "Imports/clock.webm";
  const bytes = await (await fetch("/fixture")).arrayBuffer();
  await library.writeHome(path, bytes);
  const bounds = {x:0, y:64, width:320, height:180, coordinateSpace:"window-logical"};
  const slot = {bounds, clip:bounds, surface:7, surfaceId:"video-output", node:7 * 2**32 + 1};
  const media = {
    supported:true, report() {},
    frame:() => ({snapshot:{generation:1, mediaSlots:[slot]}, canvas:{left:0, top:0}}),
  };
  const player = createBrowserPlayer({media, engine, owner:7, wake() {},
    open:item => library.homeBlob(item.path, bytes.byteLength)});
  window.player = player;
  const play = event =>
    player.start({id:"movie", path}, 0, null, () => event.isTrusted && navigator.userActivation.isActive);
  document.querySelector("button").onclick = event => {
    if (!player.active) return play(event);
    player.seek(2);
    try { play(event); } catch (error) { window.refused = error.message; }
  };
}
"""

RACE = """
() => {
  const before = player.take();
  player.seek(5);
  const pending = player.state;
  let pauseRejected = false, seekRejected = false;
  try { player.pause(); } catch (error) { pauseRejected = error.message === "Wait for the seek to finish."; }
  try { player.seek(4); } catch (error) { seekRejected = error.message === "Wait for playback."; }
  player.checkpoint();
  const sample = player.take();
  return {before, pending, pauseRejected, seekRejected, sample};
}
"""


def check(browser, engine, fixture):
    def serve(route):
        path = route.request.url.removeprefix("http://127.0.0.1:18876/")
        if not path:
            route.fulfill(content_type="text/html", body="<button>Play</button>")
        elif path == "fixture":
            route.fulfill(content_type="video/webm", path=fixture)
        elif path in modules:
            route.fulfill(content_type="text/javascript", path=ROOT / path)
        elif path == "pkg/cavetto_video.wasm" and engine == "static":
            route.fulfill(content_type="application/wasm", path=ROOT / path)
        else:
            route.abort()

    modules = {f"platforms/web/cavetto-{name}.js" for name in MODULES}
    page = browser.new_page()
    page.route("**/*", serve)
    page.goto("http://127.0.0.1:18876/")
    page.evaluate(SETUP, engine)
    play = page.get_by_role("button")
    play.click()
    page.wait_for_function("player.state.playing")
    race = page.evaluate(RACE)
    print(engine, json.dumps(race, ensure_ascii=False), flush=True)
    assert race["pauseRejected"] and race["seekRejected"] and race["pending"]["seeking"]
    assert race["sample"]["save"] and race["sample"]["position"] == race["before"]["position"]
    page.wait_for_function("!player.state.seeking && player.state.playing && player.pending")
    moved = page.evaluate("player.take()")
    assert moved["save"] and abs(moved["position"] - 5) < .35, moved
    page.evaluate("player.pause()")
    page.wait_for_function("!player.state.pausing && player.pending")
    paused = page.evaluate("player.take()")
    assert paused["status"] == "Paused" and paused["save"] and paused["position"] >= 4.65, paused
    play.click()
    assert page.evaluate("window.refused") == "A playback command is in progress."
    page.wait_for_function("!player.state.seeking && player.pending")
    held = page.evaluate("player.take()")
    assert held["status"] == "Paused" and abs(held["position"] - 2) < .35, held
    page.evaluate("player.seek(6); player.stop()")
    saved = page.evaluate("player.take()")
    assert saved["save"] and saved["position"] == held["position"], saved
    assert not page.locator("[data-cavetto-video]").count()
    print(engine, json.dumps(dict(moved=moved, paused=paused, held=held, saved=saved)), flush=True)
    page.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--executable", help="Installed Chromium executable")
    parser.add_argument("--static", action="store_true", help="Also exercise pkg/cavetto_video.wasm")
    args = parser.parse_args()
    with TemporaryDirectory() as directory, sync_playwright() as playwright:
        clip = Path(directory) / "clock.webm"
        subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=s=160x90:r=20",
                        "-t", "8", "-c:v", "libvpx-vp9", "-speed", "8", str(clip)], check=True)
        browser = playwright.chromium.launch(executable_path=args.executable)
        check(browser, "browser", clip)
        if args.static:
            check(browser, "static", clip)
        browser.close()


if __name__ == "__main__":
    main()
