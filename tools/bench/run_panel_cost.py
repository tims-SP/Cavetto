#!/usr/bin/env python3
"""Measure Rune panel composition in private Linux Xvfb windows."""
import argparse
import csv
import datetime
import hashlib
import json
from pathlib import Path
import platform
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
CASES = ("single", "all", "hidden", "suspended")
TARGETS = [0, 8, 1, 9, 2, 10, 3, 11, 4, 5, 6, 7]
SOURCES = [
    "tools/bench/run_panel_cost.py",
    "tools/bench/benchmark_display.py",
    "tools/e2e/project_x11.py",
    "tools/e2e/x11_supervisor.py",
    "crates/cavetto-bench-core/examples/panel_cost.rs",
    "crates/cavetto-rune-host-renderer/src/renderer.rs",
    "crates/cavetto-rune-host-renderer/src/harness/benchmark.rs",
    "crates/cavetto-rune-host-renderer/src/lib.rs",
    "crates/cavetto-core/src/lib.rs",
    "crates/cavetto-core/src/execution.rs",
    "crates/cavetto-core/src/presentation.rs",
    "crates/cavetto-scene-mutation/src/lib.rs",
]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def measure(binary, case, env, folder, *, timeout=45):
    output = folder / "result.json"
    points = output.with_suffix(".points")
    with subprocess.Popen([binary, case, output], env=env) as host:
        try:
            until = time.monotonic() + timeout
            while not points.exists():
                if host.poll() is not None or time.monotonic() >= until:
                    raise RuntimeError(f"No rendered targets for {case}")
                time.sleep(.005)
            targets = json.loads(points.read_text())
            expected = {"single": 1, "all": 20, "hidden": 12, "suspended": 12}[case]
            if (len(targets) != expected or len({tuple(p) for p in targets}) != expected
                    or any(not (0 <= x < 1000 and 0 <= y < 620) for x, y in targets)):
                raise RuntimeError(f"{case} invalid or overlapping targets: {targets}")
            window, = subprocess.check_output(
                ["xdotool", "search", "--all", "--pid", str(host.pid),
                 "--name", "^Cavetto Panel Cost$"], text=True, env=env, timeout=5
            ).strip().splitlines()
            args = ["xdotool", "windowfocus", window]
            indices = [i % len(targets) for i in TARGETS]
            for i in indices:
                x, y = targets[i]
                args += ["mousemove", "--window", window, str(x), str(y),
                         "mousedown", "1", "mouseup", "1", "sleep", "0.075"]
            subprocess.run(args, check=True, env=env, timeout=10)
            code = host.wait(timeout=timeout)
            if code:
                raise RuntimeError(f"{case} exited with {code}")
        finally:
            if host.poll() is None:
                host.kill()
    record = json.loads(output.read_text())
    actual = [c["index"] for frame in record["frames"] for c in frame["clicks"]]
    if actual != indices:
        raise RuntimeError(f"{case} expected clicks at {indices}, received {actual}")
    return record


def check(case, record):
    if case not in CASES:
        raise RuntimeError("Unknown panel cost case")
    count = 1 if case == "single" else 20
    providers = min(count, 8)
    visible = min(count, 12) if case in ("hidden", "suspended") else count
    if (record["backend"] != "rune" or record["latency_origin"] != "native_event_sink"
            or record["visible"] != visible or record["suspended"] is not (case == "suspended")
            or (record["all_visible_warmup"], record["visibility_warmup"], record["drain"]) != (24, 16, 14)
            or len(record["frames"]) != 108
            or [r["phase"] for r in record["resources"]] != ["all_warmed", "measured", "detached", "closed"]):
        raise RuntimeError(f"{case} incomplete native measurement")
    if [c["index"] for frame in record["frames"] for c in frame["clicks"]] != [i % visible for i in TARGETS]:
        raise RuntimeError(f"{case} unexpected panel click sequence")
    for row in record["resources"]:
        expected = 0 if row["phase"] == "closed" else providers
        mounts = count if row["phase"] in ("all_warmed", "measured") else 0
        attached = visible if row["phase"] == "measured" else mounts
        if not (all(type(value) is int for key, value in row.items() if key != "phase")
                and row["instances"] == row["workers"] == expected and row["mounted"] == mounts
                and row["provider_nodes"] == mounts * 5 and row["attached"] == attached
                and row["rendered_nodes"] == attached * 4 and row["rss_kib"] >= row["pss_kib"] > 0
                and 0 < row["private_kib"] <= row["rss_kib"] and row["open_fds"] > 0 and row["threads"] > expected):
            raise RuntimeError(f"{case} resource mismatch {row}")
    for index, frame in enumerate(record["frames"]):
        interval = frame["paint_interval_us"]
        if ((index == 0 and interval is not None)
                or (index > 0 and (type(interval) is not int or interval <= 0))):
            raise RuntimeError(f"{case} invalid frame interval")
        updates = visible if case == "suspended" else count
        if not all(type(frame[key]) is int for key in (
                "visible_commits", "hidden_commits", "update_us", "tree_us", "through_paint_us")):
            raise RuntimeError(f"{case} invalid native measurement")
        if frame["visible_commits"] != visible or frame["hidden_commits"] != updates - visible:
            raise RuntimeError(f"{case} commit count mismatch")
        if (min(frame["update_us"], frame["tree_us"]) < 0
                or frame["through_paint_us"] < frame["update_us"] + frame["tree_us"]):
            raise RuntimeError(f"{case} impossible frame timing")
        for c in frame["clicks"]:
            if not (all(type(value) is int for value in c.values())
                    and 0 <= c["to_owner_us"] <= c["to_commit_us"] <= c["to_paint_us"]):
                raise RuntimeError(f"{case} click order mismatch")


def stats(values):
    data = sorted(v for v in values if v is not None)
    return {"n": len(data), "p50": data[round((len(data)-1) * .5)],
            "p95": data[round((len(data)-1) * .95)], "max": data[-1]}


def save(folder, meta, records):
    rows = {"frames": [], "clicks": [], "resources": []}
    for (case, repeat), record in records.items():
        key = {"case": case, "round": repeat}
        for n, frame in enumerate(record["frames"]):
            frame_key = key | {"frame": n}
            rows["clicks"].extend(frame_key | c for c in frame["clicks"])
            rows["frames"].append(frame_key | {k: v for k, v in frame.items() if k != "clicks"})
        rows["resources"].extend(key | r for r in record["resources"])
    meta["cases"] = {}
    for case in CASES:
        frames, clicks, resources = [[r for r in table if r["case"] == case]
                                     for table in rows.values()]
        meta["cases"][case] = {
            "timings": {k: stats(r[k] for r in table) for table in (frames, clicks)
                        for k in table[0] if k.endswith("_us")},
            "visible_commits": sum(f["visible_commits"] for f in frames),
            "hidden_commits": sum(f["hidden_commits"] for f in frames),
            "click_commits": len(clicks),
            "median_resources": {
                phase: {k: stats(r[k] for r in resources if r["phase"] == phase)["p50"]
                        for k in resources[0] if k not in ("case", "round", "phase")}
                for phase in ("all_warmed", "measured", "detached", "closed")
            },
        }
    folder.mkdir(exist_ok=True, parents=True)
    for name, table in rows.items():
        path = folder / f"{name}.csv"
        with path.open("w", newline="") as stream:
            writer = csv.DictWriter(stream, fieldnames=table[0], lineterminator="\n")
            writer.writeheader()
            writer.writerows(table)
        meta[name + "_sha256"] = digest(path)
    (folder / "summary.json").write_text(json.dumps(meta, indent=2) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/bench-release/examples/panel_cost")
    parser.add_argument("--out", type=Path, default=ROOT / "benchmarks/results/rune-panel-cost")
    parser.add_argument("--rounds", type=int, default=4)
    parser.add_argument("--timeout", type=int, default=45,
                        help="Seconds per phase before terminating a stalled process")
    parser.add_argument("--driver", required=True, help="Observed Rune renderer and driver, including CPU mode")
    args = parser.parse_args()
    if args.out.exists() and any(args.out.iterdir()):
        parser.error("Use a new empty evidence directory")
    if args.rounds < 1 or args.timeout < 1:
        parser.error("Need at least one round and a positive timeout")
    binary = args.binary.resolve()
    quota = Path("/sys/fs/cgroup/cpu.max")
    meta = {
        "schema": "cavetto-panel-cost/v2",
        "utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        "base": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
        "backend": "rune", "latency_origin": "native_event_sink",
        "system": platform.platform(), "driver": args.driver,
        "cpu_quota": quota.read_text().strip() if quota.exists() else None,
        "rustc": subprocess.check_output(["rustc", "--version"], text=True).strip(),
        "binary_sha256": digest(binary), "profile_directory": binary.parent.parent.name,
        "sources": {name: digest(ROOT / name) for name in SOURCES},
        "rounds": args.rounds, "timeout_s": args.timeout, "t4_gpu_present_latency_ms": None,
    }
    records = {}
    if __package__:
        from .benchmark_display import private_display
    else:
        from benchmark_display import private_display
    with tempfile.TemporaryDirectory() as work, private_display() as env:
        for i in range(args.rounds):
            # Rotate order so each case occurs at each position once per four rounds.
            for j in range(len(CASES)):
                case = CASES[(j + i) % len(CASES)]
                path = Path(work) / f"{case}-{i}"
                path.mkdir()
                record = measure(binary, case, env, path, timeout=args.timeout)
                check(case, record)
                records[case, i] = record
                print(f"Round {i + 1} {case} passed", flush=True)
    save(args.out, meta, records)


if __name__ == "__main__":
    main()
