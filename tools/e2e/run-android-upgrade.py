#!/usr/bin/env python3
"""Operator-assisted Android Foundation upgrade on a disposable physical test phone.

Offline: python3 tools/e2e/run-android-upgrade.py OLD.apk NEW.apk
Live: append --disposable-device SERIAL --case connections (or images) --cli PATH.
Use trusted debuggable Dev Host builds with the same test signer, increasing
versionCode and bundled sample feed. Use a fresh device profile per case.
Connections needs an old build predating provider policy. Images needs bundled
Images v1. The new build needs the corresponding Android host and UI changes.
Follow the prompts on the phone. No RPC actions, policy edits, automatic grants,
uninstall or cleanup. The test installation stays on the phone for inspection.
This does not qualify a production signer or non-debuggable release.
"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import time

if __package__:
    from .core_matrix import read_matrix
    from .dev_credentials import control_env, control_failure
    from .foundation_mobile import PACKAGE, TestDevice
else:
    from core_matrix import read_matrix
    from dev_credentials import control_env, control_failure
    from foundation_mobile import PACKAGE, TestDevice

SYSTEM = "files/cavetto-dev-data-foundation/system"


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def output(*cmd):
    return subprocess.check_output(cmd, text=True, timeout=120, env=control_env()).strip()


def inspect_apk(path):
    certs = output("apksigner", "verify", "--print-certs", str(path))
    signers = re.findall(r"^Signer #\d+ certificate SHA-256 digest: ([0-9a-fA-F]{64})$", certs, re.M)
    require(len(signers) == 1, "Expected one verified APK signer")
    require(output("apkanalyzer", "manifest", "application-id", str(path)) == PACKAGE,
            "Wrong Android application ID")
    require(output("apkanalyzer", "manifest", "debuggable", str(path)) == "true",
            "Private Foundation verification requires a debuggable test APK")
    version = int(output("apkanalyzer", "manifest", "version-code", str(path)))
    with path.open("rb") as stream:
        return version, signers[0].lower(), hashlib.file_digest(stream, "sha256").hexdigest()


def pair(old, new):
    before, after = inspect_apk(old), inspect_apk(new)
    require(before[1] == after[1], "Different APK signers")
    require(0 < before[0] < after[0], "Expected increasing APK versionCode")
    return before, after


def install(device, apk, expected, *, replace=False):
    with apk.open("rb") as stream:
        require(hashlib.file_digest(stream, "sha256").hexdigest() == expected[2], "APK input changed")
    device.execute("install", "-r" if replace else "-R", str(apk))
    path = device.execute("shell", "pm", "path", PACKAGE).decode().strip()
    require(re.fullmatch(r"package:/[A-Za-z0-9_./=+~-]+/base\.apk", path), "Expected one installed APK")
    digest = device.execute("shell", "sha256sum", path.removeprefix("package:")).split()
    require(digest and digest[0].decode() == expected[2], "Installed APK differs from verified input")


def installations(device, case):
    def private(*cmd):
        return device.execute("shell", "-T", "run-as", PACKAGE, *cmd)

    apps = ("images",) if case == "images" else ("feed-reader", "staging-board", "file-manager")
    records = []
    for app in apps:
        key = hashlib.sha256(app.encode()).hexdigest()
        raw = private("cat", f"{SYSTEM}/installs/{key}/record.json")
        record = json.loads(raw)
        require(record["app"] == app and record["installation"] and record["active"]
                and not record.get("disabled"), "Missing active old installation")
        records.append((record["installation"], record["active"]["version"]))
    return records


def legacy(device, case):
    records = installations(device, case)
    if case == "images":
        require(records[0][1] == 1, "Expected Images v1")
    else:
        files = device.execute("shell", "-T", "run-as", PACKAGE, "find", SYSTEM, "-name", "provider-access.json")
        require(not files.strip(), "Expected a real pre-policy installation. Leave existing policy intact")
        require(device.no_files(), "Expected an unused sample library")
    return records


def observe(device, endpoint, cli):
    def query(*command):
        result = subprocess.run([cli, "--endpoint", endpoint, *command], env=control_env(device.token),
                                timeout=30, capture_output=True, text=True)
        if result.returncode:
            raise control_failure(command[0], result)
        response = json.loads(result.stdout)
        require(response["ok"], "Foundation query failed")
        return response["data"]

    def node(name, timeout=8):
        deadline = time.monotonic() + timeout
        while True:
            try:
                data = query("query", "--id", name)
                hits = data["matches"]
                if data["boundsConsistent"] and len(hits) == 1:
                    box = hits[0].get("bounds") or {}
                    if box.get("width", 0) > 0 and box.get("height", 0) > 0:
                        return hits[0]
            except (RuntimeError, subprocess.TimeoutExpired):
                if name != "nav-home":
                    raise
            if time.monotonic() >= deadline:
                raise TimeoutError(f"Missing unique painted control {name}")
            time.sleep(0.3)

    node("nav-home", device.args.device_ready_timeout)
    read_matrix(query, "android")
    return node


def step(instruction):
    input(instruction + " Wait for the screen to settle, then press Enter here. ")


def connections(node, collect, save):
    for link, allowed in (("collect", collect), ("save", save)):
        expected = "Allowed" if allowed else "Not allowed"
        require(node(f"provider-{link}-status")["name"] == expected, f"Unexpected {link} access")


def authorize(node, device):
    step("Open Reader before granting access.")
    require(node("collect")["states"]["enabled"] is False, "Collection already enabled")
    node("collect-blocked")
    step("Open Apps → App connections. Do not grant anything yet.")
    connections(node, False, False)
    for link, label in (("collect", "Reader to Board"), ("save", "Board to Files")):
        if link == "save":
            step("Open Board and inspect the old sample without saving.")
            require(node("board-title")["name"] == "Bring your own reading list", "Lost old collection")
            require(node("save-as")["states"]["enabled"] is False, "Sharing also enabled saving")
            node("save-blocked")
            step("Return to Apps → App connections.")
            connections(node, True, False)
        node(f"provider-{link}-allow")
        step(f"Open the {label} review only.")
        node(f"provider-{link}-confirm")
        connections(node, link == "save", False)
        step(f"Confirm only {label} on the phone.")
        connections(node, True, link == "save")
        node(f"provider-{link}-revoke")
        require(device.no_files(), "Granting access created a document")


def receipt(node, device, original=None):
    record = json.loads(node("file-receipt")["value"])
    require(record["status"] == "saved", "No confirmed save")
    require(re.fullmatch(r"Documents/article-[0-9a-f]{16}\.txt", record["file"]), "Unexpected document")
    data = device.read(Path(record["file"]))
    require(len(data) == record["bytes"] and hashlib.sha256(data).hexdigest() == record["sha256"],
            "Receipt differs from actual document")
    identity = (record["file"], data)
    require(original is None or original == identity, "Document changed across restart")
    return identity


def check_connections(device, cli, records):
    with device.launch() as endpoint:
        node = observe(device, endpoint, cli)
        require(installations(device, "connections") == records, "Startup replaced an old installation")
        authorize(node, device)
        step("Open Reader on the first sample, Save a story for later.")
        title, body = node("article-title")["name"], node("article-body")["name"]
        require(title == "Save a story for later" and body, "Wrong sample article")
        step("Collect the article and view Board.")
        require(node("board-title")["name"] == title, "Wrong collected article")
        step("Choose Save As on Board.")
        require(title in node("picker-title")["name"], "Wrong article in picker")
        node("save-documents")
        step("Choose Documents. Wait for Saved and open Files.")
        original = receipt(node, device)
        text = original[1].decode()
        require(text.startswith(title + "\n") and body in text, "Wrong document contents")
    with device.launch() as endpoint:
        node = observe(device, endpoint, cli)
        require(installations(device, "connections") == records, "Restart replaced an installation")
        step("After restart open Apps → App connections.")
        connections(node, True, True)
        step("Open Board.")
        require(node("board-title")["name"] == title, "Lost collected article")
        node("board-next")
        step("Choose Next on Board to inspect the older collection.")
        require(node("board-title")["name"] == "Bring your own reading list", "Lost old collection")
        step("Open Files without saving again.")
        receipt(node, device, original)


def check_images(device, cli, records):
    with device.launch() as endpoint:
        node = observe(device, endpoint, cli)
        step("Open Images. Do not take a photo.")
        node("image-camera-update-review")
        step("Choose Check camera upgrade.")
        node("image-camera-update-confirm")
        node("image-camera-update-cancel")
        step("Cancel update.")
        node("image-camera-update-review")
        require(installations(device, "images") == records, "Cancel changed Images")
        step("Review again and choose Update Images. Do not choose Take photo.")
        require(node("image-camera")["states"]["enabled"], "Take photo is unavailable")
        updated = installations(device, "images")
        require(updated == [(records[0][0], 2)], "Expected an in-place Images v2 upgrade")
    with device.launch() as endpoint:
        node = observe(device, endpoint, cli)
        require(installations(device, "images") == updated, "Images update did not persist")
        step("After restart open Images without taking a photo.")
        require(node("image-camera")["states"]["enabled"], "Take photo is unavailable")


def run(device, args, before, after):
    require(device.execute("get-devpath").strip().startswith(b"usb:"), "Use a USB test phone")
    for key in ("ro.kernel.qemu", "ro.boot.qemu"):
        require(device.execute("shell", "getprop", key, "0").strip() == b"0", "Use a physical phone")
    users = device.execute("shell", "pm", "list", "users")
    require(re.findall(rb"UserInfo[{]([0-9]+):", users) == [b"0"], "Use a single-user test phone")
    packages = device.execute("shell", "pm", "list", "packages", "-u").splitlines()
    require(b"package:android" in packages and ("package:" + PACKAGE).encode() not in packages,
            "Cannot establish a clean test device")
    require(input("Confirm a dedicated, empty test phone by typing its serial: ") == args.android_serial,
            "Device confirmation failed")
    install(device, args.old, before)
    device.execute("shell", "am", "start", "-W", "-n", PACKAGE + "/.CavettoDevActivity",
                   "--es", "framework", "foundation", "--es", "tls", "0")
    if args.case == "connections":
        step("In old Reader choose the second sample, Bring your own reading list. "
             "Add to board and verify its title. Do not save.")
    else:
        step("Open old Images. Do not import any personal data.")
    device.execute("shell", "am", "force-stop", PACKAGE)
    records = legacy(device, args.case)
    install(device, args.new, after, replace=True)
    require(legacy(device, args.case) == records, "Upgrade lost the original installation records")
    print("APK_UPGRADE_RETAINED", before[0], after[0])
    (check_images if args.case == "images" else check_connections)(device, args.cli, records)
    print("ANDROID_DEV_HOST_UPGRADE_PASS", args.case)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("old", type=Path)
    parser.add_argument("new", type=Path)
    parser.add_argument("--disposable-device", dest="android_serial")
    parser.add_argument("--case", choices=("connections", "images"))
    parser.add_argument("--cli", type=Path, default=Path("target/debug/cavetto-dev"))
    args = parser.parse_args()
    if bool(args.android_serial) != bool(args.case):
        parser.error("Supply both --disposable-device and --case for live verification")
    args.old, args.new = args.old.resolve(strict=True), args.new.resolve(strict=True)
    before, after = pair(args.old, args.new)
    print("APK_PAIR_VERIFIED", before[0], after[0])
    if args.android_serial:
        if not __debug__ or not sys.stdin.isatty() or not args.cli.is_file():
            parser.error("Live checks require assertions, an interactive terminal and Dev CLI")
        args.cli = args.cli.resolve(strict=True)
        args.device_ready_timeout = 180
        run(TestDevice(args), args, before, after)


if __name__ == "__main__":
    main()
