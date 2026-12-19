"""Real Web Preview input against a built workspace or unpacked kit."""

import argparse
import hashlib
import importlib
import json
import os
from pathlib import Path
import shutil
import tempfile

from playwright.sync_api import sync_playwright

foundation = importlib.import_module("run-foundation-cli")


def canvas_parser(description, feed="apps/foundation/welcome.xml"):
    parser = argparse.ArgumentParser(description=description)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--web-bridge", default="target/debug/cavetto-web-bridge")
    parser.add_argument("--cli", default="target/debug/cavetto-dev")
    parser.add_argument("--feed", type=Path, default=Path(feed))
    parser.add_argument("--profile", choices=["debug", "release"], default="release")
    parser.add_argument("--storage", choices=["OPFS", "IndexedDB"], default="OPFS")
    parser.add_argument("--executable", default=shutil.which("chromium"))
    return parser


def run_canvas(options, driver, *args):
    if not __debug__:
        raise RuntimeError("Canvas checks require Python assertions")
    options.android_serial = options.ios_udid = None
    options.signed = False
    options.width, options.height = 1152, 1040
    env = dict(os.environ)
    with tempfile.TemporaryDirectory(prefix="cavetto-web-") as temp, sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=options.executable,
                                             args=["--enable-unsafe-swiftshader"])
        try:
            context = browser.new_context(viewport={"width": options.width, "height": options.height})
            if options.storage == "IndexedDB":
                context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
            foundation.verify(options, env, Path(temp), context,
                              driver=lambda **kw: driver(options, context, *args, **kw))
        finally:
            browser.close()


class Canvas:
    """Use the public CLI for bounds and painted results only. Click the actual canvas."""

    def __init__(self, options, browser, cli, boots):
        self.options, self.browser, self.cli = options, browser, cli
        self.report = {"profile": options.profile, "browser": browser.browser.version,
                       "boots": boots, "clicks": [], "captures": {}, "inputs": {}}
        suffix = ".js" if options.profile == "release" else ".debug.js"
        apps = ("shell", "feed-reader", "staging-board", "file-manager", "home", "images", "books", "video")
        paths = [Path(options.web_bridge), Path(options.cli), options.feed,
                 *sorted(Path("platforms/web").glob("cavetto-*.*")),
                 Path("pkg/cavetto_spidermonkey.wasm"), Path("pkg/cavetto_gpui_web_host.js"),
                 Path("pkg/cavetto_gpui_web_host_bg.wasm"), *(Path("dist") / (app + suffix) for app in apps)]
        deck = Path("dist") / ("shell-deck" + suffix)
        if deck.is_file():
            paths.append(deck)
        for path in paths:
            with path.open("rb") as source:
                self.report["inputs"][path.name] = hashlib.file_digest(source, "sha256").hexdigest()

    @property
    def page(self):
        return self.browser.pages[-1]

    def read(self, name, minimum=0):
        data = self.cli("query", "--id", name)
        if not data["boundsConsistent"] or data["sceneRevision"] < minimum:
            return None
        matches = data.get("matches", [])
        if len(matches) != 1:
            return None
        return matches[0], data["sceneRevision"]

    def node(self, name, text="", minimum=0):
        def find():
            result = self.read(name, minimum)
            return result if result and text in result[0].get("name", "") else None

        try:
            return foundation.until(find, 20)
        except TimeoutError as error:
            self.snapshot("missing-" + name)
            raise AssertionError(f"Expected visible {name!r} containing {text!r}") from error

    def click(self, name, expected, text="", *, files=None):
        target, before = self.node(name)
        bounds = target["bounds"]
        rect = self.page.locator("canvas").first.bounding_box()
        x = rect["x"] + bounds["x"] + bounds["width"] / 2
        y = rect["y"] + bounds["y"] + bounds["height"] / 2
        actual = self.page.evaluate("([x,y]) => document.elementFromPoint(x,y)?.tagName", [x, y])
        assert actual == "CANVAS", (name, actual, x, y)
        if files is None:
            self.page.mouse.click(x, y)
        else:
            with self.page.expect_file_chooser(timeout=15000) as chooser:
                self.page.mouse.click(x, y)
            assert not chooser.value.is_multiple()
            chooser.value.set_files(files)
        item, committed = self.node(expected, text, before + 1)
        self.report["clicks"].append({"id": name, "point": [x, y], "before": before,
                                      "committed": committed, "observed": expected})
        print(f"{name} → {expected} at {committed}", flush=True)
        return item

    def snapshot(self, name, clip=None):
        data = self.page.screenshot(path=self.options.out / (name + ".png"), clip=clip, timeout=30000)
        digest = hashlib.sha256(data).hexdigest()
        self.report["captures"][name] = digest
        return digest

    def finish(self, label):
        (self.options.out / "report.json").write_text(json.dumps(self.report, indent=2, ensure_ascii=False) + "\n")
        print(label, self.options.storage, len(self.report["clicks"]))
