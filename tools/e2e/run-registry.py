#!/usr/bin/env python3
"""Exercise independent SDK releases through the local registry and Linux desktop.

Requires a public SDK tarball, a kit containing bin/cavetto-dev, the installed
cavetto executable, Xvfb/xfwm4, xdotool, ImageMagick import and Tesseract eng.
All publisher, operator and user profiles are disposable. The release host is
observed through the OS window, without a debug transport or database access.
"""

import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import pty
import re
import shutil
import signal
import subprocess
import tempfile

from project_sdk import NotesProject, require, sha256, until
from project_x11 import desktop, X11


APP = "org.example.notes"
FIRST = "maple syrup"
SECOND = "mango cake"


class Distribution:
    def __init__(self, project, executable, env):
        self.project = project
        self.desktop = executable
        self.env = dict(env, OMP_THREAD_LIMIT="1", LP_NUM_THREADS="2")
        self.env.pop("CAVETTO_DEV_HOME", None)
        self.publisher = project.temp / "publisher"
        self.server = project.temp / "operator"
        self.reader = project.temp / "consumer"
        self.user = self.reader / "app data"
        self.publisher.mkdir()
        self.server.mkdir()
        self.reader.mkdir()
        self.original = project.source.read_text()
        self.launch = [executable, "--app", APP, "--data-dir", self.user]
        self.receipts = {}

    def cli(self, actor, *arguments, reject=False):
        result = subprocess.run([self.project.cli, *arguments], cwd=actor, env=self.env,
                                capture_output=True, text=True, timeout=60)
        require("cvreg1_" not in result.stderr + result.stdout, "credential exposed in CLI output")
        if reject:
            require(result.returncode != 0 and not result.stdout, "expected CLI rejection")
            return None
        require(result.returncode == 0, f"{arguments[:2]} failed: {result.stderr[-300:]}")
        response = json.loads(result.stdout)
        require(response.get("ok") is True, f"{arguments[:2]} failed")
        return response["data"]

    def initialize(self):
        # Publisher keys are provisioned out of band, never from a catalog entry.
        identity = self.cli(self.publisher, "package", "keygen", "--secret", "sign.pk8",
                            "--public", "notes.pub")
        for target in [self.reader, self.server]:
            shutil.copyfile(self.publisher / "notes.pub", target / "trusted.pub")
            require(sha256(target / "trusted.pub") == identity["publisher"], "wrong publisher key")
        for actor in [self.reader, self.publisher]:
            self.cli(actor, "registry", "token", "--out", "registry.token")
        self.project.record("provisioned", publisher=identity["publisher"])

    @contextmanager
    def serving(self):
        ready = self.server / "ready.json"
        command = [self.project.cli, "registry", "serve", "--listen", "127.0.0.1:0",
                   "--root", "store", "--ready-file", ready, "--trust", f"{APP}=trusted.pub",
                   "--publish-token-file", self.publisher / "registry.token",
                   "--read-token-file", self.reader / "registry.token"]
        server = subprocess.Popen(command, cwd=self.server, env=self.env, stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE, text=True)
        try:
            until(lambda: ready.exists() or server.poll() is not None, "registry startup", timeout=20)
            require(server.poll() is None, "registry failed to start")
            self.url = json.loads(ready.read_text())["url"]
            require(self.url.startswith("http://127.0.0.1:"), "registry is not loopback")
            yield
        finally:
            if server.poll() is None:
                server.send_signal(signal.SIGINT)
            try:
                output, errors = server.communicate(timeout=40)
            except subprocess.TimeoutExpired:
                server.kill()
                server.wait()
                raise
            require(server.returncode == 0 and not ready.exists(), "registry did not close cleanly")
            require("cvreg1_" not in output + errors, "credential exposed by service")

    def remote(self, actor, operation, *args, reject=False):
        return self.cli(actor, "registry", operation, "--url", self.url,
                        "--token-file", "registry.token", *args, reject=reject)

    def publish(self, version, fail=False):
        metadata = self.project.root / "cavetto.json"
        config = json.loads(metadata.read_text())
        config["version"] = version
        metadata.write_text(json.dumps(config, ensure_ascii=False, indent=2) + "\n")
        source = self.original.replace("Save a short note on this device.", f"Notebook release {version}")
        source = source.replace('"Saved"', '"Saved locally"')
        if fail:
            # The SDK allows staged reads but denies writes until activation.
            # Assert both sides of the boundary before failing this real launch.
            source = source.replace("mount(Notes);", """
const before = storage.get("note");
if (!before.ok || before.value !== EXPECTED_NOTE) throw new Error("Trial lost its original note");
const trial = storage.set("note", "failed trial");
if (trial.ok || trial.code !== "DENIED") throw new Error("Staged write policy failed");
const after = storage.get("note");
if (!after.ok || after.value !== before.value) throw new Error("Rejected write changed the note");
throw new Error("Trial aborted after denied staged write");
""".replace("EXPECTED_NOTE", json.dumps(FIRST)))
        self.project.source.write_text(source)
        self.project.run(["npm", "run", "typecheck"])
        self.project.run(["npm", "run", "build"])
        name = f"notes-{version}.cavetto"
        info = self.cli(self.publisher, "package", "pack", "--dist", self.project.root / "dist",
                        "--secret", "sign.pk8", "--out", name)
        require(info["version"] == version and info["id"] == APP, "release identity mismatch")
        receipt = self.remote(self.publisher, "publish", "--package", name, "--public", "notes.pub")
        require(info == receipt, "registry returned another release")
        self.receipts[version] = receipt
        self.project.record("published", version=version, signed_sha256=info["digest"],
                            release_sha256=sha256(self.project.root / "dist/app.js"), failing_trial=fail)

    def install(self, version, reject=False):
        discovery = self.remote(self.reader, "list")
        info = self.receipts[version]
        require(discovery["verified"] is False and info in discovery["applications"], "missing listing")
        selection = ["--id", APP, "--version", str(version), "--public", "trusted.pub"]
        package = self.reader / f"copy-{version}.cavetto"
        if not package.exists():
            result = self.remote(self.reader, "download", *selection, "--out", package)
            require(info == result and info["digest"] == sha256(package), "wrong package bytes")
        result = self.remote(self.reader, "install", *selection, "--data-dir", self.user, reject=reject)
        if reject:
            self.project.record("downgrade-rejected", version=version)
            return
        require(result == info, "unexpected installed identity")
        state = self.manage("status")
        require(state["needs_confirmation"] and state["version"] == version, "missing launch trial")
        self.project.record("installed", version=version, previous=state["previous"])

    def manage(self, operation, *args):
        return self.cli(self.reader, "package", operation, "--id", APP, "--data-dir", self.user, *args)

    def expect_error(self, marker):
        # Use a terminal exactly as an interactive user would. This keeps the
        # expected diagnostic on stderr instead of opening a modal dialog.
        master, terminal = pty.openpty()
        try:
            process = subprocess.run(self.launch, cwd=self.reader, env=self.env, stderr=terminal,
                                     stdout=subprocess.DEVNULL, timeout=45)
            require(process.returncode == 1, "expected a rejected desktop launch")
            os.set_blocking(master, False)
            text = os.read(master, 65536).decode(errors="replace")
            require(marker in text, f"expected {marker!r}, got {text[-300:]}")
            self.project.record("launch-rejected", reason=marker)
        finally:
            os.close(terminal)
            os.close(master)

    def frame(self, window, label, *expected):
        path = self.project.output / f"{label}.png"

        def check():
            window.screenshot(path)
            # The focused textbox border may split OCR's sparse-text region.
            # Both modes inspect the same captured frame. Every requested
            # phrase must actually occur in an OCR result for that frame.
            readings = []
            for mode in ("11", "6"):
                output = subprocess.check_output(
                    ["tesseract", path, "stdout", "-l", "eng", "--psm", mode],
                    env=self.env, text=True, timeout=25, stderr=subprocess.DEVNULL)
                readings.append(" ".join(re.findall(r"[a-z0-9]+", output.lower())))
                if all(any(term in text for text in readings) for term in expected):
                    return " / ".join(readings)
            return None

        observed = until(check, f"{label} with {expected}", timeout=45)
        require("failed trial" not in observed, "unconfirmed data escaped into the live application")
        self.project.record("painted", image=path.name, screenshot_sha256=sha256(path),
                            expected=list(expected), observed=observed)

    def window(self, label, version, note=None, edit=None):
        with (self.reader / "desktop.log").open("w") as log:
            process = subprocess.Popen(self.launch, cwd=self.reader, env=self.env, stdout=log, stderr=log)
        try:
            window = X11(self.env, process.pid)
            status = ["restored", note] if note else ["no saved note", "write a note"]
            self.frame(window, label, f"release {version}", *status)
            if edit:
                # Public notes scaffold at 1x scale. Validate the typed value,
                # button response and persisted note in subsequent launches.
                window.click(110, 125)
                if note:
                    window.key("ctrl+a")
                window.type(edit, delay=120)
                self.frame(window, f"{label}-typed", edit, "unsaved changes")
                window.click(60, 177)
                self.frame(window, f"{label}-saved", edit, "saved locally")
            window.close()
            require(process.wait(timeout=30) == 0, "desktop did not exit cleanly")
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
        state = self.manage("status")
        require(not state["needs_confirmation"] and state["version"] == version,
                "desktop did not confirm the selected release")
        self.project.record("closed", version=version, highest=state["highest"], previous=state["previous"])

    def exercise(self):
        self.initialize()
        with self.serving():
            self.publish(1)
            self.install(1)
        self.window("first", 1, edit=FIRST)
        self.window("reopened", 1, FIRST)
        require(not self.manage("disable")["enabled"], "disable ignored")
        self.expect_error("disabled")
        require(self.manage("enable")["enabled"], "enable ignored")
        with self.serving():
            self.publish(2, fail=True)
            self.install(2)
        self.expect_error("Trial aborted after denied staged write")
        self.window("recovered", 1, FIRST)
        with self.serving():
            self.publish(3)
            self.install(3)
        self.window("updated", 3, FIRST, edit=SECOND)
        self.window("updated-reopened", 3, SECOND)
        state = self.manage("rollback")
        require(state["version"] == 1 and state["highest"] == 3, "rollback lost the version pin")
        self.window("rolled-back", 1, SECOND)
        retained = self.manage("uninstall", "--level", "retain")
        require(retained["sandbox_retained"] and not self.manage("status")["installed"], "retain failed")
        with self.serving():
            self.install(1, reject=True)
            self.install(3)
        self.window("retained", 3, SECOND)
        self.delete()
        with self.serving():
            self.install(3)
        self.window("fresh", 3)
        self.delete()
        self.project.record("complete", last_release=3, uninstalled=True)

    def delete(self):
        result = self.manage("uninstall", "--level", "delete-app-data")
        require(result["cavetto_home_preserved"] and not result["sandbox_retained"]
                and not self.manage("status")["installed"], "application data was retained")
        self.project.record("deleted", files=result["reclaimed_files"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ("dev-home", "sdk", "desktop", "out"):
        parser.add_argument("--" + flag, type=Path, required=True)
    parser.add_argument("--offline", action="store_true", help="Use a prefilled npm cache")
    args = parser.parse_args()
    executable = args.desktop.resolve(strict=True)
    args.out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix="cavetto-registry-") as folder:
        temp = Path(folder)
        project = NotesProject(args, temp, "registry", ["bin/cavetto-dev"],
                               report={"desktop_sha256": sha256(executable), "display": "Linux Xvfb"})
        with desktop(temp, project.env) as env:
            Distribution(project, executable, env).exercise()


if __name__ == "__main__":
    main()
