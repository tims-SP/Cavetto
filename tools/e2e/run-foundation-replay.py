#!/usr/bin/env python3
"""Record Dev CLI host_input clicks and replay them against an isolated Foundation.

This checks observable business outcomes. It does not restore VM state, force
async scheduling, or compare transient revisions, frame IDs or pixels across runs.
"""
import argparse
from contextlib import ExitStack
import hashlib
import importlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

if __package__:
    from .core_matrix import read_matrix
    foundation = importlib.import_module(".run-foundation-cli", __package__)
else:
    from core_matrix import read_matrix
    foundation = importlib.import_module("run-foundation-cli")

FEED = Path("tests/fixtures/foundation.xml")
FLOW = (
    "article-next article-prev collect skin-switch save-as save-cancel "
    "save-as save-documents nav-board save-as save-documents "
    "nav-board save-as save-archive nav-board board-remove nav-files"
).split()
LABELS = ("article-title", "article-body", "board-count", "board-title", "picker-title",
          "file-list", "skin-switch", "shell-status")
FORMAT = "foundation-host-clicks-v1"
READER = ["article-next", "article-prev"]


class ReplayError(ValueError):
    """A diagnostic about replay metadata or step number, excluding field values."""


def require(ok, reason):
    if not ok:
        raise ReplayError(reason)


def digest(path):
    with Path(path).open("rb") as handle:
        return hashlib.file_digest(handle, "sha256").hexdigest()


def build_identity(args):
    files = {"host": args.web_bridge or args.host, "cli": args.cli, "feed": FEED}
    for name in ("shell", "feed-reader", "staging-board", "file-manager", "home", "images", "books", "video"):
        files[name] = f"dist/{name}.js"
    if args.web_bridge:
        for name in ("foundation", "web-runtime", "spidermonkey", "spidermonkey-worker", "wasi"):
            files[name] = f"platforms/web/cavetto-{name}.js"
        for name in ("cavetto_spidermonkey.wasm", "cavetto_rune_web_host_bg.wasm", "cavetto_rune_web_host.js"):
            files[name] = Path("pkg", name)
    return {key: digest(path) for key, path in files.items()}


def validate_script(script, identity):
    require(script["format"] == FORMAT, "Unsupported replay format")
    require(script["build"] == identity, "Build or feed digest changed")
    require(0 < len(script["steps"]) <= 64, "Empty or excessive input sequence")
    for seq, step in enumerate(script["steps"], 1):
        require(step["seq"] == seq and step["target"] in FLOW and step["action"] == "click"
                and isinstance(step["after"], dict), f"Invalid recorded click at step {seq}")


def compare(seq, target, expected, actual):
    for key in sorted(set(expected) | set(actual)):
        if key not in expected or key not in actual or expected[key] != actual[key]:
            field = key if key in (*LABELS, "active", "receipt") else "unexpected"
            raise ReplayError(f"Divergence at step {seq} ({target}), field {field}")


def inspect_journal(journal, outcomes):
    """Read the actual ordered Runtime journal. Only retain the replayable fields."""
    rec, entries = journal["recording"], journal["entries"]
    require(rec["completeness"] == "complete" and rec["app_id"] == "foundation"
            and len(entries) == rec["entry_count"] == rec["last_rec_seq"] == len(outcomes),
            "Incomplete Dev CLI recording")
    clicks = []
    for index, (entry, outcome) in enumerate(zip(entries, outcomes), 1):
        data = entry["payload"]
        require(entry["family"] == "host_input" and entry["rec_seq"] == index
                and entry["origin_actor"] == "agent" and entry["replay_policy"] == "deterministic"
                and entry["expected_scene_rev"] == outcome["sceneRevision"]
                and data["route"] == "host_input" and data["action"] == "click"
                and data["listener_invoked"] and data["value"] is None
                and data["targetId"] == data["routed_public_id"] == outcome["routedPublicId"],
                f"Unexpected Dev CLI event at step {index}")
        clicks.append({"seq": index, "target": data["targetId"], "action": data["action"]})
    return clicks


def observe(cli, minimum_revision=0, *, saving=False):
    """Use the same completed layout for all stable fields of a checkpoint."""
    def settled():
        obs = cli("observe")
        if not (obs["boundsConsistent"] and obs["sceneRevision"] >= minimum_revision
                and obs["sceneRevision"] == obs["renderedSceneRevision"] == obs["logicalSceneRevision"]):
            return None
        nodes = {}
        pending = [obs["gcp"]["root"]]
        while pending:
            node = pending.pop()
            nodes[node["id"]] = node
            pending.extend(node.get("children", []))
        labels = {key: nodes[key].get("name") for key in LABELS if key in nodes}
        visible = [name for name in ("reader", "board", "files", "home", "images", "books", "video") if name in nodes]
        require(len(visible) == 1, "Expected one active application")
        labels["active"] = visible[0]
        value = nodes.get("file-receipt", {}).get("value")
        if value:
            labels["receipt"] = json.loads(value)
        if saving and not labels.get("receipt"):
            return None
        return labels, obs["renderedSceneRevision"]
    return foundation.until(settled, 20)


def click_script(journal, outcomes, states, *, initial, identity):
    clicks = inspect_journal(journal, outcomes)
    require(len(clicks) == len(states), "Missing observed state after click")
    for step, state in zip(clicks, states):
        step["after"] = state
    return {"format": FORMAT, "build": identity, "initial": initial, "steps": clicks}


def checkpoint_digest(state):
    return hashlib.sha256(json.dumps(state, sort_keys=True, separators=(",", ":")).encode()).hexdigest()


def run_session(args, output, identity, expected=None):
    reader = args.reader_only
    actions = READER if reader else FLOW
    if expected is not None:
        validate_script(expected, identity)
        actions = [step["target"] for step in expected["steps"]]
    if reader:
        require(actions == READER, "Reader replay requires exactly next and previous")
    output.mkdir(parents=True, exist_ok=True)
    platform = "web" if args.web_bridge else {"darwin": "macos", "win32": "windows"}.get(sys.platform, sys.platform)

    def drive(*, host, cli, click, capture, read_file, no_files, storage, snapshots, boots):
        outcomes, states, frames, verified = [], [], [], {}
        with host():
            target = read_matrix(cli, platform)["activeTarget"]
            require(target["framework"] == "foundation", "Wrong application")
            require(no_files(), "Expected an empty library")
            # Navigate before recording so a recording starts with a settled
            # Reader checkpoint and remains independent of Home placement data.
            click("nav-reader")
            first, _ = observe(cli)
            require(first["active"] == "reader" and first["article-body"], "No readable article")
            if expected is not None:
                compare(0, "boot", expected["initial"], first)
            capture("00-reader")
            rec_id = cli("record", "start", "foundation", "--no-source")["recording"]["recording_id"]
            for seq, name in enumerate(actions, 1):
                result = click(name)
                saving = name in ("save-documents", "save-archive")
                state, rendered = observe(cli, result["sceneRevision"], saving=saving)
                if expected is not None:
                    compare(seq, name, expected["steps"][seq - 1]["after"], state)
                if name == "article-next":
                    require(state["article-title"] != first["article-title"], "Reader did not advance")
                if name == "collect":
                    require(state["board-title"] == first["article-title"], "Wrong article collected")
                if name == "save-as":
                    require(first["article-title"] in state["picker-title"], "Wrong picker")
                if name == "save-cancel":
                    require(state["shell-status"] == "Save cancelled" and no_files(), "Cancel wrote a file")
                if saving:
                    receipt = state["receipt"]
                    folder = "Documents" if name == "save-documents" else "Archive"
                    if folder in verified:
                        require(receipt == {"status": "conflict", "file": verified[folder]["file"]},
                                "Missing conditional write conflict")
                    else:
                        require(receipt["status"] == "saved", "Save failed")
                        verified[folder] = receipt
                    saved = verified[folder]
                    path = f"{folder}/article-{saved['sha256'][:16]}.txt"
                    require(saved["file"] == path, "Unexpected library path")
                    actual = read_file(storage / path)
                    require(len(actual) == saved["bytes"] and hashlib.sha256(actual).hexdigest() == saved["sha256"]
                            and actual.decode().startswith(first["article-title"] + "\n")
                            and first["article-body"] in actual.decode(), "Export read-back mismatch")
                if name == "board-remove":
                    require("board-title" not in state, "Reference not removed")
                if reader or saving or name in ("collect", "save-cancel", "nav-files"):
                    capture(f"{seq:02}-{name}")
                outcomes.append(result)
                states.append(state)
                frames.append({"committed": result["sceneRevision"], "rendered": rendered,
                               "route": result["route"], "frame": result.get("frameId")})

            if reader:
                require(states[0]["active"] == "reader" and states[0]["article-body"]
                        and states[0]["article-body"] != first["article-body"], "Reader body did not advance")
                compare(2, "article-prev", first, states[1])
                require(no_files(), "Reader navigation wrote a file")
            else:
                require(set(verified) == {"Documents", "Archive"}, "Missing save destination")
                for saved in verified.values():
                    require(hashlib.sha256(read_file(storage / saved["file"])).hexdigest() == saved["sha256"],
                            "Saved file not retained")
                require(verified["Documents"]["sha256"] == verified["Archive"]["sha256"], "Different exports")
            require(cli("record", "stop")["recording"]["recording_id"] == rec_id, "Recording changed")
            journal = cli("record", "inspect", rec_id)
            script = click_script(journal, outcomes, states, initial=first, identity=identity)
            for name in snapshots:
                shutil.copyfile(args.out / (name + ".png"), output / (name + ".png"))
            evidence = {"target": target, "clicks": len(script["steps"]), "frames": frames,
                        "captures": snapshots, "verified_exports": verified, "physical_present_ms": None,
                        "segments": [{key: segment[key] for key in ("start_seq", "end_seq", "payload_sha256")}
                                     for segment in journal["segments"]]}
            if reader:
                evidence["checkpoint_sha256"] = [checkpoint_digest(state) for state in (first, *states)]
                evidence["session_sha256"] = hashlib.sha256(journal["recording"]["session_id"].encode()).hexdigest()
                if browser:
                    evidence["profile_sha256"] = hashlib.sha256(os.fsencode(profile)).hexdigest()
            if boots:
                evidence.update(browser=args.browser, version=browser.browser.version,
                                engine=boots[0]["engine"], storage=boots[0]["storage"])
            write_json(output / "run.json", evidence)
            return script

    # Keep all launch descriptors, lease caches, logs and recording stores private.
    with tempfile.TemporaryDirectory(prefix="foundation-replay-") as tmp, ExitStack() as stack:
        root = Path(tmp)
        args = argparse.Namespace(**{**vars(args), "out":root / "artifacts"})
        env = dict(os.environ, XDG_RUNTIME_DIR=tmp)
        browser = None
        if args.web_bridge:
            from playwright.sync_api import sync_playwright
            playwright = stack.enter_context(sync_playwright())
            options = {}
            if args.browser == "chromium":
                options.update(executable_path=shutil.which("chromium"))
            viewport = {"width": args.width, "height": args.height}
            if reader:
                # The profile and Host data are separate, newly created directories.
                # Both are destroyed before a second run can start.
                profile = root / "profile"
                profile.mkdir(mode=0o700)
                root = root / "host"
                root.mkdir(mode=0o700)
                browser = playwright[args.browser].launch_persistent_context(profile, viewport=viewport, **options)
            else:
                instance = playwright[args.browser].launch(**options)
                stack.callback(instance.close)
                browser = instance.new_context(viewport=viewport)
            stack.callback(browser.close)
            if reader:
                require(browser.storage_state() == {"cookies": [], "origins": []}, "Nonempty browser profile")
        elif sys.platform.startswith("linux"):
            server = stack.enter_context(foundation.running(
                ["Xvfb", "-displayfd", "1", "-screen", "0", f"{args.width}x{args.height}x24", "-nolisten", "tcp"],
                stdout=subprocess.PIPE, text=True))
            env["DISPLAY"] = ":" + server.stdout.readline().strip()
        return foundation.verify(args, env, root, browser, driver=drive)


def write_json(path, data):
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=Path("target/reports/foundation-replay"))
    parser.add_argument("--replay", type=Path, help="Replay an existing recording against the identical build")
    parser.add_argument("--reader-only", action="store_true",
                        help="verify exactly two Reader clicks and no saved files using a private click script")
    parser.add_argument("--cli", default="target/debug/cavetto-dev")
    parser.add_argument("--host", default="target/debug/cavetto-dev-host")
    parser.add_argument("--web-bridge")
    parser.add_argument("--browser", choices=["chromium", "firefox", "webkit"], default="chromium")
    parser.set_defaults(android_serial=None, ios_udid=None, signed=False, profile="release",
                        feed=FEED, width=880, height=680)
    args = parser.parse_args()
    if sys.platform == "win32":
        args.cli = shutil.which(args.cli) or args.cli
        args.host = shutil.which(args.host) or args.host
    args.out.mkdir(mode=0o700, parents=True, exist_ok=True)
    for name in ("report.json", "failure.json"):
        (args.out / name).unlink(missing_ok=True)
    try:
        verify(args)
    except ReplayError as error:
        write_json(args.out / "failure.json", {"rejected": True, "diagnostic": str(error)})
        raise SystemExit(str(error)) from None


def verify(args):
    output = args.out
    path = args.replay or output / "recording.json"
    if args.replay is None:
        script = run_session(args, output / "record", build_identity(args))
        write_json(path, script)
    require(path.suffix.lower() != ".cavtrace", "Portable traces are view-only. Supply a private click script.")
    script_bytes = path.read_bytes()
    script = json.loads(script_bytes)
    replayed = run_session(args, output / "replay", build_identity(args), script)
    # Avoid passing a replay while concurrent builds replace the executable
    # or an artifact between the preflight digest and the final observation.
    validate_script(script, build_identity(args))
    require(replayed == script, "Recorded inputs or outcomes changed")
    report = {"format": FORMAT, "scope": "host_input", "fresh_vm_replay": False,
              "recording_sha256": hashlib.sha256(script_bytes).hexdigest(),
              "clicks_per_run": len(script["steps"]), "matched": True}
    if args.reader_only:
        report["flow"] = "reader"
        if args.replay is None:
            source, target = [json.loads((output / phase / "run.json").read_bytes()) for phase in ("record", "replay")]
            require(source["session_sha256"] != target["session_sha256"], "Reader replay reused Host session")
            if args.web_bridge:
                require(source["profile_sha256"] != target["profile_sha256"], "Reader replay reused browser profile")
    write_json(output / "report.json", report)
    print("CAVETTO_HOST_REPLAY_PASS", len(script["steps"]), "clicks")


if __name__ == "__main__":
    main()
