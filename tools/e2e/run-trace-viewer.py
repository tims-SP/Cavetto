"""Verify offline viewing with a real record.inspect receipt and a step-one capture."""
import argparse
import functools
import hashlib
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import struct
import subprocess
import sys
import threading
import time

from PIL import Image
from playwright.sync_api import expect, sync_playwright

TOOLS = Path(__file__).resolve().parents[1]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def load_viewer(page):
    handler = functools.partial(SimpleHTTPRequestHandler, directory=str(TOOLS / "trace-viewer"))
    with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            page.goto(f"http://127.0.0.1:{server.server_port}/index.html")
        finally:
            server.shutdown()
            thread.join()
    page.context.set_offline(True)


def modified(raw, change, *, replace_png=None):
    size = struct.unpack_from("<I", raw, 10)[0]
    index = json.loads(raw[46:46 + size])
    change(index)
    png = raw[46 + size:] if replace_png is None else replace_png
    encoded = json.dumps(index).encode()
    return raw[:10] + struct.pack("<I", len(encoded)) + hashlib.sha256(encoded).digest() + encoded + png


def verify_pixels(page, frame):
    page.locator("#frame").evaluate("img => img.decode()")
    expected = hashlib.sha256(Image.open(frame).convert("RGBA").tobytes()).hexdigest()
    actual = page.locator("#frame").evaluate("""async img => {
      const canvas = document.createElement("canvas");
      canvas.width = img.naturalWidth;
      canvas.height = img.naturalHeight;
      const ctx = canvas.getContext("2d");
      ctx.drawImage(img, 0, 0);
      const bytes = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
      const hash = await crypto.subtle.digest("SHA-256", bytes);
      return Array.from(new Uint8Array(hash), n => n.toString(16).padStart(2, "0")).join("");
    }""")
    if actual != expected:
        raise ValueError("decoded pixels differ from the original capture")
    return actual


def verify(page, trace, frame, out, *, linked, second):
    requests, errors = [], []
    page.on("pageerror", lambda err: errors.append(str(err)))
    load_viewer(page)
    page.on("request", lambda req: requests.append(req.url) if not req.url.startswith("blob:") else None)
    page.on("websocket", lambda ws: requests.append(ws.url))
    page.on("dialog", lambda dialog: (errors.append("unexpected dialog"), dialog.dismiss()))
    page.set_default_timeout(5000)
    with page.expect_file_chooser() as chooser:
        page.get_by_text("Import recording", exact=True).click()
    start = time.monotonic()
    chooser.value.set_files(trace)
    expect(page.locator("#viewer")).to_be_visible()
    page.locator("#frame").evaluate("img => img.decode()")
    ready_ms = round((time.monotonic() - start) * 1000)
    actual = verify_pixels(page, frame)
    raw = trace.read_bytes()
    size = struct.unpack_from("<I", raw, 10)[0]
    index = json.loads(raw[46:46 + size])
    if index["version"] != (2 if linked else 1):
        raise ValueError("unexpected trace version")
    if linked:
        revision = index["entries"][0]["frame"]["scene_revision"]
        expect(page.locator("#caption")).to_contain_text(f"Runtime step 1 · Scene revision {revision}")
    else:
        expect(page.locator("#caption")).to_contain_text("Manual link")
    expect(page.locator("#redacted")).to_contain_text("payload")
    expect(page.locator("#evidence")).to_contain_text(digest(frame))
    page.screenshot(path=out / "first.png", full_page=True)
    seek = page.locator("#seek")
    expect(seek).to_be_focused()
    page.keyboard.press("ArrowRight")
    expect(seek).to_have_value("2")
    page.locator("#previous").press("Enter")
    expect(page.locator("#previous")).to_be_disabled()
    expect(seek).to_be_focused()
    expect(page.locator("#evidence")).to_contain_text(digest(frame))
    seek.press("End")
    page.keyboard.press("ArrowLeft")
    page.locator("#next").press("Enter")
    expect(page.locator("#next")).to_be_disabled()
    expect(seek).to_be_focused()
    page.keyboard.press("ArrowLeft")
    expect(page.locator("#next")).to_be_enabled()
    seek.press("Home")
    page.click("#next")
    expect(page.locator("#seek")).to_have_value("2")
    expect(page.locator("#gap")).to_be_visible()
    expect(page.locator("#frame")).to_be_hidden()
    page.click("#previous")
    page.click("#play")
    expect(page.locator("#seek")).to_have_value("2")
    if page.locator("#play").inner_text() == "Pause":
        page.click("#play")
    page.locator("#seek").press("End")
    expect(page.locator("#next")).to_be_disabled()
    page.locator("#seek").press("Home")
    expect(page.locator("#frame")).to_be_visible()
    page.set_viewport_size({"width": 360, "height": 780})
    if page.evaluate("document.body.scrollWidth > innerWidth"):
        raise ValueError("horizontal overflow")
    page.screenshot(path=out / "narrow.png", full_page=True)

    def select(buf):
        page.set_input_files("#file", {"name": "input.cavtrace", "mimeType": "application/octet-stream",
                                       "buffer": buf})

    # Text must stay inert even with a valid index digest.
    markup = '<img src="https://example.invalid/trace" onerror="alert(1)">'
    select(modified(raw, lambda idx: idx["recording"].update(app_id=markup)))
    expect(page.locator("#recording")).to_contain_text(markup)
    expect(page.locator("#recording img")).to_have_count(0)
    invalid = [
        (raw[:8], "header"),
        (raw[:14] + bytes(32) + raw[46:], "SHA-256"),
        (modified(raw, lambda idx: idx.update(version=7)), "version"),
        (modified(raw, lambda idx: idx["recording"].update(format_version=1)), "version"),
        (modified(raw, lambda idx: idx["entries"][1].update(rec_seq=1)), "steps"),
        (modified(raw, lambda idx: idx.update(assets=[])), "Missing"),
        (modified(raw, lambda idx: idx["assets"][0].update(width=20000)), "size"),
        (raw[:-1], "truncated"),
        (raw[:-1] + bytes([raw[-1] ^ 1]), "SHA-256"),
        (raw + b"extra", "trailing"),
        (modified(raw, lambda idx: idx.update(script="alert(1)")), "fields"),
    ]
    if linked:
        invalid.extend([
            (modified(raw, lambda idx: idx["entries"][0]["frame"].update(scene_revision=revision ^ 1)), "revision"),
            (modified(raw, lambda idx: idx["entries"][0]["frame"].pop("scene_revision")), "fields"),
            (modified(raw, lambda idx: idx["entries"][0].update(expected_scene_rev=None)), "revision"),
            (modified(raw, lambda idx: (idx["entries"][0].update(frame=None), idx.update(assets=[])),
                      replace_png=b""), "Missing runtime frame"),
            (modified(raw, lambda idx: idx.update(version=1)), "fields"),
        ])
    else:
        invalid.append((modified(raw, lambda idx: idx.update(version=2)), "fields"))
    svg = b'<svg onload="alert(1)"/>'
    invalid.append((modified(raw, lambda idx: (
        idx["assets"][0].update(byte_size=len(svg), sha256=hashlib.sha256(svg).hexdigest()),
        idx["entries"][0]["frame"].update(sha256=hashlib.sha256(svg).hexdigest())),
        replace_png=svg), "PNG"))
    for data, message in invalid:
        select(data)
        expect(page.locator("#status.error")).to_contain_text(message)
        expect(page.locator("#viewer")).to_be_hidden()
    oversized = out / "oversize.cavtrace"
    with oversized.open("xb") as stream:
        stream.truncate(32 * 1024 * 1024 + 1)
    page.set_input_files("#file", oversized)
    expect(page.locator("#status.error")).to_contain_text("32 MiB")
    oversized.unlink()
    page.set_input_files("#file", trace)
    expect(page.locator("#viewer")).to_be_visible()
    paired = {}
    if second:
        pair = out / "both.cavtrace"
        page.set_input_files("#file", pair)
        expect(page.locator("#status")).to_contain_text("2 with frames")
        first_hash = verify_pixels(page, frame)
        page.click("#next")
        expect(page.locator("#caption")).to_contain_text("Runtime step 2")
        expect(page.locator("#evidence")).to_contain_text(digest(second))
        second_hash = verify_pixels(page, second)
        if first_hash == second_hash:
            raise ValueError("expected different Reader captures")
        paired = {"paired_trace_sha256": digest(pair), "second_frame_sha256": digest(second),
                  "second_receipt_sha256": digest(second.with_suffix(".json")), "second_rgba_sha256": second_hash}
    if requests or errors:
        raise ValueError("viewer initiated a connection or raised a page error")
    return {**paired, "offline": True, "network_requests": len(requests), "invalid_cases": len(invalid) + 1,
            "trace_version": index["version"], "trace_sha256": hashlib.sha256(raw).hexdigest(),
            "first_frame_ms": ready_ms, "rgba_sha256": actual, "bytes": len(raw)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("journal", type=Path, help="record inspect result with at least two steps")
    parser.add_argument("frame", type=Path, help="opaque step-one PNG with its Dev CLI JSON sidecar")
    parser.add_argument("--linked", action="store_true", help="require a runtime-linked step-one capture")
    parser.add_argument("--second", type=Path, help="also verify a two-frame export with this linked second PNG")
    parser.add_argument("--chromium")
    parser.add_argument("--out", type=Path, required=True, help="new private directory for screenshots and trace")
    args = parser.parse_args()
    if args.second and not args.linked:
        parser.error("--second requires --linked")
    args.out.mkdir(mode=0o700, parents=True)
    trace = args.out / "recording.cavtrace"
    capture = ["--capture", args.frame] if args.linked else ["--frame", f"1={args.frame}"]
    subprocess.run([sys.executable, TOOLS / "export_trace.py", args.journal, *capture,
                    "--out", trace], check=True)
    if args.second:
        # The recording decides the order, regardless of CLI argument order.
        subprocess.run([sys.executable, TOOLS / "export_trace.py", args.journal, "--capture", args.second,
                        "--capture", args.frame, "--out", args.out / "both.cavtrace"], check=True)
    with sync_playwright() as p:
        browser = p.chromium.launch(executable_path=args.chromium)
        page = browser.new_page()
        try:
            report = verify(page, trace, args.frame, args.out, linked=args.linked, second=args.second)
            viewer = {name: digest(TOOLS / "trace-viewer" / name)
                      for name in ("index.html", "viewer.css", "trace.js", "viewer.js")}
            print(json.dumps({**report, "browser": browser.version, "viewer_sha256": viewer,
                              "journal_sha256": digest(args.journal), "frame_sha256": digest(args.frame),
                              "capture_receipt_sha256": digest(args.frame.with_suffix(".json"))}))
        except Exception:
            page.screenshot(path=args.out / "first-failure.png", full_page=True)
            raise
        finally:
            browser.close()


if __name__ == "__main__":
    main()
