#!/usr/bin/env python3
"""Upgrade and restore Files inside a Dev Host in one disposable iPhone Simulator.

Spec: docs/product/features/FTR-ECO-003-article-save.md and FTR-ECO-004-signed-install.md.
Run from the repo root with the same prerequisites and CLI as run-ios-e2e.py.
Only Files' embedded VM version changes. No policy file is written by this test.
Simulator ad hoc signatures exercise neither publisher trust nor OS revocation.
"""
import argparse
import hashlib
import importlib
import json
import mmap
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile

if __package__:
    foundation = importlib.import_module(".run-foundation-cli", __package__)
    from . import ios_bundle, ios_spidermonkey
    from .dev_credentials import control_env
    from .foundation_mobile import PACKAGE, TestDevice, fresh_iphone
else:
    foundation = importlib.import_module("run-foundation-cli")
    import ios_bundle
    import ios_spidermonkey
    from dev_credentials import control_env
    from foundation_mobile import PACKAGE, TestDevice, fresh_iphone

EXE = "cavetto_dev_host_ios"
SIMCTL = ["xcrun", "simctl"]


def require(ok, message):
    if not ok:
        raise AssertionError(message)


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def files_manifest(original, script, version):
    info = json.loads(original.read_bytes())
    require(info.get("artifact_id") == "file-manager:debug" and info.get("build_profile") == "debug"
            and info.get("artifact_digest") == digest(script) and "installation" not in info
            and "version" not in info, "Expected the ordinary embedded Files debug bundle")
    return json.dumps(dict(info, version=version), separators=(",", ":")).encode()


def fixtures(work, out):
    # One source snapshot and one pinned SpiderMonkey override for both builds.
    env = control_env()
    for key in list(env):
        if key.startswith(("CAVETTO_DEV_", "SIMCTL_CHILD_CAVETTO_")):
            del env[key]
    env["CAVETTO_MOBILE_PROFILE"] = "debug"
    lines = subprocess.check_output([sys.executable, "tools/build_mobile_bundles.py",
                                     "--out-dir", str(work / "bundles")], env=env, text=True)
    for line in lines.splitlines():
        key, _, path = line.partition("=")
        if re.fullmatch(r"CAVETTO_DEV_[A-Z]+_(?:JS|MANIFEST|XML)", key):
            env[key] = path
    source = ios_spidermonkey.prepare(work)
    env = ios_spidermonkey.target_environment(env)
    manifest, script = Path(env["CAVETTO_DEV_FILES_MANIFEST"]), Path(env["CAVETTO_DEV_FILES_JS"])
    apps = []
    for version in (1, 2):
        report = out / f"build-{version}"
        report.mkdir()
        changed = work / f"files-{version}.json"
        changed.write_bytes(files_manifest(manifest, script, version))
        build = dict(env, CAVETTO_DEV_FILES_MANIFEST=str(changed))
        exe = ios_spidermonkey.build_executable("aarch64-apple-ios-sim", source, build, report, "debug")
        with exe.open("rb") as stream, mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ) as image:
            require(image.find(changed.read_bytes()) >= 0 and image.find(script.read_bytes()) >= 0,
                    "Build did not embed the requested Files version")
        # Copy before the next incremental Cargo build reuses the executable path.
        apps.append(simulator_fixture(work, exe, version))
    require(digest(apps[0] / EXE) != digest(apps[1] / EXE), "Expected distinct installations")
    # Restore Files v1 in a newer outer app build. Never uninstall or edit stored decisions.
    apps.append(simulator_fixture(work, apps[0] / EXE, 3))
    return apps


def simulator_fixture(work, exe, version):
    app = work / str(version) / "CavettoDevHost.app"
    app.mkdir(parents=True)
    shutil.copy2(exe, app / EXE)
    ios_bundle.write_plist(app, EXE, PACKAGE, "CavettoDevHost", "Cavetto Dev Host", device=False)
    plist = app / "Info.plist"
    data = plistlib.loads(plist.read_bytes())
    data["CFBundleVersion"] = str(version)
    plist.write_bytes(plistlib.dumps(data))
    subprocess.run(["codesign", "--force", "--sign", "-", app], check=True)
    subprocess.run(["codesign", "--verify", "--strict", app], check=True)
    return app


def install(udid, app, version):
    subprocess.run([*SIMCTL, "install", udid, app], check=True, timeout=180)
    path = subprocess.check_output([*SIMCTL, "get_app_container", udid, PACKAGE, "app"],
                                   text=True, timeout=30).strip()
    installed = Path(path)
    info = plistlib.loads((installed / "Info.plist").read_bytes())
    require(info["CFBundleIdentifier"] == PACKAGE and info["CFBundleExecutable"] == EXE
            and info["CFBundleSupportedPlatforms"] == ["iPhoneSimulator"]
            and info["CFBundleVersion"] == str(version), "Wrong installed simulator version")
    actual = digest(installed / EXE)
    require(actual == digest(app / EXE), "Installed app does not match the fixture")
    return {"build": version, "files_version": 1 if version == 3 else version, "installed_sha256": actual}


def verify_receipt(record, read, original=None):
    name = record["file"]
    require(re.fullmatch(r"Documents/article-[0-9a-f]{16}[.]txt", name), "Unexpected receipt path")
    require(record["status"] in (("saved", "recovered") if original else ("saved",)),
            "Missing terminal save result")
    data = read(Path(name))
    identity = {field: record[field] for field in ("file", "bytes", "sha256")}
    require(len(data) == record["bytes"] and hashlib.sha256(data).hexdigest() == record["sha256"],
            "Receipt does not match the actual file")
    if original is not None:
        require(identity == original, "Upgrade changed the saved file or receipt")
    return identity, data


def drive(args, report, install_build, *, host, cli, capture, click, no_files, **_):
    def node(name):
        def painted():
            result = cli("query", "--id", name)
            hits = result.get("matches", [])
            if result["boundsConsistent"] and len(hits) == 1 and hits[0].get("bounds"):
                b = hits[0]["bounds"]
                if (0 <= b["x"] < b["x"] + b["width"] <= args.width + 1
                        and 0 <= b["y"] < b["y"] + b["height"] <= args.height + 1):
                    return hits[0]
        return foundation.until(painted, timeout=20)

    def connections(stage, saving):
        click("nav-apps")
        values = [node(f"provider-{link}-status")["name"] for link in ("collect", "save")]
        report["connections"][stage] = values
        capture(stage + "-access")
        require(values == ["Allowed", "Allowed" if saving else "Not allowed"],
                "Unexpected Reader → Board or Board → Files grant")
        # Apps also has destinations below the connection cards. Use the
        # first row on Home so the next routed click fits a phone viewport.
        click("nav-home")
        node("nav-reader" if saving else "nav-board")

    def receipt(original=None):
        # Re-resolve the data container after simctl install. Its path can change.
        device = TestDevice(args)
        record = json.loads(node("file-receipt")["value"])
        return verify_receipt(record, device.read, original)

    report["stage"] = "before"
    with host():
        require(no_files(), "Expected a new simulator library")
        connections("before", True)
        click("nav-reader")
        title, body = node("article-title")["name"], node("article-body")["name"]
        require(title and body, "Expected a readable article")
        click("collect")
        require(node("board-title")["name"] == title, "Wrong collected article")
        click("save-as")
        node("picker-title")
        click("save-documents")
        original, content = receipt()
        require(content.decode().startswith(title + "\n") and body in content.decode(), "Wrong document")
        report["receipt"] = original
        capture("before-saved")

    for stage, build in (("updated", 2), ("restarted", None), ("restored-files-v1", 3)):
        if build:
            report["stage"] = f"install-{build}"
            report["installs"].append(install_build(build))
        report["stage"] = stage
        with host():
            connections(stage, False)
            click("nav-board")
            require(node("board-title")["name"] == title, "Upgrade lost the collected article")
            require(node("save-as")["states"]["enabled"] is False and node("save-blocked")["name"],
                    "An expired grant still permits saving")
            capture(stage + "-blocked")
            click("board-read")
            require(node("article-title")["name"] == title and node("article-body")["name"] == body,
                    "Unchanged Reader connection failed to reopen the saved article")
            click("nav-files")
            require(receipt(original)[1] == content, "Previous document bytes changed")
            capture(stage + "-retained")
            report["retained"].append(stage)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--cli", type=Path, default=Path("target/debug/cavetto-dev"))
    args = parser.parse_args()
    if not __debug__ or sys.platform != "darwin" or not shutil.which("xcrun") or not args.cli.is_file():
        parser.error("Requires macOS with Xcode, Dev CLI and Python assertions enabled")
    if any(key.startswith("SIMCTL_CHILD_CAVETTO_") for key in os.environ):
        parser.error("Remove inherited simulator launch overrides")
    args.out.mkdir(parents=True, exist_ok=False)
    args.android_serial = None
    args.ios_system, args.task, args.signed, args.profile = True, False, False, "debug"
    args.device_ready_timeout = 180
    report = {"platform": "ios-simulator", "profile": "embedded debug", "input": "Dev CLI host_input",
              "stage": "build", "installs": [], "connections": {}, "retained": [],
              "untested": ["publisher-signed upgrade", "OS revocation", "re-grant", "physical device"]}
    try:
        with tempfile.TemporaryDirectory(prefix="ios-upgrade-") as temp:
            work = Path(temp)
            apps = fixtures(work, args.out)
            report["stage"] = "prepare-simulator"
            with fresh_iphone() as udid:
                args.ios_udid = udid

                def install_build(version):
                    return install(udid, apps[version - 1], version)

                report["stage"] = "install-1"
                report["installs"].append(install_build(1))
                foundation.verify(args, os.environ, work, driver=lambda **kw: drive(
                    args, report, install_build, **kw))
                report["stage"] = "cleanup-simulator"
        report["stage"] = "complete"
    except subprocess.TimeoutExpired as error:
        # Do not persist arguments, simulator IDs, control credentials or output.
        cmd = error.cmd
        if (isinstance(cmd, (list, tuple)) and len(cmd) >= 3 and list(cmd[:2]) == SIMCTL
                and cmd[2] in ("list", "create", "bootstatus", "shutdown", "delete", "install",
                               "get_app_container", "launch", "terminate", "io")):
            report["simctl_timeout"] = {"operation": cmd[2], "seconds": error.timeout}
        raise
    finally:
        (args.out / "upgrade.json").write_text(json.dumps(report, indent=2) + "\n")
    print("IOS_SIMULATOR_FILES_UPGRADE_PASS")


if __name__ == "__main__":
    main()
