#!/usr/bin/env python3
"""Remove Board references beside an open Files picker on static Web and Web Preview."""
from contextlib import contextmanager
import hashlib
import importlib
import json
import os
from pathlib import Path
import tempfile
from types import SimpleNamespace
from urllib.parse import urlsplit

from playwright.sync_api import sync_playwright

from web_canvas import Canvas, canvas_parser, foundation

pair = importlib.import_module("run-web-article-pair")
product = pair.product
PICKER = ("picker-title", "save-documents", "save-archive", "save-cancel")
SAVED = {"status": "saved", "file": product.SAVED, "bytes": len(product.EXPORT), "sha256": product.DIGEST}

# Observe journal and export attempts, including writes that leave no final file.
WATCH = """(() => {
  const writes = window.offerWrites = [];
  function watch(proto, method, key) {
    const original = proto[method];
    proto[method] = function(...args) {
      const leaf = String(key(this, args)).split("/").pop();
      if (leaf === "last-save.json" || leaf.startsWith("article-")) writes.push(leaf);
      return original.apply(this, args);
    };
  }
  watch(FileSystemFileHandle.prototype, "createWritable", handle => handle.name);
  for (const method of ["add", "put"]) watch(IDBObjectStore.prototype, method, (_, args) => args[1]);
})();"""

# Evaluate negative assertions against the same painted frame as a positive anchor.
OBSERVE = """async ([module, ids]) => {
  const {cavetto_web_snapshot} = await import("/pkg/cavetto_rune_web_host.js");
  const raw = cavetto_web_snapshot(true);
  const lookup = """ + product.LOOKUP + """;
  const nodes = Object.fromEntries(ids.map(id => [id, lookup({snapshot:() => raw, id, text:"", after:0})]));
  const library = await (await import(module)).openLibrary();
  try {
    return {nodes, files:await library.list(), journal:await library.read("last-save.json", null),
      board:await library.read("board.json"), writes:window.offerWrites};
  } finally { library.close?.(); }
}"""


def check(view, args, report, module, reopened):
    page = view.page
    click, node = view.click, view.node

    def observe(step, anchor):
        ids = [*PICKER, "file-task", "file-receipt", anchor]
        state = report[step] = page.evaluate(OBSERVE, [module, ids])
        page.screenshot(path=args.out / (step + ".png"))
        assert state["nodes"][anchor] and state["nodes"][anchor]["frame"] > 0, state
        return state

    node("home")
    if reopened:
        click("nav-board", "board-title", "Autumn")
        click("nav-files", "file-receipt-toggle")
    else:
        click("nav-reader", "article-title")
        click("reader-source-menu", "reader-open-feed")
        click("reader-open-feed", "reader-feed-status", "Local feed saved",
              files={"name": "offer.xml", "mimeType": "application/xml", "buffer": product.RSS})
        click("reader-source-menu", "article-title", "Spring")
        click("skin-deck", "skin-badge", "Cavetto Deck")
        click("collect", "board-title", "Spring")
        click("article-next", "article-title", "Autumn")
        click("collect", "board-title", "Autumn")
        click("board-next", "board-title", "Spring")
        click("save-as", "picker-title", "Spring")
        node("file-storage", args.storage)
        # Stay in the split view. Navigating to Board would cancel the picker.
        click("board-prev", "board-title", "Autumn")
        click("board-remove", "board-title", "Spring")
        kept = observe("kept", "board-title")
        assert all(kept["nodes"][key] for key in PICKER)
        assert "Spring" in kept["nodes"]["picker-title"]["name"]
        picker = kept["nodes"]["picker-title"]["bounds"]
        board = kept["nodes"]["board-title"]["bounds"]
        assert picker["x"] + picker["width"] <= board["x"], "Files and Board must be side by side"
        assert len(kept["board"]) == 1 and product.DIGEST not in kept["board"]
        assert not kept["nodes"]["file-task"] and not kept["nodes"]["file-receipt"]
        assert kept["files"] == kept["writes"] == [] and kept["journal"] is None

        click("board-remove", "board-empty")
        cancelled = observe("cancelled", "board-empty")
        assert cancelled["files"] == cancelled["board"] == cancelled["writes"] == []
        assert cancelled["journal"] is None and not cancelled["nodes"]["file-task"]
        assert not any(cancelled["nodes"][key] for key in PICKER), "Removed article still has a destination picker"
        assert json.loads(cancelled["nodes"]["file-receipt"]["value"]) == {"status": "cancelled"}

        click("nav-reader", "article-title", "Autumn")
        click("collect", "board-title", "Autumn")
        click("save-as", "picker-title", "Autumn")
        assert not page.evaluate("offerWrites")
        click("save-documents", "file-receipt-toggle")

    node("file-storage", args.storage)
    step = "reopened" if reopened else "saved"
    state = observe(step, "file-receipt-toggle")
    assert not any(state["nodes"][key] for key in PICKER)
    assert json.loads(state["nodes"]["file-receipt"]["value"]) == SAVED
    assert state["journal"]["result"] == SAVED and state["files"] == [product.SAVED]
    assert state["board"] == [product.DIGEST]
    if reopened:
        assert state["writes"] == [] and state["journal"] == report["saved"]["journal"]
    else:
        task = json.loads(state["nodes"]["file-task"]["value"])
        assert task["id"] == 1 and task["phase"] == "finished"
        assert state["writes"].count(Path(product.SAVED).name) == 1
    pair.verify_file(page, module, report, step + "Bytes")


@contextmanager
def session(pw, args, profile, offline=False):
    context = pw.chromium.launch_persistent_context(
        profile, executable_path=args.executable, offline=offline,
        viewport={"width": args.width, "height": args.height})
    try:
        if args.storage == "IndexedDB":
            context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
        context.add_init_script(WATCH)
        yield context
    finally:
        for page in context.pages:
            page.close()
        context.close()


def web(pw, args, report, root):
    requests = []

    def visit(reopened):
        with session(pw, args, root / "profile", reopened) as context:
            page = context.pages[0]
            response = page.goto(origin, wait_until="domcontentloaded")
            assert response.ok and response.from_service_worker == reopened
            page.wait_for_function("() => startup.hidden || !retry.hidden", timeout=70000)
            assert page.is_hidden("#startup"), page.inner_text("#status")
            report["browser"] = context.browser.version
            check(pair.StaticCanvas(context, report), args, report, "/cavetto-foundation.js", reopened)
            if not reopened:
                page.wait_for_function("() => Boolean(navigator.serviceWorker.controller)", timeout=45000)

    with product.serve(args.site, requests) as origin:
        visit(False)
    visit(True)
    assert not any(path.startswith("/bridge") for path in requests)


def preview(pw, args, report, root):
    # Reuse the existing host/CLI session driver and its origin across two
    # Bridge starts. Each new_page call uses a freshly launched Chromium.
    browser = SimpleNamespace()

    def drive(*, host, cli, boots, **_):
        origins = []
        for reopened in (False, True):
            with session(pw, args, root / "profile") as context:
                browser.new_page = context.new_page
                with host():
                    view = Canvas(args, context, cli, boots)
                    view.report["clicks"] = report["clicks"]
                    report["browser"] = context.browser.version
                    origins.append(urlsplit(view.page.url).netloc)
                    assert origins[0] == origins[-1] and boots[-1]["storage"] == args.storage
                    check(view, args, report, "/platforms/web/cavetto-foundation.js", reopened)
        assert len(boots) == 2
        report["bridgeStarts"] = len(boots)

    env = dict(os.environ, HOME=str(root), XDG_STATE_HOME=str(root))
    foundation.verify(args, env, root, browser, driver=drive)


if __name__ == "__main__":
    parser = canvas_parser(__doc__)
    parser.add_argument("--site", type=Path, required=True)
    parser.add_argument("--target", choices=["web", "preview", "both"], default="both")
    args = parser.parse_args()
    if not __debug__ or args.profile != "release":
        parser.error("Use release bundles and enabled assertions")
    args.width, args.height = 1440, 1120
    args.android_serial = args.ios_udid = None
    args.signed = False
    args.default_feed = True
    output = args.out
    output.mkdir(parents=True, exist_ok=True)
    if any(output.iterdir()):
        parser.error("Use an empty output directory")
    inputs = pair.identity(args)
    preview_js = Path("platforms/web/cavetto-foundation.js")
    site_js = args.site / "cavetto-foundation.js"
    adapter = preview_js.read_bytes()
    assert adapter == site_js.read_bytes()
    with sync_playwright() as pw:
        for run in (web, preview):
            if args.target not in ("both", run.__name__):
                continue
            args.out = output / run.__name__
            args.out.mkdir()
            report = {"storage": args.storage, "inputs": inputs, "clicks": [],
                      "adapter": hashlib.sha256(adapter).hexdigest()}
            try:
                with tempfile.TemporaryDirectory() as temp:
                    run(pw, args, report, Path(temp))
                assert pair.identity(args) == inputs
                assert preview_js.read_bytes() == site_js.read_bytes() == adapter
                print("PASS", run.__name__, args.storage, flush=True)
            finally:
                (args.out / "offer.json").write_text(json.dumps(report, indent=2) + "\n")
