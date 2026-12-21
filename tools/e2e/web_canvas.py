"""Real Web Preview input against a built workspace or unpacked kit."""

import argparse
from contextlib import contextmanager
import hashlib
import importlib
import json
import os
from pathlib import Path
import shutil
import subprocess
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


@contextmanager
def browser_context(playwright, options, temp, real_visibility):
    viewport = {"width":options.width, "height":options.height}
    if not real_visibility:
        browser = playwright.chromium.launch(executable_path=options.executable)
        try:
            yield browser.new_context(viewport=viewport)
        finally:
            browser.close()
        return

    # Playwright normally forces every tab to be focused and visible, even
    # when navigating between real tabs. Attach to a private, loopback-only
    # Chromium with no default overrides to exercise its visibility policy.
    from browser_launcher import CHROMIUM_FLAGS
    profile = temp / "visibility-profile"
    profile.mkdir(mode=0o700)
    process = subprocess.Popen([
        options.executable or playwright.chromium.executable_path, *CHROMIUM_FLAGS,
        "--headless=new", "--remote-debugging-address=127.0.0.1", "--remote-debugging-port=0",
        f"--user-data-dir={profile}", "about:blank"
    ], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        def ready():
            if process.poll() is not None:
                raise RuntimeError("Chromium stopped during startup")
            marker = profile / "DevToolsActivePort"
            lines = marker.read_text().splitlines() if marker.exists() else []
            return int(lines[0]) if len(lines) >= 2 else None

        port = foundation.until(ready, 20)
        browser = playwright.chromium.connect_over_cdp(f"http://127.0.0.1:{port}", no_defaults=True)
        try:
            context = browser.contexts[0]
            context.on("page", lambda page: page.set_viewport_size(viewport))
            yield context
        finally:
            browser.close()
    finally:
        process.terminate()
        try:
            process.wait(timeout=15)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(timeout=5)


def run_canvas(options, driver, *args, real_visibility=False, viewport=(1152, 1040)):
    if not __debug__:
        raise RuntimeError("Canvas checks require Python assertions")
    options.android_serial = options.ios_udid = None
    options.signed = False
    options.width, options.height = viewport
    env = dict(os.environ)
    with tempfile.TemporaryDirectory(prefix="cavetto-web-") as temp, sync_playwright() as playwright:
        with browser_context(playwright, options, Path(temp), real_visibility) as context:
            if options.storage == "IndexedDB":
                context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
            foundation.verify(options, env, Path(temp), context,
                              driver=lambda **kw: driver(options, context, *args, **kw))


class Canvas:
    """Use the public CLI for bounds and painted results only. Click the actual canvas."""

    def __init__(self, options, browser, cli, boots):
        self.options, self.browser, self.cli = options, browser, cli
        self.report = {"profile": options.profile, "browser": browser.browser.version,
                       "boots": boots, "clicks": [], "captures": {}, "inputs": {}}
        suffix = ".js" if options.profile == "release" else ".debug.js"
        apps = ("shell", "feed-reader", "staging-board", "file-manager", "home", "images", "books", "video")
        paths = [Path(options.web_bridge), Path(options.cli), options.feed,
                 *sorted(Path("pkg").glob("cavetto_video.*")),
                 *sorted(Path("platforms/web").glob("cavetto-*.*")),
                 *sorted(Path("pkg").glob("Inter-*.ttf")),
                 *sorted(Path("pkg/snippets").rglob("*.js")),
                 Path("pkg/cavetto_spidermonkey.wasm"), Path("pkg/cavetto_rune_web_host.js"),
                 Path("pkg/cavetto_rune_web_host_bg.wasm"), *(Path("dist") / (app + suffix) for app in apps)]
        deck = Path("dist") / ("shell-deck" + suffix)
        if deck.is_file():
            paths.append(deck)
        for path in paths:
            with path.open("rb") as source:
                name = str(path) if "snippets" in path.parts else path.name
                self.report["inputs"][name] = hashlib.file_digest(source, "sha256").hexdigest()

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
        rect = self.page.locator("canvas[data-rune-canvas]").bounding_box()
        x = rect["x"] + bounds["x"] + bounds["width"] / 2
        y = rect["y"] + bounds["y"] + bounds["height"] / 2
        hit = self.page.evaluate(
            "([x,y]) => document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')", [x, y])
        assert hit, (name, x, y)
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

    def check_frame(self):
        """Correlate Rune's draw receipt, staged faces, raw PNG and Chromium pixels."""
        from PIL import Image, ImageChops, ImageStat

        def ready():
            state = self.page.evaluate("async () => (await (await fetch('/bridge/state')).json()).browserReports")
            return state if state and state.get("workerBooted") else None

        runtime = foundation.until(ready, 15)
        assert runtime["backend"] == "rune"
        first = runtime["firstContentFrame"]
        assert first["frameSeq"] > 0 and first["revision"] > 0
        assert first["renderer"] in ("cpu", "webgpu") and runtime["renderer"] in ("cpu", "webgpu")
        assert 0 < runtime["firstFrameMs"] <= runtime["firstInteractiveMs"]
        stages = runtime["spiderMonkeyBoot"]
        for stage in ("connectMs", "modulesMs", "storageCheckMs", "workerBootMs", "waitForPaintMs"):
            assert 0 <= stages[stage] <= runtime["firstInteractiveMs"] + 1, stages
        # Engine compilation and storage diagnostics overlap. Workers wait for both.
        critical = max(stages["modulesMs"], stages["storageCheckMs"]) + stages["workerBootMs"]
        assert critical <= stages["modulesMs"] + stages["hostAndAppsMs"] + 1, stages
        assert stages["connectMs"] + critical + stages["waitForPaintMs"] <= runtime["firstInteractiveMs"] + 1, stages
        assert self.page.locator("#cavetto-startup").is_hidden()
        assert not self.page.locator("#cavetto-preview-hud").evaluate("el => el.inert")
        snapshots = self.page.evaluate("""async () => {
            const {cavetto_web_snapshot,cavetto_web_render_stats} = await import("/pkg/cavetto_rune_web_host.js");
            const full = cavetto_web_snapshot(), geometry = cavetto_web_snapshot(false);
            const {sceneSnapshot,gcp,...rest} = JSON.parse(full);
            const encoder = new TextEncoder();
            return {fullBytes:encoder.encode(full).length, geometryBytes:encoder.encode(geometry).length,
                    renderPath:JSON.parse(cavetto_web_render_stats()).render_path,
                    hasTree:!!(sceneSnapshot && gcp?.root),
                    matches:JSON.stringify(rest) === JSON.stringify(JSON.parse(geometry))};
        }""")
        assert snapshots["hasTree"] and snapshots["matches"], snapshots
        assert snapshots["renderPath"]["renderer"] in ("cpu", "gpu"), snapshots
        for key in ("adapted_transforms", "omitted_content_blurs"):
            assert snapshots["renderPath"][key] >= 0, snapshots
        assert 0 < snapshots["geometryBytes"] < snapshots["fullBytes"], snapshots
        fonts = self.page.evaluate("""() => performance.getEntriesByType('resource')
            .filter(r=>r.name.endsWith('.ttf')).map(r=>[new URL(r.name).pathname,r.responseEnd,r.decodedBodySize])""")
        for weight in ("Regular", "Medium", "SemiBold"):
            asset = f"pkg/Inter-{weight}.ttf"
            expected = Path(asset).stat().st_size
            assert any(path == "/" + asset and size == expected and end <= runtime["firstFrameMs"] + 1
                       for path, end, size in fonts), (asset, fonts)
        # Capture both paths without the Preview toolbar in the comparison.
        name = "frame-" + str(len(self.report["boots"]))
        path = self.options.out / (name + "-canvas.png")
        receipt = self.cli("capture", "--out", str(path))
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        assert receipt["artifact"]["sha256"] == digest
        self.report["captures"][path.stem] = digest
        self.snapshot(name)
        with Image.open(path) as canvas, Image.open(self.options.out / (name + ".png")) as screen:
            assert canvas.size == screen.size
            region = (0, 48, screen.width, screen.height)
            raw = canvas.convert("RGBA").crop(region)
            visible = screen.convert("RGB").crop(region)
            opaque = raw.getchannel("A").point(lambda a: 255 if a >= 250 else 0)
            coverage = ImageStat.Stat(opaque).mean[0] / 255
            assert coverage > .05, ("no opaque application content", coverage)
            source = raw.convert("RGB")
            spread = [max(ImageStat.Stat(image, opaque).stddev) for image in (source, visible)]
            error = max(ImageStat.Stat(ImageChops.difference(source, visible), opaque).mean)
            assert min(spread) > 5 and error < 20, ("blank or mismatched Rune output", spread, error)
        self.report.setdefault("draws", []).append({
            "first": first, "firstFrameMs": runtime["firstFrameMs"], "interactiveMs": runtime["firstInteractiveMs"],
            "renderer": runtime["renderer"], "fallback": runtime.get("gpuFallback"), "fonts": fonts,
            "snapshots": snapshots,
            "opaqueFraction": coverage, "stddev": spread, "maxChannelMeanError": error,
        })

    def finish(self, label):
        assert self.report["boots"] and self.report["clicks"]
        (self.options.out / "report.json").write_text(json.dumps(self.report, indent=2, ensure_ascii=False) + "\n")
        print(label, self.options.storage, len(self.report["clicks"]))
