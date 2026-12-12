"""Interactive SM5 checks. Send commands only after each real JS pause."""
import argparse
import json
from pathlib import Path
import queue
import shutil
import subprocess
import sys
import threading

HERE = Path(__file__).resolve().parent
BINARY = HERE.parent / "target/debug/examples" / ("debugger.exe" if sys.platform == "win32" else "debugger")
COMMANDS = [{"op":"set", "token":0, "value":90}, {"op":"set", "token":1, "value":12},
            {"op":"step", "token":1}, {"op":"resume", "token":2}]


def verify(rows, disconnect):
    expected = [(1, 3, 7)] if disconnect else [(1, 3, 7), (1, 3, 7), (1, 3, 12), (2, 4, 24)]
    assert len(rows) == len(expected) + 1, rows
    for row, (token, line, value) in zip(rows, expected):
        assert row["url"] == "board.js" and row["name"] == "collect", row
        assert row["token"] == token and row["line"] == line and row["column"] > 0, row
        assert row["reason"] == ("step" if token == 2 else "breakpoint"), row
        assert row["next"] == value and row["evaluated"] == value + 1, row
    if not disconnect:
        assert rows[1]["error"] == "stale pause", rows[1]
    assert rows[-1]["engine"].startswith("JavaScript-C"), rows
    assert rows[-1]["returned"] == (14 if disconnect else 24), rows


def native(commands):
    proc = subprocess.Popen([BINARY], text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    replies = queue.Queue()

    def consume():
        for line in proc.stdout:
            replies.put(json.loads(line))
        replies.put(None)

    thread = threading.Thread(target=consume, daemon=True)
    thread.start()
    try:
        rows = [replies.get(timeout=20)]
        for command in commands:
            assert rows[-1] and rows[-1].get("reason"), rows
            proc.stdin.write(json.dumps(command) + "\n")
            proc.stdin.flush()
            rows.append(replies.get(timeout=10))
        proc.stdin.close()
        if not commands:
            rows.append(replies.get(timeout=10))
        assert proc.wait(timeout=10) == 0 and replies.get(timeout=10) is None
        verify(rows, not commands)
        return rows
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()
        thread.join(timeout=5)
        proc.stdin.close()
        proc.stdout.close()


def web(playwright, name, origin):
    from browser import DIST
    executable = shutil.which("chromium") if name == "chromium" else None
    browser = playwright[name].launch(executable_path=executable)
    try:
        page = browser.new_page()
        page.goto(origin)
        sibling = {"manifest": (DIST / "settings-solid.js.manifest.json").read_text(),
                   "source": (DIST / "settings-solid.js").read_text()}
        data = page.evaluate("""async ([commands, sibling]) => {
          const compile = file => WebAssembly.compileStreaming(fetch(file));
          const [module, settings] = await Promise.all([compile("debugger.wasm"), compile("settings.wasm")]);
          async function run(disconnect) {
            const worker = new Worker("debugger-worker.js", {type:"module"});
            const other = new Worker("worker.js", {type:"module"});
            const mailbox = new SharedArrayBuffer(4100);
            const count = new Int32Array(mailbox, 0, 1);
            const rows = [];
            const receive = (w, send) => new Promise((resolve, reject) => {
              const t = setTimeout(() => reject(Error("Debugger Worker timed out")), 45000);
              w.onerror = e => { clearTimeout(t); reject(Error(e.message)); };
              w.onmessage = ({data}) => {
                clearTimeout(t);
                if (data.stderr || (data.error && !data.reason)) reject(Error(JSON.stringify(data)));
                else resolve(data);
              };
              send();
            });
            function command(value) {
              const bytes = new TextEncoder().encode(JSON.stringify(value) + "\\n");
              new Uint8Array(mailbox, 4).set(bytes);
              Atomics.store(count, 0, value ? bytes.length : -1);
              Atomics.notify(count, 0);
            }
            try {
              rows.push(await receive(worker, () => worker.postMessage({module, mailbox})));
              if (rows[0].reason !== "breakpoint") throw Error("Missing pause");
              const live = await receive(other, () => other.postMessage({module:settings, input:sibling}));
              for (const cmd of disconnect ? [null] : commands) {
                rows.push(await receive(worker, () => command(cmd)));
              }
              return {rows, sibling:live.turns};
            } finally { worker.terminate(); other.terminate(); }
          }
          return [await run(false), await run(true)];
        }""", [COMMANDS, sibling])
        for i, result in enumerate(data):
            verify(result["rows"], i == 1)
            turns = result["sibling"]
            assert [r["label"] for r in turns] == ["Light Mode", "Dark Mode"], turns
            assert turns[1]["revision"] > turns[0]["revision"] and all(r["nodes"] for r in turns)
        return {"version":browser.version, "runs":data}
    finally:
        browser.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("browsers", nargs="*")
    parser.add_argument("--out", type=Path, default=Path("target/reports/core-debugger.json"))
    args = parser.parse_args()
    results = {"native":{"os":sys.platform, "runs":[native(COMMANDS), native([])]}}
    print("DEBUGGER_PASS", sys.platform, flush=True)
    if args.browsers:
        from browser import LocalAssets, ThreadingHTTPServer, sync_playwright
        with ThreadingHTTPServer(("127.0.0.1", 0), LocalAssets) as server, sync_playwright() as pw:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                for browser in args.browsers:
                    results[browser] = web(pw, browser, f"http://127.0.0.1:{server.server_port}/")
                    print("DEBUGGER_PASS", browser, flush=True)
            finally:
                server.shutdown()
                thread.join()
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(results, indent=2) + "\n")
