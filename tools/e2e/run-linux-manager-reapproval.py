#!/usr/bin/env python3
"""Check signed-app notification consent after rollback in both Linux Manager update flows.

Requires the run-linux-registry.py prerequisites plus dunst on the isolated X11
session. Only the signed sample declares notifications. No notification is sent.
"""
import hashlib
from importlib import import_module
import json
import shutil
import subprocess

from dev_credentials import control_env
from manager_publisher import Publisher, window_check
from manager_x11 import fingerprint, portal_desktop, running
from project_sdk import require, sha256
from project_x11 import desktop_env


discovery = import_module("run-linux-registry")
manager, registry = discovery.manager, discovery.registry


class Reapproval(discovery.Recipient):
    # Use the same independently pinned bytes for both routes. The local copies
    # leave the chooser directory before the registry session starts.
    archive = manager.Manager.archive

    def expected_capabilities(self, version):
        return ["storage.app"] + (["notifications"] if version == 2 else [])

    def decision(self, stage, expected):
        # Read only the disposable profile. Keep IDs and raw grant data out of the report.
        base = self.profile / "installed-apps"
        identity = hashlib.sha256(self.app_id.encode()).hexdigest()
        sandbox = base / "sandboxes" / identity
        record = (base / "system/installs" / identity / "record.json").read_bytes()
        require((sandbox / "grant-owner").read_text() == json.loads(record)["installation"],
                "Wrong grant owner")
        grants = (sandbox / "grants.json").read_bytes()
        permission = json.loads(grants)["grants"]["notifications"]
        require(permission["capability_id"] == "notifications" and permission["state"] == expected,
                f"Unexpected notification permission at {stage}")
        self.record("notification-policy", stage=self.prefix + stage, state=expected)
        return record, grants

    def notifications(self, stage, *, approve):
        self.click("Manage")
        self.read(stage + "-settings", "Notifications", "Back")
        self.click("Notifications")
        self.read(stage + "-permission", "Allow notifications", "Cancel",
                  conditions=("send desktop notifications",), missing=("Block notifications",))
        if approve:
            self.click("Allow notifications")
            self.read(stage + "-granted", "Open", "Manage", conditions=("Notifications allowed",))
            self.decision(stage, "granted")
        else:
            self.click("Cancel")
            self.read(stage + "-declined", "Notifications", "Back", conditions=("No permission changes",))
            self.click("Back")
            self.read(stage + "-library", "Open", "Manage")
            self.decision(stage, "denied")

    def retry(self, *, download):
        self.change("rollback", "Restore previous version", "Restore version", "Previous version restored")
        self.state(1)
        self.open("rollback", 1, note=manager.FIRST)
        self.click("Manage")
        self.read("no-request", "Back", "Storage access", missing=("Notifications",))
        self.click("Back")
        self.read("library", "Install or update", "Browse registry", "Open")
        before = self.decision("rolled-back", "granted")
        for stage in ("cancel", "approve"):
            terms = ["Signature verified", self.app_id, "Version 2", "replaces version 1",
                     "New requests notifications"]
            if download:
                self.browse(stage, 2)
                self.choose_key(stage)
                self.click("Download and verify")
                terms.extend(("Downloaded from", self.service.url))
            else:
                self.offer(stage, 2)
            self.read(stage + "-review", "Trust and update", "Cancel", conditions=terms)
            fingerprint(self.screen.image, self.publisher, self.env)
            self.record("trusted-fingerprint", version=2, sha256=self.publisher, registry=download)
            if stage == "cancel":
                self.click("Cancel")
                self.read("cancelled", "Open", "Manage", "Install or update", "Browse registry")
                self.state(1)
                require(self.decision("cancelled", "granted") == before, "Cancel changed the installation")
                self.open("cancelled", 1, note=manager.FIRST)
        self.click("Trust and update")
        self.read("trial", "Open", "Manage", conditions=("Awaiting first launch",))
        self.state(2, trial=True, previous=1)
        self.decision("before-launch", "denied")
        self.open("updated", 2, note=manager.FIRST, previous=1)
        self.notifications("review-again", approve=False)


def run(args, work, root):
    executable = args.desktop.resolve(strict=True)
    daemon = shutil.which("dunst")
    require(daemon, "Install dunst for the private desktop session")
    project = Publisher(args, work, "manager-reapproval", ["bin/cavetto-dev"],
                        report={"desktop_sha256": sha256(executable), "display": "Linux Xvfb"})
    service = registry.Distribution(project, executable, project.env)
    service.initialize()
    files = root / "recipient"
    files.mkdir(mode=0o700)
    shutil.copyfile(service.reader / "trusted.pub", files / "publisher.pub")
    config = project.root / "cavetto.json"
    with service.serving():
        for version in (1, 2):
            requests = ["storage.app"] if version == 1 else ["storage.app", "notifications"]
            config.write_text(json.dumps({"id": registry.APP, "version": version,
                                          "name": "Field Journal", "permissions": requests}) + "\n")
            service.publish(version)
            source = service.publisher / f"{registry.APP}-{version}.cavetto"
            shutil.copyfile(source, files / f"Journal {version}.cavetto")
    with portal_desktop(root, control_env(), args.portal_prefix.resolve(strict=True)) as env, \
            running([daemon], root, desktop_env(env)) as notifications:
        subprocess.run(["gdbus", "wait", "--session", "--timeout", "15", "org.freedesktop.Notifications"],
                       env=env, timeout=20, check=True, capture_output=True)
        require(notifications.poll() is None, "Private notification service exited")
        user = Reapproval(service, files, env)
        user.versions[2] = user.fetch("verify", "--package", user.archive(2), "--public", user.keys)
        require(user.versions[2] == service.receipts[2]
                and user.versions[2]["capabilities"] == user.expected_capabilities(2),
                "Unverified update or missing notification request")
        with user.session("local-"):
            # Leave the disclosures and confirm row visible at the standard 1x width.
            user.window.resize(820, 900)
            user.read("empty", "Install or update", conditions=("No installed apps",))
            user.review("baseline", 1)
            user.open("first", 1, edit=manager.FIRST)
            user.review("initial-update", 2, previous=1)
            user.open("initial-update", 2, note=manager.FIRST, previous=1)
            user.notifications("initial", approve=True)
            user.retry(download=False)
            user.notifications("explicit-renewal", approve=True)
        for version in (1, 2):
            shutil.move(user.archive(version), service.reader)
        require(not list(files.glob("*.cavetto")), "Local archives still available")
        with service.serving(access=user.access), user.session("registry-"):
            user.window.resize(820, 900)
            user.read("reopened", "Open", "Manage", "Browse registry")
            user.state(2, previous=1)
            user.retry(download=True)
        require(notifications.poll() is None, "Notification service stopped during review")
    project.record("complete", sources=["local", "registry"], restored_without_consent=False)


if __name__ == "__main__":
    window_check(__doc__, run)
