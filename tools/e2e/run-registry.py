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
import time

from PIL import Image, ImageOps

from project_sdk import NotesProject, require, sha256, until
from project_x11 import desktop, ocr, X11


APP = "org.example.notes"
JOURNAL = "org.example.journal"
FIRST = "maple syrup"
SECOND = "mango cake"
SEPARATE = "ginger tea"
DOWNGRADE = "cavetto-dev error: version downgrade or changed release identity"
# Old receipts predate the typed InstallError propagated through AppError::Trust.
ARCHIVED_DOWNGRADE = "cavetto-dev error: application selection failed: version downgrade or changed release identity"
TRIAL_FAILURE = "Trial aborted after denied staged write"


def check_trial_diagnostic(text, app_id, attempted, restored, marker):
    # Match the host's own failure first. A later publisher exception may
    # contain arbitrary text, including a second, misleading recovery message.
    header = f"Cavetto: {app_id} version {attempted} failed to start or closed unexpectedly."
    action = f"Version {restored} is selected. Open it again from Apps.: "
    cause = {
        TRIAL_FAILURE: "Could not open the installed application: Error: " + TRIAL_FAILURE,
        "No usable frame": "No usable frame. The application update could not be confirmed",
    }[marker]
    # Rune may report CPU fallback before the desktop reports a failed frame.
    lines = text.splitlines()
    require(lines[-2:] == [header, action + cause] and all(line.startswith("rune: ") for line in lines[:-2]),
            "unexpected trial failure or recovery")


def check_notes_selection(state, release, *, pending):
    version = 2 if pending else 1
    require(type(state["version"]) is int and state["version"] == version
            and type(state["highest"]) is int and state["highest"] == 2
            and state["installed"] is True and state["enabled"] is True
            and state["needs_confirmation"] is pending and state["sandbox_retained"] is False
            and state["revoked_through"] is None, "unexpected Notes trial state")
    previous = state["previous"]
    require((type(previous) is int and previous == 1) if pending else previous is None,
            "unexpected Notes rollback target")
    require(state["id"] == APP and state["capabilities"] == ["storage.app"]
            and all(state[key] == release[key] for key in
                    ("id", "version", "publisher", "digest", "name", "capabilities")),
            "trial selection differs from the signed Notes release")


def check_downgrade(event, publisher, *, archived=False):
    """Match the CLI diagnostic to a lower release and an unchanged retained profile."""
    reasons = (DOWNGRADE, ARCHIVED_DOWNGRADE) if archived else (DOWNGRADE,)
    require(type(event["exit"]) is int and event["exit"] == 1 and event["reason"] in reasons
            and type(event["version"]) is int and event["version"] == 1, "unexpected rejection")
    require(event["before"] == event["after"], "downgrade changed the retained profile")
    for state in (event["before"], event["after"]):
        require(state["id"] == APP and state["publisher"] == publisher
                and state["installed"] is False and state["enabled"] is False and state["version"] is None
                and state["sandbox_retained"] is True and state["needs_confirmation"] is False
                and state["previous"] is None and state["revoked_through"] is None
                and type(state["highest"]) is int and state["highest"] == 3, "invalid retained downgrade state")


def endpoint(url):
    """Permit only the exact numeric loopback URL issued by our local server."""
    match = re.fullmatch(r"http://127\.0\.0\.1:([1-9][0-9]{0,4})", url) if isinstance(url, str) else None
    require(match and int(match.group(1)) <= 65535, "Unexpected registry endpoint")
    return url.removeprefix("http://")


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
        self.receipts = {}

    def cli(self, actor, *arguments, reject=False):
        result = subprocess.run([self.project.cli, *arguments], cwd=actor, env=self.env,
                                capture_output=True, text=True, timeout=60)
        require(not any(prefix in result.stderr + result.stdout for prefix in ("cvreg1_", "cvdesk1_")),
                "credential exposed in CLI output")
        if reject:
            require(result.returncode != 0 and not result.stdout, "expected CLI rejection")
            return result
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
    def serving(self, *, access=None, same_address=False):
        ready = self.server / "ready.json"
        listen = endpoint(self.url) if same_address else "127.0.0.1:0"
        command = [self.project.cli, "registry", "serve", "--listen", listen,
                   "--root", "store", "--ready-file", ready, "--trust", f"{APP}=trusted.pub",
                   "--publish-token-file", self.publisher / "registry.token",
                   "--read-token-file", self.reader / "registry.token"]
        if access is not None:
            require(not os.path.lexists(access), "Expected a fresh registry invitation")
            command.extend(["--desktop-access", access])
        server = subprocess.Popen(command, cwd=self.server, env=self.env, stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE, text=True)
        try:
            until(lambda: ready.exists() or server.poll() is not None, "registry startup", timeout=20)
            require(server.poll() is None, "registry failed to start")
            description = json.loads(ready.read_text())
            require(set(description) == {"url", "session"}, "Unexpected registry descriptor")
            address = endpoint(description["url"])
            if same_address:
                require(address == listen, "Registry did not restart at the original address")
            self.url = description["url"]
            if access is not None:
                info = access.lstat()
                require(not access.is_symlink() and access.is_file() and info.st_nlink == 1
                        and info.st_uid == os.geteuid() and not info.st_mode & 0o077
                        and 0 < info.st_size <= 512, "Unsafe registry invitation")
            yield server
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
            require(not any(prefix in output + errors for prefix in ("cvreg1_", "cvdesk1_")),
                    "credential exposed by service")
            if access is not None:
                require(not os.path.lexists(access), "Registry left a live invitation after shutdown")

    def remote(self, actor, operation, *args, reject=False):
        return self.cli(actor, "registry", operation, "--url", self.url,
                        "--token-file", "registry.token", *args, reject=reject)

    def build(self, version, *, app_id=APP, fail=False, blank=False):
        metadata = self.project.root / "cavetto.json"
        current = json.loads(metadata.read_text())
        config = current.copy()
        config["id"] = app_id
        if app_id == JOURNAL:
            config["name"] = "Journal"
        config["version"] = version
        if config != current:
            metadata.write_text(json.dumps(config, ensure_ascii=False, indent=2) + "\n")
        source = self.original.replace("Save a short note on this device.", f"Notebook release {version}")
        source = source.replace('"Saved"', '"Saved locally"')
        require(source.count("mount(Notes);") == 1, "unexpected SDK entry point")
        if blank:
            # A clickable panel has geometry and a listener. Neither one
            # makes an otherwise empty release usable by the reader.
            source = source.replace("mount(Notes);", """
mount(() => <column id="empty" width={240} height={160} onClick={() => {}} />);
""")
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
        if self.project.source.read_text() != source:
            self.project.source.write_text(source)
        self.project.run(["npm", "run", "typecheck"])
        self.project.run(["npm", "run", "build"])
        name = f"{app_id}-{version}.cavetto"
        info = self.cli(self.publisher, "package", "pack", "--dist", self.project.root / "dist",
                        "--secret", "sign.pk8", "--out", name)
        require(info["version"] == version and info["id"] == app_id, "release identity mismatch")
        return name, info

    def publish(self, version, fail=False):
        name, info = self.build(version, fail=fail)
        receipt = self.remote(self.publisher, "publish", "--package", name, "--public", "notes.pub")
        require(info == receipt, "registry returned another release")
        self.receipts[version] = receipt
        self.project.record("published", version=version, signed_sha256=info["digest"],
                            source_sha256=sha256(self.project.source), config_sha256=sha256(self.project.root / "cavetto.json"),
                            release_sha256=sha256(self.project.root / "dist/app.js"), failing_trial=fail)

    def install(self, version, reject=False):
        discovery = self.remote(self.reader, "list")
        info = self.receipts[version]
        require(discovery["verified"] is False and info in discovery["applications"], "missing listing")
        selection = ["--id", APP, "--version", str(version), "--public", "trusted.pub"]
        package = self.reader / f"copy-{version}.cavetto"
        if not package.exists():
            result = self.remote(self.reader, "download", *selection, "--out", package)
            require(info == result, "wrong download receipt")
        require(info["digest"] == sha256(package), "wrong package bytes")
        if reject:
            before = self.manage("status")
        result = self.remote(self.reader, "install", *selection, "--data-dir", self.user, reject=reject)
        if reject:
            event = dict(version=version, exit=result.returncode, reason=result.stderr.strip(),
                         before=before, after=self.manage("status"))
            check_downgrade(event, info["publisher"])
            self.project.record("downgrade-rejected", **event)
            return
        require(result == info, "unexpected installed identity")
        state = self.manage("status")
        require(state["needs_confirmation"] and state["version"] == version, "missing launch trial")
        self.project.record("installed", version=version, previous=state["previous"])

    def manage(self, operation, *args, app_id=APP, reject=False):
        return self.cli(self.reader, "package", operation, "--id", app_id, "--data-dir", self.user,
                        *args, reject=reject)

    def command(self, app_id):
        return [self.desktop, "--app", app_id, "--data-dir", self.user]

    def expect_error(self, marker, *, app_id=APP, blank=False, trial=None):
        # Use a terminal exactly as an interactive user would. This keeps the
        # expected diagnostic on stderr instead of opening a modal dialog.
        master, terminal = pty.openpty()
        try:
            start = time.monotonic()
            process = subprocess.Popen(self.command(app_id), cwd=self.reader, env=self.env,
                                       stderr=terminal, stdout=subprocess.DEVNULL)
            try:
                if blank:
                    window = X11(self.env, process.pid)
                    window.active()
                    # X11.screenshot deliberately rejects a flat surface.
                    # Here the unfixed host would keep it open indefinitely.
                    path = self.project.output / "blank-trial.png"
                    subprocess.run(["import", "-window", window.wid, path], env=self.env,
                                   timeout=20, check=True)
                process.wait(timeout=45)
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait()
            require(process.returncode == 1, "expected a rejected desktop launch")
            os.set_blocking(master, False)
            text = os.read(master, 65536).decode(errors="replace")
            require(marker in text, f"missing expected diagnostic {marker!r}")
            if marker == TRIAL_FAILURE or blank:
                require(trial is not None, "missing trial versions")
                check_trial_diagnostic(text, app_id, *trial, marker)
            if blank:
                elapsed = time.monotonic() - start
                require(elapsed >= 30, "blank launch skipped its trial deadline")
                self.project.record("trial-timeout", app_id=app_id, elapsed_s=round(elapsed, 3),
                                    screenshot_sha256=sha256(path))
            self.project.record("launch-rejected", app_id=app_id, reason=marker)
        finally:
            os.close(terminal)
            os.close(master)

    def frame(self, window, label, *expected):
        path = self.project.output / f"{label}.png"

        def check():
            window.screenshot(path)
            # The template uses a dark card on a light window. Scale its small
            # type for OCR without modifying the raw screenshot or combining
            # evidence from different frames. Sparse text handles the cursor
            # and border of the focused editor differently from block mode.
            with Image.open(path) as frame:
                card = frame.crop((0, 0, frame.width, min(240, frame.height))).convert("L")
                card = ImageOps.invert(card).resize(
                    (card.width * 2, card.height * 2), Image.Resampling.LANCZOS)
            readings = []
            for source, mode in ((card, 6), (card, 11)):
                output = ocr(source, self.env, mode)
                readings.append(" ".join(re.findall(r"[a-z0-9]+", output.lower())))
                if all(any(f" {term} " in f" {text} " for text in readings) for term in expected):
                    return " / ".join(readings)
            return None

        observed = until(check, f"{label} with {expected}", timeout=45)
        require("failed trial" not in observed, "unconfirmed data escaped into the live application")
        self.project.record("painted", image=path.name, screenshot_sha256=sha256(path),
                            expected=list(expected), observed=observed)

    @contextmanager
    def running(self, app_id):
        with (self.reader / f"{app_id}.log").open("w") as log:
            process = subprocess.Popen(self.command(app_id), cwd=self.reader, env=self.env,
                                       stdout=log, stderr=log)
        try:
            window = X11(self.env, process.pid)
            yield window
            window.close()
            require(process.wait(timeout=30) == 0, "desktop did not exit cleanly")
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()

    def window(self, label, version, note=None, edit=None, app_id=APP):
        with self.running(app_id) as window:
            status = ["restored", note] if note else ["no saved note", "write a note"]
            self.frame(window, label, f"release {version}", *status)
            if edit:
                # Public notes scaffold at 1x scale. Validate the typed value,
                # button response and persisted note in subsequent launches.
                window.click(110, 112)
                if note:
                    window.key("ctrl+a")
                window.type(edit, delay=120)
                # Leave the editor by clicking the empty part of the card.
                # The unsaved value must survive blur, and a blinking cursor
                # must not be mistaken for a trailing letter by OCR.
                window.click(400, 160)
                self.frame(window, f"{label}-typed", edit, "unsaved changes")
                window.click(60, 160)
                self.frame(window, f"{label}-saved", edit, "saved locally")
        state = self.manage("status", app_id=app_id)
        require(not state["needs_confirmation"] and state["version"] == version,
                "desktop did not confirm the selected release")
        self.project.record("closed", app_id=app_id, version=version, highest=state["highest"],
                            previous=state["previous"])

    def concurrent(self):
        # Both programs intentionally use storage.app with the same key and
        # publisher. Only their independent installation identities differ.
        name, info = self.build(4, app_id=JOURNAL)
        with self.running(APP) as primary:
            self.frame(primary, "parallel-primary", "release 3", "restored", SECOND)
            result = self.cli(self.reader, "package", "install", "--package", self.publisher / name,
                              "--public", "trusted.pub", "--data-dir", self.user)
            require(result == info, "independent installation blocked or changed")
            entries = self.cli(self.reader, "package", "list", "--data-dir", self.user)["applications"]
            require({entry["id"] for entry in entries} == {APP, JOURNAL}, "incomplete live inventory")
            self.expect_error("application busy")
            self.manage("disable", reject=True)
            self.manage("uninstall", "--level", "delete-app-data", reject=True)
            self.window("parallel-journal", 4, edit=SEPARATE, app_id=JOURNAL)
            self.window("parallel-journal-reopened", 4, SEPARATE, app_id=JOURNAL)
            self.check_blank_trial()
            result = self.manage("uninstall", "--level", "delete-app-data", app_id=JOURNAL)
            require(not result["sandbox_retained"], "cannot remove an idle sibling")
            primary.command("windowactivate", "--sync", primary.wid)
            self.frame(primary, "parallel-isolated", "release 3", "restored", SECOND)
        self.project.record("parallel", primary=APP, removed=JOURNAL, signed_sha256=info["digest"])

    def check_blank_trial(self, *, close_early=False):
        name, info = self.build(5, app_id=JOURNAL, blank=True)
        result = self.cli(self.reader, "package", "install", "--package", self.publisher / name,
                          "--public", "trusted.pub", "--data-dir", self.user)
        require(result == info, "blank update changed in transit")
        pending = self.manage("status", app_id=JOURNAL)
        require(pending["needs_confirmation"] and pending["version"] == 5
                and pending["previous"] == 4, "missing blank trial")
        if close_early:
            # A trial still owns the profile lock. Check it through the public
            # CLI before closing the actual window, without touching the store.
            master, terminal = pty.openpty()
            try:
                started = time.monotonic()
                process = subprocess.Popen(self.command(JOURNAL), cwd=self.reader, env=self.env,
                                           stderr=terminal, stdout=subprocess.DEVNULL)
                try:
                    window = X11(self.env, process.pid)
                    busy = self.manage("status", app_id=JOURNAL, reject=True)
                    require("installation busy" in busy.stderr, "trial did not hold its lease")
                    path = self.project.output / "blank-trial-closed.png"
                    subprocess.run(["import", "-window", window.wid, path], env=self.env,
                                   timeout=5, check=True)
                    require(process.poll() is None, "trial stopped before the close gesture")
                    pressed = time.monotonic()
                    window.close()
                    code = process.wait(timeout=10)
                    stopped = time.monotonic()
                finally:
                    if process.poll() is None:
                        process.kill()
                        process.wait()
                os.set_blocking(master, False)
                text = os.read(master, 65536).decode(errors="replace")
            finally:
                os.close(terminal)
                os.close(master)
            self.project.record("trial-user-close", app_id=JOURNAL, version=5, previous=4,
                                signed_sha256=info["digest"], image=path.name, screenshot_sha256=sha256(path),
                                lease_busy=True, exit=code, elapsed_s=round(stopped - started, 3),
                                close_s=round(stopped - pressed, 3))
            require(stopped - started < 30 and code == 1, "expected trial failure before the deadline")
            check_trial_diagnostic(text, JOURNAL, 5, 4, "No usable frame")
        else:
            self.expect_error("No usable frame", app_id=JOURNAL, blank=True, trial=(5, 4))
        state = self.manage("status", app_id=JOURNAL)
        require(state["highest"] == 5 and state["version"] == 4
                and not state["needs_confirmation"], "failed to restore confirmed journal")
        self.window("parallel-journal-recovered", 4, SEPARATE, app_id=JOURNAL)
        if close_early:
            reopened = self.manage("status", app_id=JOURNAL)
            require(reopened["highest"] == 5 and reopened["version"] == 4
                    and not reopened["needs_confirmation"], "reopening lost the version pin")

    def exercise_trial(self):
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
        check_notes_selection(self.manage("status"), self.receipts[2], pending=True)
        # Opening the store can itself trigger recovery. Require the desktop's
        # verified fallback diagnostic before any later CLI query or relaunch.
        self.expect_error(TRIAL_FAILURE, trial=(2, 1))
        recovered = self.manage("status")
        check_notes_selection(recovered, self.receipts[1], pending=False)
        self.window("recovered", 1, FIRST)
        reopened = self.manage("status")
        check_notes_selection(reopened, self.receipts[1], pending=False)
        require(reopened == recovered, "reopening changed the recovered selection")
        self.project.record("trial-recovered", app_id=APP, attempted=2, version=1, highest=2,
                            attempted_sha256=self.receipts[2]["digest"], signed_sha256=recovered["digest"])

    def exercise(self):
        self.exercise_trial()
        with self.serving():
            self.publish(3)
            self.install(3)
        self.window("updated", 3, FIRST, edit=SECOND)
        self.window("updated-reopened", 3, SECOND)
        self.concurrent()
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
