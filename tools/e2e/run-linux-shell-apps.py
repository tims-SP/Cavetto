#!/usr/bin/env python3
"""Check the bundled Linux Shell with two independently signed SDK applications.

A real X11 client remains on Apps while the public CLI installs, disables,
updates and removes releases. All paths belong to a fresh disposable profile.
The sole fault injected is a damaged signed archive, never an edited record.
"""
import argparse
from pathlib import Path
import shutil
import subprocess
import tempfile

from dev_credentials import control_env
from manager_publisher import Publisher, package
from manager_x11 import app_child, focus, running
from project_sdk import require, sha256
from project_x11 import X11, desktop
from shell_x11 import ShellScreen, corrupt_archive, selected_command

NOTES = "org.example.notes"
OTHER = "org.example.journal"
NOTE = "maple syrup"


class ShellApps:
    def __init__(self, project, executable, files, env):
        self.project = project
        self.executable = executable
        self.files = files
        self.profile = files / "profile"
        self.env = env
        self.screen = ShellScreen(project, files, env)
        self.record = project.record

    def operation(self, operation, *flags):
        return package(self.project.cli, self.files, self.env, operation, *flags, "--data-dir", self.profile)

    def install(self, app, version):
        published = self.files / app
        archive = published / f"Journal {version}.cavetto"
        key = published / "publisher.pub"
        installed = self.operation("install", "--package", archive, "--public", key)
        require(installed["id"] == app and installed["version"] == version
                and installed["publisher"] == sha256(key) and installed["digest"] == sha256(archive)
                and installed["capabilities"] == ["storage.app"], "Unexpected installed identity")
        self.record("installed-with-apps-visible", id=app, version=version, digest=installed["digest"])
        return installed

    def check_pin(self, current, old):
        for release in (current, old):
            result = subprocess.run([self.executable, "--data-dir", self.profile, "--app", NOTES,
                                     "--check", "--expect-digest", release["digest"]],
                                    cwd=self.files, env=self.env, capture_output=True, text=True, timeout=60)
            if release is current:
                require(result.returncode == 0 and "version 2 verified" in result.stdout,
                        "Could not check the new release under its install lease")
            else:
                require(result.returncode != 0 and "The installed app changed." in result.stderr,
                        "An obsolete digest was accepted or failed for another reason")
        self.record("updated-selection-rejected-old-pin", old=old["digest"], current=current["digest"])

    def details(self, info, **kwargs):
        tag = f"v{info['version']}"
        self.screen.catalog(self.shell, tag + "-list", count=1, **kwargs)
        if "close" not in self.screen.positions:
            self.screen.click(self.shell, "Details")
        self.screen.catalog(self.shell, tag + "-identity", count=1, details=True, **kwargs)
        self.screen.identity(info)

    def busy(self, app_id):
        # The read-only catalog must not own this lease. The actual child must
        # hold it throughout the session, even while its parent has focus.
        result = subprocess.run([self.project.cli, "package", "disable", "--id", app_id,
                                 "--data-dir", self.profile], cwd=self.files, env=self.env,
                                capture_output=True, text=True, timeout=60)
        require(result.returncode != 0 and "application busy" in result.stderr,
                "Disabling a running release did not report its active app lease")
        self.record("running-lease-protected", id=app_id)

    def launch(self, info, stage, *, save=False):
        version = info["version"]
        self.screen.click(self.shell, "Open")
        app_id = info["id"]
        restored = app_id == NOTES and not save
        with app_child(self.shell, self.executable) as app:
            selected_command(int(app.command("getwindowpid", app.wid)), app_id, info["digest"])
            expected = ("Restored", NOTE) if restored else ("Write a note", "No saved note")
            if app_id == NOTES:
                expected = (f"release {version}", *expected)
            self.screen.read(app, stage + "-opened", note=True, conditions=expected)
            if save:
                app.click(110, 112)
                app.type(NOTE, delay=120)
                self.screen.read(app, stage + "-edited", note=True, conditions=(NOTE, "Unsaved changes"))
                app.click(60, 159)
                self.screen.read(app, stage + "-saved", note=True, conditions=(NOTE, "Saved locally"))
            focus(self.shell)
            self.screen.catalog(self.shell, stage + "-running", count=0,
                                present=("Field Journal", "Running in this workspace"))
            self.busy(app_id)
        self.screen.catalog(self.shell, stage + "-closed", count=1, present=("Field Journal",),
                            absent=("Running in this workspace",))
        self.record("child-reaped", id=app_id, version=version, digest=info["digest"], restored=restored)

    def confirmed(self, info):
        current = self.operation("status", "--id", info["id"])
        require(current["digest"] == info["digest"] and current["enabled"]
                and not current["needs_confirmation"], "No confirmed launch after closing the child")
        self.record("confirmed", id=info["id"], version=info["version"])

    def exercise(self):
        with running([self.executable, "--data-dir", self.profile], self.files, self.env) as process:
            self.shell = X11(self.env, process.pid)
            self.screen.open_apps(self.shell)
            empty = ("No additional apps installed",)
            self.screen.catalog(self.shell, "empty", count=0, present=empty)
            first = self.install(NOTES, 1)
            self.details(first, present=("Field Journal",))
            self.launch(first, "v1", save=True)
            self.confirmed(first)

            require(not self.operation("disable", "--id", NOTES)["enabled"], "Disable failed")
            self.screen.catalog(self.shell, "disabled", count=0, present=("Field Journal", "Disabled"))
            # A damaged first trial is retired by Core. Confirm the second
            # identity first, also checking that it cannot read the saved note.
            other = self.install(OTHER, 1)
            require(other["name"] == first["name"] and other["publisher"] != first["publisher"],
                    "Expected two independently signed apps with the same display name")
            both = ("Field Journal", "org.example.journal")
            self.screen.catalog(self.shell, "one-enabled", count=1, present=(*both, "Disabled"))
            self.launch(other, "isolated")
            self.confirmed(other)
            require(self.operation("enable", "--id", NOTES)["enabled"], "Enable failed")
            second = self.install(NOTES, 2)
            self.check_pin(second, first)
            warning = "Some apps could not be read or verified"
            self.screen.catalog(self.shell, "two-installed", count=2, present=both)
            path, altered = corrupt_archive(self.files, other["digest"])
            self.details(second, present=("Field Journal", warning), absent=("org.example.journal", *empty))
            self.launch(second, "v2")
            self.confirmed(second)
            require(path.read_bytes() == altered, "Launching a neighbor changed the damaged release")
            published = self.files / OTHER
            repaired = self.operation("repair", "--package", published / "Journal 1.cavetto",
                                      "--public", published / "publisher.pub")
            require(repaired == other and sha256(path) == other["digest"],
                    "Repair did not restore the same verified release")
            self.confirmed(other)
            self.record("repaired", id=OTHER, digest=other["digest"])
            self.screen.catalog(self.shell, "recovered", count=2, present=both, absent=(warning,))
            self.operation("uninstall", "--id", OTHER, "--level", "delete-app-data")
            self.screen.catalog(self.shell, "one-remains", count=1, present=("Field Journal",),
                                absent=("org.example.journal", warning))
            self.launch(second, "v2-reopened")
            self.operation("uninstall", "--id", NOTES, "--level", "delete-app-data")
            self.screen.catalog(self.shell, "removed", count=0, present=empty, absent=both)
            self.shell.close()
            require(process.wait(timeout=60) == 0, "Bundled Shell did not exit normally")
            self.record("closed", exit=0)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--desktop", required=True, type=Path)
    parser.add_argument("--dev-home", required=True, type=Path)
    parser.add_argument("--sdk", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--offline", action="store_true", help="Use an already populated npm cache")
    parser.add_argument("--keep-published", action="store_true",
                        help="Retain just the two signed releases and public key per test publisher")
    args = parser.parse_args()
    args.out = args.out.resolve()
    args.out.mkdir(parents=True, exist_ok=False, mode=0o700)
    executable = args.desktop.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="cavetto-shell-selection-") as folder:
        root = Path(folder)
        files = root / "consumer"
        files.mkdir(mode=0o700)
        report = {"desktop_sha256": sha256(executable), "display": "Linux Xvfb"}
        for app in (OTHER, NOTES):
            published = files / app
            published.mkdir(mode=0o700)
            with tempfile.TemporaryDirectory(prefix="cavetto-publisher-") as publishing:
                options = argparse.Namespace(**vars(args))
                if app == OTHER:
                    options.out = args.out / "secondary"
                    options.out.mkdir(mode=0o700)
                project = Publisher(options, Path(publishing), "linux-shell-apps", ["bin/cavetto-dev"],
                                    report=report)
                project.sign(published, app_id=app, label="Field Journal")
            if args.keep_published:
                retained = args.out / "published" / app
                retained.mkdir(parents=True, mode=0o700)
                for name in ("Journal 1.cavetto", "Journal 2.cavetto", "publisher.pub"):
                    shutil.copyfile(published / name, retained / name)
                    require(sha256(retained / name) == sha256(published / name),
                            "Retained public artifact changed")
        try:
            with desktop(root, dict(control_env(), OMP_THREAD_LIMIT="1"), size=(1440, 1100)) as env:
                ShellApps(project, executable, files, env).exercise()
        except Exception as error:
            project.record("failure", kind=type(error).__name__)
            raise


if __name__ == "__main__":
    main()
