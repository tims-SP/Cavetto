#!/usr/bin/env python3
"""Observe a packaged signed app through actual X11 focus transitions."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

from PIL import Image

from manager_x11 import text_point
from project_sdk import require, until
from project_x11 import X11, desktop, desktop_env

APPLIED = re.compile(r"Cavetto window focus: (Foreground|Background), turn (\d+) ms, "
                     r"changes (\d+), completed (\d+)")


def exercise(binary, profile, app, work, session):
    policy = dict(turn_ms=500, unfocused_turn_ms=40, gc_heap_bytes=33554432, total_workers=1, group_workers=1)
    env = dict(desktop_env(session), RUNE_CPU_FIRST="only", VK_DRIVER_FILES="/dev/null")
    path = work / "host.log"
    with path.open("wb") as log:
        process = subprocess.Popen([binary, "--app", app, "--data-dir", profile, "--runtime-policy",
                                    json.dumps(policy)], cwd=work, env=env, stdin=subprocess.DEVNULL,
                                   stdout=subprocess.DEVNULL, stderr=log)

    def applied(start, phase, budget):
        def read():
            require(process.poll() is None, "Client exited during focus change")
            rows = APPLIED.findall(path.read_bytes()[start:].decode(errors="replace"))
            if not rows or rows[-1][0] != phase:
                return None
            _, ms, changes, count = rows[-1]
            require(int(ms) == budget, "Owner applied the wrong execution limit")
            return int(changes), int(count)

        return until(read, f"{phase} {budget} ms", timeout=15)

    try:
        window = X11(session, process.pid)
        frame = work / "window.png"

        def button(label):
            def visible():
                window.active()
                window.screenshot(frame)
                with Image.open(frame) as source:
                    image = source.convert("RGB")
                require(image.size == (960, 680), "Window dimensions changed")
                zoom = image.resize((image.width * 2, image.height * 2), Image.Resampling.LANCZOS)
                point = text_point(zoom, label, session, mode=11)
                if point:
                    return point[0] // 2, point[1] // 2

            return until(visible, label, timeout=20)

        window.click(*button("Ready today"))
        previous = None
        for current, following in [("First chapter", "Second chapter"), ("Second chapter", "Third chapter")]:
            button(current)
            start = path.stat().st_size
            window.command("windowminimize", "--sync", window.wid)
            background, before = applied(start, "Background", 40)
            if previous is not None:
                require(background == previous[0] + 1 and before > previous[1],
                        "The restored owner did not complete another turn")
            start = path.stat().st_size
            window.command("windowactivate", "--sync", window.wid)
            window.active()
            foreground, resumed = applied(start, "Foreground", 500)
            require(foreground == background + 1 and resumed >= before, "Lifecycle counters regressed")
            previous = foreground, resumed
            window.click(*button(current))
            button(following)
            print(f"PASS {current} -> 40 ms -> 500 ms -> {following}, changes {foreground}, turns {resumed}")
        window.close()
        require(process.wait(timeout=20) == 0, "Client failed to shut down")
        diagnostics = path.read_text(errors="replace")
        require("window focus update rejected" not in diagnostics, "Host rejected focus observations")
        require("turn 500 ms, JS GC heap 33554432 bytes, this Runtime main workers 1/1, selected group 1/1"
                in diagnostics, "Initial limits differ from the explicit policy")
    except Exception:
        print(path.read_text(errors="replace")[-1800:], file=sys.stderr)
        raise
    finally:
        if process.poll() is None:
            process.kill()
            process.wait(timeout=10)


if __name__ == "__main__":
    client, root, identity = sys.argv[1:]
    with tempfile.TemporaryDirectory() as directory:
        scratch = Path(directory)
        with desktop(scratch, dict(os.environ, OMP_THREAD_LIMIT="1")) as isolated:
            exercise(Path(client).resolve(), Path(root).resolve(), identity, scratch, isolated)
