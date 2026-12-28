"""Recompute both 60-cycle samples from public data. Standard library only."""

import argparse
import copy
import hashlib
import json
import math
from pathlib import Path
from statistics import median


ROOT = Path(__file__).resolve().parent
STAGES = ("mounted", "resized", "active", "removed", "opened", "closed")
COUNTS = ((103, 32), (100, 32), (98, 32), (97, 34), (104, 35), (96, 34))
MEMBERS = {"showcase-motion-group", "showcase-animated-box", "hero-thumb", "hero-detail"}
DIALOG = "showcase-dialog"


class Mismatch(Exception):
    pass


def require(condition, reason):
    if not condition:
        raise Mismatch(reason)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def digest(value):
    return sha(json.dumps(value, sort_keys=True, separators=(",", ":"),
                          ensure_ascii=False, allow_nan=False).encode())


def profiles(shapes):
    require(set(shapes) == set(STAGES), "stage set")
    hashes = []
    for index, key in enumerate(STAGES):
        obj = shapes[key]
        nodes, entries = obj["nodes"], obj["components"]
        require((len(nodes), len(entries)) == COUNTS[index], "stage counts")
        labels = [name for name, _ in nodes if name in MEMBERS or name == DIALOG]
        want = MEMBERS if index < 3 else {DIALOG} if index == 4 else set()
        require(len(labels) == len(want) and set(labels) == want, "mounted nodes")
        sites = {(name, line, col) for name, line, col, _, _ in entries}
        require(len(sites) == len(entries), "distinct call sites")
        for name, line, col, parent, held in entries:
            require(parent in (None, "outside") or tuple(parent) in sites, "in-file parent")
            require(all(n in nodes for n in held), "retired reference")
        declarations = {(name, line) for name, line, *_ in entries}
        require((("MotionGroup", 583) in declarations) == (index < 3)
                and (("Animated", 584) in declarations) == (index < 3)
                and (("Dialog", 408) in declarations) == (index >= 3), "component lifetime")
        hashes.append(digest(obj))
    return hashes


def geometry(info, host):
    # These are the measured source and destination tiles. The group itself is stationary.
    y = 253.25 if host == "web" else 213.25
    layouts = info["geometry"]
    require(len(layouts) == 2, "transition directions")
    for i, row in enumerate(layouts):
        w = 240 if i == 0 else 120
        require(row["group"] == [26, y, 1228, 48] and row["box"] == [26, y, w, 28], "group or width")
        require(row["thumb"] == [142+w, y, 110, 32] and row["detail"] == [262+w, y, 220, 48], "tile placement")
        a, b = row["thumb"], row["detail"]
        if i:
            a, b = b, a
        t = row["progress"]
        require(0 < t < 1, "progress")
        expected = [u + t*(v-u) for u, v in zip(a, b)]

        def edges(x, y, width, height):
            return tuple(round(k) for k in (x, y, x + width, y + height))

        require(edges(*row["proxy"]) == edges(*expected), "in-flight proxy")


def host_rows(rows, host, signatures):
    require(len(rows) == 60, "cycle count")
    seen = set()
    previous = emitted = 0
    for i, row in enumerate(rows, 1):
        require(row["host"] == host and row["cycle"] == i, "cycle order")
        require(row["profile"] == signatures, "App.tsx signature")
        require(row["revisions"] == list(range(i*6 - 4, i*6 + 2)), "scene order")
        first, live, gone = row["frames"]
        switch, toggle, leave = row["actions"]
        require(previous < first < live < gone and previous <= switch <= toggle <= first
                and live <= leave <= gone, "input and paint order")
        previous = gone

        mounted, resized, active, removed, opened, closed = row["aliases"]
        require(mounted == resized == active and len(active) == 4 and len(opened) == 1
                and removed == closed == [], "retired node")
        fresh = set(active + opened)
        require(len(fresh) == 5 and all(type(n) is int and n > 0 for n in fresh)
                and not seen.intersection(fresh), "reused node")
        seen.update(fresh)

        require(len(row["memory"]) == 6 and type(row["tree"]) is int and row["tree"] > 0, "memory samples")
        for rss, anon, file, shared in row["memory"]:
            require(all(type(x) is int and x >= 0 for x in (rss, anon, file, shared))
                    and rss == anon + file + shared and anon > 0, "RSS components")

        require(len(row["delta"]) == 4 and all(type(n) is int and n >= 0 for n in row["delta"])
                and min(row["delta"][:2]) > 0, "trace stages")
        emitted += sum(row["delta"])
        require(emitted == row["emitted"] and row["overwritten"] == max(0, emitted - 4096), "trace counters")
        hits, area, changed, dialog_area = row["paint"]
        require(0 < area and 0.85*area <= hits <= area and 0 < dialog_area
                and 0.05*dialog_area < changed <= dialog_area, "painted areas")
    return seen


def verify(data, shapes, rows):
    require(data["inputs"]["bundle"] not in (data["early"]["baseline"], data["early"]["intermediate"]),
            "earlier bundle")
    require(data["early"]["parent"] == dict(status="unavailable", line=583, same_file=True,
                                            same_rev=True, stale=False), "historical failure")
    signatures = profiles(shapes)
    require(len(rows) == 120, "paired runs")
    for host, subset in (("linux", rows[:60]), ("web", rows[60:])):
        geometry(data[host], host)
        host_rows(subset, host, signatures)
    for linux, web in zip(rows[:60], rows[60:]):
        require(linux["pixels"] == web["pixels"] and linux["paint"] == web["paint"], "paired RGB")
    require(digest([data, shapes, rows]) == "429c34784440dd44db7959edfa48fcd6e7ae36b64aaaf97a4da40653bb72da34", "archive identity")


def self_test(data, shapes, rows):
    controls = [
        ("earlier bundle", (0, "inputs", "bundle"), data["early"]["baseline"]),
        ("earlier bundle", (0, "inputs", "bundle"), data["early"]["intermediate"]),
        ("group or width", (0, "linux", "geometry", 0, "group", 0), 27),
        ("tile placement", (0, "web", "geometry", 1, "thumb", 0), 382),
        ("in-flight proxy", (0, "web", "geometry", 0, "proxy", 1), 213.25),
        ("component lifetime", (1, "active", "components"), [
            ["Absent", *entry[1:]] if entry[0] == "MotionGroup" else entry
            for entry in shapes["active"]["components"]
        ]),
        ("stage counts", (1, "closed", "nodes"), shapes["opened"]["nodes"]),
        ("App.tsx signature", (2, 5, "profile", 2), rows[5]["profile"][1]),
        ("retired node", (2, 0, "aliases", 3), rows[0]["aliases"][0]),
        ("retired node", (2, 6, "aliases", 5), rows[6]["aliases"][4]),
        ("reused node", (2, 61, "aliases"), rows[60]["aliases"]),
        ("scene order", (2, 60, "revisions", 1), 2),
        ("input and paint order", (2, 7, "frames", 0), rows[6]["frames"][2]),
        ("input and paint order", (2, 70, "actions", 2), rows[70]["frames"][1] - 1),
        ("RSS components", (2, 2, "memory", 5, 1), 0),
        ("memory samples", (2, 71, "tree"), None),
        ("painted areas", (2, 118, "paint", 0), 1),
        ("paired RGB", (2, 75, "pixels", 0), "0" * 64),
        ("trace counters", (2, 119, "overwritten"), 0),
        ("trace counters", (2, 50, "emitted"), rows[49]["emitted"]),
    ]
    reject_controls(controls, [data, shapes, rows], verify)


def reject_controls(controls, inputs, check):
    for reason, keys, replacement in controls:
        candidate = copy.deepcopy(inputs)
        item = candidate
        for key in keys[:-1]:
            item = item[key]
        item[keys[-1]] = replacement
        try:
            check(*candidate)
        except Mismatch as exc:
            require(str(exc) == reason, "negative control diagnosis")
        else:
            raise Mismatch("accepted invalid control")
    print(f"Rejected {len(controls)} controls")


def offset_layout(layout, original, host):
    before, after = layout["before"], layout["after"]
    require(layout["distance"] == 56, "scroll distance")
    viewport = layout["viewport"]
    top = 171.5 if host == "web" else 131.5
    require(viewport == [14, top, 1252, 388 - top], "compact viewport")

    def visible(rect):
        x, y, w, h = rect
        return 14 <= x < x + w <= 1266 and top <= y < y + h <= 388

    for key in ("group", "box", "thumb", "detail"):
        x, y, w, h = before[key]
        require(before[key] == original[key] and visible(before[key]), "before scroll")
        require(after[key] == [x, y - 56, w, h] and visible(after[key]), "parent and members")
    x, y, w, h = original["proxy"]
    require(after["progress"] == original["progress"] and after["proxy"] == [x, y - 56, w, h],
            "shifted proxy")

    x, y, w, h = layout["trigger"]
    clip = math.ceil(top)
    height = y + h - 56 - clip
    require(visible(layout["trigger"]) and round(y + h / 2 - top) == 56
            and layout["visible"] == [x, clip, w, height] and 0 < height < h
            and clip + height < y, "clipped trigger")
    return [round(x + w / 2), round(clip + height / 2)]


def verify_offset(meta, rows, data, shapes):
    require(meta["inputs"] == {k: data["inputs"][k] for k in ("app", "bundle", "map")}
            and meta["observer"] == data["observer"], "same debug inputs")
    require(len(rows) == 120, "offset runs")
    signatures = profiles(shapes)
    for host, subset in (("linux", rows[:60]), ("web", rows[60:])):
        layouts = meta[host]["layouts"]
        require(len(layouts) == 2, "offset directions")
        points = [offset_layout(item["layout"], data[host]["geometry"][i], host)
                  for i, item in enumerate(layouts)]
        for item in layouts:
            require(item["stalePaint"] == [0, item["paint"][1]], "old proxy location")
        expanded = []
        for i, row in enumerate(subset):
            direction = i % 2
            require(row["before"] == row["aliases"][2], "replaced moving node")
            require(row["click"] == points[direction], "visible click")
            expanded.append(dict(row, profile=meta["profile"], paint=layouts[direction]["paint"]))
        host_rows(expanded, host, signatures)
    for linux, web in zip(meta["linux"]["layouts"], meta["web"]["layouts"]):
        require(linux["pixels"] == web["pixels"] and linux["paint"] == web["paint"], "offset RGB")
    require(digest([meta, rows]) == "960c6142139de3dfeec1ba030438f59e8edae17764809d8fd16b4a07cd332622",
            "offset archive identity")


def offset_controls(meta, rows, data, shapes):
    first = (0, "linux", "layouts", 0, "layout")
    other = (0, "web", "layouts", 1, "layout")
    controls = [
        ("same debug inputs", (0, "inputs", "bundle"), data["early"]["baseline"]),
        ("scroll distance", (*first, "distance"), 0),
        ("compact viewport", (*other, "viewport", 1), 131.5),
        ("before scroll", (*first, "before", "box", 1), 157.25),
        ("parent and members", (*first, "after", "group", 1), 213.25),
        ("parent and members", (*other, "after", "detail", 1), 253.25),
        ("shifted proxy", (*other, "after", "proxy", 1), 253.25),
        ("clipped trigger", (*first, "visible", 1), 131.5),
        ("visible click", (1, 0, "click"), [648, 187]),
        ("visible click", (1, 61, "click"), rows[1]["click"]),
        ("replaced moving node", (1, 60, "before"), rows[61]["before"]),
        ("App.tsx signature", (0, "profile", 2), meta["profile"][1]),
        ("old proxy location", (0, "linux", "layouts", 0, "stalePaint"), [4195, 4515]),
        ("offset RGB", (0, "web", "layouts", 1, "pixels", 0), "0" * 64),
        ("RSS components", (1, 119, "memory", 5, 1), 0),
        ("trace counters", (1, 59, "overwritten"), 0),
    ]
    reject_controls(controls, [meta, rows], lambda m, r: verify_offset(m, r, data, shapes))


def report(mode, rows):
    print(f"Checked 2 x 60 cycles and 720 stage observations ({mode})")
    for target, subset in (("Linux", rows[:60]), ("Web", rows[60:])):
        print(target, "median KiB, cycles 1–10 / 31–40 / 51–60")
        for index, name in enumerate(("VmRSS", "RssAnon", "RssFile", "RssShmem", "client tree")):
            values = [r["memory"][-1][index] if index < 4 else r["tree"] for r in subset]
            windows = [median(values[i:i+10]) for i in (0, 30, 50)]
            print(f"  {name}  {windows}  change {windows[-1] - windows[0]:+g}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    files = ["README.md", "summary.json", "series.jsonl", "shapes.json", "verify.py", "offset.json", "offset.jsonl"]
    hashes = [f"{sha((ROOT / name).read_bytes())}  {name}" for name in files]
    require(sorted(hashes) == sorted((ROOT / "SHA256SUMS").read_text().splitlines()), "file checksums")
    data = json.loads((ROOT / "summary.json").read_text())
    shapes = json.loads((ROOT / "shapes.json").read_text())
    rows = [json.loads(line) for line in (ROOT / "series.jsonl").read_text().splitlines()]
    verify(data, shapes, rows)
    report("Stationary", rows)
    meta = json.loads((ROOT / "offset.json").read_text())
    offset = [json.loads(line) for line in (ROOT / "offset.jsonl").read_text().splitlines()]
    verify_offset(meta, offset, data, shapes)
    report("Scrolled", offset)
    if args.self_test:
        self_test(data, shapes, rows)
        offset_controls(meta, offset, data, shapes)


if __name__ == "__main__":
    try:
        main()
    except Mismatch as exc:
        raise SystemExit(f"Mismatch in {exc}") from None
    except (OSError, ValueError, IndexError, KeyError, TypeError):
        raise SystemExit("Missing or malformed evidence") from None
