#!/usr/bin/env python3
"""Install the paired Linux artifacts as a normal user and drive the desktop by XTEST."""
import argparse
import ctypes
import json
import os
from pathlib import Path
import platform
import select
import signal
import subprocess
import tempfile
import time
from contextlib import contextmanager

from PIL import Image, ImageOps

import linux_packages as packages
from manager_x11 import button_text, manager_buttons, running, text_point, words
from project_sdk import require, sha256, until
from project_x11 import X11, desktop, ocr
from verify_core_targets import WELCOME_EXPORT


def menu_pid(env, binary):
    """The launcher is asynchronous. Bind input and cleanup to the exact installed ELF."""
    def active():
        result = subprocess.run(["xdotool", "getactivewindow", "getwindowpid"], env=env,
                                capture_output=True, text=True, timeout=10)
        if result.returncode == 0 and result.stdout.strip().isdigit():
            pid = int(result.stdout)
            try:
                if Path(f"/proc/{pid}/exe").samefile(binary):
                    return pid
            except (FileNotFoundError, ProcessLookupError):
                pass

    return until(active, "installed process launched by desktop entry")


@contextmanager
def desktop_child(entry, binary, work, session, env, outcome):
    # GIO detaches its child. Adopt it on this private Linux test runner so
    # Alt+F4 must produce a real zero exit status, even inside a container.
    get_subreaper, set_subreaper = 37, 36
    prctl = ctypes.CDLL(None).prctl
    previous = ctypes.c_int()
    require(prctl(get_subreaper, ctypes.byref(previous), 0, 0, 0) == 0
            and prctl(set_subreaper, 1, 0, 0, 0) == 0, "Could not track launcher children")
    try:
        # A pipe here stays open for the lifetime of the window.
        subprocess.run(["gio", "launch", entry], cwd=work, env=env, check=True, timeout=30,
                       stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        pid = menu_pid(session, binary)
        require(Path(f"/proc/{pid}/exe").samefile(binary), "Launcher child changed")
        fd = os.pidfd_open(pid)
        try:
            yield pid
            require(select.select([fd], [], [], 45)[0], "Desktop did not exit after Alt+F4")
        finally:
            if not select.select([fd], [], [], 0)[0]:
                signal.pidfd_send_signal(fd, signal.SIGTERM)
                if not select.select([fd], [], [], 10)[0]:
                    signal.pidfd_send_signal(fd, signal.SIGKILL)
            os.close(fd)
            _, status = os.waitpid(pid, 0)
        outcome["exit_status"] = os.waitstatus_to_exitcode(status)
        require(outcome["exit_status"] == 0, "Desktop menu process failed")
    finally:
        prctl(set_subreaper, previous.value, 0, 0, 0)


@contextmanager
def launch(binary, entry, work, session, env, outcome):
    if entry is not None:
        with desktop_child(entry, binary, work, session, env, outcome) as pid:
            window = X11(session, pid)
            yield window
            window.close()
        return
    with running([binary], work, env) as process:
        require(Path(f"/proc/{process.pid}/exe").samefile(binary), "Unexpected installed command")
        window = X11(session, process.pid)
        yield window
        window.close()
        outcome["exit_status"] = process.wait(timeout=45)
        require(outcome["exit_status"] == 0, "Desktop did not exit cleanly")


def button(image, label, session):
    """Use the visible label on a real button, never an occurrence in the article body."""
    navigation = label in ("Reader", "Files")
    controls = manager_buttons(image, min_width=32, height_range=(32, 48) if navigation else (24, 40))
    if navigation:
        point = text_point(image, label, session)
        if point and any(x <= point[0] < right and y <= point[1] < bottom
                         for x, y, right, bottom in controls):
            return point
    for bounds in controls:
        left, top, right, bottom = bounds
        if not navigation and image.getpixel((left + 8, top + 5))[0] < 200:
            continue
        if words(ocr(button_text(image, bounds), session, 7)) == words(label):
            return (left + right) // 2, (top + bottom) // 2


def file_list(image, session, *, first):
    """Match the visible file list separately from the footer notification."""
    body = image.crop((0, 92, image.width * 2 // 3, image.height - 50))
    rendered = ImageOps.autocontrast(ImageOps.invert(body.convert("L")))
    required = ["documents article", "txt"]
    if first:
        required.extend(["verified", f"{WELCOME_EXPORT[0]} bytes"])
    for scale in (1, 2):
        text = words(ocr(rendered.resize((rendered.width * scale, rendered.height * scale)), session))
        if all(token in text for token in required):
            return True
    return False


def frame(window, out, report, stage, *, click=None, first=False):
    path = out / (stage + ".png")
    last = None
    def ready():
        nonlocal last
        window.active()
        window.screenshot(path)
        with Image.open(path) as source:
            image = source.convert("RGB")
        pixels = image.tobytes()
        if last == pixels:
            return None
        last = pixels
        if click:
            return button(image, click, window.env)
        return file_list(image, window.env, first=first)

    result = until(ready, f"painted {stage}", timeout=90)
    event = {"image": path.name, "sha256": sha256(path)}
    if click:
        window.click(*result)
        event.update(click=click, point=result)
    report["frames"].append(event)
    print("Observed", stage, flush=True)


def saved_file(profile):
    size, digest = WELCOME_EXPORT
    file = profile / "apps/foundation/Documents" / f"article-{digest[:16]}.txt"
    require(file.is_file() and not file.is_symlink() and file.resolve() == file
            and file.stat().st_size == size and sha256(file) == digest, "Saved article is missing or changed")
    return {"file": file.name, "bytes": size, "sha256": digest}


def exercise(release, deb, work, out, report):
    report.update(display="Xvfb + xfwm4", input="XTEST", frames=[], launches=[], retained=[],
                  platform=platform.freedesktop_os_release().get("PRETTY_NAME"),
                  kernel=platform.release(), arch=platform.machine())
    report["elf_sha256"] = sha256(release / "cavetto")
    with desktop(work, dict(os.environ, OMP_THREAD_LIMIT="1")) as session:
        env = packages.user_env(session)
        profile = Path(env["XDG_DATA_HOME"]) / "cavetto"
        binary, entry = packages.portable(release, work, env)
        require(not profile.exists(), "The installer created or reused a user profile")

        def run(label, executable, launcher=None):
            outcome = {"entry": label, "cpu_first": env.get("RUNE_CPU_FIRST", "default"),
                       "vulkan_driver_files": env.get("VK_DRIVER_FILES", "default")}
            report["launches"].append(outcome)
            started = time.monotonic()
            with launch(executable, launcher, work, session, env, outcome) as window:
                visible_ms = round((time.monotonic() - started) * 1000, 1)
                wm_class = subprocess.check_output(["xprop", "-id", window.wid, "WM_CLASS"],
                                                   env=session, text=True, timeout=15).strip()
                require(packages.desktop.installer.APP in wm_class, "Unexpected application identity")
                outcome.update(visible_ms=visible_ms, wm_class=wm_class)
                if launcher:
                    for state, control in (("home", "Reader"), ("reader", "Add to board"),
                                           ("board", "Save as"), ("picker", "Documents")):
                        frame(window, out, report, state, click=control)
                    frame(window, out, report, "saved", first=True)
                else:
                    frame(window, out, report, label + "-home", click="Files")
                    frame(window, out, report, label + "-files")
                report["export"] = saved_file(profile)
            outcome["exit"] = "Alt+F4"

        run("gio-launch", binary, entry)
        env.pop("RUNE_CPU_FIRST")
        run("portable-restart", binary)
        packages.remove_portable(work, env)
        report["retained"].append({"after": "portable uninstall", **saved_file(profile)})
        installed, arguments = packages.dpkg(deb, release, work, env)
        run("dpkg-private-root", installed)
        packages.remove_deb(arguments, work, env)
        report["retained"].append({"after": "dpkg remove", **saved_file(profile)})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--packages", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    require(os.geteuid() != 0, "Use a non-root account")
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    require(not any(out.iterdir()), "Use a new output directory")
    report = {"status": "failed"}
    try:
        files = packages.checksums(args.packages)
        report["packages"] = files
        with tempfile.TemporaryDirectory(prefix="cavetto-installed-", dir="/tmp") as directory:
            work = Path(directory)
            release, deb = packages.artifacts(args.packages.resolve(), work, files)
            exercise(release, deb, work, out, report)
        report["status"] = "passed"
    finally:
        (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
