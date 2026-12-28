#!/usr/bin/env python3
"""Build one SDK gallery, scroll through every PNG and click a partially revealed control.

Uses the installed tools and real X11 and Chromium input. The list stats select
the expected rows but only physical pixels count towards the 160-row check.
"""
import argparse
import base64
import hashlib
import importlib
import json
from pathlib import Path
import struct
import tempfile
import zlib

from project_sdk import engine_version, require, sha256, until

ROWS = 160


def uri(i):
    def chunk(name, data):
        return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data))

    rgb = bytes((234, 18, i))
    data = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 2, 2, 8, 2, 0, 0, 0)) +
            chunk(b"IDAT", zlib.compress((b"\0" + rgb * 2) * 2)) + chunk(b"IEND", b""))
    return "data:image/png;base64," + base64.b64encode(data).decode()


def gallery():
    return """import { mount } from "@cavetto/sdk";
import { For, createSignal } from "solid-js";

const rows = [\n""" + ",\n".join("  " + json.dumps(uri(i)) for i in range(ROWS)) + """
];
function Gallery() {
  const [revealed, setRevealed] = createSignal(false);
  return (
    <column width="full" height="full" background="#ffffff">
      <virtual_list id="gallery" itemCount={rows.length} itemHeight={24} width={120} height={192}>
        <For each={rows}>
          {(src: string) => <image src={src} fit="fill" width={48} height={24} alt="missing row"/>}
        </For>
      </virtual_list>
      <button id="outside" position="absolute" left={1100} top={8} width={120} height={44}
        label={revealed() ? "Revealed" : "Reveal"} onClick={() => setRevealed(true)}/>
    </column>
  );
}
mount(Gallery);
"""


def measured_rows(state, pixels):
    """Match a one-pixel-wide strip against a measured virtual viewport."""
    first, end = state["start"], state["end"]
    require(type(first) is int and type(end) is int and 0 <= first < end <= ROWS,
            "invalid visible list interval")
    # A row clipped to a fraction of a pixel may be part of the
    # logical range but have no sampled pixel. Every physical pixel
    # must still match the exact sequence of 24px images in order.
    if len(pixels) != 192 or end - first not in (8, 9):
        return None
    expected = [(234, 18, row) for row in range(first, end) for _ in range(24)]
    offsets = [i for i in range(25) if expected[i:i + 192] == pixels]
    if len(offsets) != 1:
        return None
    shown = list(dict.fromkeys(blue for _, _, blue in pixels))
    raw = bytes(channel for rgb in pixels for channel in rgb)
    return {"start": first, "end": end, "shown": shown, "offset": offsets[0],
            "rgb_sha256": hashlib.sha256(raw).hexdigest()}


def measured_frame(state, frame, x, y):
    """Keep the original row digest, but require every column of the solid-color images."""
    require(0 <= x <= frame.width - 48 and 0 <= y <= frame.height - 192, "clipped gallery sample")
    pixels = [frame.getpixel((x + 12, iy)) for iy in range(y, y + 192)]
    sample = measured_rows(state, pixels)
    if sample is None:
        return None
    expected = b"".join(bytes(color) * 48 for color in pixels)
    return sample if frame.crop((x, y, x + 48, y + 192)).tobytes() == expected else None


class Gallery:
    def __init__(self, project):
        self.project = project
        self.output = project.output / project.target
        self.output.mkdir()
        self.native = project.target == "native"

    def resize(self, width):
        if self.native:
            window = self.project.window
            window.resize(width, 680)
            until(lambda: f"WIDTH={width}" in window.command(
                "getwindowgeometry", "--shell", window.wid).splitlines(), "X11 client width")
        else:
            self.project.page.set_viewport_size({"width": width, "height": 680})
            canvas = self.project.page.locator("canvas[data-rune-canvas]")
            until(lambda: (canvas.bounding_box() or {}).get("width") == width, "browser canvas width")

    def screenshot(self, path):
        if self.native:
            self.project.window.screenshot(path)
        else:
            self.project.page.screenshot(path=path)

    def wheel(self, x, y, direction):
        if self.native:
            window = self.project.window
            window.active()
            window.command("mousemove", "--window", window.wid, x, y, "click", "5" if direction > 0 else "4")
        else:
            mouse = self.project.page.mouse
            mouse.move(x, y)
            mouse.wheel(0, direction * 120)

    def stats(self):
        data = self.project.control("render", "stats")
        require(data.get("backend") == "rune", "wrong rendering backend")
        require("virtual_lists" in data, "this host lacks virtual list measurements in render.stats")
        lists = data["virtual_lists"]
        require(len(lists) <= 1, "unexpected additional virtual lists")
        return lists[0]["visible"] if lists else None, data

    def scroll(self):
        from PIL import Image

        bounds = self.project.node("gallery")["bounds"]
        x, y, width, height = (round(bounds[key]) for key in ("x", "y", "width", "height"))
        require((width, height, bounds["scaleFactor"]) == (120, 192, 1), "gallery dimensions")
        seen, samples = set(), []
        last, previous_frame, direction = -1, 0, 1
        trace, actual = self.output / "wheel.json", self.output / "current.png"

        def painted():
            state, data = self.stats()
            if not state or (state["start"] - last) * direction <= 0 or data["drawn_frames"] <= previous_frame:
                return None
            self.screenshot(actual)
            with Image.open(actual) as frame:
                frame = frame.convert("RGB")
                require(frame.size == (960, 680), "unexpected window size or device scale")
                sample = measured_frame(state, frame, x, y)
            if sample is None or self.stats()[0] != state:
                return None
            return data, {**sample, "seq": data["drawn_frames"], "wheel": 0 if not samples else direction}

        for index in range(192):
            data, sample = until(painted, f"the 192 expected pixels after wheel {index}", timeout=15)
            samples.append(sample)
            seen.update(sample["shown"])
            trace.write_text("[\n" + ",\n".join(json.dumps(item) for item in samples) + "\n]\n")
            if index == 0:
                require(sample["start"] == 0, "initial scroll offset")
                actual.rename(self.output / "top.png")
            if direction > 0 and sample["shown"][-1] == ROWS - 1:
                require(len(seen) == ROWS, "missed images on the way down")
                actual.rename(self.output / "bottom.png")
                # The bottom viewport is also the first frame of the return trip.
                seen = set(sample["shown"])
                direction = -1
            elif direction < 0 and sample["shown"][0] == 0:
                require(len(seen) == ROWS, "missed images on the way up")
                actual.rename(self.output / "back.png")
                break
            last, previous_frame = sample["start"], sample["seq"]
            self.wheel(x + 12, y + 20, direction)
        else:
            raise AssertionError("did not reach the beginning again")
        self.project.record("scrolled", samples=len(samples), distinct=len(seen),
                            renderer=data["render_path"]["renderer"], trace_sha256=sha256(trace))

    def verify(self):
        p = self.project
        self.resize(960)

        def outside():
            item = p.query("outside")
            return item is not None and not item.get("bounds")

        until(outside, "outside control excluded from painted bounds", timeout=15)
        p.record("outside", clipped=True)
        self.scroll()
        self.resize(1160)
        until(lambda: ((p.query("outside") or {}).get("bounds") or {}).get("width") == 60,
              "partially revealed control")
        if self.native:
            p.click("outside")
        else:
            p.pointer("outside")
        until(lambda: (p.query("outside") or {}).get("name") == "Revealed", "click on visible part")
        p.record("resized", bounds=p.node("outside")["bounds"], clicked=True)
        self.screenshot(self.output / "resized.png")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dev-home", type=Path, required=True)
    parser.add_argument("--sdk", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--offline", action="store_true")
    parser.add_argument("--executable", help="installed Chromium executable")
    parser.add_argument("--native-only", action="store_true")
    args = parser.parse_args()
    args.out.mkdir(parents=True)
    from project_x11 import desktop

    NativeNotes = importlib.import_module("run-native-project").NativeNotes
    args.ime = False
    with tempfile.TemporaryDirectory(prefix="images-") as base:
        temp = Path(base)
        p = NativeNotes(args, temp)
        p.source.write_text(gallery())
        p.run(["npm", "run", "typecheck"])
        p.run(["npm", "run", "build"])
        source = sha256(p.source)
        p.record("prepared", source_sha256=source, release_sha256=sha256(p.root / "dist/app.js"))
        environment = p.env
        with desktop(temp, p.env) as env:
            p.env = env
            with p.start("initial", 1, False, controls=("gallery",)):
                Gallery(p).verify()
        if args.native_only:
            return

        from playwright.sync_api import sync_playwright

        p.env = environment
        with sync_playwright() as playwright:
            browser = playwright.chromium.launch(executable_path=args.executable)
            try:
                web = importlib.import_module("run-web-project").Project(args, temp, browser, existing=p)
                require(sha256(web.source) == source, "gallery source changed between hosts")
                with web.start(False, control="gallery"):
                    web.check_map("gallery", reverse=True)
                    Gallery(web).verify()
                web.record("shared-source", source_sha256=source,
                           engine=engine_version(web.report["events"], paired=True))
            finally:
                browser.close()


if __name__ == "__main__":
    main()
