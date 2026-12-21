"""Round-trip a box on the second frame of run-foundation-trace's both.cavtrace.

Pass both.cavtrace alongside its one-frame sibling recording.cavtrace.
"""
import argparse
import copy
import importlib
import io
import json
from pathlib import Path
import shutil
import struct

from playwright.sync_api import expect, sync_playwright

viewer = importlib.import_module("run-trace-viewer")
DEFAULT_REGION = (256, 150, 510, 210)
NOTE = '核对标题 <img src="https://example.invalid/x" onerror="alert(1)">'


def offline_page(browser, errors):
    page = browser.new_page(viewport={"width": 1240, "height": 900})
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.on("dialog", lambda dialog: (errors.append("unexpected dialog"), dialog.dismiss()))
    viewer.load_viewer(page)
    page.on("request", lambda req: errors.append("network request") if not req.url.startswith("blob:") else None)
    page.on("websocket", lambda _: errors.append("websocket"))
    page.set_default_timeout(5000)
    return page


def image_area(page, asset):
    stage = page.locator("#frame").bounding_box()
    scale = min(stage["width"] / asset["width"], stage["height"] / asset["height"])
    x = stage["x"] + (stage["width"] - scale * asset["width"]) / 2
    y = stage["y"] + (stage["height"] - scale * asset["height"]) / 2
    return x, y, scale


def check_overlay(page, asset, box):
    x, y, scale = image_area(page, asset)
    rect = page.locator("#region").evaluate("node => node.getBoundingClientRect().toJSON()")
    expected = dict(x=x + scale * box["x"], y=y + scale * box["y"],
                    width=scale * box["width"], height=scale * box["height"])
    if any(abs(rect[key] - target) > 1 for key, target in expected.items()):
        raise ValueError(f"box moved away from captured pixels {rect} expected {expected}")


def draw_and_export(page, trace, asset, out, region):
    page.set_input_files("#file", trace)
    page.click("#next")
    page.locator("#frame").evaluate("img => img.decode()")
    page.click("#draw")
    x, y, scale = image_area(page, asset)
    # Start in a letterbox margin, then draw backwards over the Reader title.
    page.mouse.move(x - 10, y + 100)
    page.mouse.down()
    page.mouse.move(x + 20, y + 150)
    page.mouse.up()
    expect(page.locator("#editor")).to_be_hidden()
    left, top, right, bottom = region
    if not (0 <= left < right <= asset["width"] and 0 <= top < bottom <= asset["height"]):
        raise ValueError("annotation target outside the frame")
    page.mouse.move(x + right * scale, y + bottom * scale)
    page.mouse.down()
    page.mouse.move(x + left * scale, y + top * scale, steps=5)
    page.mouse.up()
    page.fill("#note", NOTE)
    with page.expect_download() as download:
        page.click("#export-marks")
    path = out / "annotations.json"
    download.value.save_as(path)
    doc = json.loads(path.read_bytes())
    mark, = doc["annotations"]
    if (doc["trace_sha256"] != viewer.digest(trace) or mark["rec_seq"] != 2
            or mark["sha256"] != asset["sha256"] or mark["text"] != NOTE):
        raise ValueError("incorrect annotation identity")
    box = mark["bounds"]
    expected = dict(x=left, y=top, width=right - left, height=bottom - top)
    if any(abs(box[k] - v) > 2 for k, v in expected.items()):
        raise ValueError("incorrect source pixel coordinates")
    check_overlay(page, asset, box)
    return path, doc


def refuse_invalid(page, doc):
    cases = [
        lambda d, m: d.update(version=5),
        lambda d, m: d.update(recording_id="wrong"),
        lambda d, m: d.update(trace_sha256="0" * 64),
        lambda d, m: m.update(sha256="0" * 64),
        lambda d, m: m.update(rec_seq=1),
        lambda d, m: m.update(rec_seq=999),
        lambda d, m: m.update(text="x" * 257),
        lambda d, m: m.update(url="https://example.invalid/"),
        lambda d, m: m["bounds"].update(x=-1),
        lambda d, m: m["bounds"].update(width=0),
        lambda d, m: m["bounds"].update(height=20000),
        lambda d, m: m["bounds"].update(y=0.25),
        lambda d, m: m["bounds"].update(coordinateSpace="window"),
        lambda d, m: d["annotations"].append(m),
        lambda d, m: d.update(annotations=[m] * 129),
    ]
    invalid = [b"{}", b"\xff", b" " * (256 * 1024 + 1)]
    for change in cases:
        corrupt = copy.deepcopy(doc)
        change(corrupt, corrupt["annotations"][0])
        invalid.append(json.dumps(corrupt).encode())
    for raw in invalid:
        page.locator("#marks-status").evaluate("node => node.textContent = ''")
        page.set_input_files("#marks-file", {"name": "bad.json", "mimeType": "application/json", "buffer": raw})
        expect(page.locator("#marks-status.error")).not_to_be_empty()
        expect(page.locator("#note")).to_have_value(NOTE)
        expect(page.locator("#region")).to_be_visible()
    return len(invalid)


def verify(browser, trace, out, region=DEFAULT_REGION):
    initial = viewer.digest(trace)
    raw = trace.read_bytes()
    offset = 46 + struct.unpack_from("<I", raw, 10)[0]
    index = json.loads(raw[46:offset])
    step = index["entries"][1]
    images = {}
    for item in index["assets"]:
        end = offset + item["byte_size"]
        images[item["sha256"]] = raw[offset:end]
        offset = end
    asset = next(a for a in index["assets"] if a["sha256"] == step["frame"]["sha256"])
    errors = []
    page = offline_page(browser, errors)
    path, doc = draw_and_export(page, trace, asset, out, region)
    page.context.close()

    page = offline_page(browser, errors)
    page.set_input_files("#marks-file", path)
    expect(page.locator("#marks-status.error")).to_contain_text("original recording")
    # Same ID, different export. A missing frame cannot inherit its old box.
    single = trace.with_name("recording.cavtrace")
    page.set_input_files("#file", single)
    page.click("#next")
    expect(page.locator("#draw")).to_be_disabled()
    page.set_input_files("#marks-file", path)
    expect(page.locator("#marks-status.error")).to_contain_text("exact original")
    page.set_input_files("#file", trace)
    expect(page.locator("#viewer")).to_be_visible()
    expect(page.locator("#editor")).to_be_hidden()
    page.set_input_files("#marks-file", path)
    expect(page.locator("#seek")).to_have_value("2")
    expect(page.locator("#note")).to_have_value(NOTE)
    expect(page.locator("#evidence")).to_contain_text(asset["sha256"])
    expect(page.locator("#editor img")).to_have_count(0)
    check_overlay(page, asset, doc["annotations"][0]["bounds"])
    rgba = viewer.verify_pixels(page, io.BytesIO(images[asset["sha256"]]))
    page.screenshot(path=out / "reopened.png", full_page=True)
    page.click("#previous")
    expect(page.locator("#editor")).to_be_hidden()
    expect(page.locator("#region")).to_be_hidden()
    page.select_option("#marked", "2")
    expect(page.locator("#note")).to_have_value(NOTE)
    page.set_viewport_size({"width": 360, "height": 760})
    check_overlay(page, asset, doc["annotations"][0]["bounds"])
    if page.evaluate("document.body.scrollWidth > innerWidth"):
        raise ValueError("horizontal overflow")
    page.screenshot(path=out / "narrow.png", full_page=True)
    count = refuse_invalid(page, doc)
    page.fill("#note", "Edited")
    with page.expect_download() as changed:
        page.click("#export-marks")
    edited = json.loads(changed.value.path().read_bytes())
    doc["annotations"][0]["text"] = "Edited"
    if edited != doc:
        raise ValueError("editing a note changed evidence references")
    page.click("#remove")
    expect(page.locator("#editor")).to_be_hidden()
    expect(page.locator("#region")).to_be_hidden()
    if errors or initial != viewer.digest(trace):
        raise ValueError("network, dialog, script error or recording changed")
    return {"browser": browser.version, "trace_sha256": initial, "annotation_sha256": viewer.digest(path),
            "bytes": path.stat().st_size, "frame_sha256": asset["sha256"], "rec_seq": step["rec_seq"],
            "bounds": doc["annotations"][0]["bounds"], "invalid_cases": count, "missing_original_rejected": True,
            "offline_contexts": 2, "network_requests": 0, "other_export_rejected": True, "rgba_sha256": rgba}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("trace", type=Path)
    parser.add_argument("--out", type=Path, required=True, help="new private directory")
    parser.add_argument("--chromium", default=shutil.which("chromium"))
    parser.add_argument("--region", nargs=4, type=int, default=DEFAULT_REGION,
                        metavar=("LEFT", "TOP", "RIGHT", "BOTTOM"), help="drag target in second-frame pixels")
    args = parser.parse_args()
    args.out.mkdir(mode=0o700, parents=True)
    with sync_playwright() as p:
        instance = p.chromium.launch(executable_path=args.chromium)
        try:
            report = verify(instance, args.trace, args.out, args.region)
            (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
            print(json.dumps(report))
        finally:
            instance.close()
