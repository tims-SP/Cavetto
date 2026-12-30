#!/usr/bin/env python3
"""Measure cold desktop startup and a single real click on an isolated X11 display."""

import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from PIL import Image

from project_sdk import require, sha256, until
from project_x11 import X11, desktop, desktop_env, ocr


def check_display(exe, profile, env):
    headless = dict(env, DISPLAY="", WAYLAND_DISPLAY="")
    subprocess.run([exe, "--check"], env=headless, check=True, timeout=15)
    for session, expected in (
        (headless, "A running Wayland or X11 session is required"),
        (dict(headless, WAYLAND_DISPLAY="missing"), "Could not open the application window"),
        (dict(headless, DISPLAY=":32764", WAYLAND_DISPLAY="missing"), "Could not open the application window"),
    ):
        result = subprocess.run([exe, "--data-dir", profile], env=session, capture_output=True,
                                timeout=15, text=True)
        print(result.stderr.strip(), flush=True)
        require(result.returncode == 1 and expected in result.stderr, "missing display diagnostic")
        if not session["DISPLAY"]:
            require("Can't open display" not in result.stderr, "xmessage attempted an empty display")
        if session is headless:
            require(result.stderr.strip() == "Cavetto: " + expected, "retried dialog without a display")
        else:
            require("graphical session" in result.stderr and "Wayland" in result.stderr
                    and "X11" in result.stderr, "missing recovery action or underlying cause")


def disconnect(exe, profile, session, out):
    # Drop only a second X server. Keep the login session, D-Bus and the WM
    # alive for the subsequent restart with the same profile.
    script = 'echo "$DISPLAY"; echo "$XAUTHORITY"; read line || true'
    command = ["xvfb-run", "-a", "sh", "-c", script]
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          env=session, text=True) as server:
        isolated = dict(session, DISPLAY=server.stdout.readline().strip(),
                        XAUTHORITY=server.stdout.readline().strip())
        require(isolated["DISPLAY"] and isolated["DISPLAY"] != session["DISPLAY"], "missing private X11")
        with (out / "disconnect.log").open("w") as log, subprocess.Popen(
            [exe, "--data-dir", profile], env=desktop_env(isolated), stderr=log,
        ) as proc:
            try:
                def home_visible():
                    require(proc.poll() is None, "desktop exited before display loss")
                    search = ["xdotool", "search", "--onlyvisible", "--pid", str(proc.pid)]
                    windows = subprocess.run(search, capture_output=True, env=isolated, text=True, timeout=5)
                    if windows.returncode:
                        return False
                    path = out / "before-loss.png"
                    subprocess.run(["import", "-window", windows.stdout.splitlines()[-1], path],
                                   env=isolated, check=True, timeout=5)
                    with Image.open(path) as image:
                        return "Staging board" in ocr(image, isolated)

                until(home_visible, "Home before display loss", timeout=15)
                server.communicate(timeout=10)
                code = proc.wait(timeout=10)
                print(f"X11 disconnect exit {code}", flush=True)
                require(server.returncode == 0 and code == 1, "unexpected exit after X11 loss")
            finally:
                if proc.poll() is None:
                    proc.kill()


def measure(exe, profile, session, out, cpu, workers):
    """Upper bounds from process launch, including X11 polling and screen capture."""
    pin = ["taskset", "-c", str(cpu)]
    env = dict(desktop_env(session), WAYLAND_DISPLAY="missing")
    home, settings = out / "home.png", out / "settings.png"
    out.mkdir()
    with ExitStack() as stack:
        # Real, finite compilations on the very same logical CPU as the desktop.
        command = [*pin, "g++", "-std=c++20", "-fsyntax-only", "-x", "c++",
                   "-include", "bits/stdc++.h", "/dev/null"]
        jobs = [stack.enter_context(subprocess.Popen(command, env=env)) for _ in range(workers)]
        log = stack.enter_context((out / "desktop.log").open("w"))
        start = time.monotonic()
        proc = stack.enter_context(subprocess.Popen([*pin, exe, "--data-dir", profile], env=env,
                                                    stdout=log, stderr=subprocess.STDOUT))
        try:
            window = X11(session, proc.pid)
            window.screenshot(home)
            painted = time.monotonic()
            window.click(692, 28)  # Settings, 960 x 680 at scale 1

            def changed():
                window.screenshot(settings)
                with Image.open(settings) as image:
                    # Wait for the white selected Dark button below Appearance.
                    return image.convert("L").getpixel((44, 205)) > 200

            until(changed, "first Settings response", timeout=10)
            responded = time.monotonic()
            require(all(job.poll() is None for job in jobs), "compilation ended before first input")
            window.close()
            require(proc.wait(timeout=10) == 0, "failed to close Cavetto")
        finally:
            if proc.poll() is None:
                proc.kill()
        require(all(job.wait(timeout=30) == 0 for job in jobs), "compiler failed")
    require("budget exceeded" not in (out / "desktop.log").read_text(), "execution timed out")
    for path, label in ((home, "Staging board"), (settings, "Appearance")):
        with Image.open(path) as image:
            require(label in ocr(image, session), f"missing {label} in {path}")
    result = dict(sample=out.name, compilers=workers, home_ms=round((painted - start) * 1000),
                  settings_ms=round((responded - start) * 1000))
    print(json.dumps(result), flush=True)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--desktop", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--runs", type=int, default=8)
    args = parser.parse_args()
    require(args.runs > 0, "expected at least one idle and one loaded start")
    exe = args.desktop.resolve(strict=True)
    args.out.mkdir(parents=True)
    cpu = min(os.sched_getaffinity(0))
    report = dict(sha256=sha256(exe), cpu=cpu, samples=[])
    driver = dict(os.environ, OMP_THREAD_LIMIT="1")
    with tempfile.TemporaryDirectory() as temp, desktop(Path(temp), driver) as session:
        recovery = Path(temp) / "recovery"
        check_display(exe, recovery, desktop_env(session))
        disconnect(exe, recovery, session, args.out)
        report["recovery"] = measure(exe, recovery, session, args.out / "recovery", cpu, 0)
        for i in range(args.runs):
            for workers in (0, 4):
                name = f"cold-{i}-{workers}"
                row = measure(exe, Path(temp) / name, session, args.out / name, cpu, workers)
                report["samples"].append(row)
    require(report["sha256"] == sha256(exe), "desktop changed during measurement")
    (args.out / "summary.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
