#!/usr/bin/env python3
"""Exercise trusted registry discovery and installation through real Linux windows.

Use an unpacked kit, a public SDK tarball and the installed desktop. Requires
the manager's Xvfb, XTEST, GTK portal and OCR dependencies. Signing keys,
registry operator credentials and raw packages stay outside the GUI profile.
"""
from contextlib import ExitStack, contextmanager
from importlib import import_module
import os
import shutil
import signal

from dev_credentials import control_env
from manager_publisher import Publisher, window_check
from manager_x11 import choose, fingerprint, has_phrase, ocr, portal_desktop, scroll_actions, words
from project_sdk import require, sha256, until

registry = import_module("run-registry")
manager = import_module("run-linux-manager")
ACCESS_PICKER = "Select access to a local Cavetto registry"


@contextmanager
def suspended(server):
    """Interrupt only the temporary listener owned by this run."""
    require(server.poll() is None, "Test registry exited before interruption")
    try:
        server.send_signal(signal.SIGSTOP)

        def stopped():
            pid, status = os.waitpid(server.pid, os.WNOHANG | os.WUNTRACED)
            if pid:
                require(os.WIFSTOPPED(status), "Test registry exited")
                return True

        until(stopped, "suspended registry", timeout=10)
        yield
    finally:
        server.send_signal(signal.SIGCONT)


class Recipient(manager.Manager):
    def __init__(self, service, files, env):
        self.service = service
        self.access = files / "desktop.access"
        self.expired = files / "expired.access"
        # The observer can compare the expected digest with the original
        # signed bytes. The desktop only ever receives the invitation and
        # independent public keys via the trusted system chooser.
        super().__init__(service.project, service.desktop, files, env, versions=(1,))
        require(service.receipts[1] == self.versions[1], "Unexpected first release")

    def archive(self, version):
        return self.service.publisher / f"{registry.APP}-{version}.cavetto"

    def connect(self, stage, *, expired=False):
        self.click("Browse registry")
        self.read(stage + "-access", "Back", "Choose access file", conditions=("Local registry",),
                  missing=("Connect", "Trust and install"))
        if stage == "preview":
            self.pick("Choose access file", ACCESS_PICKER, None)
            self.read("closed-picker", "Choose access file", missing=("Connect",))
            self.click("Choose access file")
            choose(self.window, ACCESS_PICKER, None, cancel_button=True)
            self.record("file", selection="Cancel button")
            self.read("cancelled-picker", "Choose access file", missing=("Connect",))
            text = ocr(self.screen.image, self.env)
            require(not any(has_phrase(text, term) for term in ("No file selected", "failed", "denied")),
                    "Explicit Cancel incorrectly displayed a failure")
            self.state(0)
        self.pick("Choose access file", ACCESS_PICKER, self.expired if expired else self.access)
        self.read(stage + "-connect", "Connect", conditions=("Confirm this address", self.service.url),
                  missing=("Download and verify",))
        self.click("Connect")

    def browse(self, stage, version):
        self.connect(stage)
        label = f"Choose v{version}"
        terms = [registry.APP, "listings are unverified", f"Listed version {version}"]
        if version == 2:
            terms.append("Installed version 1")
        self.read(stage + "-listing", label, "Refresh catalog", conditions=terms,
                  missing=("Trust and install", "Trust and update"))
        if version == 2:
            self.order([2, 1])
            self.click("Show updates")
            self.read(stage + "-updates", label, "All releases", conditions=terms,
                      missing=("Choose v1", "Trust and update", "Download and verify"))
        self.click(label)
        self.read(stage + "-selected", "Choose public key", "Back",
                  conditions=(registry.APP, "Unverified listing", f"Listed version {version}"),
                  missing=("Download and verify",))

    def choose_key(self, stage, *, wrong=False):
        self.pick("Choose public key", manager.KEY_PICKER, self.files / "other.pub" if wrong else self.keys)
        self.read(stage + "-key", "Download and verify", conditions=("Public key selected",))

    def review_release(self, stage, version, *, cancel=False):
        self.click("Download and verify")
        action = "Trust and install" if version == 1 else "Trust and update"
        terms = ["Signature verified", registry.APP, f"Version {version}", "storage app",
                 "Downloaded from", self.service.url]
        if version == 2:
            terms.append("replaces version 1")
        self.read(stage + "-review", "Cancel", action, conditions=terms)
        fingerprint(self.screen.image, self.publisher, self.env)
        self.record("trusted-fingerprint", version=version, sha256=self.publisher)
        if cancel:
            self.click("Cancel")
            self.read(stage + "-cancel", "Browse registry", conditions=("No installed apps",))
            self.state(0)
            return
        self.click(action)
        self.read(stage + "-installed", "Open", "Manage", "Browse registry", conditions=("Awaiting first launch",))
        self.state(version, trial=True, previous=1 if version == 2 else None)

    def preview(self):
        self.read("library", "Install or update", "Browse registry", conditions=("No installed apps",))
        self.state(0)
        self.browse("preview", 1)
        self.choose_key("wrong", wrong=True)
        self.click("Download and verify")
        self.read("wrong-rejected", "Choose public key", conditions=("verification failed",),
                  missing=("Trust and install",))
        self.state(0)
        self.choose_key("preview")
        self.review_release("preview", 1, cancel=True)
        self.browse("first", 1)
        self.choose_key("first")
        self.review_release("first", 1)
        self.open("first", 1, edit=manager.FIRST)
        self.service.publish(2)
        self.versions[2] = self.fetch("verify", "--package", self.archive(2), "--public", self.keys)
        require(self.versions[2] == self.service.receipts[2], "Unexpected update")
        self.browse("interrupted", 2)
        self.choose_key("interrupted")
        # Emulate an authorised reader keeping a copy. Never log the
        # invitation or leave it in the recipient's application profile.
        with self.access.open("rb") as source:
            fd = os.open(self.expired, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
            with os.fdopen(fd, "wb") as target:
                shutil.copyfileobj(source, target)

    def offline(self):
        require(not self.access.exists(), "Expired invitation was not removed")
        self.click("Download and verify")
        self.read("offline", "Back", conditions=("Registry unavailable",), missing=("Trust and update",))
        self.state(1)
        self.click("Back")
        self.read("offline-list", "Back", "Choose v2")
        self.click("Back")
        self.read("offline-library", "Open", "Browse registry")
        self.open("offline", 1, note=manager.FIRST)
        self.record("offline-preserved", version=1)

    def order(self, versions):
        positions = self.screen.positions
        labels = [words(f"Choose v{version}") for version in versions]
        require({label for label in positions if label.startswith("choose v ")} == set(labels),
                "Unexpected release choices on the current page")
        rows = [positions[label] for label in labels]
        require(all(len(points) == 1 for points in rows), "Expected one choice per release")
        ys = [points[0][1] for points in rows]
        require(all(a < b for a, b in zip(ys, ys[1:])), "Releases were not ordered newest first")
        self.record("visible-order", versions=versions)

    def latest(self, stage):
        self.read(stage, "Next", "Back", "Choose v10", "Choose v9",
                  conditions=("Installed version 2",), missing=("Previous", "Choose v1"))
        scrolled = words("Choose v2") not in self.screen.positions
        if scrolled:
            scroll_actions(self.window)
            self.read(stage + "-lower", "Choose v10", "Choose v9", "Choose v2", missing=("Choose v1",))
        self.order([10, 9, 2])
        if scrolled:
            scroll_actions(self.window, up=True)
            self.read(stage + "-top", "Next", "Back", "Choose v10")

    def updates(self, stage):
        self.read(stage, "Choose v10", "Choose v9", "All releases",
                  conditions=("Installed version 2", "listings are unverified"),
                  missing=("Choose v2", "Choose v1", "Next", "Previous"))
        self.order([10, 9])

    def older(self, stage):
        self.read(stage, "Previous", "Choose v1", "Refresh catalog", "Show updates",
                  conditions=("Listed version 1", "Installed version 2"),
                  missing=("Next", "All releases", "Choose v2", "Choose v9", "Choose v10"))
        self.order([1])

    def denied(self, stage):
        self.read(stage, "Back", "Choose access file", "Connect", conditions=("HTTP 401",),
                  missing=("Refresh catalog", "Show updates", "All releases", "Previous", "Next",
                           "Choose v1", "Choose v2", "Choose v9", "Choose v10"))

    def review_pages(self, server):
        for version in (9, 10):
            self.service.publish(version)
        self.connect("pages")
        self.latest("latest")
        self.click("Next")
        self.older("older")
        # Cancellation must restore the same page before the listener resumes.
        with suspended(server):
            self.click("Refresh catalog")
            self.read("refresh-pending", "Cancel", conditions=("Getting the app list",),
                      missing=("Refresh catalog", "Previous", "Next",
                               "Choose v1", "Choose v2", "Choose v9", "Choose v10"))
            self.click("Cancel")
            self.older("refresh-cancelled")
        self.state(2, previous=1)
        self.click("Refresh catalog")
        self.latest("refresh-retried")
        self.click("Next")
        self.older("older-retried")
        self.click("Show updates")
        self.updates("updates")
        self.click("Choose v9")
        self.read("candidate", "Choose public key", "Back", conditions=("Listed version 9",),
                  missing=("Download and verify",))
        self.click("Back")
        self.updates("updates-again")
        self.click("All releases")
        self.latest("restored")
        self.click("Next")
        self.older("older-restored")
        self.click("Choose v1")
        self.read("older-selected", "Choose public key", conditions=("Listed version 1",),
                  missing=("Download and verify",))
        self.choose_key("older")
        self.click("Download and verify")
        self.read("downgrade-blocked", "Back", conditions=("older release",),
                  missing=("Trust and update", "Trust and install"))
        self.state(2, previous=1)
        self.click("Back")
        self.older("older-again")
        self.click("Previous")
        self.latest("latest-again")

    def finish(self):
        with self.service.serving(access=self.access, same_address=True) as server:
            try:
                self.connect("expired", expired=True)
                self.denied("expired-rejected")
                self.state(1)
            finally:
                self.expired.unlink()
            self.click("Back")
            self.read("fresh", "Browse registry", "Open")
            self.browse("updated", 2)
            self.choose_key("updated")
            with suspended(server):
                self.click("Download and verify")
                self.read("in-flight", "Cancel", conditions=("Downloading and checking",),
                          missing=("Trust and update",))
                self.click("Cancel")
                self.read("cancelled-download", "Back", "Download and verify", conditions=("Listed version 2",),
                          missing=("Trust and update",))
            self.state(1)
            self.review_release("updated", 2)
        self.open("updated", 2, note=manager.FIRST, edit=manager.SECOND, previous=1)
        with self.service.serving(access=self.access) as server:
            self.review_pages(server)
        # A completed denial retires the old rows, unlike a cancelled refresh.
        with self.service.serving(access=self.access, same_address=True):
            self.click("Refresh catalog")
            self.denied("refresh-denied")
            self.state(2, previous=1)
            self.click("Back")
            self.read("refresh-library", "Browse registry", "Open")
            self.connect("reconnected")
            self.latest("reconnected-latest")
            self.click("Back")
            self.read("verified-library", "Open", "Manage", "Browse registry")
        self.change("rollback", "Restore previous version", "Restore version", "Previous version restored")
        self.state(1)
        self.open("rolled-back", 1, note=manager.SECOND)
        self.change("delete", "Uninstall and delete data", "cannot undo", "deleted private app data")
        self.state(None)
        require(not list(self.files.glob("*.cavetto")), "Unexpected package in consumer directory")


def run(args, work, root):
    executable = args.desktop.resolve(strict=True)
    project = Publisher(args, work, "linux-registry", ["bin/cavetto-dev"], report={
        "desktop_sha256": sha256(executable), "display": "Linux Xvfb", "chooser": "XDG GTK",
    })
    service = registry.Distribution(project, executable, project.env)
    service.initialize()
    files = root / "recipient"
    files.mkdir(mode=0o700)
    shutil.copyfile(service.reader / "trusted.pub", files / "publisher.pub")
    service.cli(service.publisher, "package", "keygen", "--secret", "other.pk8", "--public", "other.pub")
    shutil.copyfile(service.publisher / "other.pub", files / "other.pub")
    with portal_desktop(root, control_env(), args.portal_prefix.resolve(strict=True)) as env:
        with ExitStack() as first:
            first.enter_context(service.serving(access=files / "desktop.access"))
            service.publish(1)
            user = Recipient(service, files, env)
            with user.session("discovery-"):
                user.preview()
                # The user has chosen a release and key. End the real
                # listener before the explicit Download action.
                first.close()
                user.offline()
        # A fresh process and a fresh service prove the invitation and
        # registry session are independent of local data and app identity.
        with user.session("retry-"):
            user.read("library", "Browse registry", "Open")
            user.finish()
    project.record("complete", desktop_exit=0, app_removed=True, private_data_removed=True)


if __name__ == "__main__":
    window_check(__doc__, run)
