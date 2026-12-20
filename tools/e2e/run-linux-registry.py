#!/usr/bin/env python3
"""Exercise trusted registry discovery and installation through real Linux windows.

Use an unpacked kit, a public SDK tarball and the installed desktop. Requires
the manager's Xvfb, XTEST, GTK portal and OCR dependencies. Signing keys,
registry operator credentials and raw packages stay outside the GUI profile.
"""
import argparse
from contextlib import ExitStack
from importlib import import_module
import json
from pathlib import Path
import shutil
import tempfile

from dev_credentials import control_env
from manager_publisher import Publisher
from manager_x11 import fingerprint, portal_desktop, portal_services
from project_sdk import require, sha256

registry = import_module("run-registry")
manager = import_module("run-linux-manager")
ACCESS_PICKER = "Select access to a local Cavetto registry"


class Recipient(manager.Manager):
    def __init__(self, service, files, env):
        self.service = service
        self.access = files / "desktop.access"
        # The observer can compare the expected digest with the original
        # signed bytes. The desktop only ever receives the invitation and
        # independent public keys via the trusted system chooser.
        super().__init__(service.project, service.desktop, files, env, versions=(1,))
        require(service.receipts[1] == self.versions[1], "Unexpected first release")

    def archive(self, version):
        return self.service.publisher / f"{registry.APP}-{version}.cavetto"

    def browse(self, stage, version):
        self.click("Browse registry")
        self.read(stage + "-access", "Back", "Choose access file", conditions=("Local registry",),
                  missing=("Connect", "Trust and install"))
        if stage == "preview":
            self.pick("Choose access file", ACCESS_PICKER, None)
            self.read("cancelled-picker", "Choose access file", missing=("Connect",))
        self.pick("Choose access file", ACCESS_PICKER, self.access)
        self.read(stage + "-connect", "Connect", conditions=("Confirm this address", self.service.url),
                  missing=("Download and verify",))
        self.click("Connect")
        label = f"Choose v{version}"
        terms = [registry.APP, "listings are unverified", f"Listed version {version}"]
        if version == 2:
            terms.append("Installed version 1")
        self.read(stage + "-listing", label, "Refresh catalog", conditions=terms,
                  missing=("Trust and install", "Trust and update"))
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

    def finish(self):
        with self.service.serving(access=self.access):
            self.browse("updated", 2)
            self.choose_key("updated")
            self.review_release("updated", 2)
        self.open("updated", 2, note=manager.FIRST, edit=manager.SECOND, previous=1)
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("desktop", "dev-home", "sdk", "out"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--portal-prefix", type=Path, default=Path("/usr"))
    parser.add_argument("--offline", action="store_true", help="Use a prefilled npm cache")
    args = parser.parse_args()
    try:
        portal_services(args.portal_prefix.resolve())
        args.out.mkdir(mode=0o700, parents=True, exist_ok=False)
    except AssertionError as error:
        parser.error(str(error))
    except OSError:
        parser.error("Provide a fresh output directory")
    try:
        with tempfile.TemporaryDirectory(prefix="cv-publish-") as work, \
             tempfile.TemporaryDirectory(prefix="cv-recipient-") as root:
            run(args, Path(work), Path(root))
    except Exception as error:
        # Do not emit subprocess command lines, private locations or user input.
        summary = args.out / "summary.json"
        report = json.loads(summary.read_text()) if summary.exists() else {"events": []}
        report["events"].append({"event": "failure", "kind": type(error).__name__})
        summary.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
        raise SystemExit("Registry window check failed. See the last recorded action.") from None


if __name__ == "__main__":
    main()
