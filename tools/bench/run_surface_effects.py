#!/usr/bin/env python3
"""Exercise native Rune clipping, X11 input and concurrent animated roots on an isolated Xvfb."""
import argparse
import csv
from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import platform
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
MODES = ("plain", "effects", "overlay")
CASES = [(count, mode) for count in (1, 4) for mode in MODES]
SOURCES = (
    "tools/bench/run_surface_effects.py",
    "crates/cavetto-rune-host-renderer/src/renderer.rs",
    "crates/cavetto-rune-host-renderer/src/harness/benchmark.rs",
    "crates/cavetto-rune-host-renderer/src/lib.rs",
    "crates/cavetto-rune-host-renderer/examples/surface_effects.rs",
)


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def wait_for(host, path):
    # Software Vulkan may build shaders before a window has a frame.
    deadline = time.monotonic() + (120 if path.suffix == ".ready" else 15)
    while not path.exists():
        require(host.poll() is None and time.monotonic() < deadline, f"missing {path.suffix}")
        time.sleep(.01)


def focus_window(host):
    window, = subprocess.check_output(
        ["xdotool", "search", "--sync", "--all", "--onlyvisible", "--pid", str(host.pid),
         "--name", "^Cavetto Surface Effects$"], text=True, timeout=120
    ).splitlines()
    subprocess.run(["xdotool", "windowfocus", "--sync", window], check=True, timeout=10)
    return window


def sample_window(host, output):
    wait_for(host, output.with_suffix(".ready"))
    window = focus_window(host)
    points = []
    for shifted in (False, True):
        if shifted:
            output.with_suffix(".shift").touch()
            wait_for(host, output.with_suffix(".shifted"))
        rgb = subprocess.check_output(["import", "-window", window, "-depth", "8", "rgb:-"],
                                      timeout=10)
        require(len(rgb) == 960 * 200 * 3, "expected 960x200 X11 client area at 1x")
        args = ["xdotool", "windowfocus", window]
        for root in range(4):
            start = 72 if shifted and root % 2 == 0 else 92
            # 157 changes from visible to clipped only on the two edited roots.
            for x, y, role in [(145, 65, "blue"), (185, 65, "clipped"), (42, 65, "old"),
                               (157, 65, "edge"), (start + 50, 48, "overlay"),
                               (start + 20, 65, "red"), (start + 40, 65, "seam"),
                               (start + 50, 65, "control")]:
                x += 240 * root
                i = 3 * (y * 960 + x)
                points.append(dict(root=root, shifted=shifted, role=role,
                                   x=x, y=y, rgb=list(rgb[i:i + 3])))
                if role not in ("red", "seam", "control"):
                    args.extend(["mousemove", "--window", window, str(x), str(y), "click", "1"])
        subprocess.run(args, check=True, timeout=10)
    output.with_suffix(".stop").touch()
    return points


def validate_probe(mode, points, events):
    expected = []
    roles = {"blue", "clipped", "old", "edge", "overlay", "red", "seam", "control"}
    expected_probes = {(root, shifted, role) for root in range(4) for shifted in (False, True) for role in roles}
    actual = {(p["root"], p["shifted"], p["role"]) for p in points}
    require(mode in MODES and len(points) == 64 and actual == expected_probes, "incomplete readback")
    controls = {(p["root"], p["shifted"]): p["rgb"][0] for p in points if p["role"] == "control"}
    for p in points:
        role = p["role"]
        r, g, b = p["rgb"]
        intensity = 255 if mode == "plain" else 128
        hidden = role in ("old", "clipped") or (
            role == "edge" and p["shifted"] and p["root"] % 2 == 0)
        if hidden:
            ok = max(abs(v - 128) for v in (r, g, b)) <= 3
        elif role == "red":
            ok = abs(r - intensity) <= 5 and max(g, b) <= 5
        elif role == "seam" and mode != "plain":
            ok = min(r, b) > 25 and abs(r + b - 128) <= 5 and g <= 5
        elif role in ("control", "overlay") and mode != "plain":
            # Both probes sit 10 px from the seam. With sigma=6 the control
            # still carries red. The backdrop must produce a second, larger
            # spread, independently on every root before and after the edit.
            ref = controls[p["root"], p["shifted"]]
            if role == "overlay" and mode == "overlay":
                ok = 6 <= r - ref <= 20
            else:
                ok = 2 <= r <= 10 and abs(r - ref) <= 2
            ok = ok and abs(r + b - 128) <= 5 and g <= 5
        else:
            ok = abs(b - intensity) <= 5 and max(r, g) <= 5
        require(ok, f"{mode} pixel mismatch {p}")
        if not hidden and role in ("blue", "edge", "overlay"):
            expected.append((p["shifted"], p["root"], 4, "click", p["x"], p["y"]))
    routed = [(e["shifted"], e["root"], e["node"], e["kind"], *map(round, e["point"]))
              for e in events]
    require(len(routed) == 22 and routed == expected, f"{mode} hit mismatch, expected {expected}, got {routed}")


def run(binary, count, mode, frames, focus=True):
    with tempfile.TemporaryDirectory() as work:
        output = Path(work) / "host.json"
        with subprocess.Popen([binary, str(count), mode, str(frames), output]) as host:
            try:
                if frames and focus:
                    focus_window(host)
                points = sample_window(host, output) if not frames else None
                deadline = time.monotonic() + (120 if frames else 60)
                hwm = 0
                while host.poll() is None:
                    require(time.monotonic() < deadline, "timed out waiting for Rune")
                    try:
                        status = Path(f"/proc/{host.pid}/status").read_text()
                    except (FileNotFoundError, ProcessLookupError):
                        break
                    for line in status.splitlines():
                        if line.startswith("VmHWM:"):
                            hwm = max(hwm, int(line.split()[1]))
                    time.sleep(.02)
                require(host.wait(timeout=5) == 0, "native example failed")
            finally:
                if host.poll() is None:
                    host.kill()
        data = json.loads(output.read_text())
    require(data["backend"] == "rune", "expected native Rune draw evidence")
    if frames:
        require(hwm > 0 and len(data["frames"]) == frames, "incomplete sample")
        return data["frames"], hwm
    validate_probe(mode, points, data["events"])
    return {"pixels": points, "events": data["events"]}


def validate_frames(rows, count, mode):
    widths = list(zip(*(row["meter_widths"] for row in rows), strict=True))
    require(len(widths) == count and len(set(widths)) == count, "lost or mirrored root motion")
    require(all(len(set(series)) >= 8 for series in widths), "starved motion")
    previous = 0
    for row in rows:
        require(row["frame_seq"] > previous and row["paint_interval_us"] > 0, "missing Rune draw")
        require(row["through_paint_us"] >= row["tree_us"] >= 0, "invalid draw timing")
        # Rune elements() reports inherited content blur. Every card and
        # its blue child have effective blur. Backdrop is local to the sheet.
        require(row["content_blur_nodes"] == (0 if mode == "plain" else 2 * count), "content blur mismatch")
        require(row["backdrop_blur_nodes"] == (count if mode == "overlay" else 0), "backdrop blur mismatch")
        previous = row["frame_seq"]


def summary(rows):
    result = {}
    for key in ("paint_interval_us", "through_paint_us", "tree_us"):
        values = sorted(row[key] for row in rows)
        result[key] = {f"p{q}": values[round((len(values) - 1) * q / 100)] for q in (50, 95, 100)}
    result["samples"] = len(rows)
    result["intervals_over_25ms"] = sum(r["paint_interval_us"] > 25000 for r in rows)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/bench-release/examples/surface_effects")
    parser.add_argument("--display", required=True, help="Record windowing environment and driver")
    parser.add_argument("--out", type=Path, default=ROOT / "benchmarks/results/rune-surface-effects")
    parser.add_argument("--background", action="store_true", help="Leave timing windows unfocused")
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--frames", type=int, default=50)
    parser.add_argument("--warmup", type=int, default=10)
    args = parser.parse_args()
    if args.out.exists() and any(args.out.iterdir()):
        parser.error("Use a new empty evidence directory")
    require(args.rounds >= 1 and args.frames >= 15 and args.warmup >= 2, "invalid sample count")
    args.out.mkdir(exist_ok=True, parents=True)
    report = {
        "schema": "cavetto-surface-effects/v2",
        "utc": datetime.now(timezone.utc).isoformat(),
        "base": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
        "display": args.display, "system": platform.platform(),
        "cpu_quota": Path("/sys/fs/cgroup/cpu.max").read_text().strip()
        if Path("/sys/fs/cgroup/cpu.max").exists() else None,
        "profile": args.binary.parent.parent.name, "binary_sha256": digest(args.binary),
        "sources": {name: digest(ROOT / name) for name in SOURCES},
        "focused": not args.background, "backend": "rune", "t4_gpu_present_latency_ms": None,
        "rounds": args.rounds, "warmup": args.warmup, "frames": args.frames, "cases": {},
    }
    probes = {mode: run(args.binary, 4, mode, 0) for mode in MODES}
    (args.out / "probes.json").write_text(json.dumps(probes, separators=(",", ":")) + "\n")
    all_rows = []
    for iteration in range(args.rounds):
        order = CASES if iteration % 2 == 0 else reversed(CASES)
        for count, mode in order:
            label = f"{count}-{mode}"
            rows, hwm = run(args.binary, count, mode, args.warmup + args.frames, not args.background)
            validate_frames(rows[args.warmup:], count, mode)
            report["cases"].setdefault(label, {"vm_hwm_kib": []})["vm_hwm_kib"].append(hwm)
            for i, row in enumerate(rows):
                all_rows.append(dict(case=label, trial=iteration, sample=i - args.warmup, **row))
    for label, case in report["cases"].items():
        case.update(summary([r for r in all_rows if r["case"] == label and r["sample"] >= 0]))
    with (args.out / "frames.csv").open("w", newline="") as out:
        writer = csv.DictWriter(out, fieldnames=all_rows[0].keys(), lineterminator="\n")
        writer.writeheader()
        writer.writerows(all_rows)
    report["frames_sha256"] = digest(args.out / "frames.csv")
    report["probes_sha256"] = digest(args.out / "probes.json")
    (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report["cases"], indent=2))


if __name__ == "__main__":
    main()
