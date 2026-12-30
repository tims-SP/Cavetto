"""复算同一次控制流程的摘要，不启动宿主或访问原始文件。"""
from copy import deepcopy
from hashlib import sha256
import json
from pathlib import Path
import re

CASES = {
    "linux": ("823f592fa62404e42716229fc0b393d24d620f9ec0b0ccf4d5ade13a09541936",
              "native-window", 960, 680, "window_frame", "offscreen_scene"),
    "web": ("138e5f7c111cf7246b74e910f3ab25f5ae365313b014e48a1438a4e4a0e9f56b",
            "web-wasi-worker", 1100, 770, "canvas_readback", "canvas_readback"),
}
CHECKS = ("before initialWindow localRefusal sdkRejected cliRejected mcpRejected "
          "sdkRender mcpRender cliRender existingPair finalWindow after").split()
MARKER = sha256(b'{"demo":true}\n').hexdigest()


def equal(a, b):
    if json.dumps(a, sort_keys=True) != json.dumps(b, sort_keys=True):
        raise ValueError("record mismatch")


def check(p, d):
    _, mode, width, height, window, render = CASES[p]
    r = d["receipts"]
    equal([d["platform"], d["ok"], d["probeExit"], d["hostExited"], d["inputsUnchanged"]],
          [p, True, 0, True, True])
    equal([r["platform"], r["checks"], r["failures"], r["ok"]], [p, CHECKS, [], True])
    equal(d["ordinaryFiles"], ["reserved.json", "screen.json", "screen.png"])
    if p == "web":
        equal([d["blockedRequests"], d["browserVersion"]], [0, "156.0.8078.79"])
    equal(d["inputs"]["cavetto-test-sdk-0.1.0.tgz"],
          "ce0a149fef553822143efd1cd091a96563b142bc2b4175a17a094ef9e7ee07a1")
    binding = dict(sameSession=True, sameGeneration=True)
    start, end = r["before"]["frame"], r["after"]["frame"]
    equal(type(start) is type(end) is int and end > start > 0, True)
    state = dict(**binding, executionMode=mode, backend="rune", engine="spidermonkey",
                 revision=1, nodes=175, root="theme-toggle-btn", title="Light Mode")
    equal(r["before"], dict(**state, frame=start))
    equal(r["after"], dict(**state, frame=end, placeholderEqual=True, noUnexpectedOutputs=True))
    equal(r["localRefusal"], dict(before=MARKER, after=MARKER, exit=1, emptyStdout=True,
                                  reasonMatched=True, noPng=True))
    error = dict(ok=False, code="INVALID_ARGUMENT", retryable=False, noArtifact=True)
    equal(r["sdkRejected"], error)
    equal(r["cliRejected"], dict(**error, exit=2, noPair=True))
    equal(r["mcpRejected"], dict(**error, exit=0, isError=True, textEqual=True))
    equal(r["existingPair"], dict(**error, exit=2, pngEqual=True, jsonEqual=True))

    def image(name, kind, source):
        entry = r[name]
        size, digest = entry["bytes"], entry["sha256"]
        equal(type(size) is int and size > 0 and bool(re.fullmatch("[0-9a-f]{64}", digest)), True)
        equal(entry, dict(**binding, width=width, height=height, kind=kind, source=source,
                          bytes=size, sha256=digest))
        return entry

    frame = image("initialWindow", "frame_png", window)
    rendered = image("sdkRender", "render_png", render)
    equal(r["mcpRender"], dict(**rendered, exit=0, isError=False, textEqual=True))
    equal(r["cliRender"], dict(**rendered, exit=0))
    equal(r["finalWindow"], dict(**frame, exit=0, newOperation=True))
    colors = d["cliPng"]["sampleColors"]
    equal(type(colors) is int and colors > 1, True)
    equal(d["cliPng"], dict(width=width, height=height, sampleColors=colors, sha256=frame["sha256"]))


records = {}
for platform, (digest, *_) in CASES.items():
    raw = Path(__file__).with_name(platform + ".json").read_bytes()
    equal(sha256(raw).hexdigest(), digest)
    records[platform] = json.loads(raw)
    check(platform, records[platform])
for name in ("cavetto-dev", "settings-solid.debug.js", "settings-solid.debug.js.map",
             "settings-solid.debug.js.manifest.json", "probe.mjs", "index.mjs"):
    equal(records["linux"]["inputs"][name], records["web"]["inputs"][name])

# 跳过外层摘要，直接确认改坏单个事实后语义检查会拒绝。
negative = [("localRefusal", "after", "0" * 64), ("localRefusal", "noPng", False),
            ("cliRejected", "exit", 1), ("sdkRejected", "retryable", True),
            ("mcpRejected", "isError", False), ("mcpRejected", "textEqual", False),
            ("existingPair", "jsonEqual", False), ("existingPair", "pngEqual", False),
            ("mcpRender", "source", "window_frame"), ("cliRender", "sha256", "0" * 64),
            ("after", "sameGeneration", False), ("finalWindow", "newOperation", False)]
for platform, original in records.items():
    for row, field, value in negative:
        bad = deepcopy(original)
        bad["receipts"][row][field] = value
        try:
            check(platform, bad)
        except ValueError:
            continue
        raise ValueError(f"missed {platform}/{row}/{field}")
print(f"{len(records) * len(CHECKS)} recorded checks passed, "
      f"{len(records) * len(negative)} mutations rejected")
