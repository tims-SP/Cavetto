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
import sys
import tempfile
import time
from contextlib import contextmanager

from PIL import Image, ImageOps

import linux_dpkg
import linux_packages as packages
from foundation_exports import WELCOME_EXPORT
from manager_x11 import button_text, manager_buttons, running, words
from project_sdk import require, sha256, until
from project_x11 import X11, desktop, ocr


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


def launcher(image, label, session):
    """Read only labels on a row of peer launch controls, excluding explanatory text."""
    # Home has two rows of three icon tiles. Older installed packages have a
    # single row of six short buttons. Either can sit next to a card that
    # mentions Reader or Files. A text match anywhere on that card is unsafe.
    for heights, count in (((82, 92), 3), ((36, 46), 6)):
        controls = manager_buttons(image, min_width=76, height_range=heights)
        row = []
        for left, top, right, bottom in controls:
            if row:
                x, y, end, _ = row[-1]
                if abs(left - x) <= 2 and abs(top - y) <= 2:
                    continue  # Duplicate runs along a rounded corner.
                if abs(top - y) > 1 or abs((right - left) - (end - x)) > 3 or not 5 <= left - end <= 12:
                    row = []
            row.append((left, top, right, bottom))
            if len(row) != count:
                continue
            for x, y, end, edge in row:
                # Only the lower half of an icon tile contains its label.
                line = (x, (y + edge) // 2 if count == 3 else y, end, edge)
                if words(ocr(button_text(image, line), session, 7)) == words(label):
                    return (x + end) // 2, (y + edge) // 2
            row = []


def button(image, label, session, *, primary=True):
    """Use the visible label on a real button, never an occurrence in the article body."""
    if label in ("Reader", "Files", "Video"):
        return launcher(image, label, session)
    controls = manager_buttons(image, min_width=32, height_range=(24, 40))
    for bounds in controls:
        left, top, right, bottom = bounds
        if (image.getpixel((left + 8, top + 5))[0] >= 200) != primary:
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


def frame(window, out, report, stage, *, click=None, first=False, primary=True):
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
            return button(image, click, window.env, primary=primary)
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


def manager_evidence(folder, target, elf, versions):
    """Bind each independent end-to-end report to the installed bytes and its SDK."""
    path = folder / "summary.json"
    data = json.loads(path.read_text())
    events = data["events"]
    compact = target == "linux-manager-compact"
    require(data["target"] == target and data["desktop_sha256"] == elf and data["versions"] == versions,
            "Manager evidence belongs to a different build or scenario")
    require(events and all(e["target"] == target and e["event"] != "failure" for e in events)
            and events[-1]["event"] == "complete" and events[-1]["desktop_exit"] == 0
            and events[-1]["app_removed"] and events[-1]["private_data_removed"],
            "Manager install, exit or removal is incomplete")
    verified = [e for e in events if e["event"] == "verified"]
    require(len(verified) == 1 and verified[0]["versions"] == ([1] if compact else [1, 2])
            and verified[0]["desktop_environment"] == "isolated-x11"
            and verified[0]["rendering"] == "default", "Manager process used an unexpected environment")
    publisher = verified[0]["publisher_sha256"]
    trusted = [(e["version"], e["sha256"]) for e in events if e["event"] == "trusted-fingerprint"]
    require(trusted == [(v, publisher) for v in ([1, 1] if compact else [1, 2, 2, 2])],
            "Manager trust review is missing or belongs to another publisher")
    releases = [e for e in events if e["event"] == "signed"]
    signed = {e["version"]: e["sha256"] for e in releases}
    require(len(releases) == 2 and set(signed) == {1, 2} and signed[1] != signed[2],
            "Expected two distinct signed releases")
    # Storage denial and restoration each launch the same installed v1 again.
    # Bind the pictures to those launches so extra opens cannot stand in for consent.
    sequence = ([1, "initial-application-saved.png", "initial-purge-cancel.png",
                 1, "reinstall-application-opened.png"] if compact else [
        1, "first-saved.png", "storage-cancelled.png", "storage-blocked.png",
        1, "storage-denied.png", "storage-allowed.png", 1, "storage-restored-opened.png",
        2, "updated-saved.png", 1, "rolled-back-opened.png", 2, "retained-opened.png", 2, "empty-opened.png",
    ])
    observed = []
    frames = set()
    for event in events:
        if event["event"] == "opened-selection":
            version = event["version"]
            require(event["id"] == "org.example.notes" and version in signed and event["digest"] == signed[version],
                    "The desktop opened a different signed application or release")
            observed.append(version)
        if event["event"] != "frame":
            continue
        image = folder / event["image"]
        require(event["image"] == image.name and image.suffix == ".png" and image.is_file()
                and not image.is_symlink() and image.name not in frames and sha256(image) == event["sha256"],
                "Missing, duplicate or changed manager screenshot")
        frames.add(image.name)
        if image.name in sequence:
            observed.append(image.name)
    require(observed == sequence, "Missing or out-of-order manager launches and screenshots")
    if not compact:
        require({"wrong-key-rejected.png", "broken-copy-rejected.png"} <= frames,
                "Missing manager rejection screenshots")
    return {"summary_sha256": sha256(path), "frames": len(frames), "publisher_sha256": publisher}


def installed_managers(binary, work, out, report, options):
    sdk = options.sdk.resolve(strict=True)
    home = options.dev_home.resolve(strict=True)
    versions = {"bin/cavetto-dev": sha256(home / "bin/cavetto-dev"), sdk.name: sha256(sdk)}
    report["developer_tools"] = versions
    report["managers"] = {}
    for target in ("linux-manager", "linux-manager-compact"):
        folder = out / target
        require(not folder.exists(), "Expected new manager evidence directories")
        result = {"status": "failed", "summary": target + "/summary.json"}
        report["managers"][target] = result
        command = [sys.executable, Path(__file__).resolve().with_name("run-linux-manager.py"),
                   "--desktop", binary, "--dev-home", home, "--sdk", sdk, "--out", folder,
                   "--portal-prefix", options.portal_prefix.resolve()]
        if options.offline:
            command.append("--offline")
        if target == "linux-manager-compact":
            command.append("--compact")
        run = subprocess.run(command, cwd=work, stdin=subprocess.DEVNULL)
        require(run.returncode == 0, f"{target} failed, see the independent report")
        result.update(manager_evidence(folder, target, report["elf_sha256"], versions), status="passed")


def wayland_evidence(folder, elf):
    """Validate the Wayland lifecycle, including mixed and inherited displays."""
    data = json.loads((folder / "summary.json").read_bytes())
    require(data["desktop_sha256"] == elf and data["protocol"] == "xdg_shell",
            "Unexpected Wayland executable or protocol")
    launches = data["launches"]
    require([(row["stage"], row["exit"]) for row in launches]
            == [("save", 0), ("disconnect", 1), ("reopen", 0), ("mixed", 0), ("inherited", 0)],
            "Incomplete Wayland lifecycle")
    for row in launches:
        require(row["app_id"] == packages.desktop.installer.APP and row["shell"] == "xdg_shell"
                and (row["export"]["bytes"], row["export"]["sha256"]) == WELCOME_EXPORT,
                "Wayland application identity or stored file changed")
    require("The application window closed unexpectedly" in launches[1]["error"]
            and "Wayland display" in launches[1]["error"], "Missing display loss diagnosis")
    controls = [("home", "Reader"), ("reader", "Add to board"), ("board", "Save as"),
                ("picker", "Documents"), ("saved", None)]
    for stage in ("disconnect", "reopen", "mixed", "inherited"):
        controls.extend([(stage + "-home", "Files"), (stage + "-files", None)])
    require([(row["image"], row.get("click")) for row in data["frames"]]
            == [(stage + ".png", action) for stage, action in controls],
            "Missing or reordered Wayland actions")
    prior = None
    for row in data["frames"]:
        path = folder / row["image"]
        require(not path.is_symlink() and path.is_file() and sha256(path) == row["sha256"] != prior,
                "Missing, stale or altered Wayland frame")
        with Image.open(path) as image:
            require(list(image.size) == data["size"] and image.format == "PNG",
                    "Wrong Wayland output resolution or format")
            if "click" in row:
                x, y = row["point"]
                require(0 <= x < image.width and 0 <= y < image.height, "Invalid Wayland input")
            image.verify()
        prior = row["sha256"]
    return {"summary": "wayland/summary.json", "sha256": sha256(folder / "summary.json")}


def exercise(release, deb, work, out, report, *, manager=None, wayland=False, dpkg_pipes=None):
    report.update(display="Xvfb + xfwm4", input="XTEST", frames=[], launches=[], retained=[],
                  platform=platform.freedesktop_os_release().get("PRETTY_NAME"),
                  kernel=platform.release(), arch=platform.machine())
    report["elf_sha256"] = sha256(release / "cavetto")
    with desktop(work, dict(os.environ, OMP_THREAD_LIMIT="1")) as session:
        env = packages.user_env(session)
        profile = Path(env["XDG_DATA_HOME"]) / "cavetto"
        binary, entry = packages.portable(release, work, env)
        require(not profile.exists(), "The installer created or reused a user profile")

        def run(label, executable, launcher=None, *, stale_wayland=False):
            outcome = {"entry": label, "cpu_first": env.get("RUNE_CPU_FIRST", "default"),
                       "vulkan_driver_files": env.get("VK_DRIVER_FILES", "default")}
            report["launches"].append(outcome)
            started = time.monotonic()
            login = env
            if stale_wayland:
                login = dict(env, WAYLAND_DISPLAY="cavetto-missing")
                outcome["wayland"] = "unavailable"
            with launch(executable, launcher, work, session, login, outcome) as window:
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
        installed, arguments = packages.dpkg(deb, release, work, env, pipes=dpkg_pipes)
        run("dpkg-private-root", installed)
        if wayland:
            run("dpkg-x11-fallback", installed, stale_wayland=True)
            folder = out / "wayland"
            subprocess.run([sys.executable, Path(__file__).with_name("run-linux-wayland.py").resolve(),
                            "--desktop", installed, "--out", folder], cwd=work, stdin=subprocess.DEVNULL,
                           check=True, timeout=1200)
            report["wayland"] = wayland_evidence(folder, report["elf_sha256"])
        packages.remove_deb(arguments, work, env, pipes=dpkg_pipes)
        report["retained"].append({"after": "dpkg remove", **saved_file(profile)})
        if manager is not None:
            # Complete the ordinary install, restart and dpkg checks first.
            # Reinstall the same portable ELF and exercise it as two independent
            # recipients while preserving the original user's saved article.
            binary, _ = packages.portable(release, work, env)
            try:
                installed_managers(binary, work, out, report, manager)
            finally:
                packages.remove_portable(work, env)
                report["retained"].append({"after": "manager uninstall", **saved_file(profile)})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--packages", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--wayland", action="store_true",
                        help="Also test the installed Debian application under private Sway")
    parser.add_argument("--dev-home", type=Path, help="Also exercise the installed manager using this CLI kit")
    parser.add_argument("--sdk", type=Path, help="Public SDK tarball for both manager scenarios")
    parser.add_argument("--offline", action="store_true", help="Use a pre-filled npm cache for SDK builds")
    parser.add_argument("--portal-prefix", type=Path, help="Prefix containing the XDG GTK portal (default /usr)")
    parser.add_argument("--dpkg-pipes", type=int, nargs=2, metavar=("SEND", "RECEIVE"),
                        help="Private installation service provided by run-linux-isolated.py")
    args = parser.parse_args()
    if (args.dev_home is None) != (args.sdk is None) or (args.dev_home is None and (args.offline or args.portal_prefix)):
        parser.error("--dev-home and --sdk are both required for manager options")
    args.portal_prefix = args.portal_prefix or Path("/usr")
    require(os.geteuid() != 0, "Use a non-root account")
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    require(not any(out.iterdir()), "Use a new output directory")
    report = {"status": "failed"}
    try:
        if args.dpkg_pipes:
            report["isolation"] = linux_dpkg.isolation()
            for fd in args.dpkg_pipes:
                os.set_inheritable(fd, False)
        files = packages.checksums(args.packages)
        report["packages"] = files
        with tempfile.TemporaryDirectory(prefix="cavetto-installed-", dir="/tmp") as directory:
            work = Path(directory)
            release, deb = packages.artifacts(args.packages.resolve(), work, files)
            exercise(release, deb, work, out, report, manager=args if args.dev_home else None,
                     wayland=args.wayland, dpkg_pipes=args.dpkg_pipes)
        report["status"] = "passed"
    finally:
        (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
