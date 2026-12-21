"""Repeat or summarize the paired Linux startup example. Use only trusted local inputs."""
import argparse
from collections import Counter
import json
import os
from pathlib import Path
import resource
from statistics import median
import subprocess
import tempfile
import time

INPUTS = ("shell.debug.js", "home.debug.js")
VARIANTS = ("current", "fast")


def cpu():
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return usage.ru_utime + usage.ru_stime


def schedule():
    order = [("current", INPUTS[0]), ("fast", INPUTS[0]),
             ("fast", INPUTS[1]), ("current", INPUTS[1])]
    for index in range(4):
        for variant, name in (reversed(order) if index % 2 else order):
            yield index, variant, name


def measure(programs, dist):
    with tempfile.TemporaryDirectory() as tmp:
        for index, variant, name in schedule():
            profile = Path(tmp) / (variant + name[:-3])
            before = cpu()
            start = time.monotonic()
            result = subprocess.run([programs[variant], profile, dist / name], capture_output=True,
                                    text=True, timeout=60, check=True)
            data = json.loads(result.stdout)
            data.update(variant=variant, input=name, run=index, load_1m=round(os.getloadavg()[0], 2),
                        cpu_us=round((cpu() - before) * 1e6), wall_us=round((time.monotonic() - start) * 1e6),
                        status=result.returncode)
            print(json.dumps(data, separators=(",", ":")), flush=True)


def summarize(source):
    rows = [json.loads(line) for line in source.read_text().splitlines()]
    if [(r["run"], r["variant"], r["input"]) for r in rows] != list(schedule()):
        raise ValueError("Missing, duplicated or reordered observations")
    sizes = Counter()
    for row in rows:
        stats = row["stats"]
        if (row["status"] or row["ok"] is not True or row["scene"] is None
                or stats["misses"] != int(row["run"] == 0) or stats["hits"] != int(row["run"] != 0)):
            raise ValueError("Unexpected runtime or cache result")
        sizes[row["input"], row["bytes"]] += 1
    if len(sizes) != len(INPUTS):
        raise ValueError("Input lengths changed during measurement")
    for variant in VARIANTS:
        group = [r for r in rows if r["variant"] == variant]
        values = [[row[field] for row in group] for field in ("cpu_us", "wall_us", "bundle_us")]
        for event, field in (("hits", "last_cache_read_us"), ("misses", "last_cache_write_us")):
            values.append([r["stats"][field] for r in group if r["stats"][event]])
        print(variant, *("%.2f" % (median(series) / 1000) for series in values))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--summarize", type=Path)
    parser.add_argument("--dist", type=Path, default=Path("dist"))
    parser.add_argument("--current", type=Path)
    parser.add_argument("--fast", type=Path)
    args = parser.parse_args()
    if args.summarize:
        summarize(args.summarize)
    elif args.current and args.fast:
        measure({v: getattr(args, v).resolve(strict=True) for v in VARIANTS}, args.dist)
    else:
        parser.error("Pass --summarize <jsonl> or both --current and --fast")
