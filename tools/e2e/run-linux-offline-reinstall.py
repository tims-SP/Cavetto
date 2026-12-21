#!/usr/bin/env python3
"""Retain a signed Notes draft across a GUI uninstall and offline reinstall.

Reuse the repository's synthetic ecosystem download without building or signing.
Only the disposable loopback registry receives an upload. The CLI verifies the
archive, saves a second recipient copy and observes state. All installation,
editing and removal happen in the desktop, on a private GTK/X11 session.
"""

import argparse
from contextlib import ExitStack, contextmanager
from hashlib import sha256 as digest
from importlib import import_module
import json
from pathlib import Path
import shutil
import tempfile

from dev_credentials import control_env
from manager_x11 import portal_desktop
from project_sdk import NotesProject, require, sha256

ecosystem = import_module("run-ecosystem")
registry = ecosystem.registry
manager = ecosystem.manager
linux = import_module("run-linux-registry")
FIXTURE = Path(__file__).resolve().parents[2] / "docs/evidence/rune-linux-2026-12-20/ecosystem-signed"
VERSIONS = (1, 3)  # v2 is a deliberately failed trial.


def fixture(root):
    report = json.loads((root / "summary.json").read_text())
    events = report["events"]
    ecosystem.verify_handoff(events)
    publisher, releases = ecosystem.published_releases(events)
    downloads = root / "downloads"
    expected_files = {f"Journal {v}.cavetto": releases[v] for v in VERSIONS}
    expected_files["publisher.pub"] = publisher
    for name, expected in expected_files.items():
        path = downloads / name
        require(not downloads.is_symlink() and not path.is_symlink() and path.is_file()
                and sha256(path) == expected, "Unexpected ecosystem fixture: " + name)
    return publisher, {v: releases[v] for v in VERSIONS}, report


class Replay:
    """Use the existing recorder and release provenance without creating an SDK project."""
    target = "offline-reinstall"
    record = NotesProject.record

    def __init__(self, args, temp):
        self.temp = temp
        self.source = args.ecosystem / "summary.json"
        self.output = args.out.resolve()
        self.cli = (args.dev_home / "bin/cavetto-dev").resolve(strict=True)
        self.report = {"target": self.target, "events": [], "cli_sha256": sha256(self.cli)}


class Recipient(linux.Recipient):
    # Observe and reselect only the received copy, never the operator's original.
    archive = manager.Manager.archive


@contextmanager
def receive(service, files, publisher, signed):
    source = service.project.source.parent / "downloads"
    for actor in (service.server, service.reader):
        shutil.copyfile(source / "publisher.pub", actor / "trusted.pub")
    for actor in (service.reader, service.publisher):
        service.cli(actor, "registry", "token", "--out", "registry.token")
    key = source / "publisher.pub"
    with service.serving(access=files / "desktop.access") as server:
        for version, expected in signed.items():
            package = source / f"Journal {version}.cavetto"
            info = service.cli(service.publisher, "package", "verify", "--package", package, "--public", key)
            require(info["id"] == registry.APP and info["version"] == version and info["digest"] == expected
                    and info["publisher"] == publisher and info["capabilities"] == ["storage.app"],
                    "Wrong signed sample")
            receipt = service.remote(service.publisher, "publish", "--package", package, "--public", key)
            require(receipt == info, "Loopback registry changed the release")
            received = service.remote(service.reader, "download", "--id", registry.APP, "--version", str(version),
                                      "--public", "trusted.pub", "--out", f"copy-{version}.cavetto")
            require(received == receipt, "Wrong download receipt")
            service.receipts[version] = received
        manager.stage_downloads(service, files, VERSIONS)
        saved = service.project.output / "downloads"
        saved.mkdir(mode=0o700)
        manager.stage_downloads(service, saved, VERSIONS)
        service.project.record("received", publisher=publisher, signed_sha256=signed)
        yield server


def desktop_install(user):
    user.versions[3] = user.fetch("verify", "--package", user.archive(3), "--public", user.keys)
    require(user.versions[3] == user.service.receipts[3], "Wrong update receipt")
    with user.session("online-"):
        user.read("library", "Browse registry", conditions=("No installed apps",))
        user.state(0)
        user.browse("first", 1)
        user.choose_key("first")
        user.review_release("first", 1)
        user.open("first", 1, edit=manager.FIRST)
        user.review("update", 3, previous=1)
        user.open("updated", 3, note=manager.FIRST, edit=manager.SECOND, previous=1)


def offline(user, signed):
    with user.session("offline-"):
        user.read("library", "Open", "Manage", conditions=("Enabled",))
        user.open("before", 3, note=manager.SECOND, previous=1)
        user.change("keep", "Uninstall and keep data", "kept for the same publisher", "Uninstalled")
        user.state(None, retained=True)
    with user.session("reinstall-"):
        user.read("library", "Install or update", "Manage", missing=("Open",))
        user.state(None, retained=True)
        require(sha256(user.archive(3)) == signed[3] and sha256(user.keys) == user.publisher,
                "Offline files changed")
        user.review("reinstall", 3, retained=True)
        user.open("restored", 3, note=manager.SECOND)
    user.record("offline-reinstalled", id=registry.APP, version=3, signed_sha256=signed[3],
                draft_sha256=digest(manager.SECOND.encode()).hexdigest(), desktop_restarts=2)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ecosystem", type=Path, default=FIXTURE, help="Existing run-ecosystem.py output")
    parser.add_argument("--dev-home", type=Path)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--desktop", type=Path)
    parser.add_argument("--portal-prefix", type=Path, default=Path("/usr"))
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check-fixture", action="store_true", help="Check archived receipts and hashes only")
    mode.add_argument("--registry-only", action="store_true", help="Check loopback download and shutdown only")
    args = parser.parse_args()
    args.ecosystem = args.ecosystem.resolve(strict=True)
    publisher, signed, report = fixture(args.ecosystem)
    if args.check_fixture:
        print(json.dumps(dict(check="archived-receipts-and-hashes", publisher=publisher, signed_sha256=signed)))
        return
    if not args.dev_home or not args.out or not (args.registry_only or args.desktop):
        parser.error("Provide --dev-home, --out and either --desktop or --registry-only")
    desktop = None if args.registry_only else args.desktop.resolve(strict=True)
    if desktop:
        require(sha256(desktop) == report["desktop_sha256"], "Desktop differs from ecosystem run")
        require(sha256(args.dev_home / "bin/cavetto-dev") == report["versions"]["bin/cavetto-dev"],
                "CLI differs from ecosystem run")
    args.out.mkdir(parents=True, exist_ok=False, mode=0o700)
    with tempfile.TemporaryDirectory(prefix="cavetto-offline-") as scratch, ExitStack() as stack:
        root = Path(scratch)
        project = Replay(args, root)
        files = root / "recipient"
        files.mkdir(mode=0o700)
        service = registry.Distribution(project, desktop, dict(control_env(), HOME=str(root)))
        if desktop:
            project.report["desktop_sha256"] = sha256(desktop)
            env = stack.enter_context(portal_desktop(root, control_env(), args.portal_prefix.resolve()))
        with receive(service, files, publisher, signed) as server:
            if desktop:
                user = Recipient(service, files, env)
                desktop_install(user)
        require(server.returncode == 0 and not (files / "desktop.access").exists(), "Registry still active")
        project.record("registry-closed", exit=server.returncode, invitation_removed=True)
        if desktop:
            offline(user, signed)


if __name__ == "__main__":
    main()
