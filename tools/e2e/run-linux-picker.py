#!/usr/bin/env python3
"""Exercise one-file consent in an installed, independently signed Linux application.

Build three releases using only the packed SDK and public CLI. Verify the
permission before installation and on update, then drive each application
through XTEST and the real GTK portal. Requires the Linux manager test tools.
"""
from importlib import import_module
import json
from pathlib import Path
import shutil
import tempfile

from dev_credentials import control_env
from manager_publisher import Publisher, package, window_check
from manager_x11 import choose, fingerprint, portal_desktop
from project_sdk import require, sha256

manager = import_module("run-linux-manager")
APP = "org.example.feedcheck"
PICKER = "Open one document for " + APP
VERSIONS = {1: [], 2: ["file.picker"], 3: []}


SOURCE = r"""
import { createSignal } from "solid-js";
import { mount, picker, type PickTextFailure } from "@cavetto/sdk";
import { Button } from "@cavetto/sdk/ui";
import { themes } from "@cavetto/sdk/tokens";

const feedback: Record<PickTextFailure, string> = {
  CANCELLED: "Selection cancelled",
  DENIED: "Permission denied",
  UNSUPPORTED_CAPABILITY: "Picker unavailable",
  BUSY: "Finish the previous selection",
  INVALID_ARGUMENT: "Unknown file type",
  INVALID_FILE: "File type refused",
  INVALID_ENCODING: "Invalid encoding",
  INVALID_CONTENT: "Invalid feed",
  TOO_LARGE: "File too large",
  TIMEOUT: "Request expired",
  IO_ERROR: "Read failed",
};

function FeedCheck() {
  const [busy, setBusy] = createSignal(false);
  const [status, setStatus] = createSignal("Choose a local feed");
  async function inspect(deferred: boolean) {
    setBusy(true);
    setStatus("Waiting for selection");
    if (deferred) await Promise.resolve();
    const result = await picker.pickText({ kind: "feed" });
    setBusy(false);
    // Even a rejected request must not expose a name, file content or path.
    const keys = Reflect.ownKeys(result);
    if (keys.length !== 2 || !keys.includes("ok") || !keys.includes(result.ok ? "text" : "code")) {
      setStatus("Unexpected result fields");
    } else if (!result.ok) {
      setStatus(feedback[result.code]);
    } else {
      const articles = result.text.match(/<(?:item|entry)\b/gi)?.length ?? 0;
      const characters = Array.from(result.text).length;
      setStatus("Articles " + articles + "   Characters " + characters);
    }
  }
  return (
    <column width="full" height="full" padding={32} gap={20}
            background={themes.light.background} color={themes.light.foreground}>
      <label fontSize={24}>Feed Inspector</label>
      <label fontSize={18}>Release RELEASE_NUMBER</label>
      <label fontSize={20}>{status()}</label>
      <Button id="inspect" label="Choose feed" theme="light"
        disabled={busy()} onClick={() => { void inspect(false); }} />
      <Button id="deferred" label="Deferred request" theme="light"
        disabled={busy()} onClick={() => { void inspect(true); }} />
    </column>
  );
}

mount(FeedCheck);
"""


def publish(project, files):
    signing = project.temp / "publisher"
    signing.mkdir(mode=0o700)
    public = signing / "publisher.pub"
    key = signing / "sign.pk8"
    identity = package(project.cli, signing, project.env, "keygen", "--secret", key, "--public", public)
    require(sha256(public) == identity["publisher"], "Unexpected signing identity")
    shutil.copyfile(public, files / public.name)
    for version, capabilities in VERSIONS.items():
        config = dict(id=APP, name="Feed Inspector", version=version, permissions=capabilities)
        (project.root / "cavetto.json").write_text(json.dumps(config) + "\n")
        project.source.write_text(SOURCE.replace("RELEASE_NUMBER", str(version)))
        project.run(["npm", "run", "typecheck"])
        project.run(["npm", "run", "build"])
        archive = signing / f"Feed {version}.cavetto"
        info = package(project.cli, signing, project.env, "pack", "--dist", project.root / "dist",
                       "--secret", key, "--out", archive)
        require(info["id"] == APP and info["version"] == version and info["capabilities"] == capabilities
                and info["publisher"] == identity["publisher"] and info["digest"] == sha256(archive),
                "Signed permission declaration mismatch")
        shutil.copyfile(archive, files / archive.name)
        project.record("signed", version=version, capabilities=capabilities,
                       sha256=info["digest"], source_sha256=sha256(project.source))


def sample(count, *, atom=False):
    if atom:
        entries = "".join(f"<entry><title>Article {i}</title><id>urn:sample:{i}</id>"
                          f"<content>第 {i} 篇 🍵</content></entry>\r\n" for i in range(1, count + 1))
        return ('<feed xmlns="http://www.w3.org/2005/Atom"><title>本地</title>\r\n'
                + entries + '</feed>')
    items = "".join(f"<item><title>Article {i}</title><guid>urn:sample:{i}</guid>"
                    f"<description>Article {i} body</description></item>\n"
                    for i in range(1, count + 1))
    return ('<?xml version="1.0" encoding="UTF-8"?>\n<rss version="2.0"><channel>'
            '<title>订阅</title><link>https://example.test/</link><description>Feed</description>\n'
            + items + '</channel></rss>\n')


class Reader(manager.Manager):
    app_id = APP

    def expected_capabilities(self, version):
        return VERSIONS[version]

    def archive(self, version):
        return self.files / f"Feed {version}.cavetto"

    def install(self, stage, version, *, cancel=False):
        self.offer(stage, version)
        previous = version - 1 if version > 1 else None
        action = "Trust and update" if previous else "Trust and install"
        terms = [APP, "Signature verified", f"Version {version}"]
        if previous:
            terms.append(f"replaces version {previous}")
            if version == 2:
                terms.append("New requests file picker")
            elif version == 3:
                terms.append("No longer requested file picker")
        if VERSIONS[version]:
            terms.extend(["file picker", "You choose each time", "does not receive a path"])
        else:
            terms.append("No additional capabilities requested")
        self.read(stage + "-review", action, "Cancel", conditions=terms)
        fingerprint(self.screen.image, self.publisher, self.env)
        self.record("review", version=version, publisher=self.publisher, capabilities=VERSIONS[version])
        if cancel:
            self.click("Cancel")
            self.read(stage + "-cancelled", "Open", "Install or update")
            self.state(previous)
            return
        self.click(action)
        self.read(stage + "-installed", "Open", "Manage", conditions=("Awaiting first launch",))
        self.state(version, trial=True, previous=previous)

    def request(self, app, stage, message, *, path=None, dialog=False, cancel=False, deferred=False):
        label = "Deferred request" if deferred else "Choose feed"
        point = self.screen.read(app, stage + "-button", locate=label)
        app.click(*point)
        self.record("click", button=label, point=point)
        if dialog:
            choose(app, PICKER, path, cancel_button=cancel)
        self.screen.read(app, stage + "-result", conditions=("Feed Inspector", message))
        self.record("outcome", stage=stage, observed=message, chooser=dialog)

    def ready(self, app, stage, version):
        self.screen.read(app, stage + "-ready", conditions=("Feed Inspector", f"Release {version}",
                                                           "Choose a local feed"))

    def denied(self, stage, version):
        with self.launch(stage, version, previous=version-1 or None) as app:
            self.ready(app, stage, version)
            self.request(app, stage, "Permission denied")

    def inspect(self, stage, documents, *, restart=False):
        with self.launch(stage, 2, previous=1) as app:
            self.ready(app, stage, 2)
            self.request(app, stage + "-deferred", "Permission denied", deferred=True)
            self.request(app, stage + "-cancel", "Selection cancelled", dialog=True, cancel=True)
            if not restart:
                self.request(app, stage + "-closed", "Read failed", dialog=True)
                invalid = (
                    ("wrong.txt", sample(1).encode("utf-8"), "File type refused"),
                    ("encoding.xml", b"\xff\xfe\x80", "Invalid encoding"),
                    ("content.xml", b"<example/>", "Invalid feed"),
                    ("large.rss", b"x" * (2 * 1024 * 1024 + 1), "File too large"),
                )
                for name, content, outcome in invalid:
                    path = documents / name
                    path.write_bytes(content)
                    self.request(app, stage + "-" + path.stem, outcome, dialog=True, path=path)
            # An edit to the same external file is invisible until another
            # explicit choice. The application only shows aggregate counts.
            path = documents / "reader.xml"
            previous = None
            for count in ((5,) if restart else (2, 3)):
                text = sample(count, atom=restart)
                path.write_bytes((b"\xef\xbb\xbf" if restart else b"") + text.encode("utf-8"))
                if previous:
                    self.screen.read(app, stage + "-before-reselect", conditions=("Feed Inspector", previous))
                expected = f"Articles {count} Characters {len(text)}"
                self.request(app, stage + f"-read-{count}", expected, dialog=True, path=path)
                previous = expected

    def access(self, stage, expected, reasons):
        data = self.fetch("access", "--id", APP, "--data-dir", self.profile,
                          "--capability", "file.picker", "--history")
        review = data["review"]
        require(data["changed"] is False and review["app"] == self.versions[2]
                and review["capability"] == "file.picker" and review["state"] == expected,
                "Wrong reader installation or permission state")
        events = [event["envelope"] for event in data["history"]]
        require([event["payload"]["reason"] for event in events] == reasons
                and all(event["origin"] == {"actor": "user", "channel": "host_ui"}
                        and event["payload"]["capability_id"] == "file.picker" for event in events),
                "Unexpected permission history or actor")
        self.record("permission", stage=stage, state=expected, reasons=reasons)

    def feed_settings(self, stage, *, restore=False):
        action = "Allow requests" if restore else "Block requests"
        warning = "Feed requests are blocked" if restore else "can ask you to choose a feed"
        blocked = ["block_requested", "blocked"]
        self.click("Manage")
        self.read(stage + "-settings", "Feed requests", missing=("Storage access",))
        self.click("Feed requests")
        self.read(stage + "-review", action, "Cancel", conditions=(warning,))
        self.click("Cancel")
        self.read(stage + "-cancelled", "Feed requests", conditions=("No permission changes",))
        self.access(stage + "-unchanged", "denied" if restore else "not_requested",
                    blocked if restore else [])
        self.click("Feed requests")
        self.read(stage + "-retry", action, "Cancel", conditions=(warning,))
        self.click(action)
        result = "Feed requests allowed" if restore else "Feed requests blocked"
        self.read(stage + "-complete", "Open", "Manage", conditions=(result,))
        self.access(stage, "not_requested" if restore else "denied",
                    blocked + ["restore_requested", "ask_each_time"] if restore else blocked)

    def exercise(self, documents):
        with self.session("first-"):
            self.read("empty", "Install or update", conditions=("No installed apps",))
            self.state(0)
            self.install("denied", 1)
            self.denied("not-declared", 1)
            self.install("candidate", 2, cancel=True)
            self.denied("unchanged", 1)
            self.install("declared", 2)
            self.inspect("selected", documents)
            self.feed_settings("block")
        with self.session("restart-"):
            self.read("library", "Open", "Install or update", conditions=("Enabled",))
            self.denied("blocked-after-restart", 2)
            self.feed_settings("restore", restore=True)
            self.inspect("again", documents, restart=True)
            self.install("removed", 3)
            self.denied("no-longer-declared", 3)
            self.change("delete", "Uninstall and delete data", "cannot undo", "deleted private app data")
            self.state(None)
        self.record("complete", app_removed=True, private_data_removed=True, desktop_exit=0)


def run(args, work, root):
    executable = args.desktop.resolve(strict=True)
    project = Publisher(args, work, "linux-picker", ["bin/cavetto-dev"], report={
        "desktop_sha256": sha256(executable), "display": "Linux Xvfb", "chooser": "XDG GTK",
    })
    files = root / "consumer"
    files.mkdir(mode=0o700)
    publish(project, files)
    # The SDK workspace may live on /dev/shm. Core correctly refuses every
    # file under /dev, independent of extension, size or encoding. Put only
    # the disposable user documents in a regular directory outside the profile.
    with tempfile.TemporaryDirectory(prefix="cavetto-feeds-", dir="/tmp") as documents, \
            portal_desktop(root, control_env(), args.portal_prefix.resolve(strict=True)) as env:
        reader = Reader(project, executable, files, env, versions=tuple(VERSIONS))
        reader.exercise(Path(documents))


if __name__ == "__main__":
    window_check(__doc__, run)
