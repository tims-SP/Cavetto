#!/usr/bin/env python3
"""Exercise Reader → Board → Files with release applications and OPFS or IndexedDB.

Run node tools/build.mjs --foundation --profile=release first. This fixture feeds
normalized Reading Desk articles into the Web coordinator. Iframes supply the
VM transport. The original tools/test_core_desktop.py covers RSS decoding,
Rune painting, OS input, and abrupt process loss.
"""
import argparse
import base64
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
from xml.etree import ElementTree

from playwright.sync_api import sync_playwright


ROOT = Path(__file__).resolve().parents[2]
FEED = ROOT / "apps/foundation/feed.xml"
APPS = ("shell", "shell-deck", "feed-reader", "staging-board", "file-manager",
        "home", "images", "books", "video")
ORIGIN = "http://127.0.0.1:18879/"

SCENARIO = r"""
async ({pins, records, reboot, shellLayout, backend}) => {
  const {foundation, openLibrary} = await import("/cavetto-foundation.js");
  const check = (ok, why) => { if (!ok) throw Error(why); };
  const library = await openLibrary();
  check(library.backend === backend, "unexpected browser storage: " + library.backend);
  const surfaces = [];
  const steps = [];
  const lifecycle = {opened:0, aborted:0, lateEmits:0, lateWakes:0};
  let closed = false;
  let omitDeckRoute = false;
  let omittedDeckRoute = false;

  // Initial providers use their map index. A replacement Shell passes
  // startup options and still belongs to surface zero.
  function open(bundle, options) {
    const owner = Number.isInteger(options) ? options : 0;
    options?.signal?.throwIfAborted();
    const frame = document.createElement("iframe");
    document.body.append(frame);
    const vm = frame.contentWindow;
    const lifetime = new AbortController();
    const surface = {nodes:new Map(), state:null, signal:lifetime.signal};
    lifecycle.opened++;
    lifetime.signal.addEventListener("abort", () => lifecycle.aborted++, {once:true});
    const mounted = surfaces[owner] ??= [];
    mounted.push(surface);
    const {nodes} = surface;
    const omitRoute = omitDeckRoute && JSON.parse(bundle.manifest).artifact_id === "shell-deck:release";
    let batches = [];
    let revision = 0;
    vm.cavettoEmit = raw => {
      if (lifetime.signal.aborted) { lifecycle.lateEmits++; return; }
      const batch = JSON.parse(raw).filter(([op, , attr, value]) => {
        if (!omitRoute || op !== "attr" || attr !== "id" || value !== "nav-apps") return true;
        omittedDeckRoute = true;
        return false;
      });
      batches.push(batch);
      for (const [op, id, key, value, data] of batch) {
        if (op === "create") nodes.set(id, {text:data ?? "", attrs:{}, clicks:false});
        else if (op === "insert") nodes.get(key).parent = id;
        else if (op === "remove") nodes.get(key).parent = undefined;
        else if (op === "attr") nodes.get(id).attrs[key] = value;
        else if (op === "text") nodes.get(id).text = key;
        else if (op === "event" && key === "click") nodes.get(id).clicks = value === true;
      }
    };
    const script = vm.document.createElement("script");
    script.textContent = bundle.source;
    vm.document.body.append(script);
    function result(reply) {
      vm.__cavettoTick();
      const view = {reply, batches, revision:++revision, nodes:nodes.size};
      batches = [];
      return view;
    }
    return {
      initial:result(),
      signal:lifetime.signal,
      close(reason) {
        if (lifetime.signal.aborted) return;
        lifetime.abort(reason);
        const index = mounted.indexOf(surface);
        if (index !== -1) mounted.splice(index, 1);
        frame.remove();
      },
      fitsMailbox:() => true,
      dispatch(input) {
        check(!lifetime.signal.aborted, "dispatch to retired application");
        if (input.message) {
          if (input.message.type === "state") surface.state = input.message.value;
          return result(vm.__cavettoReceive(input.message));
        }
        for (const event of input) {
          check(vm.__cavettoDispatchEvent({publicId:event.public_id, eventType:event.event_type,
            targetNodeId:event.target_node_id}), "application did not accept " + event.public_id);
        }
        return result();
      },
    };
  }

  async function bundle(name) {
    check(pins[name], "unexpected application bundle " + name);
    const response = await fetch("/apps/" + name + ".json", {integrity:pins[name], credentials:"omit"});
    check(response.ok, "application bundle unavailable");
    return {...await response.json(), builtinIntegrity:pins[name]};
  }

  const wake = () => { if (closed) lifecycle.lateWakes++; };
  const host = await foundation({...await bundle("shell.js"), feed:records, feedSource:"welcome"},
    open, wake, () => {}, {bundle});
  let turn = host.initial;
  const state = owner => surfaces[owner][0].state;

  function control(owner, publicId) {
    const {nodes} = surfaces[owner][0];
    function visible(id) {
      while (id !== undefined && id !== 1) id = nodes.get(id)?.parent;
      return id === 1;
    }
    return [...nodes].find(([id,node]) => node.attrs.id === publicId && visible(id));
  }

  function text(owner, publicId) {
    const controlNode = control(owner, publicId);
    check(controlNode, "missing rendered control " + publicId);
    const {nodes} = surfaces[owner][0];
    function content(id) {
      return nodes.get(id).text + [...nodes].filter(([, node]) => node.parent === id)
        .map(([child]) => content(child)).join("");
    }
    return content(controlNode[0]);
  }

  function clickEvent(owner, publicId) {
    const target = control(owner, publicId);
    check(target?.[1].clicks && !target[1].attrs.disabled, "unavailable control " + publicId);
    return {public_id:publicId, phase:"target", event_type:"click",
      target_node_id:owner * 2**32 + target[0], scene_revision:turn.revision};
  }

  async function click(owner, publicId) {
    turn = await host.dispatch([clickEvent(owner, publicId)]);
    steps.push({control:publicId, revision:turn.revision});
  }

  async function openBoard() {
    await click(0, "nav-home");
    await click(4, "nav-board");
  }

  async function save(button) {
    await click(3, button);
    return settled();
  }

  async function settled() {
    const deadline = performance.now() + 10000;
    while (host.saving()) {
      check(performance.now() < deadline, "save did not settle");
      await new Promise(requestAnimationFrame);
      turn = await host.poll() ?? turn;
    }
    return state(3)?.receipt;
  }

  async function cancelDuringAccessRead() {
    // Pause only the policy read inside the active save. All storage, VM
    // and stop requests still use the application's normal paths.
    const {BUILTIN_ACCESS_KEY} = await import("/cavetto-builtin-access.js");
    const dir = FileSystemDirectoryHandle.prototype;
    const originalRead = dir.getFileHandle;
    const before = JSON.stringify(await journal());
    let blocked = false, resume;
    const gate = new Promise(resolve => { resume = resolve; });
    dir.getFileHandle = async function(name, ...args) {
      if (!blocked && name === BUILTIN_ACCESS_KEY &&
          (await navigator.locks.query()).held.some(lock => lock.name === library.lock)) {
        blocked = true;
        await gate;
      }
      return originalRead.call(this, name, ...args);
    };
    try {
      await click(3, "save-documents");
      const deadline = performance.now() + 5000;
      while (!blocked && host.saving()) {
        check(performance.now() < deadline, "save never reached its access read");
        await new Promise(requestAnimationFrame);
      }
      check(blocked && state(3)?.task?.phase === "waiting", "missing cancellable access read");
      await click(3, "save-stop");
      check(state(3)?.task?.phase === "cancelling", "stop not accepted");
    } finally {
      dir.getFileHandle = originalRead;
      resume();
    }
    const pending = await settled();
    check(pending?.status === "cancelled", "stopped save returned " + pending?.status);
    check(JSON.stringify(await journal()) === before, "stopped save changed the journal");
    check(!(await library.list()).includes(original), "stopped save created a copy");
  }

  const article = records[1];
  const body = article.text;
  const filename = "article-" + article.reader.id.slice(0, 16) + ".txt";
  const original = "Documents/" + filename;
  const retry = "Archive/" + filename;
  const edited = "externally edited destination\n";
  const read = async path => new TextDecoder().decode(await library.readHome(path));
  const journal = () => library.read("last-save.json", null);
  const shell = () => library.read("shell.json", null);
  async function editOriginal() {
    // Change only the synthetic output, independently of the Cavetto writer.
    if (backend === "OPFS") {
      let directory = await navigator.storage.getDirectory();
      for (const part of ["cavetto-foundation", "home", "Documents"]) {
        directory = await directory.getDirectoryHandle(part);
      }
      const file = await directory.getFileHandle(filename);
      const writer = await file.createWritable();
      await writer.write(edited);
      await writer.close();
      return;
    }
    const db = await new Promise((resolve, reject) => {
      const request = indexedDB.open("cavetto-foundation");
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error);
    });
    try {
      await new Promise((resolve, reject) => {
        const tx = db.transaction("files", "readwrite");
        const request = tx.objectStore("files").openCursor(original);
        request.onsuccess = () => {
          if (!request.result) return tx.abort();
          request.result.update(new TextEncoder().encode(edited).buffer);
        };
        tx.oncomplete = resolve;
        tx.onabort = () => reject(tx.error ?? Error("missing original export"));
      });
    } finally {
      db.close();
    }
  }
  function selected() {
    check(text(2, "board-title") === article.reader.title, "wrong article on Board");
  }
  async function verifySaved(result, path) {
    check(result?.status === "saved" && result.file === path &&
      result.bytes === new TextEncoder().encode(body).length && result.sha256 === article.reader.id,
      "save receipt differs from the selected article");
    check(await read(path) === body, "exported bytes differ from the original article");
    const stored = (await journal())?.result;
    check(stored?.file === result.file && stored.status === result.status &&
      stored.bytes === result.bytes && stored.sha256 === result.sha256, "durable receipt differs");
    return result;
  }

  async function expectRefused(event, message) {
    try {
      await host.dispatch([event]);
    } catch (error) {
      check(error.message === message, "unexpected rejection: " + error.message);
      return;
    }
    throw Error("input was not rejected: " + event.public_id);
  }

  async function verifyShellLayout() {
    // A distinct fallback distinguishes a deleted preference from stored null.
    const preference = () => library.read("shell.json", "missing");
    if (reboot) {
      check(state(0).skin === "columns" && await preference() === "missing",
        "explicit reset did not survive restart");
      check((await library.read("workspace.json", null))?.theme === "light",
        "reset changed a separate workspace preference");
      await openBoard();
      selected();
      return {reboot, steps, lifecycle, skin:state(0).skin, resetPersisted:true};
    }

    await click(4, "nav-reader");
    await click(1, "article-next");
    await click(1, "collect");
    selected();
    await click(0, "skin-switch");
    check(state(0).skin === "rows" && (await preference()).skin === "rows",
      "could not establish a saved nondefault layout");
    const oldBoardClick = clickEvent(2, "board-read");
    const originalShell = surfaces[0][0];
    const originalPreference = JSON.stringify(await preference());

    // Reject an actual Shell/Deck candidate with one required route omitted
    // from its initial mutations. Its providers and transport remain real.
    omitDeckRoute = true;
    await expectRefused(clickEvent(0, "skin-deck"), "Incompatible workspace skin");
    omitDeckRoute = false;
    check(omittedDeckRoute && surfaces[0].length === 1 && surfaces[0][0] === originalShell &&
      !originalShell.signal.aborted,
      "the rejected candidate replaced the original Shell");
    check(state(0).skin === "rows" && JSON.stringify(await preference()) === originalPreference,
      "missing route changed the active layout or its preference");
    selected();
    await click(0, "skin-deck");
    check(state(0).skin === "deck" && surfaces[0][0] !== originalShell &&
      originalShell.signal.aborted && !surfaces[0][0].signal.aborted, "Shell was not replaced");
    await expectRefused(oldBoardClick, "Stale or mixed surface input");
    selected();
    check((await preference()).skin === "deck", "old input changed the saved layout");

    await click(0, "nav-settings");
    await click(0, "theme-light");
    await click(0, "settings-layout-reset");
    check(state(0).skin === "columns" && await preference() === "missing",
      "explicit reset did not remove the saved layout");
    check((await library.read("workspace.json", null))?.theme === "light",
      "reset changed a separate workspace preference");
    check(text(0, "shell-status") === "Shell layout reset", "missing reset confirmation");
    return {reboot, steps, lifecycle, skin:state(0).skin, staleInputRejected:true,
      missingRouteKeptPreference:true, resetClearedPreference:true};
  }

  try {
    check(turn.storage === backend, "host used the wrong browser storage");
    if (shellLayout) return await verifyShellLayout();
    let result;
    let conflict, cancelled;
    if (!reboot) {
      check(!await shell() && state(0).skin === "columns", "wrong initial shell");
      await click(0, "nav-apps");
      if (control(0, "provider-save-allow")) {
        await click(0, "provider-save-allow");
        await click(0, "provider-save-confirm");
      }
      check(text(0, "provider-save-status") === "Allowed", "Board to Files is not authorized");
      await click(0, "nav-home");
      await click(4, "nav-reader");
      check(text(1, "article-title") === records[0].reader.title, "wrong initial article");
      await click(1, "article-next");
      check(text(1, "article-title") === article.reader.title, "wrong second article");
      await click(1, "collect");
      selected();
      await click(2, "save-as");
      if (backend === "OPFS") {
        check(typeof navigator.locks?.query === "function", "Web Locks unavailable for the cancellation check");
        await cancelDuringAccessRead();
        await openBoard();
        await click(2, "save-as");
      }
      result = await verifySaved(await save("save-documents"), original);

      await editOriginal();
      check(await read(original) === edited, "external edit was not committed");
      await openBoard();
      await click(2, "save-as");
      conflict = await save("save-documents");
      check(conflict?.status === "conflict" && conflict.file === original, "expected same-file conflict");
      check((await journal())?.result?.status === "conflict", "conflict was not recorded");
      check(await read(original) === edited, "conflict overwrote the external edit");
      await click(0, "skin-switch");
      check(state(0).skin === "rows" && (await shell())?.skin === "rows" &&
        text(0, "skin-switch") === "Top tabs", "rows preference or top-tabs control did not update");
    } else {
      check(state(0).skin === "rows" && (await shell())?.skin === "rows", "restart lost the shell preference");
      check(await read(original) === edited, "restart changed the externally edited output");
      await openBoard();
      selected();
      await click(2, "board-read");
      check(text(1, "article-title") === article.reader.title, "restored Board opened the wrong article");
      await openBoard();
      await click(2, "save-as");
      const before = await journal();
      await click(3, "save-cancel");
      check(!host.saving(), "cancellation started a save task");
      // The cancel action returns to Board. Visit Files to observe the new receipt.
      await click(0, "nav-home");
      await click(4, "nav-files");
      check(state(3)?.receipt?.status === "cancelled" && !control(3, "save-picker"),
        "Files did not show the cancelled picker");
      check(JSON.stringify(await journal()) === JSON.stringify(before), "cancellation started a journaled save");
      const files = await library.list();
      check(files.length === 1 && files[0] === original, "cancelled picker created output");
      cancelled = true;
      await openBoard();
      await click(2, "save-as");
      result = await verifySaved(await save("save-archive"), retry);
      await click(0, "skin-switch");
      check(state(0).skin === "columns" && (await shell())?.skin === "columns" &&
        text(0, "skin-switch") === "Sidebar", "columns were not restored");
      check(await read(original) === edited, "retry changed the first output");
    }
    return {reboot, steps, lifecycle, receipt:result, conflict, cancelled, shell:state(0).skin};
  } finally {
    // Closing can synchronously notify the host. A later wake is stale.
    host.close();
    closed = true;
    library.close?.();
    await new Promise(requestAnimationFrame);
    check(lifecycle.opened === lifecycle.aborted && surfaces.every(list => !list.length),
      "application left mounted after host close");
    check(!lifecycle.lateEmits, "retired application emitted a late callback");
    check(!lifecycle.lateWakes, "host was woken after close");
  }
}
"""


def articles(source):
    # Test data only: the legacy fixture has two short plain-text items.
    records = []
    for item in ElementTree.fromstring(source).findall("./channel/item"):
        title = item.findtext("title")
        body = item.findtext("description")
        link = item.findtext("link")
        text = "\n".join([title, *([link] if link else []), "", body, ""])
        records.append({
            "reader": {"id": hashlib.sha256(text.encode()).hexdigest(), "title": title, "pages": [body]},
            "text": text,
        })
    assert len(records) == 2, "expected the two committed Reading Desk articles"
    return records


def exercise(dist, executable, profile, shell_layout=False, backend="OPFS"):
    bundles = {}
    pins = {}
    for app in APPS:
        name = app + ".js"
        source = (dist / name).read_bytes()
        manifest = (dist / (name + ".manifest.json")).read_text(encoding="utf-8")
        info = json.loads(manifest)
        assert info["artifact_id"] == app + ":release"
        assert info["artifact_digest"] == hashlib.sha256(source).hexdigest()
        payload = json.dumps({"source": source.decode(), "manifest": manifest}).encode()
        bundles[name] = payload
        pins[name] = "sha256-" + base64.b64encode(hashlib.sha256(payload).digest()).decode()

    def serve(route):
        url = route.request.url
        if url == ORIGIN:
            route.fulfill(content_type="text/html", body="<!doctype html><body></body>")
        elif url.startswith(ORIGIN + "apps/") and url.rsplit("/", 1)[1][:-5] in bundles:
            name = url.rsplit("/", 1)[1][:-5]
            route.fulfill(content_type="application/json", body=bundles[name])
        elif url.startswith(ORIGIN):
            name = url.removeprefix(ORIGIN)
            module = ROOT / "platforms/web" / name
            if "/" not in name and name.startswith("cavetto-") and name.endswith(".js") and module.is_file():
                route.fulfill(content_type="text/javascript", path=module)
            else:
                route.abort()
        else:
            route.abort()

    rss = FEED.read_bytes()
    records = articles(rss)
    report = {
        "commit": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
        "scope": (f"release Shell layout, Web coordinator and {backend} using iframe transport" if shell_layout
                  else f"release TS applications, Web coordinator and {backend} using iframe transport"),
        "backend": backend,
        "feed_sha256": hashlib.sha256(rss).hexdigest(),
        "coordinator_sha256": hashlib.sha256((ROOT / "platforms/web/cavetto-foundation.js").read_bytes()).hexdigest(),
        "bundles": pins,
        "launches": [],
    }
    with sync_playwright() as playwright:
        for reboot in (False, True):
            context = playwright.chromium.launch_persistent_context(
                str(profile), executable_path=executable, service_workers="block",
            )
            errors = []
            try:
                report["browser"] = context.browser.version
                context.route("**/*", serve)
                if backend == "IndexedDB":
                    context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
                page = context.pages[0]
                page.on("pageerror", lambda error: errors.append(str(error)))
                page.goto(ORIGIN)
                result = page.evaluate(SCENARIO, {"pins": pins, "records": records, "reboot": reboot,
                                                 "shellLayout": shell_layout, "backend": backend})
                assert not errors, errors
                report["launches"].append(result)
            finally:
                context.close()
    assert FEED.read_bytes() == rss, "source fixture changed"
    return report


def main():
    if not __debug__:
        raise RuntimeError("Use Python with assertions enabled")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, default=ROOT / "dist")
    parser.add_argument("--executable")
    parser.add_argument("--storage", choices=("OPFS", "IndexedDB"), default="OPFS")
    parser.add_argument("--shell-layout", action="store_true", help="Check Shell replacement, rejection and reset")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="cavetto-reading-desk-modules-") as profile:
        print(json.dumps(exercise(args.dist, args.executable, profile, args.shell_layout, args.storage), indent=2))


if __name__ == "__main__":
    main()
