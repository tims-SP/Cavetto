"""Offline signed picker reinstall. Supply an unpacked SDK alongside its node_modules."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from manager_publisher import package
from manager_x11 import Screen, choose, portal_desktop, running
from project_sdk import require, sha256
from project_x11 import X11

APP = "org.example.reinstall"
CAP = "file.picker"
ATOM = ('<feed xmlns="http://www.w3.org/2005/Atom"><title>Demo</title>'
        '<entry><title>Test</title><id>urn:test</id><content>Test body</content></entry></feed>')
SOURCE = """
import {createSignal} from "solid-js";
import {mount, picker, storage} from "@cavetto/sdk";
import {Button} from "@cavetto/sdk/ui";
import {themes} from "@cavetto/sdk/tokens";

function Check() {
  const saved = storage.get("marker");
  const [state, show] = createSignal(!saved.ok ? "Storage error" :
    saved.value === null ? "Empty profile" : saved.value === "sample" ? "Marker restored" : "Unexpected data");
  const save = () => show(storage.set("marker", "sample").ok ? "Marker saved" : "Save error");
  async function pick() {
    const result = await picker.pickText({kind:"feed"});
    if (Reflect.ownKeys(result).length !== 2) show("Unexpected fields");
    else if (result.ok) show(result.text === EXPECTED_ATOM ? "Atom selected" : "Unexpected document");
    else show(result.code === "DENIED" ? "Permission denied" :
      result.code === "CANCELLED" ? "Selection cancelled" : result.code);
  }
  return <column width="full" height="full" padding={32} gap={20}
                 background={themes.light.background} color={themes.light.foreground}>
    <label fontSize={24}>Feed Inspector</label>
    <label fontSize={20}>{state()}</label>
    <Button id="save" label="Save marker" theme="light" onClick={save} />
    <Button id="pick" label="Choose feed" theme="light" onClick={() => { void pick(); }} />
  </column>;
}
mount(Check);
"""


def publish(args, root, env):
    """Create one disposable publisher. Only transfer public inputs to the recipient."""
    with tempfile.TemporaryDirectory() as work:
        work = Path(work)
        (work / "src").mkdir()
        (work / "src/main.tsx").write_text(SOURCE.replace("EXPECTED_ATOM", json.dumps(ATOM)))
        (work / "package.json").write_text(json.dumps(dict(private=True, name=APP, type="module")))
        (work / "cavetto.json").write_text(json.dumps(dict(
            id=APP, version=1, name="Feed Inspector", permissions=["storage.app", CAP])))
        options = dict(strict=True, noEmit=True, target="ES2022", lib=["ES2023"], module="ESNext",
                       types=[], moduleResolution="bundler", jsx="react-jsx", jsxImportSource="@cavetto/sdk")
        (work / "tsconfig.json").write_text(json.dumps(dict(compilerOptions=options, include=["src"])))
        modules = work / "node_modules"
        for name in ("solid-js", "@solidjs/universal", "@solidjs/signals", "seroval", "seroval-plugins"):
            shutil.copytree(args.sdk.parent / "node_modules" / name, modules / name)
        sdk = modules / "@cavetto/sdk"
        shutil.copytree(args.sdk / "dist", sdk / "dist")
        shutil.copyfile(args.sdk / "package.json", sdk / "package.json")
        built = subprocess.run(["node", args.sdk / "dist/cli.mjs", "build"], env=env, cwd=work,
                               capture_output=True, timeout=90)
        require(built.returncode == 0, "Offline SDK build failed")
        package(args.cli, work, env, "keygen", "--secret", "sign.pk8", "--public", root / "key.pub")
        archive = root / "app.cavetto"
        info = package(args.cli, work, env, "pack", "--secret", "sign.pk8", "--out", archive)
        require(info["id"] == APP and info["version"] == 1 and info["digest"] == sha256(archive)
                and info["publisher"] == sha256(root / "key.pub")
                and sorted(info["capabilities"]) == [CAP, "storage.app"], "Wrong signed declaration")
        return info


def exercise(args, root, env, info, record):
    profile = root / "profile"
    target = ["--id", APP, "--data-dir", profile]
    screen = Screen(root / "frame.png", env, lambda name, path: record(name, frame=sha256(path)))
    document = root / "sample.atom"
    document.write_text(ATOM)
    original = sha256(document)

    def run(op, *options):
        return package(args.cli, root, env, op, *options)

    def access(*change):
        return run("access", *target, "--capability", CAP, *change)

    def launch(stage, expected, action):
        with running([args.desktop, "--app", APP, "--data-dir", profile], root, env) as process:
            window = X11(env, process.pid)
            screen.read(window, stage + "-ready", conditions=("Feed Inspector", expected))
            label = "Save marker" if action == "save" else "Choose feed"
            window.click(*screen.read(window, stage + "-button", locate=label))
            if action in ("cancel", "select"):
                choose(window, "Open one document for " + APP, document if action == "select" else None,
                       cancel_button=action == "cancel")
            result = {"save": "Marker saved", "denied": "Permission denied",
                      "cancel": "Selection cancelled", "select": "Atom selected"}[action]
            screen.read(window, stage + "-result", conditions=("Feed Inspector", result))
            window.close()
            require(process.wait(timeout=30) == 0, "App did not exit cleanly")
            record(stage, before=expected, result=result)
        require(not run("status", *target)["needs_confirmation"], "Unconfirmed launch")

    previous = None
    for stage, expected in (("initial", "Empty profile"), ("retain", "Marker restored"),
                            ("delete-app-data", "Empty profile")):
        selected = run("install", "--package", "app.cavetto", "--public", "key.pub", "--data-dir", profile)
        require(selected == info, "Changed signed archive")
        require(run("status", *target)["needs_confirmation"], "Missing trial")
        launch(stage, expected, "save" if previous is None else "cancel")
        review = access("--history")
        fresh = review["review"]
        require(not review["changed"] and fresh["app"] == info and fresh["capability"] == CAP,
                "Wrong picker review")
        require(fresh["state"] == "not_requested" and not review["history"], "Inherited picker decision")
        require(fresh["review_id"] != previous, "Reused installation identity")
        if previous is not None:
            launch(stage + "-pick", expected, "select")
            require(access("--history") == review, "Selection created a standing grant")
        record(stage + "-review", state=fresh["state"], history=len(review["history"]))
        previous = fresh["review_id"]
        blocked = access("--block", previous)
        require(blocked["changed"] and blocked["review"]["state"] == "denied", "Block failed")
        readback = access("--history")
        require(not readback["changed"] and readback["review"] == blocked["review"], "Block not persisted")
        events = [event["envelope"] for event in readback["history"]]
        reasons = [event["payload"]["reason"] for event in events]
        require(reasons == ["block_requested", "blocked"]
                and all(event["origin"] == {"actor": "agent", "channel": "cli"}
                        and event["payload"]["capability_id"] == CAP for event in events),
                "Unexpected permission history or origin")
        record(stage + "-decision", origin="cli", reasons=reasons)
        launch(stage + "-blocked", "Empty profile" if stage == "delete-app-data" else "Marker restored", "denied")
        level = "retain" if stage == "initial" else "delete-app-data"
        run("uninstall", *target, "--level", level)
        status = run("status", *target)
        require(not status["installed"] and status["sandbox_retained"] == (level == "retain"),
                "Unexpected uninstall state")
        require(sha256(document) == original, "Changed input document")
        record("uninstalled", level=level, sandbox_retained=status["sandbox_retained"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("desktop", "cli", "sdk", "out"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--portal-prefix", type=Path, default=Path("/usr"))
    args = parser.parse_args()
    for name in ("desktop", "cli", "sdk", "portal_prefix"):
        setattr(args, name, getattr(args, name).resolve(strict=True))
    args.out.mkdir(mode=0o700, parents=True, exist_ok=False)
    events = []

    def record(event, **fields):
        events.append(dict(event=event, **fields))
        (args.out / "summary.json").write_text(json.dumps(events, indent=2) + "\n")
        print(event, flush=True)

    with tempfile.TemporaryDirectory(dir="/tmp") as temp:
        root = Path(temp)
        env = dict(PATH=os.environ["PATH"], HOME=temp, TMPDIR=temp, LANG="C.UTF-8",
                   LD_LIBRARY_PATH=os.getenv("LD_LIBRARY_PATH", ""))
        info = publish(args, root, env)
        record("signed", digest=info["digest"], cli=sha256(args.cli), desktop=sha256(args.desktop))
        with portal_desktop(root, env, args.portal_prefix) as session:
            exercise(args, root, session, info, record)
    record("complete")


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        # Avoid echoing subprocess arguments, temporary filenames or GTK history.
        raise SystemExit(f"{type(error).__name__}: check the last event in summary.json") from None
