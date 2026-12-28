"""Check the archived Rune projection against the existing release inventory, offline."""

import argparse
from copy import deepcopy
from datetime import time
from hashlib import sha256
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
SOURCE = "90ab762247c4db20a98223c317644c412cf88ec1"
RUNE = "dbc123fea7ed079d32b496bfdcfea5623bf8735a"
KIT = "dist/uikit-showcase.debug.js"
PROOF = "9faadfc406422aed94155adbb38ef45bf0a0fc3d4049002c3cbf6fe324607e7d"
RELEASE = "8b8c9d9058d0670cfa2f05f920669fb279b438e9a6e9038060445f2fe9544c36"


def check(condition, message):
    if not condition:
        raise ValueError(message)


def frozen(path, expected):
    data = path.read_bytes()
    check(sha256(data).hexdigest() == expected, "unexpected file digest")
    return json.loads(data)


def increasing(series):
    return all(type(v) is int and v > 0 for v in series) and all(
        a < b for a, b in zip(series, series[1:])
    )


def builds(data, release):
    b, stages = data["build"], data["stages"]
    check(b["commit"] == release["commit"] == SOURCE and data["rune"] == RUNE, "revision")
    check(data["recipe_source"] == "recovered-after-run" and
          data["worker_recipe"] == "unconfirmed-prerequisite", "recipe provenance")
    check(data["rune_packages"] == 54 and data["packages"] == 807 and
          data["graph"]["rows"] == 1853 and data["initial_status"]["graph"] == 1
          and data["initial_status"]["graph2"] == 0, "dependency check")
    for name, item in stages.items():
        check(type(item["status"]) is int and
              item["status"] == int(name in ("wasmSave", "workerCache")), "stage result")
        start, end = (time.fromisoformat(item[k]) for k in ("start", "end"))
        check(start < end or (start == end and name == "workerCache"), "time range")
        for key in ("target_recorded", "inventory_recorded"):
            if key in item:
                check(start <= time.fromisoformat(item[key]) <= end, "record outside stage")
    for chain in (("js", "native", "linux-kit", "linux-remount", "linux-node50"),
                  ("js", "wasm", "wasmSave", "wasmSave2", "worker", "workerCache",
                   "workerCache2", "web-kit", "web-remount", "web-node50")):
        for left, right in zip(chain, chain[1:]):
            check(stages[left]["end"] <= stages[right]["start"], "stage dependency")
    check(b["native"] == release["release_inputs"], "native build mismatch")
    listing = "".join(f"{h}  target/release/{n}\n" for n, h in sorted(b["native"].items()))
    check(sha256(listing.encode()).hexdigest() == stages["native"]["inventory_sha256"],
          "native inventory")
    for host in ("linux", "web"):
        package = release["archives"][host]
        check(b["archives"][host] == package["sha256"], "archive identity")
        for suffix in ("", ".map", ".manifest.json"):
            check(b["uikit"][KIT + suffix] == package["members"][KIT + suffix], "bundle")
    web = release["archives"]["web"]["members"]
    for name in ("pkg/cavetto_rune_web_host.js", "pkg/cavetto_rune_web_host_bg.wasm"):
        check(b["web_bindgen"][name] == web[name], "Web loader")
    check(b["worker"] == web["pkg/cavetto_spidermonkey.wasm"] and
          b["web_raw"] != web["pkg/cavetto_rune_web_host_bg.wasm"], "Web artifacts")


def worker_rebuild(data, release, saved, worker):
    b, web = data["build"], release["archives"]["web"]
    check(saved["commit"] == SOURCE and saved["mozjs_sha256"] == b["worker_dependency"]
          and saved["web_package_sha256"] == web["sha256"], "Worker rebuild inputs")
    expected = web["members"][saved["member"]]
    check(expected == b["worker"] == saved["member_sha256"], "recorded Worker")
    alternate, repeated = saved["attempts"]
    check(alternate["end"] < repeated["start"] and
          all(r["start"] < r["end"] and r["new_empty_target"] is True and
              r["build_exit"] == 0 and r["cargo_compiling_lines"] == data["stages"]["worker"]["compiled_lines"]
              for r in (alternate, repeated)), "Worker build sequence")
    check(not alternate["same_logical_target_path"] and alternate["comparison_exit"] == 1
          and alternate["sha256"] != expected, "missing first mismatch")
    check(repeated["same_logical_target_path"] and repeated["comparison_exit"] == 0 and
          repeated["sha256"] == expected, "different Worker rebuild")
    if worker is not None:
        check(worker.is_file() and worker.stat().st_size == repeated["size"] and
              sha256(worker.read_bytes()).hexdigest() == expected, "unexpected Worker file")


def anchors(report):
    rev = 44
    for name in ("tooltip", "popover"):
        a = report["anchors"][name]
        x, y, w, h = a["trigger"]
        px, py, _, ph = a["panel"]
        gap = y - py - ph if name == "tooltip" else py - y - h
        check(abs(gap - 4) <= 1 and abs(px - x) <= 1, "panel geometry")
        check(len(set(a["png"])) == 2 and a["columns"] >= 28, "open/close pixel evidence")
        center = [round(x + w / 2), round(y + h / 2)]
        outside = [round(x + w + 2), center[1]]
        expected = []
        for kind, close in (("trigger", center), ("outside", outside), ("Escape", None)):
            expected.append([kind, center, close, rev, rev + 1, rev + 2])
            rev += 2
        check(a["gestures"] == expected, "click coordinates or revisions")


def remount(row, with_sources):
    check(row["reload"] == "gen-2" and row["retiredRejects"] == 6 and
          row["completeOwners"] == (6 if with_sources else 0) and
          row["sourceLookups"] == (15 if with_sources else 0), "driver scope")
    check(len(row["cycles"]) == 3 and row["screens"] == 9, "cycle count")
    check(increasing([v for c in row["cycles"] for v in c["frames"]]), "remount frame")
    seen = set()
    for i, cycle in enumerate(row["cycles"]):
        start = 2 + 6 * i
        check(cycle["revisions"] == list(range(start, start + 6)) and
              len(cycle["frames"]) == 3 and cycle["pixels"] > 0, "remount observation")
        check(cycle["width"] == ([240, 120] if i % 2 else [120, 240]) and cycle["evicted"] == "evicted" and
              cycle["counts"] == [[1, 5, 3], [0, 0, 0]] and cycle["retired"] == 2, "retirement")
        if not with_sources:
            check("lookup" not in cycle, "unrecorded source query")
            continue
        rows = cycle["lookup"]
        a, d = rows[0][0], rows[3][0]
        check(a != d and not seen.intersection((a, d)), "reused removed node")
        seen.update((a, d))
        expected = [[a, start, 584, [a], 1, 3], [a, start + 1, 584, [a], 1, 3],
                    [a, start + 3, 584, [], 0, 0], [d, start + 4, 408, [d], 1, 10],
                    [d, start + 5, 408, [], 1, 2]]
        check(rows == expected, "reverse lookup")


def verify(data, release):
    builds(data, release)
    for host in ("linux", "web"):
        r = data[host]
        check(r["mode"] == ("native-window" if host == "linux" else "web-wasi-worker") and
              r["engine"] == "spidermonkey" and r["scale"] == 1 and r["reload"] == "gen-2"
              and r["recentTraceCount"] == 100, "target or debug controls")
        check(r["inputs"] == len(r["actions"]) == r["paintedOnReturn"] == 63 and
              r["controls"] == 74 and r["screens"] == 18 and r["xtest_anchor_actions"] == 12,
              "action coverage")
        revisions = [a[0] for a in r["actions"]]
        check(increasing(revisions) and increasing([a[1] for a in r["actions"]]) and
              revisions[35:37] == [44, 57], "stale receipt")
        anchors(r)
        for kind in ("remount", "node50"):
            check(r["bundle_sha256"] == r[kind]["bundle_sha256"] ==
                  data["build"]["uikit"][KIT], "different remount bundle")
            remount(r[kind], kind == "node50")
    check(data["linux"]["targets_sha256"] == data["web"]["targets_sha256"] and
          [r for r, _ in data["linux"]["actions"]] == [r for r, _ in data["web"]["actions"]],
          "different input sequence")


def controls(data, release):
    # Run these after the file hash checks so each rejection exercises the content rules.
    cases = [
        ("build.commit", "old"), ("rune", "different"), ("worker_recipe", "observed"),
        ("initial_status.graph", 0), ("stages.wasmSave.status", 0),
        ("stages.worker.start", "09:32:00"), ("stages.wasm.target_recorded", "10:00:00"),
        ("build.worker", "different"), ("linux.targets_sha256", "other"),
        ("web.actions.1.1", data["web"]["actions"][0][1]), ("linux.actions.0.0", True),
        ("linux.anchors.tooltip.gestures.0.1.1", 0), ("web.anchors.popover.columns", 0),
        ("linux.remount.completeOwners", 6), ("web.remount.cycles.1.counts.1.2", 1),
        ("linux.remount.cycles.1.width", [120, 240]),
        ("web.node50.bundle_sha256", "different"), ("web.node50.cycles.0.lookup.2.3", [251]),
        ("linux.node50.cycles.0.lookup.4.4", 0),
    ]
    for path, value in cases:
        copied = deepcopy(data)
        ptr = copied
        *steps, final = [int(k) if k.isdigit() else k for k in path.split(".")]
        for key in steps:
            ptr = ptr[key]
        ptr[final] = value
        try:
            verify(copied, release)
        except ValueError:
            continue
        raise ValueError(f"unexpected acceptance: {path}")
    return len(cases)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--summary", type=Path, default=HERE / "summary.json")
    parser.add_argument("--worker", type=Path, help="compare an actual WASI Worker with the archive inventory")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    record = frozen(HERE / "rune.json", PROOF)
    package = frozen(args.summary, RELEASE)
    verify(record, package)
    saved = frozen(HERE / "worker-rebuild.json", "21d5e14ae449e1442ca0d3d7beb47779301f14a26388b1fdee56f0f0c931d4cc")
    worker_rebuild(record, package, saved, args.worker)
    if args.worker is not None:
        print("Matched the supplied Worker to the recorded Web package")
    print("Verified the recorded build, UI Kit, input and remount summaries for both targets")
    if args.self_test:
        print(f"Rejected {controls(record, package)} invalid comparisons")
