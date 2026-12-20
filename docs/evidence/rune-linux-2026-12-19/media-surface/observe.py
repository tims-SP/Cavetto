"""Verify only display of typed media frames in an isolated native Rune window."""
import argparse
import datetime
import json
import os
from pathlib import Path
import select
import subprocess
import sys
import tempfile
import time

from PIL import Image

sys.path.insert(0, str(Path("tools/e2e").resolve()))
from project_x11 import desktop, X11
from project_sdk import require, sha256, until

ROOT = Path(__file__).resolve().parent
DARK, SIBLING, WHITE = (8, 8, 10), (13, 81, 51), (255, 255, 255)
PROBES = (
    "crates/cavetto-scene-mutation/src/ui_backend.rs",
    "crates/cavetto-scene-mutation/src/ui_backend/media.rs",
    "crates/cavetto-rune-host-renderer/src/lib.rs",
    "crates/cavetto-rune-host-renderer/src/media.rs",
    "crates/cavetto-rune-host-renderer/src/renderer.rs",
    "tools/e2e/project_x11.py",
    "tools/e2e/x11_supervisor.py",
)


def drive(process, env, args, record):
    def ready():
        require(process.poll() is None, "probe failed to start")
        result = subprocess.run(
            ["xdotool", "search", "--onlyvisible", "--pid", str(process.pid)],
            env=env, capture_output=True, timeout=8,
        )
        return result.returncode == 0

    until(ready, "mapped window", timeout=115)
    window = X11(env, process.pid)
    size = (240, 320)

    def send(command):
        print(command, file=process.stdin, flush=True)
        require(select.select([process.stdout], [], [], 106)[0], "probe response timed out")
        result = json.loads(process.stdout.readline())
        require(result["command"] == command, "out-of-order response")
        if command == "stats":
            return result["answer"]
        require(result["answer"] is (command != "bad"), f"unexpected reply to {command}")

    def capture(step, *samples, aux=False, timeout=20):
        # Read the client pixels before the next host query. A query must
        # never be responsible for waking an otherwise idle video surface.
        mid = size[0] // 2
        probes = list(samples) + [(mid, 275, WHITE)]
        if not aux:
            probes.extend(((mid, 94, SIBLING), (mid, 175, SIBLING)))
        dst = args.out / f"{step}.png"
        observed = []

        def compare():
            require(process.poll() is None, "native window stopped")
            subprocess.run(["import", "-window", window.wid, dst], env=env, check=True, timeout=15)
            with Image.open(dst) as image:
                frame = image.convert("RGB")
            if frame.size != size:
                return False
            observed[:] = [[x, y, target, frame.getpixel((x, y))] for x, y, target in probes]
            return all(max(abs(a - b) for a, b in zip(expected, pixel)) <= 3
                       for _, _, expected, pixel in observed)

        until(compare, step, timeout=timeout)
        host = send("stats")
        stats = host["stats"]
        require(stats["render_path"]["renderer"] == args.renderer, "unexpected renderer")
        require(stats["backend"] == "rune" and stats["generation"] == 1, "unexpected window")
        record(step, size=size, sha256=sha256(dst), observed=observed,
               renderer=stats["render_path"]["renderer"], tier=stats["render_path"]["tier"],
               adapter=host["adapter"], frame=stats["drawn_frames"], revision=stats["revision"])
        return host

    initial = capture("00_empty", (120, 20, DARK), timeout=100)
    send("landscape")
    live = capture("01_landscape", (120, 20, DARK), (120, 31, (255, 0, 0)), (110, 88, (0, 0, 255)), timeout=60)
    require(live["stats"]["drawn_frames"] > initial["stats"]["drawn_frames"], "frame not advanced")
    require(live["stats"]["revision"] == initial["stats"]["revision"] == 1, "unexpected scene change")
    main, sibling = (7 << 32) | 2, (9 << 32) | 2
    visible = live["bounds"][str(main)]
    local = live["local"][str(main)]
    require(visible["height"] == 90 and local["height"] == 172, "incorrect clipping")
    window.click(100, 35)
    window.click(120, 150)
    until(lambda: len(send("stats")["actions"]) >= 2, "both XTest clicks")
    actions = send("stats")["actions"]
    require(actions == [["click", main], ["click", sibling]], "events crossed providers")
    record("02_x11_input", actions=actions, visible=visible, local=local)

    size = (360, 340)
    window.resize(*size)
    capture("03_resize", (180, 19, (255, 0, 0)), (180, 88, (0, 0, 255)), (2, 25, DARK))
    portrait = [(180, 21, (245, 0, 245)), (180, 88, (255, 203, 0)), (98, 20, DARK)]
    send("portrait")
    capture("04_portrait", *portrait)
    send("bad")
    capture("05_bad_frame", *portrait)
    send("burst")
    capture("06_burst", (180, 50, (190, 156, 12)))
    send("same")
    until(lambda: send("stats")["stats"]["revision"] == 2, "same-stream publication")
    capture("07_republish", (180, 50, (190, 156, 12)))
    replaced = [(180, 21, (0, 227, 160)), (91, 65, DARK)]
    send("replace")
    capture("08_replace", *replaced)
    send("late")
    capture("09_late", *replaced)
    send("drop")
    capture("10_drop", (180, 22, DARK))
    send("wrong")
    capture("11_wrong_owner", (180, 22, DARK))
    send("aux")
    capture("12_sibling", (180, 22, DARK), (180, 128, (70, 85, 246)),
            (180, 174, (70, 85, 246)), (66, 200, SIBLING), aux=True)
    send("detach")
    capture("13_detach", (180, 22, DARK))
    window.close()
    require(process.wait(timeout=30) == 0, "abnormal window exit")
    record("14_closed", exit_status=process.returncode)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--renderer", choices=("cpu", "gpu"), required=True)
    args = parser.parse_args()
    args.out.mkdir(parents=True)
    started = time.monotonic()

    def record(step, **fields):
        row = dict(step=step, elapsed=round(time.monotonic() - started, 3), **fields)
        with (args.out / "trace.ndjson").open("a", encoding="utf-8") as trace:
            print(json.dumps(row, separators=(",", ":")), file=trace)
        print(step, flush=True)

    record("context", renderer_requested=args.renderer,
           utc=datetime.datetime.now(datetime.timezone.utc).isoformat(),
           input="synthetic typed RGBA8", desktop="Xvfb and XTest", exe=sha256(args.exe),
           files={path: sha256(Path(path)) for path in PROBES},
           source=sha256(ROOT / "probe.rs"), driver=sha256(Path(__file__)))
    with tempfile.TemporaryDirectory(prefix="cv-inline-") as temp, desktop(
        Path(temp), os.environ, size=(880, 720)
    ) as env, (args.out / "native.log").open("w") as log:
        cpu = args.renderer == "cpu"
        env.update(RUNE_CPU_FIRST="only" if cpu else "0", WGPU_BACKEND="vulkan")
        if cpu:
            env.update(VK_DRIVER_FILES="/dev/null", VK_ICD_FILENAMES="/dev/null")
        process = subprocess.Popen(
            [args.exe.resolve()], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=log, text=True, env=env, start_new_session=True,
        )
        try:
            drive(process, env, args, record)
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=5)


if __name__ == "__main__":
    main()
