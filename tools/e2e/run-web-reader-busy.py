#!/usr/bin/env python3
"""FTR-ECO-003: Reader source controls during a real Web Board save.

Use the five participating release bundles and browser storage. Frames replace
the VM transport. No picker gestures, OPML bindings or access grants are injected.
"""
import argparse
import hashlib
import json
from pathlib import Path
from xml.etree import ElementTree

from playwright.sync_api import sync_playwright

from foundation_task import hold_writer

ROOT = Path(__file__).resolve().parents[2]
ORIGIN = "http://127.0.0.1/"
START = """
async ({bundles, item, backend, selectable}) => {
  const {foundation, openLibrary} = await import("/cavetto-foundation.js");
  const localFiles = await import("/cavetto-local-file.js");
  const library = await openLibrary();
  if (library.backend !== backend) throw Error(library.backend);
  const states = [], attrs = new Map();
  function open(bundle, index) {
    let revision = 0;
    const batches = [];
    if (index > 4) {
      // No actions or provider data from unrelated, unmounted media applications.
      const empty = () => ({revision:++revision, nodes:1, batches:[]});
      return {initial:empty(), close() {}, dispatch:empty, fitsMailbox:() => true};
    }
    const frame = document.createElement("iframe");
    document.body.append(frame);
    const vm = frame.contentWindow;
    vm.cavettoEmit = raw => {
      const batch = JSON.parse(raw);
      if (index === 1) for (const [op, id, key, value] of batch) {
        if (op === "attr") {
          if (!attrs.has(id)) attrs.set(id, {});
          attrs.get(id)[key] = value;
        } else if (op === "remove") attrs.delete(key);
      }
      batches.push(batch);
    };
    const script = vm.document.createElement("script");
    script.textContent = bundle.source;
    vm.document.body.append(script);
    function result(reply) {
      vm.__cavettoTick();
      return {reply, batches:batches.splice(0), revision:++revision, nodes:1};
    }
    return {initial:result(), fitsMailbox:() => true, close:() => frame.remove(), dispatch(input) {
      if (input.message) {
        if (input.message.type === "state") states[index] = input.message.value;
        return result(vm.__cavettoReceive(input.message));
      }
      for (const event of input) {
        if (!vm.__cavettoDispatchEvent({publicId:event.public_id, eventType:"click"})) throw Error(event.public_id);
      }
      return result();
    }};
  }
  const resources = {
    canSelectFeed:selectable,
    bundle:name => bundles[name] ?? {manifest:JSON.stringify({artifact_id:name.slice(0,-3) + ":release"})},
  };
  let wake, wakes = 0, observed = 0;
  const host = await foundation({...bundles["shell.js"], feed:[item], feedSource:"welcome"},
    open, () => { wakes++; wake?.(); }, () => {}, resources, localFiles);
  let turn = host.initial;
  window.click = async (owner, id) => {
    turn = await host.dispatch([{scene_revision:turn.revision, target_node_id:owner * 2**32 + 1,
      phase:"target", event_type:"click", public_id:id}]);
  };
  window.inspectReader = () => {
    const node = id => [...attrs.entries()].find(([, a]) => a.id === id);
    const feed = states[1].feed, button = node("reader-open-feed")?.[1];
    return {busy:!!feed.saveBusy, pending:feed.pending, allowed:feed.canOpen,
      body:node("article-body")?.[0], button:button?.name, disabled:button?.disabled === true,
      opml:!!node("reader-open-opml"), saving:host.saving(), task:states[3]?.task, status:states[0].status};
  };
  window.arm = () => { observed = wakes; };
  window.finish = async () => {
    while (host.saving()) {
      if (wakes === observed) await new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(Error("Missing save wake")), 10000);
        wake = () => { clearTimeout(timer); wake = undefined; resolve(); };
      });
      observed = wakes;
      const next = await host.poll();
      if (next) turn = next;
    }
  };
  window.saved = async () => {
    const {receipt, task} = states[3];
    return {receipt, task, text:new TextDecoder().decode(await library.readHome(receipt.file))};
  };
  await click(4, "nav-reader");
  await click(1, "collect");
  await click(2, "save-as");
}
"""


def serve(route):
    url = route.request.url
    if url == ORIGIN:
        route.fulfill(content_type="text/html", body="<!doctype html><body></body>")
    elif url.startswith(ORIGIN + "cavetto-") and url.endswith(".js") and "/" not in url[len(ORIGIN):]:
        route.fulfill(content_type="text/javascript", path=ROOT / "platforms/web" / url[len(ORIGIN):])
    else:
        route.abort()


def exercise(browser, bundles, item, backend, selectable):
    context = browser.new_context()
    context.route("**/*", serve)
    if backend == "IndexedDB":
        context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
    page = context.new_page()
    page.goto(ORIGIN)
    run = page.evaluate
    run(START, dict(bundles=bundles, item=item, backend=backend, selectable=selectable))
    with hold_writer(None, page, "cavetto-foundation"):
        run("click(3, 'save-documents')")
        run("click(0, 'nav-home')")
        run("click(4, 'nav-reader')")
        run("click(1, 'reader-source-menu')")
        during = run("inspectReader()")
        print(backend, "waiting", during, flush=True)
        assert during["saving"] and during["task"]["phase"] == "waiting"
        assert during["busy"] and not during["pending"]
        assert during["allowed"] == selectable and not during["opml"]
        if selectable:
            assert during["disabled"] and during["button"] == "Saving…"
        else:
            assert not during.get("button")
        run("arm()")
    run("finish()")
    after = run("inspectReader()")
    assert not after["saving"] and not after["busy"] and not after["pending"]
    assert after["body"] == during["body"] and after["body"]
    assert after["allowed"] == selectable and not after["opml"]
    assert not after["disabled"] and after.get("button") == ("Open feed" if selectable else None)
    run("click(0, 'nav-home')")
    run("click(4, 'nav-files')")
    result = run("saved()")
    assert result["task"]["id"] == during["task"]["id"] and result["task"]["phase"] == "finished"
    assert result["receipt"]["status"] == "saved" and result["text"] == item["text"]
    assert result["receipt"]["sha256"] == item["reader"]["id"]
    print(backend, "PASS", "selectable" if selectable else "unavailable", flush=True)
    context.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, default=ROOT / "dist")
    parser.add_argument("--executable")
    parser.add_argument("--storage", choices=("OPFS", "IndexedDB"), default="OPFS")
    args = parser.parse_args()
    bundles = {}
    for app in ("shell", "home", "feed-reader", "staging-board", "file-manager"):
        name = app + ".js"
        source = (args.dist / name).read_text(encoding="utf-8")
        manifest = (args.dist / (name + ".manifest.json")).read_text(encoding="utf-8")
        assert hashlib.sha256(source.encode()).hexdigest() == json.loads(manifest)["artifact_digest"]
        bundles[name] = dict(source=source, manifest=manifest)
    entry = ElementTree.parse(ROOT / "apps/foundation/welcome.xml").find("./channel/item")
    title, body = entry.findtext("title"), entry.findtext("description")
    text = f"{title}\n\n{body}\n"
    item = dict(text=text, reader=dict(id=hashlib.sha256(text.encode()).hexdigest(), title=title, pages=[body]))
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=args.executable)
        for selectable in (True, False):
            exercise(browser, bundles, item, args.storage, selectable)
        browser.close()


if __name__ == "__main__":
    main()
