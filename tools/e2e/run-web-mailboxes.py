#!/usr/bin/env python3
"""Measure real WASI mailboxes in the static site and a separate reload fixture."""
import argparse
import json
from pathlib import Path
import runpy
import shutil
from urllib.parse import parse_qs, urlsplit

from playwright.sync_api import sync_playwright

product = runpy.run_path(str(Path(__file__).with_name("run-web-product.py")))
MIB = 1 << 20
FULL = 25 * MIB + 8 * 4
SHELL = MIB + 4
BOOKS = 8 * MIB + 4

# Observe the host instance and the actual buffers sent to real Workers.
# No application handlers, messages, allocation sizes or clocks are replaced.
OBSERVE = """
window.sent = [];
const post = Worker.prototype.postMessage;
Worker.prototype.postMessage = function (data, ...rest) {
  if (data?.mailbox instanceof SharedArrayBuffer) {
    sent.push({app:JSON.parse(data.boot.manifest).artifact_id, bytes:data.mailbox.byteLength});
  }
  return post.call(this, data, ...rest);
};
import(location.origin + "/cavetto-spidermonkey.js").then(({SpiderMonkeyWorker}) => {
  const send = SpiderMonkeyWorker.prototype.postMessage;
  SpiderMonkeyWorker.prototype.postMessage = function (data) {
    window.host ??= this;
    return send.call(this, data);
  };
});
"""

# Test-only host for the reload-capable branch. It serves the installed
# packages through a fixture transport, not a live Preview server or HUD.
RELOAD = """
import init, * as rune from "/pkg/cavetto_rune_web_host.js";
import { SpiderMonkeyWorker } from "/cavetto-spidermonkey.js";
const marker = document.createElement("meta");
marker.name = "cavetto-page";
marker.content = "fixture";
document.head.append(marker);
await init();
const candidate = await (await fetch("/apps/shell.js.json")).json();
candidate.feed = ["One", "Two"].map((title, i) => ({
  reader:{id:String(i).repeat(64),title,pages:[title]},text:title
}));
candidate.hasDeck = true;
const validate = (batches, reset) => rune.cavetto_web_validate_batches(JSON.stringify(batches), reset);
const runtime = new SpiderMonkeyWorker(validate);
const pending = new Map();
let sequence = 0;
window.__cavettoWebHostOnFrame = () => {};
window.__cavettoWebHostOnEvents = (_, input) => {
  const id = ++sequence;
  pending.set(id, input);
  runtime.postMessage({type:"dispatch_events", id, resolveInput:() => JSON.parse(input.resolve())});
};
runtime.onerror = err => {
  document.querySelector("#retry").hidden = false;
  document.querySelector("#status").textContent = err.message;
  throw err;
};
runtime.onmessage = ({data}) => {
  if (data.type === "reset_scene") {
    const before = window.drawStats();
    rune.cavetto_web_reset_scene();
    window.resetDraw = {before, reset:window.drawStats()};
  }
  if (data.type === "emit") rune.cavetto_web_commit_batch(JSON.stringify(data.batchJson));
  if (data.type === "ready") document.querySelector("#startup").hidden = true;
  if (data.type === "cmd_result") {
    pending.get(data.id)?.free();
    pending.delete(data.id);
    if (data.id === "reload") window.result = data;
  }
};
window.drawStats = () => JSON.parse(rune.cavetto_web_render_stats());
window.reloadCandidate = () => {
  window.result = null;
  runtime.postMessage({type:"hot_reload", id:"reload", candidate});
};
// Start one below the last distinct generation shared with JS. Keep the
// current workers usable if another replacement would alias their input.
rune.cavetto_web_start(innerWidth, innerHeight, BigInt(Number.MAX_SAFE_INTEGER - 1));
runtime.postMessage({type:"init", candidate});
"""


def exercise(browser, site, out, reload):
    mode = "reload-fixture" if reload else "static"
    requests = []
    page = browser.new_page(viewport={"width": 1170, "height": 960})
    page.add_init_script(OBSERVE)
    report = {"browser": browser.version, "mode": mode, "steps": [], "errors": []}
    page.on("pageerror", lambda e: report["errors"].append(str(e)))

    def bundle(route):
        name = parse_qs(urlsplit(route.request.url).query)["bundle"][0]
        assert name in {"dist/" + path.stem for path in (site / "apps").glob("*.js.json")}
        route.fulfill(path=site / "apps" / (Path(name).name + ".json"), content_type="application/json")

    if reload:
        page.route("**/start.js", lambda route: route.fulfill(body=RELOAD, content_type="text/javascript"))
        page.route("**/bridge/source?**", bundle)

    def node(key, after=0, text=""):
        result = page.wait_for_function(product["LOOKUP"], timeout=12000,
                                        arg=dict(snapshot=snapshot, id=key, text=text, after=after))
        try:
            return result.json_value()
        finally:
            result.dispose()

    def click(key, target=None, text=""):
        start = node(key)
        box = start["bounds"]
        point = [box["x"] + box["width"] / 2, box["y"] + box["height"] / 2]
        assert page.evaluate("([x,y]) => document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')", point)
        page.mouse.click(*point)
        if target:
            end = node(target, start["revision"], text)
            assert end["frame"] > start["frame"]
            report["steps"].append(dict(click=key, point=point, target=target, result=end))
            return end["name"]

    def usage(stage, reserved):
        observed = page.evaluate("host.mailboxUsage")
        report[stage] = observed
        assert observed["reservedBytes"] == reserved, observed
        return observed

    def limit(value):
        page.evaluate("n => host.setMailboxLimit(n)", value)

    def replace():
        page.evaluate("reloadCandidate()")
        return page.wait_for_function("() => window.result", timeout=40000).json_value()

    def workers():
        return {w for w in page.workers if w.url.endswith("cavetto-spidermonkey-worker.js")}

    def live_workers():
        # Chromium may deliver target-closed after a replacement has painted.
        for _ in range(60):
            if len(workers()) <= 8:
                break
            page.wait_for_timeout(100)
        assert len(workers()) == 8, len(workers())
        return workers()

    try:
        with product["serve"](site, requests) as origin:
            page.goto(origin)
            page.wait_for_function("() => startup.hidden || !retry.hidden", timeout=70000)
            assert page.is_hidden("#startup"), page.inner_text("#status")
            snapshot = page.evaluate_handle(
                "async () => (await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")
            usage("initial", FULL)
            assert len(workers()) == 8
            initial = workers()
            observed = page.evaluate("sent")
            assert sum(item["bytes"] for item in observed) == FULL
            assert dict((x["app"], x["bytes"]) for x in observed)["books:release"] == BOOKS
            click("nav-reader", "article-title")
            title = click("article-next", "article-title", "Two" if reload else "Bring your own")
            page.screenshot(path=out / (mode + "-reader.png"))
            if reload:
                # A second generation fits up to Images, but Books is one byte
                # too large. No quota can be supplied by a candidate manifest.
                limit(2 * FULL - SHELL - 1)
                error = replace()
                report["denied"] = error
                assert not error["ok"] and "mailbox budget exceeded for books" in error["error"], error
                assert len(page.evaluate("sent.filter(x=>x.app==='books:release')")) == 1
            else:
                limit(FULL + SHELL - 1)
                click("skin-deck")
                page.wait_for_selector("#notice:not([hidden])", timeout=10000)
                report["denied"] = page.inner_text("#notice span")
                page.click("#notice button")
                assert len(page.evaluate("sent")) == 8
            usage("afterDenial", FULL)
            click("article-larger", "article-size", "20 px")
            assert node("article-title")["name"] == title
            assert live_workers() == initial
            page.screenshot(path=out / (mode + "-continued.png"))
            if reload:
                assert page.evaluate("window.resetDraw === undefined")
                limit(2 * FULL)
                assert replace()["ok"]
                node("home")
                draws = page.evaluate("({...window.resetDraw, after:drawStats()})")
                report["reloadDraws"] = draws
                before, reset, after = (draws[key] for key in ("before", "reset", "after"))
                assert before["generation"] > 0 and before["render_path"]["renderer"] in ("cpu", "gpu")
                # At the synchronous reset no frame belongs to the new scene.
                # The lifetime frame count survives, the old paint data must not.
                assert reset["drawn_frames"] == before["drawn_frames"]
                assert reset["render_path"] is None and reset["virtual_lists"] == []
                assert all(reset[k] == 0 for k in (
                    "generation", "revision", "visible_scene_nodes", "drawn_content_blur_nodes",
                    "drawn_backdrop_blur_nodes", "drawn_group_opacity_nodes"))
                assert after["drawn_frames"] > before["drawn_frames"]
                assert before["generation"] == 2**53 - 2
                assert after["generation"] == 2**53 - 1 and after["revision"] > 0
                assert after["render_path"]["renderer"] in ("cpu", "gpu")
                peak = 2 * FULL
            else:
                limit(FULL + SHELL)
                click("skin-deck", "skin-badge", "Cavetto Deck")
                assert node("article-title")["name"] == title
                peak = FULL + SHELL
            assert usage("recovered", FULL)["peakBytes"] == peak
            click("nav-books", "book-empty")
            page.screenshot(path=out / (mode + "-books.png"))
            assert len(live_workers() & initial) == (0 if reload else 7)
            if reload:
                current = live_workers()
                before = page.evaluate("drawStats()")
                denied = report["exhausted"] = replace()
                assert not denied["ok"] and "Web generation exhausted" in denied["error"], denied
                assert live_workers() == current
                # Direct reset must also decline before losing the last paint.
                error = page.evaluate("""async () => {
                  const rune = await import('/pkg/cavetto_rune_web_host.js');
                  try { rune.cavetto_web_reset_scene(); } catch (e) { return String(e); }
                }""")
                assert error == "Web generation exhausted", error
                after = page.evaluate("drawStats()")
                for key in ("generation", "revision", "visible_scene_nodes", "render_path"):
                    assert after[key] == before[key], (before, after)
                click("nav-reader", "article-title")
                assert usage("retained", FULL) == report["recovered"]
            report["sent"] = page.evaluate("sent")
            if reload:
                # A second coordinator on the very same JS page must neither
                # borrow the first one's allowance nor release its live bytes.
                report["other"] = page.evaluate("""async limit => {
                  const {SpiderMonkeyWorker} = await import('/cavetto-spidermonkey.js');
                  const other = new SpiderMonkeyWorker(() => { throw Error("fixture rejected scene"); });
                  for (const n of [-1, 1.5, Infinity, Number.MAX_SAFE_INTEGER + 1]) {
                    try { other.setMailboxLimit(n); throw Error("accepted invalid budget"); }
                    catch (err) { if (!(err instanceof RangeError)) throw err; }
                  }
                  const pkg = await (await fetch('/apps/shell.js.json')).json();
                  const fail = candidate => new Promise((resolve, reject) => {
                    other.onmessage = () => reject(Error("unexpected publication"));
                    other.onerror = err => resolve({usage:other.mailboxUsage, error:err.message});
                    other.postMessage({type:"init", candidate});
                  });
                  other.setMailboxLimit(0);
                  const denied = await fail(pkg);
                  other.setMailboxLimit(limit);
                  const malformed = await fail({...pkg, source:pkg.source + " "});
                  const rejected = await fail(pkg);
                  return {denied, malformed, rejected};
                }""", SHELL)
                other = report["other"]
                assert other["denied"]["usage"]["peakBytes"] == 0
                assert "mailbox budget" in other["denied"]["error"]
                assert other["malformed"]["error"] != "fixture rejected scene"
                assert other["rejected"]["error"] == "fixture rejected scene"
                for attempt in other.values():
                    assert attempt["usage"]["reservedBytes"] == 0
                assert other["rejected"]["usage"]["peakBytes"] == SHELL
                assert usage("isolated", FULL) == report["recovered"]
            assert not report["errors"], report["errors"]
            assert not any(path.startswith("/bridge/") for path in requests)
            report["passed"] = True
    finally:
        if not report.get("passed"):
            page.screenshot(path=out / (mode + "-failure.png"))
        (out / (mode + ".json")).write_text(json.dumps(report, indent=2))
        page.context.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--site", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--executable", default=shutil.which("chromium"))
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=args.executable)
        for reload in (False, True):
            exercise(browser, args.site.resolve(), args.out, reload)
        browser.close()
