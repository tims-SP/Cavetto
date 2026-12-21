#!/usr/bin/env python3
"""Replay real Chromium rAF batches through a native Rune window.

The browser and Host run separately. This isolates mutation, tree construction
and Rune paint cadence without measuring IPC, end-to-end input or presentation.
"""
import argparse
import csv
import datetime
import hashlib
import json
from pathlib import Path
import platform
import shutil
import subprocess
import tempfile
import time


ROOT = Path(__file__).resolve().parents[2]
SCRIPTS = ["shared/scene.js", "benchmarks/browser/b4_animation.js", "benchmarks/browser/t5_stress.js"]
CASES = {"B4": (0, 90), "T5.6-100": (100, 30), "T5.6-500": (500, 30), "T5.6-1000": (1000, 30)}
ORIGIN = "http://cavetto.invalid/"


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def capture(browser, tracks, frame_count, path):
    # Playwright serves just the original modules, with no server or network.
    page = browser.new_page()
    sources = {ORIGIN + s: (ROOT / s).read_text() for s in SCRIPTS}
    page.route("**/*", lambda route: route.fulfill(
        body=sources.get(route.request.url, ""),
        content_type="text/javascript" if route.request.url in sources else "text/html",
    ))
    page.goto(ORIGIN)
    page.evaluate("""async ([tracks, frames]) => {
        await import("/benchmarks/browser/b4_animation.js");
        await import("/benchmarks/browser/t5_stress.js");
        window.batches = [];
        window.cavettoEmit = batch => window.batches.push(batch);
        window.__cavettoAsyncDone = (_, result) => window.report = JSON.parse(result);
        if (tracks) window.__cavettoT5Exec({family:"t5_6", tracks, frames});
        else void window.__cavettoB4Run({frames});
    }""", [tracks, frame_count])
    page.wait_for_function("() => !!window.report", timeout=60000)
    result = page.evaluate("window.report")
    if result.get("input_events_handled") == 0:
        result["input_to_update_ms"] = None
    if result.get("frames_executed") != frame_count:
        raise RuntimeError(f"browser run incomplete: {result}")
    # Retrieve one frame at a time to bound CDP payload size.
    if page.evaluate("window.batches.length") != frame_count + 1:
        raise RuntimeError("expected setup batch and one batch per frame")
    with path.open("w") as stream:
        stream.write("[")
        for index in range(frame_count + 1):
            if index:
                stream.write(",")
            stream.write(page.evaluate("i => window.batches[i]", index))
        stream.write("]")
    page.close()
    return {"trace_sha256": digest(path), "browser": result}


def distribution(samples):
    xs = sorted(samples)
    return {f"p{q}": xs[round((len(xs) - 1) * q / 100)] for q in (50, 90, 95, 99)} | {
        "n": len(xs), "max": max(xs)
    }


def replay(binary, source, output, tracks, clicks):
    output.unlink(missing_ok=True)
    point = output.with_suffix(".point")
    point.unlink(missing_ok=True)
    with subprocess.Popen([binary, source, output, str(tracks)]) as host:
        try:
            if not tracks and clicks:
                deadline = time.monotonic() + 30
                while not point.exists() or not point.stat().st_size:
                    if host.poll() is not None or time.monotonic() >= deadline:
                        raise RuntimeError("no B4 painted target")
                    time.sleep(.005)
                x, y = point.read_text().split()
                window = subprocess.check_output(
                    ["xdotool", "search", "--all", "--pid", str(host.pid),
                     "--name", "^Cavetto Motion Benchmark$"], text=True
                ).strip().splitlines()[0]
                subprocess.run(["xdotool", "windowfocus", window, "mousemove", "--window", window,
                                x, y, "click", "--repeat", str(clicks), "--delay", "40", "1"],
                               check=True, timeout=10)
            code = host.wait(timeout=90)
            if code:
                raise RuntimeError(f"Rune benchmark exited with {code}")
        finally:
            if host.poll() is None:
                host.kill()
    data = json.loads(output.read_text())
    if data.get("backend") != "rune":
        raise RuntimeError("Expected native Rune draws")
    return data["samples"]


def validate_samples(samples, tracks, frames, clicks):
    if len(samples) != frames or not samples:
        raise RuntimeError(f"Missing native draws: {len(samples)}/{frames}")
    previous = 0
    for index, sample in enumerate(samples):
        if (sample["frame_seq"] <= previous or sample["command_gaps"] != 0
                or sample["channels"] <= 0 or sample["mutation_us"] < 0 or sample["tree_us"] < 0
                or sample["through_paint_us"] < sample["mutation_us"] + sample["tree_us"]
                or (sample["paint_interval_us"] is not None if index == 0 else
                    not sample["paint_interval_us"] or sample["paint_interval_us"] <= 0)):
            raise RuntimeError(f"Invalid native draw {index}: {sample}")
        if tracks and (sample["channels"] != tracks or sample["seq"] != tracks * (index + 1)):
            raise RuntimeError(f"Lost T5.6 channel or sequence at {index}")
        previous = sample["frame_seq"]
    if not tracks and (samples[-1]["clicks"] != clicks or not samples[-1]["cancelled"]
            or not any(sample["shared_proxy"] for sample in samples)
            or not any(sample["interruptions"] > 0 for sample in samples)):
        raise RuntimeError("Incomplete B4 input, cancellation, shared proxy or retarget")


def main():
    from playwright.sync_api import sync_playwright

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/bench-release/examples/motion_host")
    parser.add_argument("--out", type=Path, default=ROOT / "benchmarks/results/rune-motion-host")
    parser.add_argument("--rounds", type=int, default=7)
    parser.add_argument("--warmups", type=int, default=10)
    parser.add_argument("--chromium", default=shutil.which("chromium") or shutil.which("google-chrome"))
    parser.add_argument("--display", help="Display / GPU environment for reproducing the run", required=True)
    parser.add_argument("--clicks", type=int, default=0, help="Native X11 clicks per B4 run on an isolated Xvfb display")
    args = parser.parse_args()
    if args.out.exists() and any(args.out.iterdir()):
        parser.error("Use a new empty evidence directory")
    if args.rounds < 1 or min(args.warmups, args.clicks) < 0:
        parser.error("need at least one measured round and nonnegative warmups")
    args.out.mkdir(exist_ok=True, parents=True)
    report = {
        "schema": "cavetto-motion-host/v2",
        "utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        "base": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
        "backend": "rune", "profile": args.binary.parent.parent.name, "binary_sha256": digest(args.binary),
        "system": platform.platform(), "display": args.display,
        "rustc": subprocess.check_output(["rustc", "--version"], text=True).strip(),
        "cpu_quota": Path("/sys/fs/cgroup/cpu.max").read_text().strip()
        if Path("/sys/fs/cgroup/cpu.max").exists() else None,
        "rounds": args.rounds, "warmups": args.warmups, "native_clicks_per_b4": args.clicks,
        "t4_gpu_present_latency_ms": None,
        "sources": {s: digest(ROOT / s) for s in SCRIPTS + [
            "tools/bench/run_motion_host.py",
            "crates/cavetto-motion/src/domain.rs", "crates/cavetto-scene-mutation/src/lib.rs",
            "crates/cavetto-rune-host-renderer/src/lib.rs",
            "crates/cavetto-rune-host-renderer/src/renderer.rs",
            "crates/cavetto-rune-host-renderer/src/shared_proxy.rs",
            "crates/cavetto-rune-host-renderer/src/harness/benchmark.rs",
            "crates/cavetto-rune-host-renderer/examples/motion_host.rs",
        ]},
        "cases": {},
    }
    rows = []
    with tempfile.TemporaryDirectory() as work:
        tmp = Path(work)
        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=args.chromium)
            report["chromium"] = browser.version
            for case, (tracks, frames) in CASES.items():
                report["cases"][case] = capture(browser, tracks, frames, tmp / case)
            browser.close()
        for iteration in range(-args.warmups, args.rounds):
            order = list(CASES)
            if iteration % 2:
                order.reverse()
            for case in order:
                print(iteration, case, flush=True)
                output = tmp / "result.json"
                tracks, frames = CASES[case]
                samples = replay(args.binary, tmp / case, output, tracks, args.clicks)
                validate_samples(samples, tracks, frames, args.clicks)
                if iteration >= 0:
                    for frame, sample in enumerate(samples):
                        rows.append({"case": case, "round": iteration, "frame": frame, **sample})
    for case, record in report["cases"].items():
        selected = [s for s in rows if s["case"] == case]
        intervals = [s["paint_interval_us"] for s in selected if s["paint_interval_us"] is not None]
        record["host"] = {
            k: distribution([s[k] for s in selected])
            for k in ("mutation_us", "tree_us", "through_paint_us")
        } | {
            "paint_interval_us": distribution(intervals),
            "command_gaps": sum(s["command_gaps"] for s in selected if s["frame"] == CASES[case][1]-1),
            "trace_evictions": sum(s["trace_evictions"] for s in selected if s["frame"] == CASES[case][1]-1),
            "over_60hz_period": sum(t * 60 > 1_000_000 for t in intervals),
            "over_120hz_period": sum(t * 120 > 1_000_000 for t in intervals),
        }
    with (args.out / "samples.csv").open("w") as stream:
        writer = csv.DictWriter(stream, fieldnames=rows[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    report["samples_sha256"] = digest(args.out / "samples.csv")
    (args.out / "summary.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
