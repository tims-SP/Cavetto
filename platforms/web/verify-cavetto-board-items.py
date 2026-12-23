"""Verify Board's Web receive/commit adapters with isolated browser storage.

Run from the repository with Playwright Chromium and the locked npm inputs.
The harness supplies one synthetic provider and consent fixture per backend.
No Cavetto site, system clipboard, external request or existing profile is used.
"""
import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import shutil
import subprocess
from urllib.parse import urlsplit

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[2]
ORIGIN = "http://127.0.0.1/"
MODULES = ("board-item-intake", "foundation", "builtin-access", "video", "video-static")

EXERCISE = r"""async backend => {
  const {openLibrary} = await import("/cavetto-foundation.js");
  const {createBoardItemIntake} = await import("/cavetto-board-item-intake.js");
  const {createImageItemSender, shareSelectedHistoryItem} = await import("/senders.js");
  const library = await openLibrary();
  const expect = (condition, message) => { if (!condition) throw Error(message); };
  expect(library.backend === backend, "Storage backend");
  const store = library.boardItems;
  const events = [];
  const manager = new AbortController();
  const endpoint = () => ({
    image:{instance:{}, generation:crypto.randomUUID()},
    history:{instanceId:crypto.randomUUID(), generation:crypto.randomUUID()},
  });
  let recipient = endpoint(), onConfirm, onCommit, claimed = 0;
  const prompts = [];
  const intake = createBoardItemIntake({
    store:{append(kind, id, data, live, claim) {
      onCommit?.();
      return store.append(kind, id, data, live, () => { claimed++; return claim(); });
    }},
    recipient:() => recipient,
    confirm:async (kind, signal) => {
      prompts.push(kind);
      if (onConfirm?.() === false || signal.aborted) return;
      return {signal, finish() {}};
    },
  });
  const canvas = new OffscreenCanvas(1, 1), ctx = canvas.getContext("2d");
  ctx.fillStyle = "red";
  ctx.fillRect(0, 0, 1, 1);
  const red = await canvas.convertToBlob({type:"image/png"});
  ctx.fillStyle = "blue";
  ctx.fillRect(0, 0, 1, 1);
  const blue = await canvas.convertToBlob({type:"image/png"});
  let selection, selectionGeneration = 0, authorizationGeneration = 1, captured = 0;
  const imageHost = intake.bindImage({
    lifetime:manager.signal,
    current:() => ({...selection, selectionGeneration, authorizationGeneration}),
    capture:async offer => {
      captured++;
      return {version:offer.version, image:offer.selectionId === "A" ? red : blue};
    },
  });
  const image = createImageItemSender(imageHost);
  const select = (selectionId, version = "v1") => {
    selection = {selectionId, version};
    selectionGeneration++;
    image.select(selection);
  };
  const imageIds = () => store.list("image-item");
  const historyIds = () => store.list("history-text");

  select("A");
  onConfirm = () => { select("B"); select("A"); };
  expect(await image.send() === "stale" && !(await imageIds()).length && captured === 0 && claimed === 0, "A-B-A delivered an old confirmation");
  events.push("D09 A→B→A: zero capture, claim and publication");
  onConfirm = () => false;
  expect(await image.send() === "cancelled" && !(await imageIds()).length && captured === 0 && claimed === 0, "Decline captured an image");
  events.push("D09 decline: zero capture, claim and publication");
  onConfirm = () => { image.cancel(); };
  expect(await image.send() === "cancelled" && !captured && !claimed, "Cancelled image was available");
  events.push("D09 cancelling the sender retires the pending confirmation");
  onConfirm = undefined;
  onCommit = () => { recipient = endpoint(); };
  expect(await image.send() !== "sent" && !(await imageIds()).length && !claimed, "Old recipient received");
  events.push("D09 recipient replacement at commit: zero claim and publication");
  onCommit = () => { authorizationGeneration++; };
  expect(await image.send() !== "sent" && !(await imageIds()).length && !claimed, "Old image grant delivered");
  events.push("D09 old grant at commit: zero claim and publication");
  onCommit = () => { selection = {...selection, version:"v2"}; };
  expect(await image.send() !== "sent" && !(await imageIds()).length && !claimed, "Old image version delivered");
  events.push("D09 object version replacement at commit: zero claim and publication");

  onCommit = undefined;
  const imageSnapshot = await (async () => {
    select("A", "v2");
    expect(await image.send() === "sent" && claimed === 1, "One approved image must claim exactly once");
    const [id] = await imageIds();
    expect(id && (await imageIds()).length === 1 && (await historyIds()).length === 0, "Image collection");
    const accepted = await store.read("image-item", id);
    const hash = async blob => Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", await blob.arrayBuffer())),
      byte => byte.toString(16).padStart(2, "0")).join("");
    const expected = await hash(red);
    expect(accepted.type === "image/png" && await hash(accepted) === expected &&
      expected !== await hash(blue), "Stored image differs from the approved A");
    events.push("D09 one immutable A PNG, one claim, no history");
    return {id, bytes:accepted.size, sha256:expected};
  })();

  const origin = {sourceId:"synthetic", itemId:"history-a", objectVersion:"v1"};
  let item = {...origin, kind:"history-text", selectionId:"A1", text:"One local synthetic item.",
    timestamp:1766460000000, owner:"local test owner", status:"saved"};
  const sender = {instanceId:"synthetic-provider", generation:"sender-1"};
  let grantGeneration = "historical-grant-1";
  const current = () => ({sender, grantGeneration, selected:item});
  const history = intake.bindHistory({lifetime:manager.signal, current});
  const runHistory = (number, handoff = history) => shareSelectedHistoryItem({
    requestId:"test-" + number, selectionId:item.selectionId, recipient:recipient.history,
  }, handoff, manager.signal);
  onConfirm = () => false;
  expect(await runHistory(1) === "declined" && !(await historyIds()).length, "Declined history delivered");
  events.push("D12 decline: zero publication");
  onConfirm = () => { item = {...item, selectionId:"B2", itemId:"history-b"}; item = {...item, ...origin, selectionId:"A3"}; };
  expect(await runHistory(2) === "stale" && !(await historyIds()).length, "Re-selected history delivered");
  events.push("D12 A→B→A with fresh selection IDs: zero publication");
  onConfirm = undefined;
  onCommit = () => { grantGeneration = "historical-grant-2"; };
  expect(await runHistory(3) === "stale" && !(await historyIds()).length, "Old history grant delivered");
  events.push("D12 old grant at commit: zero publication");
  onCommit = () => { recipient = endpoint(); };
  expect(await runHistory(4) === "stale" && !(await historyIds()).length, "Old history recipient delivered");
  events.push("D12 old recipient at commit: zero publication");
  onCommit = undefined;
  const complete = item;
  item = {...item, owner:undefined};
  expect(await runHistory(5) === "unavailable" && !(await historyIds()).length, "Missing metadata accepted");
  item = complete;
  const appended = [];
  const batch = {...history, commitOnce: (approval, publish) => history.commitOnce(approval, append => {
    return publish(value => {
      appended.push(value);
      append(value);
      append({...value, text:"Unexpected second history item"});
    });
  })};
  expect(await runHistory(6, batch) === "unconfirmed" && appended.length === 1 &&
    !(await historyIds()).length, "The receiver accepted two callbacks");
  const extra = {...history, commitOnce: (approval, publish) => history.commitOnce(approval,
    append => publish(value => append({...value, privateNote:"synthetic private metadata"})))};
  expect(await runHistory(7, extra) === "unconfirmed" && !(await historyIds()).length, "Extra history field accepted");
  events.push("D12 missing metadata, second append and extra fields: zero publication");

  expect(await runHistory(8) === "delivered", "Authorized synthetic history was not committed");
  const [id] = await historyIds();
  const historical = JSON.parse(await (await store.read("history-text", id)).text());
  expect(historical.timestamp === item.timestamp && historical.owner === item.owner && historical.status === item.status &&
    historical.text === item.text && historical.source.objectVersion === item.objectVersion, "Metadata fidelity");
  const rebound = intake.bindHistory({lifetime:manager.signal, current});
  expect(await runHistory(8, rebound) === "declined" && (await historyIds()).length === 1, "Repeated request committed");
  expect((await imageIds()).length === 1, "Separate history share changed images");
  events.push("D12 one selected row with original provenance, repeated request rejected");
  grantGeneration = "revoked";
  recipient = undefined;
  return {backend, events, prompts, image:imageSnapshot, historical};
}"""

REOPEN = r"""async evidence => {
  const {openLibrary} = await import("/cavetto-foundation.js");
  const {boardItems} = await openLibrary();
  const images = await boardItems.list("image-item"), history = await boardItems.list("history-text");
  if (images.length !== 1 || images[0] !== evidence.image.id || history.length !== 1 ||
      history[0] !== evidence.historical.snapshotId) throw Error("Cold reopen changed the snapshot IDs");
  const image = await boardItems.read("image-item", images[0]);
  const sha256 = Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", await image.arrayBuffer())),
    byte => byte.toString(16).padStart(2, "0")).join("");
  const old = JSON.parse(await (await boardItems.read("history-text", history[0])).text());
  if (sha256 !== evidence.image.sha256 || image.size !== evidence.image.bytes ||
      JSON.stringify(old) !== JSON.stringify(evidence.historical)) throw Error("Cold reopen changed snapshot contents");
  return {imageSha256:sha256, imageBytes:image.size, historyId:history[0]};
}"""


def main():
    assets = {
        f"cavetto-{name}.js": (ROOT / "platforms/web" / f"cavetto-{name}.js").read_bytes()
        for name in MODULES
    }
    sender_entry = "\n".join(
        f'export * from "./apps/foundation/{name}-item-sender.ts";'
        for name in ("image", "history")
    )
    assets["senders.js"] = subprocess.run(
        [ROOT / "node_modules/.bin/esbuild", "--bundle", "--format=esm", "--platform=browser", "--log-level=error"],
        check=True, cwd=ROOT, input=sender_entry.encode(), stdout=subprocess.PIPE,
    ).stdout
    fingerprints = {name: hashlib.sha256(data).hexdigest() for name, data in assets.items()}
    with sync_playwright() as playwright:
        for backend in ("OPFS", "IndexedDB"):
            with TemporaryDirectory(prefix="board-items-", dir=ROOT.parent) as profile:
                requests = []

                def route(request):
                    path = urlsplit(request.request.url).path.removeprefix("/")
                    requests.append(request.request.url)
                    if not request.request.url.startswith(ORIGIN):
                        request.abort()
                    elif not path:
                        request.fulfill(content_type="text/html", body="<!doctype html><title>Isolated Board items</title>")
                    elif path in assets:
                        request.fulfill(content_type="application/javascript", body=assets[path])
                    else:
                        request.abort()

                def with_profile(exercise, argument):
                    context = playwright.chromium.launch_persistent_context(
                        profile, executable_path=shutil.which("chromium"), args=["--disable-background-networking", "--no-proxy-server"],
                    )
                    try:
                        if backend == "IndexedDB":
                            context.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
                        context.route("**/*", route)
                        page = context.new_page()
                        page.goto(ORIGIN)
                        return page.evaluate(exercise, argument)
                    finally:
                        context.close()

                evidence = with_profile(EXERCISE, backend)
                evidence["coldReopen"] = with_profile(REOPEN, evidence)
                assert all(url.startswith(ORIGIN) for url in requests)
                evidence["inputs"] = fingerprints
                print(json.dumps(evidence, ensure_ascii=False), flush=True)


if __name__ == "__main__":
    main()
