#!/usr/bin/env python3
"""Install, use, update, roll back and remove a signed SDK app through the Linux GUI.

Run on an isolated X11 desktop with the real GTK FileChooser and a temporary
publisher. The default flow only signs test releases and reads public status
with the CLI. The separate repair scenario prepares two isolated installations
with the public CLI and uses the GUI to restore an intentionally damaged file.
Use --repair-rollback to isolate a disabled rollback and CLI repair in one profile.
The compact scenario starts with preselected files and tests explicit cleanup
of retained data, including cancellation and a fresh process after cleanup.
No release credentials, pre-existing profile or development endpoint are used.
"""
import argparse
from contextlib import contextmanager
from copy import copy
import json
from pathlib import Path
import shutil
import tempfile

from dev_credentials import control_env
from manager_publisher import Publisher, package
from manager_title import watch
from manager_x11 import (
    Screen,
    app_child,
    choose,
    fingerprint,
    focus,
    portal_desktop,
    portal_services,
    running,
    scroll_actions,
)
from project_sdk import require, sha256
from project_x11 import X11, desktop_env
from shell_x11 import selected_command


FIRST, SECOND = "maple syrup", "ginger tea"
PACKAGE_PICKER = "Select a Cavetto application package"
KEY_PICKER = "Select the publisher"


class Manager:
    app_id = "org.example.notes"

    def expected_capabilities(self, version):
        return ["storage.app"]

    def __init__(self, project, desktop, files, env, *, versions=(1, 2)):
        self.project = project
        self.desktop = desktop
        self.files = files
        self.profile = files / "profile"
        self.env = env
        self.desktop_env = desktop_env(env)
        self.record = project.record
        self.prefix = ""
        self.screen = Screen(files / "latest.png", env, self.save)
        self.keys = files / "publisher.pub"
        self.publisher = sha256(self.keys)
        self.versions = {}
        for version in versions:
            info = self.fetch("verify", "--package", self.archive(version), "--public", self.keys)
            require(info["id"] == self.app_id and info["version"] == version
                    and info["publisher"] == self.publisher
                    and info["capabilities"] == self.expected_capabilities(version),
                    "Unexpected signed SDK release")
            self.versions[version] = info
        self.highest = 0
        self.record("verified", publisher_sha256=self.publisher, versions=list(versions),
                    desktop_environment="isolated-x11", rendering="default")

    def fetch(self, operation, *args):
        return package(self.project.cli, self.files, self.env, operation, *args)

    def archive(self, version):
        return self.files / f"Journal {version}.cavetto"

    def save(self, label, path):
        target = self.project.output / (self.prefix + label + ".png")
        shutil.copyfile(path, target)
        self.record("frame", image=target.name, sha256=sha256(target))

    def state(self, version, *, enabled=True, retained=False, trial=False, previous=None):
        items = self.fetch("list", "--data-dir", self.profile)["applications"]
        if not items:
            require(version == 0, "Unexpected empty or pre-existing installation")
            self.record("empty")
            return
        require(len(items) == 1, "Expected only the SDK sample")
        item = items[0]
        require(item["id"] == self.app_id and item["publisher"] == self.publisher,
                "Unexpected package identity")
        self.highest = max(self.highest, version or 0)
        expected = dict(highest=self.highest, version=version, installed=bool(version), enabled=bool(version and enabled),
                        sandbox_retained=retained, needs_confirmation=trial, previous=previous)
        require(all(item[key] == value for key, value in expected.items()),
                f"Unexpected installation state at version {version}")
        if version:
            require(item["digest"] == self.versions[version]["digest"], "Wrong release selected")
        self.record("selected", **expected)

    def read(self, name, *buttons, conditions=(), missing=()):
        self.screen.read(self.window, name, conditions=conditions, buttons=buttons, missing=missing)

    def click(self, label, *, app_id=None):
        point = self.screen.click(self.window, label, app_id=app_id)
        self.record("click", button=label, point=point)

    def pick(self, label, title, file):
        self.click(label)
        choose(self.window, title, file)
        self.record("file", selection=file.name if file else "cancelled")

    def pick_archive(self, path):
        self.pick("Choose package", PACKAGE_PICKER, path)

    def enter(self, host):
        shell = X11(self.env, host.pid)
        for label in ("Apps", "Manage packages"):
            point = self.screen.read(shell, label.lower().replace(" ", "-"), locate=label)
            shell.click(*point)
            self.record("click", button=label, point=point)
        return shell

    def compact_review(self, terms, label):
        regular = self.screen.image.size
        compact = (320, 568)
        self.window.resize(*compact)
        self.screen.read(self.window, "compact-review", conditions=terms, size=compact)
        fingerprint(self.screen.image, self.publisher, self.env)
        scroll_actions(self.window)
        self.screen.read(self.window, "compact-actions", size=compact, buttons=("Cancel", label))
        self.record("compact", width=compact[0], height=compact[1], fingerprint=self.publisher)
        self.window.resize(*regular)
        self.screen.read(self.window, "restored-review", size=regular, buttons=(label,), conditions=terms)
        fingerprint(self.screen.image, self.publisher, self.env)

    def reject_broken_copy(self, version):
        # Keep the original and its independent key intact. Change exactly
        # one byte in a private copy offered through the real file picker.
        source = self.archive(version)
        broken = self.files / "Broken.cavetto"
        shutil.copyfile(source, broken)
        with broken.open("r+b") as archive:
            archive.seek(-1, 2)
            last = archive.read(1)
            archive.seek(-1, 2)
            archive.write(bytes([last[0] ^ 1]))
        original = self.versions[version]["digest"]
        require(sha256(source) == original and sha256(broken) != original, "Could not prepare the broken copy")
        self.pick_archive(broken)
        self.read("broken-copy", "Verify package", conditions=("Broken cavetto", "publisher pub"))
        self.click("Verify package")
        self.read("broken-copy-rejected", "Choose package", conditions=("verification failed",),
                  missing=("Trust and install",))
        self.state(0)
        self.record("corrupt-copy-rejected", version=version, original=original, damaged=sha256(broken))
        self.pick_archive(source)
        self.read("original-files", "Verify package", conditions=(f"Journal {version}", "publisher pub"))

    def offer(self, stage, version, *, repair=False):
        self.click("Install, update or repair" if repair else "Install or update")
        self.read(stage + "-select", "Choose package", "Choose public key", missing=("Verify package",))
        if stage == "install":
            self.pick("Choose package", PACKAGE_PICKER, None)
            self.read("cancelled", "Choose package", missing=("Verify package",))
        self.pick_archive(self.archive(version))
        self.read(stage + "-chosen", "Choose public key", conditions=(self.archive(version).stem,))
        if stage == "install":
            self.pick("Choose public key", KEY_PICKER, self.files / "other.pub")
            self.read("wrong-key", "Verify package", conditions=("other pub",))
            self.click("Verify package")
            self.read("wrong-key-rejected", "Choose public key", conditions=("verification failed",),
                      missing=("Trust and install",))
            self.state(0)
        self.pick("Choose public key", KEY_PICKER, self.keys)
        self.read(stage + "-files", "Verify package", conditions=("publisher pub",))
        if stage == "install":
            self.reject_broken_copy(version)
        if not repair and self.versions[version]["name"] == "Cavetto 笔记":
            self.verify_title(stage, version)
            return
        self.click("Verify package")

    def verify_title(self, stage, version):
        require(self.screen.image.size == (820, 680), "Expected a 1x notes review window")
        with tempfile.TemporaryDirectory(dir=self.files) as folder:
            frames = Path(folder)
            result = watch(self.window, frames, lambda: self.click("Verify package"))
            for label in ("first", "last"):
                self.save(f"{stage}-title-{label}", frames / (label + ".png"))
            self.record("title-rendering", version=version, **result)
            if result["invalid_at_ms"] is not None:
                self.save(f"{stage}-title-invalid", frames / "invalid.png")
                raise AssertionError("Cavetto 笔记 had a missing or unreadable glyph on the review page")

    def review(self, stage, version, *, previous=None, retained=False):
        self.offer(stage, version)
        label = "Trust and update" if previous else "Trust and install"
        terms = ["Signature verified", self.versions[version]["id"], f"Version {version}", "storage app"]
        if previous:
            terms.append(f"replaces version {previous}")
        if retained:
            terms.append("private data retained")
        self.read(stage + "-review", label, conditions=terms)
        fingerprint(self.screen.image, self.publisher, self.env)
        if stage == "install":
            self.compact_review(terms, label)
        self.record("trusted-fingerprint", version=version, sha256=self.publisher)
        self.click(label)
        self.read(stage + "-installed", "Open", "Manage", conditions=("Awaiting first launch",))
        self.state(version, trial=True, previous=previous)

    def observe_note(self, app, stage, version, *, note=None, edit=None):
        before = ("Restored", note) if note else ("No saved note", "Write a note")
        self.screen.read(app, stage + "-opened", note=True, conditions=(f"release {version}", *before))
        if edit:
            # The input and Save button belong to the unmodified single-card SDK layout.
            app.click(110, 112)
            if note:
                app.key("ctrl+a")
            app.type(edit, delay=120)
            # Blur via empty card space so the visible draft survives a
            # focus change and the caret cannot masquerade as a letter.
            app.click(400, 160)
            self.screen.read(app, stage + "-edited", note=True, conditions=(edit, "Unsaved changes"))
            self.record("edited", characters=len(edit), blurred=True)
            app.click(60, 159)
            self.screen.read(app, stage + "-saved", note=True, conditions=(edit, "Saved locally"))
            self.record("saved", version=version)

    @contextmanager
    def launch(self, stage, version, *, previous=None, in_details=False):
        self.click("Open")
        with app_child(self.window, self.desktop) as app:
            info = self.versions[version]
            selected_command(int(app.command("getwindowpid", app.wid)), info["id"], info["digest"])
            self.record("opened-selection", id=info["id"], version=version, digest=info["digest"])
            yield app
        if not in_details:
            self.read(stage + "-closed", "Open", "Manage", "Install or update", conditions=("App closed",))
        self.state(version, previous=previous)

    def open(self, stage, version, *, note=None, edit=None, previous=None):
        with self.launch(stage, version, previous=previous) as app:
            self.observe_note(app, stage, version, note=note, edit=edit)

    def change(self, stage, action, warning, result, *, cancel_first=False, app_id=None, in_details=False):
        if not in_details:
            self.click("Manage", app_id=app_id)
        self.read(stage + "-settings", action, "Back")
        self.click(action)
        self.read(stage + "-confirm", action, "Cancel", conditions=(warning,))
        if cancel_first:
            self.click("Cancel")
            self.read(stage + "-cancelled", action, "Back")
            self.state(1)
            self.click(action)
            self.read(stage + "-retry", action, "Cancel", conditions=(warning,))
        self.click(action)
        actions, missing = ["Install or update"], []
        if stage != "delete" and stage != "cleanup":
            actions.append("Manage")
        if stage in ("disabled", "keep", "delete", "cleanup"):
            missing.append("Open")
        else:
            actions.append("Open")
        self.read(stage + "-result", *actions, conditions=(result,), missing=missing)

    def storage_access(self):
        self.click("Manage")
        self.read("storage-settings", "Storage access")
        for attempt in ("cancel", "confirm"):
            self.click("Storage access")
            self.read("storage-" + attempt, "Cancel", "Block storage", conditions=("Storage is allowed",))
            if attempt == "cancel":
                self.click("Cancel")
                self.read("storage-cancelled", "Storage access")
        self.click("Block storage")
        self.read("storage-blocked", "Open", conditions=("Private data was kept",))
        with self.launch("blocked", 1) as app:
            self.screen.read(app, "storage-denied", note=True,
                             conditions=("Storage unavailable", "DENIED", "Write a note"))
        self.click("Manage")
        self.read("storage-blocked-settings", "Storage access")
        self.click("Storage access")
        self.read("storage-restore", "Allow storage", conditions=("Storage is blocked",))
        self.click("Allow storage")
        self.read("storage-allowed", "Open", conditions=("Storage access restored",))
        self.open("storage-restored", 1, note=FIRST)

    def lifecycle(self):
        self.read("library", "Install or update", conditions=("No installed apps",))
        self.state(0)
        self.review("install", 1)
        with self.launch("first", 1) as app:
            self.observe_note(app, "first", 1, edit=FIRST)
            focus(self.window)
            self.read("first-running", "Manage", conditions=("Open",),
                      missing=("Open",))
            self.click("Manage")
            self.read("first-manage", "Back", conditions=("Close this app",),
                      missing=("Restore previous version", "Disable", "Storage access", "Uninstall and keep data",
                               "Uninstall and delete data"))
            self.click("Back")
            focus(app)
        self.storage_access()
        self.review("update", 2, previous=1)
        with self.launch("updated", 2, previous=1, in_details=True) as app:
            self.observe_note(app, "updated", 2, note=FIRST, edit=SECOND)
            focus(self.window)
            self.read("updated-running", "Manage", conditions=("Open",),
                      missing=("Open",))
            self.click("Manage")
            self.read("updated-manage", "Back", conditions=("Close this app",),
                      missing=("Restore previous version",))
            focus(app)
        self.change("rollback", "Restore previous version", "Restore version",
                    "Previous version restored", in_details=True)
        self.state(1)
        self.open("rolled-back", 1, note=SECOND)
        self.change("disabled", "Disable", "No files will be deleted", "App disabled")
        self.state(1, enabled=False)
        self.change("enabled", "Enable", "No permissions will be granted", "App enabled")
        self.state(1)
        self.change("keep", "Uninstall and keep data", "kept for the same publisher", "Uninstalled",
                    cancel_first=True)
        self.state(None, retained=True)
        self.review("reinstall", 2, retained=True)
        self.open("retained", 2, note=SECOND)
        for stage in ("delete", "cleanup"):
            self.change(stage, "Uninstall and delete data", "cannot undo", "deleted private app data")
            self.state(None)
            if stage == "delete":
                self.review("fresh", 2)
                self.open("empty", 2)

    @contextmanager
    def session(self, prefix=""):
        self.prefix = prefix
        with running([self.desktop, "--data-dir", self.profile], self.files, self.desktop_env) as host:
            shell = self.enter(host)
            with app_child(shell, self.desktop) as self.window:
                require(self.window.command("getwindowname", self.window.wid).startswith("Manage apps"),
                        "Expected the trusted application manager")
                yield
            shell.close()
            require(host.wait(timeout=40) == 0, "Desktop exit failed")
        if prefix:
            self.record("desktop-closed", session=prefix.rstrip("-"), exit=0)

    def exercise(self):
        with self.session():
            self.lifecycle()
        self.record("complete", app_removed=True, private_data_removed=True, desktop_exit=0)


def stage_downloads(distribution, files, versions):
    """Move just the registry downloads and independently provisioned key to another user."""
    key = files / "publisher.pub"
    shutil.copyfile(distribution.reader / "trusted.pub", key)
    publisher = sha256(key)
    for version in versions:
        receipt = distribution.receipts[version]
        source = distribution.reader / f"copy-{version}.cavetto"
        require(receipt["id"] == "org.example.notes" and receipt["version"] == version
                and receipt["publisher"] == publisher, "Unexpected key or release in registry receipt")
        sample = files / f"Journal {version}.cavetto"
        shutil.copyfile(source, sample)
        require(sha256(sample) == receipt["digest"], "The downloaded package differs from its receipt")


def install_downloads(distribution, portal_prefix: Path):
    """Install the same published bytes through the GUI, independently of CLI installation."""
    project = copy(distribution.project)
    project.target = "registry-manager"
    # v2 is a deliberately broken launch trial exercised by Distribution.
    versions = (1, 3)
    with tempfile.TemporaryDirectory(prefix="cavetto-recipient-") as scratch:
        root = Path(scratch)
        files = root / "consumer"
        files.mkdir(mode=0o700)
        stage_downloads(distribution, files, versions)
        with portal_desktop(root, control_env(), portal_prefix.resolve()) as env:
            driver = Manager(project, distribution.desktop, files, env, versions=versions)
            for version, verified in driver.versions.items():
                require(verified == distribution.receipts[version], "Downloaded release identity changed")
                driver.record("download-verified", version=version, signed_sha256=verified["digest"])
            with driver.session("recipient-1-"):
                driver.read("library", "Install or update", conditions=("No installed apps",))
                driver.state(0)
                driver.review("download", 1)
                driver.open("first", 1, edit=FIRST)
            with driver.session("recipient-2-"):
                driver.read("library", "Open", "Manage", "Install or update", conditions=("Enabled",))
                driver.open("restarted", 1, note=FIRST)
                driver.review("update", 3, previous=1)
                driver.open("updated", 3, note=FIRST, edit=SECOND, previous=1)
            with driver.session("recipient-3-"):
                driver.read("library", "Open", "Manage", "Install or update", conditions=("Enabled",))
                driver.open("restarted", 3, note=SECOND, previous=1)
                driver.change("keep", "Uninstall and keep data", "kept for the same publisher", "Uninstalled")
                driver.state(None, retained=True)
            # Use the same downloaded bytes and pinned publisher after each restart.
            # No registry, previous app process or live invitation is required.
            for session, retained in ((4, True), (5, False)):
                with driver.session(f"recipient-{session}-"):
                    driver.read("library", "Install or update", missing=("Open",))
                    driver.state(None, retained=retained)
                    driver.review("reinstall", 3, retained=retained)
                    driver.open("reinstalled", 3, note=SECOND if retained else None)
                    frame = project.output / f"recipient-{session}-reinstalled-opened.png"
                    driver.record("reinstall-checked", version=3, retained=retained,
                                  digest=driver.versions[3]["digest"], image=frame.name, sha256=sha256(frame))
                    driver.change("delete", "Uninstall and delete data", "cannot undo", "deleted private app data")
                    driver.state(None)
            driver.record("downloaded-app-complete", versions=list(versions), restarts=4,
                          app_removed=True, private_data_removed=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("desktop", "dev-home", "sdk", "out"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--portal-prefix", type=Path, default=Path("/usr"),
                        help="Installation prefix containing GTK portal libexec and share directories")
    parser.add_argument("--offline", action="store_true", help="Use a pre-filled npm cache")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--repair", action="store_true",
                      help="Run the two-app file repair scenario separately")
    mode.add_argument("--repair-rollback", action="store_true",
                      help="Repair a disabled, rolled-back app with the CLI and read its updated note in the GUI")
    mode.add_argument("--compact", action="store_true",
                      help="Review preselected files and delete retained data at 320 × 568")
    parser.add_argument("--oversized", action="store_true",
                        help="With --repair, extend the selected temporary file beyond the package limit")
    args = parser.parse_args()
    if args.oversized and not args.repair:
        parser.error("--oversized requires --repair")
    args.out = args.out.resolve()
    if not (args.compact or args.repair_rollback):
        try:
            portal_services(args.portal_prefix.resolve())
        except AssertionError as error:
            parser.error(str(error))
    try:
        args.out.mkdir(parents=True, exist_ok=False, mode=0o700)
    except OSError:
        parser.error("Provide a new, writable evidence directory")
    run(args)


def run(args):
    phase = "setup"
    project = None
    try:
        executable = args.desktop.resolve(strict=True)
        with tempfile.TemporaryDirectory(prefix="cavetto-manager-") as folder:
            root = Path(folder)
            files = root / "consumer"
            files.mkdir(mode=0o700)
            # Keep the publisher, including signing keys, out of the GUI session.
            with tempfile.TemporaryDirectory(prefix="cavetto-publisher-") as publishing:
                phase = "sdk"
                target = "linux-manager-repair" if args.repair else "linux-manager"
                chooser = "XDG GTK"
                if args.compact:
                    target, chooser = "linux-manager-compact", "CLI preselection"
                elif args.repair_rollback:
                    target, chooser = "linux-manager-repair-rollback", "CLI repair"
                project = Publisher(args, Path(publishing), target, ["bin/cavetto-dev"], report={
                    "desktop_sha256": sha256(executable), "display": "Linux Xvfb",
                    "chooser": chooser,
                })
                phase = "signing"
                project.sign(files, alternate=args.repair)
            if args.repair:
                from manager_repair import publish_neighbor, repair
                phase = "neighbor"
                publish_neighbor(args, files)
            phase = "desktop"
            if args.compact or args.repair_rollback:
                from manager_compact import compact, compact_desktop
                display = compact_desktop(root)
            else:
                display = portal_desktop(root, control_env(), args.portal_prefix.resolve(strict=True))
            with display as env:
                phase = "manager"
                manager = Manager(project, executable, files, env, versions=(1,) if args.compact else (1, 2))
                if args.compact:
                    phase = "compact"
                    compact(manager, FIRST)
                elif args.repair_rollback:
                    from manager_repair import repair_after_rollback
                    phase = "repair-rollback"
                    repair_after_rollback(manager, SECOND)
                elif args.repair:
                    phase = "repair"
                    repair(manager, oversized=args.oversized)
                else:
                    manager.exercise()
    except Exception as error:
        # Subprocess exceptions can include absolute paths, argv and GTK
        # entry contents. Only expose our own assertions and timeout labels.
        kind = type(error).__name__
        if project is None:
            record = {"event": "failure", "phase": phase, "kind": kind}
            (args.out / "summary.json").write_text(json.dumps({"events": [record]}) + "\n")
        else:
            project.record("failure", phase=phase, kind=kind)
        if isinstance(error, (AssertionError, TimeoutError)):
            raise SystemExit(str(error)) from None
        raise SystemExit(f"Manager check failed at {phase} ({kind}). See summary.json.") from None


if __name__ == "__main__":
    main()
