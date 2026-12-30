#!/usr/bin/env python3
"""Drive an upgrade between two trusted, extracted portable packages as a disposable Linux user."""
import argparse
from importlib import import_module
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import tempfile
import time

import linux_packages as packages
from project_sdk import require, sha256
from project_x11 import desktop

installed = import_module("run-linux-desktop")
installer = packages.desktop.installer


def rejected(command, work, env, expected):
    result = subprocess.run(command, env=env, cwd=work, text=True, capture_output=True,
                            stdin=subprocess.DEVNULL, timeout=120)
    require(result.returncode == 1 and expected in result.stderr, "Expected rejection: " + expected)


def damaged_copy(package, work):
    # Give the original installer a real, truncated ELF and the unaltered
    # checksum list. Never modify or hard-link either supplied directory.
    bad = work / "truncated"
    bad.mkdir(mode=0o700)
    for name in (*installer.PAYLOAD, installer.SUMS):
        if name == "cavetto":
            with (package / name).open("rb") as original:
                (bad / name).write_bytes(original.read(4096))
        else:
            shutil.copy(package / name, bad / name)
    require((bad / "cavetto").stat().st_size < (package / "cavetto").stat().st_size,
            "Expected an actual Linux desktop executable")
    return bad / "install"


def interrupt(package, base, work, env):
    """Stop only the installer child that this test created, during a real copy."""
    length = (package / "cavetto").stat().st_size
    with subprocess.Popen([package / "install"], cwd=work, env=env, stdin=subprocess.DEVNULL,
                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as child:
        try:
            limit = time.monotonic() + 120
            partial = base / ".preparing-v1" / "payload" / "cavetto"
            while child.poll() is None and time.monotonic() < limit:
                try:
                    size = partial.stat().st_size
                except FileNotFoundError:
                    size = 0
                if 0 < size < length:
                    child.kill()
                    require(child.wait(timeout=15) == -signal.SIGKILL, "Installer did not receive SIGKILL")
                    copied = partial.stat().st_size
                    require(0 < copied < length, "Missed the interrupted copy")
                    return {"partial_bytes": copied, "total_bytes": length}
                time.sleep(.002)
            raise AssertionError("No mid-copy interruption observed")
        finally:
            if child.poll() is None:
                child.kill()


def require_unpublished(home, profile):
    local = home / ".local"
    base = local / "lib/cavetto-desktop"
    for path in (base / "current", base / "previous", local / "bin/cavetto",
                 local / "bin/cavetto-manage", local / packages.ENTRY, local / packages.ICON, profile):
        require(not os.path.lexists(path), f"First install published {path.name} before completing the copy")


def require_staging_cleared(base):
    require(not any(base.glob(".stage-*")) and not os.path.lexists(base / ".preparing-v1"),
            "Interrupted staging files were not removed on retry")


def exercise(before, after, work, out, report):
    releases = [before, after]
    report["inputs"] = [
        {"manifest": installer.verify(root), "elf": sha256(root / "cavetto"), "installer": sha256(root / "install")}
        for root in releases
    ]
    old, new = report["inputs"]
    require(old["elf"] != new["elf"], "Supply two distinct Linux desktop builds")
    with desktop(work, dict(os.environ, OMP_THREAD_LIMIT="1")) as session:
        env = packages.user_env(session)
        home = Path(env["HOME"])
        base = home / ".local/lib/cavetto-desktop"
        profile = Path(env["XDG_DATA_HOME"]) / "cavetto"
        # Only the current installer is required to support interrupted staging.
        # Exercise it on an empty profile before installing the upgrade baseline.
        require(not os.path.lexists(base), "Expected a fresh portable installation")
        require_unpublished(home, profile)
        report["first_interruption"] = interrupt(after, base, work, env)
        require_unpublished(home, profile)
        packages.portable(after, work, env)
        require_staging_cleared(base)
        packages.remove_portable(work, env)
        require_unpublished(home, profile)
        report["first_retry"] = new["manifest"]
        print("Verified interrupted first install and retry", flush=True)

        binary, menu = packages.portable(before, work, env)
        manage = binary.with_name("cavetto-manage")

        def command(*argv):
            return packages.command(argv, work, env)

        def checkpoint(stage, active, previous=None):
            current = active["manifest"]
            prior = previous["manifest"] if previous else "none"
            require(command(manage, "--status").splitlines() == [f"Current: {current}", f"Previous: {prior}"],
                    f"Unexpected version pointers after {stage}")
            require(sha256(binary) == active["elf"], "Launcher points to a different executable")
            report["checkpoints"].append({"stage": stage, "current": current, "previous": prior,
                                          "export": installed.saved_file(profile)})
            print("Verified", stage, flush=True)

        def launch(stage, *, first=False):
            command("desktop-file-validate", menu)
            outcome = {"stage": stage, "elf": sha256(binary)}
            report["launches"].append(outcome)
            with installed.launch(binary, menu, work, session, env, outcome) as window:
                if first:
                    controls = [("home", "Reader"), ("reader", "Add to board"),
                                ("board", "Save as"), ("destination", "Documents")]
                else:
                    controls = [("home", "Files")]
                for name, action in controls:
                    installed.frame(window, out, report, stage + "-" + name, click=action)
                installed.frame(window, out, report, stage + "-saved", first=first)
                outcome["export"] = installed.saved_file(profile)

        require(not profile.exists(), "Installer touched the user profile")
        launch("original", first=True)
        checkpoint("original", old)
        rejected([damaged_copy(after, work)], work, env, "Checksum mismatch for cavetto")
        checkpoint("rejected-truncated-update", old)
        report["interruption"] = interrupt(after, base, work, env)
        checkpoint("killed-during-copy", old)
        command(after / "install")
        require_staging_cleared(base)
        checkpoint("retried-update", new, old)

        # Exercise the installed manager against missing, generated and
        # replaced launchers. All test files are inside our disposable HOME.
        require(menu.is_symlink() and menu.resolve() == (base / "current" / installer.ENTRY).resolve(),
                "Unexpected desktop shortcut")
        menu.unlink()
        stale = base / "previous" / installer.ENTRY
        require(stale.is_file(), "Missing rollback entry")
        menu.symlink_to(stale)
        report["stale_launcher_rejected"] = []
        for action in ("--status", "--repair"):
            rejected([manage, action], work, env, "Another file owns")
            require(menu.is_symlink() and menu.readlink() == stale and menu.is_file(),
                    "Manager changed the mismatched desktop shortcut")
            report["stale_launcher_rejected"].append(action)
        menu.unlink()
        rejected([manage, "--status"], work, env, "--repair")
        command(manage, "--repair")
        require(menu.is_file(), "The desktop shortcut was not restored")
        menu.unlink()
        menu.write_text("user-owned launcher")
        rejected([manage, "--repair"], work, env, "Another file owns")
        require(menu.read_text() == "user-owned launcher", "Repair replaced a user file")
        menu.unlink()
        (base / "current" / installer.ENTRY).unlink()
        command(manage, "--repair")
        checkpoint("repaired-launcher", new, old)
        launch("repaired")
        command(manage, "--rollback")
        checkpoint("rolled-back", old, new)
        launch("rolled-back")
        command(manage, "--rollback")
        checkpoint("reselected-update", new, old)
        packages.remove_portable(work, env)
        report["retained_after_uninstall"] = installed.saved_file(profile)
        binary, menu = packages.portable(after, work, env)
        checkpoint("clean-reinstall", new)
        packages.remove_portable(work, env)
        report["retained_after_reinstall_removal"] = installed.saved_file(profile)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("previous", "current", "out"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    require(os.geteuid() != 0, "Use a non-root account")
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False, mode=0o700)
    report = {"status": "failed", "display": "Xvfb + xfwm4", "input": "XTEST", "launcher": "gio",
              "rendering": "RUNE_CPU_FIRST=only", "frames": [], "checkpoints": [], "launches": []}
    try:
        with tempfile.TemporaryDirectory(prefix="cavetto-upgrade-") as folder:
            exercise(args.previous.resolve(strict=True), args.current.resolve(strict=True), Path(folder), out, report)
        report["status"] = "passed"
    finally:
        (out / "summary.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
