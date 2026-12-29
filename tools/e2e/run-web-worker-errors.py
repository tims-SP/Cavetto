#!/usr/bin/env python3
"""Exercise the Web Worker transport with Chromium and tiny WASI commands, without an app."""
import argparse
import json
from pathlib import Path
import runpy
import shutil
from struct import pack
from tempfile import TemporaryDirectory

from playwright.sync_api import sync_playwright

HERE = Path(__file__).resolve().parent
WEB = HERE.parents[1] / "platforms/web"
serve = runpy.run_path(str(HERE / "run-web-product.py"))["serve"]
SLOT = (1 << 20) + 4


def command(reply, split=None, *, ask_tail=b"", after_start=False):
    """A no-op, a command that exits after its first result, or a live stdin loop."""
    def section(tag, data):
        assert len(data) < 128
        return bytes([tag, len(data)]) + data

    wasi = b"\x16wasi_snapshot_preview1"
    # Ask for a capability before the first scene. Write the result in one
    # or two calls, then read stdin. The input buffer starts at offset 128.
    ask = b'{"capability":{"id":"fixture"}}\n' + ask_tail
    end = len(reply) if split is None else split
    data = pack("<9I", 128, 1024, 36, end, 0, 36 + len(reply), len(ask),
                36 + end, len(reply) - end) + reply + ask
    assert len(data) <= 128
    read = bytes.fromhex("4100 4100 4101 4110 1000 1a")  # fd_read(0, 0, 1, 16), drop
    write = bytes.fromhex("4101 4108 4101 4110 1001 1a")  # fd_write(1, 8, 1, 16), drop
    # Optionally send the complete first record before repeating a broken turn.
    first = read + write if after_start else b""
    if split is not None:
        write += bytes.fromhex("4101 411c 4101 4110 1001 1a")  # fd_write(1, 28, 1, 16)
    body = (read
            + bytes.fromhex("418201 2d0000 4121 46 0440")  # if input byte 2 is '!'
            + write + bytes.fromhex("0f 0b")  # return, end if
            + bytes.fromhex("4101 4114 4101 4110 1001 1a")  # fd_write(1, 20, 1, 16), drop
            + first + bytes.fromhex("0340") + read + write + bytes.fromhex("0c00 0b")) if reply else b""
    return (b"\0asm\1\0\0\0"
            + section(1, bytes.fromhex("02 60047f7f7f7f017f 600000"))
            + section(2, b"\2" + wasi + b"\7fd_read\0\0" + wasi + b"\x08fd_write\0\0")
            + section(3, b"\1\1") + section(5, b"\1\0\1")
            + section(7, b"\2\6memory\2\0\6_start\0\2")
            + section(10, bytes([1, len(body) + 2, 0]) + body + b"\x0b")
            + section(11, b"\1\0\x41\0\x0b" + bytes([len(data)]) + data))


EXERCISE = """async ({mode, malformed}) => {
  const { SpiderMonkeyWorker } = await import("/cavetto-spidermonkey.js");
  const host = new SpiderMonkeyWorker(() => {});
  const workers = [];
  const post = Worker.prototype.postMessage;
  let inject = false, substitute;
  Worker.prototype.postMessage = function (...args) {
    workers.push({worker:this, receive:this.onmessage});
    if (substitute) args[0] = {...args[0], module:substitute};
    post.apply(this, args);
    if (inject) this.dispatchEvent(new MessageEvent("messageerror"));
  };
  const results = [];
  let resets = 0;
  const send = (name, command) => new Promise(resolve => {
    const start = performance.now();
    host.onmessage = ({data}) => {
      if (data.type === "reset_scene") resets++;
      if (data.type !== "cmd_result") return;
      results.push({name, ok:data.ok, error:data.error, resets, bytes:host.mailboxUsage.reservedBytes,
        ms:Math.round(performance.now() - start)});
      resolve();
    };
    host.postMessage({...command, id:name});
  });
  const load = (name, candidate = {}) =>
    send(name, {type:"hot_reload", candidate, prepareUntilMs:Date.now() + 3000});
  await load(mode);
  if (mode !== "live" || !results[0].ok) return {results};
  const {worker:old, receive:late} = workers[0];
  const cycle = {};
  cycle.privateField = cycle;
  await load("cycle", cycle);
  await load("bigint", {version:1n});
  inject = true;
  await load("host-messageerror");
  inject = false;
  const input = {type:"dispatch_events", events:[{scene_revision:1}]};
  await send("preserved", input);
  await load("early-exit", {"!exit": true});
  await send("still-live", input);
  for (const [name, bytes] of Object.entries(malformed)) {
    substitute = new WebAssembly.Module(Uint8Array.from(bytes));
    await load(name);
    substitute = undefined;
    await send("after-" + name, input);
  }
  await load("replacement");
  let touched = 0;
  const stale = {data:{get capability() { touched++; return {id:"unused"}; }}};
  old.dispatchEvent(new MessageEvent("message", stale));
  await late(stale);
  await send("reopened", input);
  return {results, touched, detached:!old.onmessage && !old.onerror && !old.onmessageerror};
}"""


REPLY = b'{"batches":[],"revision":1}\n'
PARTIAL = {
    phase + suffix: list(command(REPLY, ask_tail=tail) if phase == "capability" else
                         command(REPLY + tail, len(REPLY), after_start=True))
    for phase in ("capability", "turn")
    for suffix, tail in (("-json", b"{"), ("-utf8", b"\xe9"))
}

DUPLICATE = {
    "capability": list(command(REPLY, ask_tail=b'{"capability":{}}\n')),
    "turn": list(command(REPLY + b'{"batches":[]}\n', len(REPLY), after_start=True)),
}


# A malformed capability must not publish a request, even if its reply was
# already waiting. For later turns only valid records should receive input.
BOUNDARY = """({bytes, prefill}) => new Promise((resolve, reject) => {
  const worker = new Worker("/cavetto-spidermonkey-worker.js", {type:"module"});
  const mailbox = new SharedArrayBuffer(8);
  const size = new Int32Array(mailbox, 0, 1);
  const frames = [];
  const offer = () => {
    new Uint8Array(mailbox, 4).set([123, 125, 10]);
    Atomics.store(size, 0, 3);
    Atomics.notify(size, 0);
  };
  if (prefill) offer();
  worker.onerror = reject;
  worker.onmessage = ({data}) => {
    if (data.error || frames.length >= 3) {
      worker.terminate();
      resolve({frames, pending:Atomics.load(size, 0), error:data.error});
      return;
    }
    frames.push(data.capability ? "capability" : "turn");
    offer();
  };
  worker.postMessage({module:new WebAssembly.Module(Uint8Array.from(bytes)), mailbox, boot:{}});
})"""

MALFORMED = {
    "partial": list(command(REPLY + b"{")),
    "partial-split": list(command(REPLY + b"{", len(REPLY))),
    "partial-utf8": list(command(REPLY + b"\xe9", len(REPLY))),
    "duplicate": list(command(REPLY + b'{"batches":[]}\n')),
}


def exercise(browser, site):
    (site / "_headers").write_text("/*\nCross-Origin-Opener-Policy: same-origin\n"
                                   "Cross-Origin-Embedder-Policy: require-corp\n")
    (site / "index.html").write_text('<link rel="icon" href="data:,">')
    for name in ("spidermonkey", "spidermonkey-worker", "wasi", "local-file"):
        shutil.copy(WEB / f"cavetto-{name}.js", site)
    wasm = site / "pkg/cavetto_spidermonkey.wasm"
    wasm.parent.mkdir()
    wasm.touch()  # serve() freezes its allowed paths at startup.
    # Inject only the browser event. A deserializer failure cannot be forced portably.
    (site / "probe.js").write_text('import "./cavetto-spidermonkey-worker.js";\n'
                                   'self.dispatchEvent(new MessageEvent("messageerror")); postMessage(null);')
    report = {"browser": browser.version, "pageErrors": []}
    with serve(site, []) as origin:
        live = '{"batches":[],"revision":1,"note":"雪"}\n'.encode()
        for mode, module in [("empty", command(b"")), ("invalid", command(b"null\n")),
                             ("live", command(live, live.index(b"\xe9") + 1))]:
            wasm.write_bytes(module)
            page = browser.new_page()
            page.on("pageerror", lambda error: report["pageErrors"].append(error.name))
            page.goto(origin)
            assert page.evaluate("crossOriginIsolated")
            if mode == "empty":
                for kind, cases in (("partial", PARTIAL), ("duplicate", DUPLICATE)):
                    report[kind] = {
                        name: page.evaluate(BOUNDARY, {"bytes": data, "prefill": name.startswith("capability")})
                        for name, data in cases.items()
                    }
                report["workerError"] = page.evaluate("""() => new Promise((resolve, reject) => {
                  const probe = new Worker("/probe.js", {type:"module"});
                  probe.onmessage = e => { probe.terminate(); resolve(e.data?.error); };
                  probe.onerror = reject;
                })""")
            report[mode] = page.evaluate(EXERCISE, {"mode": mode, "malformed": MALFORMED})
            page.close()
    return report


def verify(report):
    assert report["workerError"] == "Invalid SpiderMonkey Worker startup message"
    for kind, prefix in (("partial", "Incomplete"), ("duplicate", "Unexpected extra")):
        for name, row in report[kind].items():
            capability = name.startswith("capability")
            assert row == {"frames": [] if capability else ["capability", "turn"],
                           "pending": 3 if capability else 0,
                           "error": f"{prefix} SpiderMonkey response before input"}, row
    for mode, error in (("empty", "SpiderMonkey Worker exited unexpectedly"),
                        ("invalid", "Invalid SpiderMonkey Worker response")):
        row, = report[mode]["results"]
        assert not row["ok"] and row["error"] == error and row["bytes"] == 0 and row["resets"] == 0, row
    live = report["live"]
    rows = live["results"]
    assert [row["name"] for row in rows] == [
        "live", "cycle", "bigint", "host-messageerror", "preserved",
        "early-exit", "still-live",
        *(step for name in MALFORMED for step in (name, "after-" + name)),
        "replacement", "reopened"]
    startup = "Invalid SpiderMonkey Worker startup message"
    failures = {"cycle": startup, "bigint": startup,
                "host-messageerror": "Invalid SpiderMonkey Worker response",
                "early-exit": "SpiderMonkey Worker exited unexpectedly"}
    failures.update(dict.fromkeys(MALFORMED, "Unexpected extra SpiderMonkey startup response"))
    for row in rows:
        name = row["name"]
        assert row["ok"] == (name not in failures) and row["error"] == failures.get(name), row
        assert row["resets"] == int(name in {"replacement", "reopened"}), row
        assert row["bytes"] == SLOT, row
    assert live["detached"] and live["touched"] == 0
    assert not report["pageErrors"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--executable", default=shutil.which("chromium"))
    args = parser.parse_args()
    with sync_playwright() as playwright, TemporaryDirectory() as directory:
        browser = playwright.chromium.launch(executable_path=args.executable)
        try:
            result = exercise(browser, Path(directory))
            print(json.dumps(result, indent=2))
            verify(result)
        finally:
            browser.close()
