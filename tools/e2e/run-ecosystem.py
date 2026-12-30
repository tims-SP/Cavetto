#!/usr/bin/env python3
"""Take one external SDK project through two live hosts and signed distribution.

Run on Linux with the prerequisites of run-web-project.py, run-native-project.py,
run-registry.py and run-linux-manager.py. No production keys, deployed servers
or prepared profiles.
"""

import argparse
from datetime import datetime, timezone
from importlib import import_module
import json
from pathlib import Path
import re
import tempfile

from dev_credentials import control_env
from manager_publisher import package
from manager_x11 import portal_services
from project_sdk import engine_version, project_artifact, require, sha256, until
from project_x11 import desktop

NativeNotes = import_module("run-native-project").NativeNotes
registry = import_module("run-registry")
manager = import_module("run-linux-manager")


def changed_template(source):
    """One developer edit, including a user-visible change and a validation rule."""
    for old, new in (
        ('description="Save a short note on this device."', 'description={"Notebook release " + app.version}'),
        ('function save() {', '''function save() {
    if (!text().trim()) {
      setStatus("Enter a note");
      return;
    }'''),
        ('"Saved"', '"Saved locally"'),
        ('"Restored"', '"Restored locally"'),
    ):
        require(source.count(old) == 1, "unexpected SDK notes scaffold: " + old)
        source = source.replace(old, new)
    return source


def artifact(project, profile):
    return project_artifact(project, profile, registry.APP)


def shared_revision(native, web):
    build = artifact(native, "debug")
    for project in (web, native):
        project.check_capabilities(["storage.app"])
        require(project.check_map("save-note", reverse=True) == build["revision"],
                project.target + " did not load the same revision")
    require(artifact(web, "debug") == build, "bundle changed during host comparison")
    native.record("shared-revision", engine=engine_version(native.report["events"], paired=True), **build)
    return build


def develop(native, web):
    browser_note = "Browser 42 笔记"
    linux_note = "Desktop 73"
    original = native.source.read_text()
    with web.start(True):
        web.status("No saved note")
        web.pointer("note-input")
        web.page.keyboard.insert_text(browser_note)
        web.expect_value(browser_note)
        web.pointer("save-note")
        web.status("Saved")
        with native.start("linux", scale=1, watch=True):
            native.status("No saved note")
            require(native.ready != web.ready and web.ready.is_file(), "development descriptors collided")
            before = shared_revision(native, web)
            idle = {host: host.watch_result("idle", revision=before["revision"]) for host in (native, web)}
            generation = web.state()["generation"]
            native.source.write_text(original + "\nconst broken: = ;\n")
            failed = {host: host.watch_result("build_failed", after=cursor, revision=before["revision"])
                      for host, cursor in idle.items()}
            require(sha256(native.bundle) == before["bundle_sha256"], "failed build replaced shared code")
            require(web.state()["generation"] == generation, "invalid code reached the Worker")
            native.status("No saved note")
            web.expect_value(browser_note)
            web.status("Saved")
            web.check_watch_feedback("build")
            native.record("both-builds-rejected", visible_warning=True)
            web.check_inspector_source(before["revision"], keep_open=True)
            native.source.write_text(changed_template(original))
            web.next_generation(generation, inspect_reload=True)
            web.check_watch_feedback()
            web.status("Restored locally")
            web.expect_value(browser_note)
            expected = artifact(native, "debug")["revision"]
            for host, cursor in failed.items():
                host.watch_result("reloaded", after=cursor, revision=expected)
            native.record("reloaded", **native.engine_observation())
            after = shared_revision(native, web)
            require(after["revision"] != before["revision"], "change had no effect")
            native.click("save-note")
            native.status("Enter a note")
            native.click("note-input")
            native.focus("note-input")
            native.window.type(linux_note)
            native.value(linux_note)
            native.click("save-note")
            native.status("Saved locally")
            native.window.screenshot(native.output / "linux-saved.png")
            web.pointer("note-input")
            web.page.keyboard.press("Control+a")
            web.page.keyboard.press("Backspace")
            web.expect_value("")
            web.pointer("save-note")
            web.status("Enter a note")
            web.page.screenshot(path=web.output / "web-validation.png")
            native.record("validated-both", saved_in_native=True)
        require(web.ready.is_file(), "Linux shutdown stopped Web Preview")
        # A fast run can reach the button while the last save still owns the
        # short controller lease. Wait for its actual expiry before changing owners.
        expiry = web.control("status")["session"].get("lease_expires_at")
        if expiry:
            deadline = datetime.fromisoformat(expiry.replace("Z", "+00:00"))
            until(lambda: datetime.now(timezone.utc) > deadline, "watcher lease expiry", timeout=8)
        web.reload_button()
        web.status("Restored locally")
        web.expect_value(browser_note)
        web.page.screenshot(path=web.output / "web-restored.png")
    with native.start("linux-reopened", scale=1, watch=False):
        native.status("Restored locally")
        native.value(linux_note)
        require(artifact(native, "debug") == after, "Linux restart changed the project")
        native.record("isolated-storage", web_restart="HUD reload", native_restart="new process")
    return after


def published_releases(events):
    def publication(event):
        return [item for item in events if item["target"] == "registry" and item["event"] == event]

    def digest(value):
        require(isinstance(value, str) and re.fullmatch(r"[0-9a-f]{64}", value), "invalid digest")
        return value

    publishers = publication("provisioned")
    require(len(publishers) == 1, "missing or ambiguous publisher")
    key = digest(publishers[0]["publisher"])
    releases = publication("published")
    require(all(type(r["version"]) is int for r in releases)
            and [item["version"] for item in releases] == [1, 2, 3], "wrong release sequence")
    signed = {item["version"]: digest(item["signed_sha256"]) for item in releases}
    require(len(set(signed.values())) == 3, "duplicate signed artifact")
    return key, signed


def verify_downloads(files, events, cli, *, archived=False):
    """Verify archived downloads without installing or executing the sample applications."""
    publisher, signed = published_releases(events)
    key = files / "publisher.pub"
    archives = {version: files / f"Journal {version}.cavetto" for version in signed}
    expected = {key, *archives.values()}
    require(not files.is_symlink() and files.is_dir() and set(files.iterdir()) == expected
            and all(not path.is_symlink() and path.is_file() for path in expected), "unexpected download files")
    require(sha256(key) == publisher, "publisher fingerprint mismatch")
    rejected = [e for e in events if e["target"] == "registry" and e["event"] == "downgrade-rejected"]
    require(len(rejected) == 1, "missing or ambiguous downgrade")
    registry.check_downgrade(rejected[0], publisher, archived=archived)
    for version, archive in archives.items():
        require(sha256(archive) == signed[version], "download digest mismatch")
        info = package(cli, files, control_env(), "verify", "--package", archive, "--public", key)
        require(info["id"] == registry.APP and info.get("name") == "Cavetto 笔记" and info["version"] == version
                and info["publisher"] == publisher and info["digest"] == signed[version]
                and info["capabilities"] == ["storage.app"],
                "signed download differs from publication")


def verify_recipients(events, *, reinstalled=False):
    """Correlate the GUI selections (including restarts) with this publisher."""
    def desktop_events(event):
        return [item for item in events if item["target"] == "registry-manager" and item["event"] == event]

    key, signed = published_releases(events)
    verified = desktop_events("verified")
    require(len(verified) == 1 and verified[0]["publisher_sha256"] == key, "unexpected desktop publisher")
    expected = [(v, signed[v]) for v in (1, 3)]
    require([(r["version"], r["signed_sha256"]) for r in desktop_events("download-verified")] == expected,
            "download differs from publication")
    reviews = [1, 3] + ([3, 3] if reinstalled else [])
    require([(r["version"], r["sha256"]) for r in desktop_events("trusted-fingerprint")] == [(v, key) for v in reviews],
            "publisher changed during review")
    opened = [(r["id"], r["version"], r["digest"]) for r in desktop_events("opened-selection")]
    versions = [1, 1, 3, 3] + ([3, 3] if reinstalled else [])
    require(opened == [(registry.APP, v, signed[v]) for v in versions], "wrong app opened or restored")
    checks = desktop_events("reinstall-checked")
    require(len(checks) == (2 if reinstalled else 0), "missing or unexpected reinstall receipt")
    for session, check in enumerate(checks, 4):
        name = f"recipient-{session}-reinstalled-opened.png"
        frames = [e["sha256"] for e in desktop_events("frame") if e["image"] == name]
        require(check["retained"] is (session == 4) and check["version"] == 3 and check["digest"] == signed[3]
                and check["image"] == name and frames == [check["sha256"]]
                and re.fullmatch(r"[0-9a-f]{64}", check["sha256"]), "wrong reinstalled note or frame")
    if checks:
        require(checks[0]["sha256"] != checks[1]["sha256"], "retained and empty screens are identical")
    require([r["version"] for r in desktop_events("saved")] == [1, 3], "missing edit")
    require([(r["session"], r["exit"]) for r in desktop_events("desktop-closed")]
            == [(f"recipient-{n}", 0) for n in range(1, 6 if reinstalled else 4)], "desktop exit missing or abnormal")
    removed = desktop_events("downloaded-app-complete")
    require(len(removed) == 1 and removed[0]["app_removed"] is True and removed[0]["private_data_removed"] is True,
            "incomplete removal")


def verify_reinstall_frames(root, events):
    """Verify recorded bytes locally, without following paths supplied by a receipt."""
    for trial in (e for e in events if e["event"] == "trial-timeout"):
        frame = root / "blank-trial.png"
        require(not frame.is_symlink() and frame.is_file() and sha256(frame) == trial["screenshot_sha256"],
                "missing or changed blank trial capture")
    checks = [e for e in events if e["event"] == "reinstall-checked" and e["target"] == "registry-manager"]
    for session, check in enumerate(checks, 4):
        frame = root / f"recipient-{session}-reinstalled-opened.png"
        require(frame.name == check["image"] and not frame.is_symlink() and frame.is_file()
                and sha256(frame) == check["sha256"], "missing or changed reinstall capture")


def verify_handoff(events, *, require_reinstall=False):
    """Check the order across CLI recovery, desktop restarts and the final receipt."""
    reinstalled = bool(events and events[-1].get("desktop_reinstalled") is True)
    require(reinstalled or not require_reinstall, "missing desktop reinstall proof")
    verify_recipients(events, reinstalled=reinstalled)
    cli = ["first-release", "provisioned", "published", "installed", "closed", "closed", "launch-rejected",
           "published", "installed", "launch-rejected", "closed",
           "published", "installed", "closed", "closed", "launch-rejected",
           "closed", "closed", "trial-timeout", "launch-rejected", "closed", "parallel", "closed",
           "downgrade-rejected", "installed", "closed", "deleted", "installed", "closed", "deleted", "complete"]
    gui = ["verified", "download-verified", "download-verified",
           "trusted-fingerprint", "opened-selection", "saved", "desktop-closed",
           "opened-selection", "trusted-fingerprint", "opened-selection", "saved", "desktop-closed",
           "opened-selection", "desktop-closed"]
    if reinstalled:
        gui.extend(["trusted-fingerprint", "opened-selection", "reinstall-checked", "desktop-closed"] * 2)
    gui.append("downloaded-app-complete")
    phases = [("native", ["shared-revision"] * 2), ("registry", cli), ("registry-manager", gui),
              ("registry", ["ecosystem-complete"])]
    expected = [(target, name) for target, names in phases for name in names]
    names = {name for _, name in expected} | {"trial-user-close"}
    # Exclude the developer hosts' own closes. Both signed apps must remain in the timeline.
    steps = [e for e in events if e["event"] in names
             and not (e["event"] == "closed" and e["target"] in ("native", "web") and "app_id" not in e)]
    require([(e["target"], e["event"]) for e in steps] == expected and events[-1] is steps[-1],
            "invalid ecosystem event order")
    for step in steps:
        for field in ("version", "highest", "previous", "exit", "restarts", "last_release"):
            if step.get(field) is not None:
                require(type(step[field]) is int, "expected integer " + field)
    installs = [(e["version"], e["previous"]) for e in steps if e["event"] == "installed"]
    require(installs == [(1, None), (2, 1), (3, 1), (3, None), (3, None)], "unexpected installation history")
    notes, journal = registry.APP, registry.JOURNAL
    closed = [(e.get("app_id"), e.get("version"), e.get("highest"), e["previous"])
              for e in steps if e["event"] == "closed"]
    require(closed == [(notes, 1, 1, None), (notes, 1, 1, None), (notes, 1, 2, None),
                       (notes, 3, 3, 1), (notes, 3, 3, 1),
                       (journal, 4, 4, None), (journal, 4, 4, None), (journal, 4, 5, None),
                       (notes, 1, 3, None), (notes, 3, 3, None), (notes, 3, 3, None)],
            "unexpected recovery or rollback")
    trial = next(e for e in steps if e["event"] == "trial-timeout")
    elapsed, capture = trial.get("elapsed_s"), trial.get("screenshot_sha256")
    require(trial.get("app_id") == journal and type(elapsed) in (int, float) and 30 <= elapsed < float("inf")
            and isinstance(capture, str) and re.fullmatch(r"[0-9a-f]{64}", capture), "invalid blank trial timeout")
    parallel = next(e for e in steps if e["event"] == "parallel")
    require(parallel.get("primary") == notes and parallel.get("removed") == journal,
            "unexpected parallel installation")
    cli_end = next(e for e in steps if e["event"] == "complete")
    require(cli_end["last_release"] == 3 and cli_end["uninstalled"] is True and steps[-2]["restarts"] == (4 if reinstalled else 2),
            "incomplete CLI removal or desktop restarts")
    builds = [e for e in events if e["event"] == "shared-revision"]
    release = next(e for e in events if e["event"] == "first-release")
    published = [e for e in events if e["event"] == "published"]
    reasons = [(e.get("app_id"), e.get("reason")) for e in steps if e["event"] == "launch-rejected"]
    require(all(e["failing_trial"] is (e["version"] == 2) for e in published)
            and reasons == [(notes, "disabled"), (notes, registry.TRIAL_FAILURE), (notes, "application busy"),
                            (journal, "No usable frame")],
            "missing staged write rejection or wrong trial")
    first, end = published[0], events[-1]
    require(all(builds[-1][k] == release[k] == first[k] for k in ("source_sha256", "config_sha256"))
            and release["bundle_sha256"] == first["release_sha256"], "changed first release")
    require(end["first_signed_sha256"] == first["signed_sha256"] and end["debug_revision"] == builds[-1]["revision"]
            and end["recipients"] == ["cli", "desktop"], "inconsistent final receipt")


def deliver(project, executable, build, portal_prefix):
    project.target = "registry"
    project.run(["npm", "run", "typecheck"])
    project.run(["npm", "run", "build"])
    release = artifact(project, "release")
    for key in ("source_sha256", "config_sha256"):
        require(release[key] == build[key], "release inputs differ from preview: " + key)
    project.record("first-release", **release)
    distribution = registry.Distribution(project, executable, project.env)
    distribution.exercise()
    first = [item for item in project.report["events"] if item["event"] == "published" and item["version"] == 1]
    require(len(first) == 1 and first[0]["release_sha256"] == release["bundle_sha256"]
            and all(first[0][key] == build[key] for key in ("source_sha256", "config_sha256")),
            "published v1 changed after verification")
    files = project.output / "downloads"
    files.mkdir(mode=0o700)
    manager.stage_downloads(distribution, files, (1, 2, 3))
    verify_downloads(files, project.report["events"], project.cli)
    manager.install_downloads(distribution, portal_prefix)
    captures = {name: sha256(project.output / (name + ".png")) for name in
                ("linux", "linux-saved", "linux-reopened", "web-build-failed", "web-validation", "web-restored")}
    receipt = dict(debug_revision=build["revision"], first_signed_sha256=first[0]["signed_sha256"],
                   recipients=["cli", "desktop"], developer_captures=captures, desktop_reinstalled=True)
    verify_handoff([*project.report["events"], dict(event="ecosystem-complete", target=project.target, **receipt)],
                   require_reinstall=True)
    verify_reinstall_frames(project.output, project.report["events"])
    project.record("ecosystem-complete", **receipt)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ("dev-home", "out"):
        parser.add_argument("--" + flag, type=Path, required=True)
    parser.add_argument("--sdk", type=Path)
    parser.add_argument("--desktop", type=Path)
    parser.add_argument("--verify-only", action="store_true", help="Recheck signed downloads and recipient receipts in --out")
    parser.add_argument("--executable", help="installed Chromium executable")
    parser.add_argument("--portal-prefix", type=Path, default=Path("/usr"),
                        help="installation prefix of the XDG portal and GTK backend")
    parser.add_argument("--offline", action="store_true", help="require cached npm packages")
    parser.set_defaults(ime=False)
    args = parser.parse_args()
    if args.verify_only:
        root = args.out.resolve(strict=True)
        events = json.loads((root / "summary.json").read_text())["events"]
        verify_handoff(events)
        verify_reinstall_frames(root, events)
        verify_downloads(root / "downloads", events, args.dev_home.resolve(strict=True) / "bin/cavetto-dev", archived=True)
        print("Verified three signed downloads, downgrade rejection and desktop receipts")
        return
    if not args.sdk or not args.desktop:
        parser.error("--sdk and --desktop are required to run the application")
    portal_services(args.portal_prefix.resolve())
    # Unit checks on input provenance do not require a browser installation.
    from playwright.sync_api import sync_playwright
    web_notes = import_module("run-web-project").Project

    args.out.mkdir(parents=True, exist_ok=False)
    executable = args.desktop.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="cavetto-ecosystem-") as scratch:
        temp = Path(scratch)
        project = NativeNotes(args, temp)
        project.report["desktop_sha256"] = sha256(executable)
        with desktop(temp, project.env) as env:
            project.env = env
            with sync_playwright() as playwright:
                browser = playwright.chromium.launch(executable_path=args.executable)
                try:
                    web = web_notes(args, temp, browser, existing=project)
                    build = develop(project, web)
                finally:
                    browser.close()
            deliver(project, executable, build, args.portal_prefix)


if __name__ == "__main__":
    main()
