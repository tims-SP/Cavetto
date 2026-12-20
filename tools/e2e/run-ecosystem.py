#!/usr/bin/env python3
"""Take one external SDK project through two live hosts and signed distribution.

Run on Linux with the prerequisites of run-web-project.py, run-native-project.py,
run-registry.py and run-linux-manager.py. No production keys, deployed servers
or prepared profiles.
"""

import argparse
from importlib import import_module
import json
from pathlib import Path
import re
import tempfile

from manager_x11 import portal_services
from project_sdk import require, sha256, until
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
    """Match on-disk code to the inputs actually consumed by the public build."""
    bundle = project.bundle if profile == "debug" else project.root / "dist/app.js"
    manifest = json.loads(bundle.with_name(bundle.name + ".manifest.json").read_text())
    fingerprint = sha256(bundle)
    require(manifest["artifact_id"] == registry.APP and manifest["version"] == 1
            and manifest["build_profile"] == profile and manifest["framework"] == "solid"
            and manifest["artifact_digest"] == fingerprint, "wrong notes build")
    inputs = {"src/main.tsx": sha256(project.source), "cavetto.json": sha256(project.root / "cavetto.json")}
    for name, digest in inputs.items():
        entries = [m["digest"] for m in manifest["modules"] if m["module_id"] == name]
        require(entries == [digest], "wrong source or duplicate module: " + name)
    return dict(source_sha256=inputs["src/main.tsx"], config_sha256=inputs["cavetto.json"],
                bundle_sha256=fingerprint, revision=manifest["code_revision"])


def shared_revision(native, web):
    build = artifact(native, "debug")
    for project in (web, native):
        require(project.check_map("save-note", reverse=True) == build["revision"],
                project.target + " did not load the same revision")
    require(artifact(web, "debug") == build, "bundle changed during host comparison")
    native.record("shared-revision", **build)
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
            generation = web.state()["generation"]
            native.source.write_text(original + "\nconst broken: = ;\n")
            for host in (native, web):
                until(lambda: "Debug build failed" in host.log.read_text(), host.target + " TSX diagnostic")
            require(sha256(native.bundle) == before["bundle_sha256"], "failed build replaced shared code")
            require(web.state()["generation"] == generation, "invalid code reached the Worker")
            native.status("No saved note")
            web.expect_value(browser_note)
            web.status("Saved")
            native.record("both-builds-rejected")
            native.source.write_text(changed_template(original))
            web.next_generation(generation)
            web.status("Restored locally")
            web.expect_value(browser_note)
            until(lambda: "Reloaded native application" in native.log.read_text(), "Linux reload")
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


def verify_recipients(events):
    """Correlate the GUI selections (including restarts) with this publisher."""
    def receipts(target, event):
        return [item for item in events if item["target"] == target and item["event"] == event]

    def publication(event):
        return receipts("registry", event)

    def desktop_events(event):
        return receipts("registry-manager", event)

    def digest(value):
        require(isinstance(value, str) and re.fullmatch(r"[0-9a-f]{64}", value), "invalid digest")
        return value

    publishers = publication("provisioned")
    verified = desktop_events("verified")
    require(len(publishers) == len(verified) == 1, "missing or ambiguous publisher")
    key = digest(publishers[0]["publisher"])
    require(verified[0]["publisher_sha256"] == key, "unexpected desktop publisher")
    releases = publication("published")
    require([item["version"] for item in releases] == [1, 2, 3], "wrong release sequence")
    signed = {item["version"]: digest(item["signed_sha256"]) for item in releases}
    require(len(set(signed.values())) == 3, "duplicate signed artifact")
    expected = [(v, signed[v]) for v in (1, 3)]
    require([(r["version"], r["signed_sha256"]) for r in desktop_events("download-verified")] == expected,
            "download differs from publication")
    require([(r["version"], r["sha256"]) for r in desktop_events("trusted-fingerprint")] == [(1, key), (3, key)],
            "publisher changed during review")
    opened = [(r["id"], r["version"], r["digest"]) for r in desktop_events("opened-selection")]
    require(opened == [(registry.APP, v, signed[v]) for v in (1, 1, 3, 3)], "wrong app opened or restored")
    require([r["version"] for r in desktop_events("saved")] == [1, 3], "missing edit")
    require([(r["session"], r["exit"]) for r in desktop_events("desktop-closed")]
            == [(f"recipient-{n}", 0) for n in (1, 2, 3)], "desktop exit missing or abnormal")
    removed = desktop_events("downloaded-app-complete")
    require(len(removed) == 1 and removed[0]["app_removed"] is True and removed[0]["private_data_removed"] is True,
            "incomplete removal")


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
    manager.install_downloads(distribution, portal_prefix)
    verify_recipients(project.report["events"])
    captures = {name: sha256(project.output / (name + ".png")) for name in
                ("linux", "linux-saved", "linux-reopened", "web-validation", "web-restored")}
    project.record("ecosystem-complete", debug_revision=build["revision"],
                   first_signed_sha256=first[0]["signed_sha256"], recipients=["cli", "desktop"],
                   developer_captures=captures)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ("dev-home", "sdk", "desktop", "out"):
        parser.add_argument("--" + flag, type=Path, required=True)
    parser.add_argument("--executable", help="installed Chromium executable")
    parser.add_argument("--portal-prefix", type=Path, default=Path("/usr"),
                        help="installation prefix of the XDG portal and GTK backend")
    parser.add_argument("--offline", action="store_true", help="require cached npm packages")
    parser.set_defaults(ime=False)
    args = parser.parse_args()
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
