#!/usr/bin/env python3
"""Test only the private release loader in a fresh Chromium profile.

Use the QA pair of signed Notes releases, a separately supplied publisher key
and synthetic selection records in OPFS. No installation, trial or VM launch.
"""
import argparse
import base64
import hashlib
import importlib
import json
from pathlib import Path
import shutil
import zipfile

from playwright.sync_api import sync_playwright

product = importlib.import_module("run-web-product")


EXERCISE = """async ({key, files, releases}) => {
  const before = window.onmessage;
  const {loadApprovedEntry} = await import("/verify-app.js");
  if (window.onmessage !== before || window.loadApprovedEntry) throw Error("global entry selector");
  const [one, three] = releases.map(row => row.checked);
  const [first, third] = files.map(f => Uint8Array.from(atob(f), c => c.charCodeAt(0)));
  let root = await navigator.storage.getDirectory();
  for (const name of ["system", "packages", one.id]) {
    root = await root.getDirectoryHandle(name, {create:true});
  }
  async function write(name, bytes) {
    const handle = await root.getFileHandle(name, {create:true});
    const stream = await handle.createWritable();
    await stream.write(bytes);
    await stream.close();
  }
  const read = async name => (await root.getFileHandle(name)).getFile();
  const select = row => write("selection.json", JSON.stringify(row));
  const store = {
    read:async () => JSON.parse(await (await read("selection.json")).text()),
    load:async (_, name) => (await read(name)).arrayBuffer(),
  };
  const signal = AbortSignal.timeout(20000);
  const token = crypto.randomUUID();
  const active = {slot:"a", version:one.version, digest:one.digest};
  const candidate = {slot:"b", version:three.version, digest:three.digest, token};
  const row = {schema:1, id:one.id, publicKey:key, publisher:one.publisher,
    highest:three.version, digest:three.digest, state:"activating", active, candidate};
  const trial = {...three, token};
  const refused = [];
  async function reject(name, identity=trial, origin=store, lifetime=signal) {
    try { await loadApprovedEntry(origin, identity, lifetime); }
    catch { refused.push(name); return; }
    throw Error("Unexpectedly returned an entry for " + name);
  }
  const accepted = [];
  async function check(identity, fixture) {
    const result = await loadApprovedEntry(store, identity, signal);
    const hash = new Uint8Array(await crypto.subtle.digest("SHA-256",
      new TextEncoder().encode(result.source)));
    const hex = [...hash].map(b => b.toString(16).padStart(2, "0")).join("");
    if (result.entry !== "app.js" || result.info.digest !== identity.digest ||
        hex !== fixture.app_js_sha256 || hex !== result.source_digest ||
        result.code_revision !== "rev-" + hex.slice(0, 12)) throw Error("Wrong verified source");
    accepted.push({id:result.info.id, version:result.info.version, digest:result.info.digest,
      source_digest:hex, code_revision:result.code_revision, entry:result.entry});
  }
  await write("a", first);
  await write("b", third);
  await select({...row, state:"pending"});
  await reject("pending");
  await select(row);
  await check(trial, releases[1]);
  await reject("wrong token", {...trial, token:crypto.randomUUID()});
  await reject("no token", three);
  await reject("aborted", trial, store, AbortSignal.abort());
  let touched = false;
  await reject("unsafe ID", {...trial, id:"../app"}, {read(){touched = true;}});
  if (touched) throw Error("Invalid ID reached the package store");
  await select({...row, publicKey:Array(32).fill(0)});
  await reject("wrong key");
  await select({...row, id:"org.example.other"});
  await reject("wrong signed ID", {...trial, id:"org.example.other"});
  await select({...row, candidate:{...candidate, slot:"a"}});
  await reject("active slot alias");
  await select(row);
  await write("b", first);
  await reject("other signed version");
  const corrupt = third.slice();
  corrupt[corrupt.length - 1] ^= 1;
  await write("b", corrupt);
  await reject("corrupt");
  await write("b", third);
  const stable = {...row, state:"stable", candidate:null};
  await reject("superseded during load", trial, {...store, async load(...args) {
    const bytes = await store.load(...args);
    await select(stable);
    return bytes;
  }});
  await check(one, releases[0]);
  await reject("stale trial after rollback");
  await select({...stable, enabled:false});
  await reject("disabled installation", one);
  await select({...stable, enabled:"true"});
  await reject("invalid availability", one);
  await select(stable);
  await reject("disabled during verification", one, {...store, async load(...args) {
    const bytes = await store.load(...args);
    await select({...stable, enabled:false});
    return bytes;
  }});
  return {accepted, refused};
}"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("site", "out", "public", "fixtures"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--executable", default=shutil.which("chromium"))
    args = parser.parse_args()
    key = args.public.read_bytes()
    with zipfile.ZipFile(args.fixtures) as bundle:
        checks = json.loads(bundle.read("checks.json"))
        releases = checks["releases"]
        files = [bundle.read(row["file"]) for row in releases]
    if (len(key) != 32 or hashlib.sha256(key).hexdigest() != checks["publisher_sha256"]
            or [row["checked"]["version"] for row in releases] != [1, 3]
            or any(hashlib.sha256(data).hexdigest() != row["checked"]["digest"]
                   for data, row in zip(files, releases))):
        raise ValueError("Invalid QA inputs")
    workers = []
    requests = []
    with product.serve(args.site, requests) as origin, sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=args.executable)
        try:
            page = browser.new_page()
            page.on("worker", lambda worker: workers.append(worker.url.removeprefix(origin)))
            page.goto(origin + "welcome.xml")
            report = page.evaluate(EXERCISE, dict(key=list(key), releases=releases,
                files=[base64.b64encode(data).decode() for data in files]))
            report.update(browser=browser.version, workers=workers, requests=requests,
                          fixture=checks["revision"], syntheticSelection=True)
            if not workers or set(workers) != {"verify-app.js"} or set(requests) - {
                "/welcome.xml", "/verify-app.js", "/apps/releases.js", "/cavetto-wasi.js",
                "/pkg/cavetto_web_verify_app.wasm", "/favicon.ico"
            }:
                raise RuntimeError("Unexpected worker or request")
            args.out.write_text(json.dumps(report, indent=2))
        finally:
            browser.close()


if __name__ == "__main__":
    main()
