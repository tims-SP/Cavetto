"""Recompute the recorded UI Kit geometry and timing without starting a host."""

import argparse
import copy
import hashlib
import json
import math
from pathlib import Path

ROOT = Path(__file__).resolve().parent
SUMMARY = "ee8b3fe412d879019bd20e8c36c29c039c8620a78fe3dffe38ef403a93f0f9af"


def require(ok, message):
    if not ok:
        raise ValueError(message)


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def check_originals(directory, host):
    """Optional. Compare the original report and ordered file lists with the archive."""
    require(sha(directory / "report.json") == host["report"], "report")
    for field, names, suffix in (("pngSet", ("hero", "dialog", "closed", "scroll-1", "scroll-2", "scroll-3"), "png"),
                                 ("traceSet", ("trace",), "json")):
        digest = hashlib.sha256()
        for i in range(1, len(host["cycles"]) + 1):
            for name in names:
                item = directory / "screens" / f"cycle-{i}-{name}.{suffix}"
                digest.update((sha(item) + "\n").encode("ascii"))
        require(digest.hexdigest() == host[field], field)


def response(seconds):
    z = 4 * math.pi * seconds
    return 1 - (1 + z) * math.exp(-z)


def geometry(data):
    errors, differences = [], []
    for direction, sign in (("forward", 1), ("reverse", -1)):
        blocks = data["pixels"][direction]["matches"]
        require(len(blocks) == 4, "missing crop")
        normalized = []
        for key, bar in (("linux", 0), ("web", 40)):
            group = data["geometry"][key]
            y = 157.25 + bar
            require(group["groupY"] == [y + delta for delta in (56, 0, 16, 32, 48)], "scroll")
            stage = group[direction]
            start, end = stage["endpoints"]
            source, target = ((110, 32), (220, 48)) if sign == 1 else ((220, 48), (110, 32))
            require(start == [382, y, *source] and end == [382 + sign * 120, y, *target], "endpoint")
            require(stage["click"] == [648 if sign == 1 else 641, 141 + bar], "clipped trigger")
            samples = []
            for i, (rect, (matches, area)) in enumerate(zip(stage["rects"], blocks, strict=True)):
                x, top, width, height = rect
                expected = [a + (b - a) * response(.060001 + .016 * i) for a, b in zip(start, end)]
                expected[1] += 16 * sum(response(.016 * step) for step in range(1, i + 1))
                errors.extend(abs(a - b) for a, b in zip(rect, expected))
                samples.extend([x, top - bar, width, height])
                size = (round(x + width) - round(x)) * (round(top + height) - round(top))
                require(size == area and .85 * area <= matches <= area, "proxy pixels")
            normalized.append(samples)
        differences.extend(abs(a - b) for a, b in zip(*normalized, strict=True))
    require(max(errors) < .001 and max(differences) < .001, "proxy geometry")
    return max(errors), max(differences)


def timeline(host, count, mode):
    require(host["mode"] == mode and len(host["cycles"]) == count, "target or cycles")
    require(host["actions"] == 3 * count and host["rejected"] == 2 * count, "routed or stale input")
    previous = emitted = last_motion = 0
    owners = set()
    for i, row in enumerate(host["cycles"]):
        require(row["scene"] == list(range(2 + 6 * i, 8 + 6 * i)), "scene revisions")
        require(len(row["owners"]) == 5 and owners.isdisjoint(row["owners"]), "owner reused")
        owners.update(row["owners"])
        tab, change, leave = row["actions"]
        prior, active, retired = row["draws"]
        frame = row["start"]
        require(previous <= tab <= change <= prior < active <= frame, "mount frames")
        require(len(row["steps"]) == 3 and len(row["motion"]) == 4, "missing step")
        for wheel, moved, drawn, painted in row["steps"]:
            require(frame < wheel <= moved < drawn <= painted, "wheel frames")
            frame = painted
        require(frame <= leave <= retired and frame < retired, "unmount frames")
        previous = retired
        first, us = row["motion"][0]
        require(last_motion < first and row["motion"] == [[first + j, us + 16000 * j] for j in range(4)], "clock")
        require(row["motion"][-1] == row["eviction"], "eviction")
        last_motion = row["eviction"][0]
        active_count, *tail = row["trace"]
        require(active_count > 0 and tail == [1, 0, 0], "transition history")
        emitted += sum(row["trace"])
    require(len(owners) == host["distinctNodes"] == 5 * count, "owner count")
    require(emitted == host["events"] and host["dropped"] == 0, "trace count")


def verify(data):
    common = data["common"]
    require(data["initialLinuxExit"] == 2 and common["distance"] == 56 and common["deltas"] == [16] * 3, "setup")
    require(common["graph"] == [[1, 5, 3], [0, 0, 0]], "graph")
    require(common["mapCounts"] == [[1, 3], [1, 3], [0, 0], [1, 10], [1, 2]], "source lookup")
    require(common["dialogArea"] == 32000 and common["dialogDelta"] == 9702, "dialog")
    for n, run in zip((2, 5), data["runs"], strict=True):
        require(run["cyclesPerHost"] == n, "paired cycles")
        timeline(run["linux"], n, "native-window")
        timeline(run["web"], n, "web-wasi-worker")
    return geometry(data)


def controls(data):
    row = ("runs", 1, "web", "cycles", 1)
    cases = [
        (row + ("owners", 0), 1),
        (row + ("eviction", 1), 0),
        (row + ("trace", 1), 0),
        (row + ("steps", 0, 0), 1),
        (row + ("motion", 1, 0), 1),
        (("geometry", "web", "groupY", 2), 197.25),
        (("geometry", "linux", "forward", "rects", 3, 1), 157.25),
        (("pixels", "reverse", "matches", 2, 0), 0),
    ]
    for path, value in cases:
        changed = copy.deepcopy(data)
        item = changed
        for key in path[:-1]:
            item = item[key]
        item[path[-1]] = value
        try:
            verify(changed)
        except ValueError:
            continue
        raise ValueError(f"Accepted invalid {path}")
    print(f"Rejected {len(cases)} invalid records.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reports", nargs=4, type=Path, metavar=("LINUX2", "WEB2", "LINUX5", "WEB5"))
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    path = ROOT / "observations.json"
    require(sha(path) == SUMMARY, "observation digest")
    facts = json.loads(path.read_bytes())
    error, delta = verify(facts)
    print(f"14 cycles, 42 steps. Max error {error:.8f} px, cross-host delta {delta:.8f} px.")
    if args.reports:
        hosts = [run[key] for run in facts["runs"] for key in ("linux", "web")]
        for directory, item in zip(args.reports, hosts, strict=True):
            check_originals(directory, item)
        print("Matched 4 original reports, 84 PNGs and 14 trace files.")
    if args.self_test:
        controls(facts)
