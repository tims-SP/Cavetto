"""Check the saved, redacted cross-entrypoint comparisons. No live process required."""
import argparse
from copy import deepcopy
from hashlib import sha256
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
ORDER = ["linux1", "web1", "web2", "web3", "web4", "linux2", "web5"]
CHANNELS = ["sdk", "cli", "mcp"]
STEPS = ["before", "capabilities", "target", "visible", "missing", "snapshot", "retained", "capture", "after"]
COMMON = ["cavetto-dev", "settings-solid.debug.js", "settings-solid.debug.js.map",
          "settings-solid.debug.js.manifest.json", "probe.mjs", "index.mjs", "cavetto-test-sdk-0.1.0.tgz"]
WEB = ["cavetto_rune_web_host_bg.wasm", "cavetto_spidermonkey.wasm", "cavetto-web-runtime.js"]


def same(actual, expected):
    if json.dumps(actual, sort_keys=True) != json.dumps(expected, sort_keys=True):
        raise ValueError("inconsistent cross-entrypoint data")


def check_target(run, web):
    system = "web" if web else "linux"
    mode = "web-wasi-worker" if web else "native-window"
    source = "canvas_readback" if web else "window_frame"
    width, height, frame = (1100, 770, 3) if web else (960, 680, 2)
    codes = {"missing": "NODE_NOT_FOUND", "snapshot": "UNSUPPORTED_CAPABILITY" if web else "DEBUG_ERROR"}
    if web:
        same(run["blockedRequests"], 0)
    log = run["receipts"]
    same([run["platform"], log["platform"]], [system, system])
    same([run["ok"], run["hostExited"], run["inputsUnchanged"], run["probeExit"]], [True, True, True, 0])
    same([log["ok"], log["failures"]], [True, []])
    same(log["checks"], [f"{c}.{step}" for step in STEPS for c in CHANNELS])
    same(sorted(log["channels"]), sorted(CHANNELS))
    image = run["cliPng"]
    same([image["width"], image["height"], image["sampleColors"] > 1], [width, height, True])
    for c, rows in log["channels"].items():
        same(sorted(rows), sorted(STEPS))
        for step, row in rows.items():
            ok = step not in codes
            same(row["ok"], ok)
            if c == "cli":
                same(row["exit"], 0 if ok else 2)
            if c == "mcp":
                same([row["exit"], row["isError"], row["textEqual"]], [0, not ok, True])
            if not ok:
                same([row["code"], row["retryable"]], [codes[step], False])
        for step in ["before", "after"]:
            r = rows[step]
            same([r["sameSession"], r["sameGeneration"], r["executionMode"], r["backend"], r["engine"]],
                 [True, True, mode, "rune", "spidermonkey"])
        same([rows["capabilities"]["snapshot"], rows["target"]["scope"], rows["target"]["sourceBreakpoints"]],
             [not web] * 3)
        for step in ["visible", "retained"]:
            r = rows[step]
            same([r["root"], r["title"], r["revision"], r["frame"], r["nodes"]],
                 ["theme-toggle-btn", "Light Mode", 1, frame, 175])
        cap = rows["capture"]
        same([cap["sameSession"], cap["sameGeneration"], cap["source"], cap["width"], cap["height"],
              cap["sha256"], cap["bytes"] > 0], [True, True, source, width, height, image["sha256"], True])


def check(data, logs=None):
    same(data["sequence"], ORDER)
    same(data["inputs"][COMMON[-1]], "ce0a149fef553822143efd1cd091a96563b142bc2b4175a17a094ef9e7ee07a1")
    same([sample["ok"] for sample in data["startup"]], [False] * 3)
    same([sample["failure"]["phase"] for sample in data["startup"][:2]], ["browser"] * 2)
    same(data["startup"][2]["receipts"]["checks"], [])
    same(data["startup"][2]["receipts"]["failures"][0]["stage"], "wait")
    check_target(data["linux"], False)
    check_target(data["web"], True)
    for name in ORDER:
        web = name.startswith("web")
        keys = ["cavetto-web-bridge", *COMMON, *WEB] if web else ["cavetto-dev-host", *COMMON]
        item = data["startup"][int(name[-1]) - 1] if name in ORDER[1:4] else data["web" if web else "linux"]
        raw = {"platform": item["platform"], "inputs": {k: data["inputs"][k] for k in keys}, **item}
        encoded = (json.dumps(raw, indent=2) + "\n").encode()
        same(sha256(encoded).hexdigest(), data["sha256"][name])
        if logs:
            same(sha256((logs / name / "result.json").read_bytes()).hexdigest(), data["sha256"][name])


def negatives(data):
    for platform, channel, step, field, value in [
        ("linux", "sdk", "missing", "code", "UNSUPPORTED_CAPABILITY"),
        ("web", "cli", "snapshot", "code", "DEBUG_ERROR"),
        ("web", "cli", "missing", "exit", 1),
        ("linux", "mcp", "missing", "isError", False),
        ("web", "mcp", "snapshot", "textEqual", False),
        ("linux", "sdk", "capture", "source", "canvas_readback"),
        ("web", "sdk", "capture", "sha256", "0" * 64),
        ("web", "cli", "retained", "revision", 2),
        ("linux", "mcp", "after", "sameGeneration", False),
    ]:
        sample = deepcopy(data[platform])
        sample["receipts"]["channels"][channel][step][field] = value
        try:
            check_target(sample, platform == "web")
        except ValueError:
            continue
        raise ValueError("accepted an altered result")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--logs", type=Path, help="also verify seven projected files")
    args = parser.parse_args()
    data = json.loads((HERE / "receipts.json").read_text())
    check(data, args.logs)
    negatives(data)
    print("Linux and Web Preview: 27 checks each, 3 preflight failures retained, 9 mutations rejected")
