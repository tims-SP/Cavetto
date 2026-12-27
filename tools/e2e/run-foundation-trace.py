"""Record Reader navigation through Dev CLI, stop the Host, then inspect offline.

Run from the checkout root with release JS bundles and a fresh output directory.
The Linux native target requires an X display. With --web-bridge, also reopen
the exported file and its annotations in clean offline browser contexts.
For independent execution use run-foundation-replay.py --reader-only --replay
<out>/recording.json with the same build. Keep this click script private.
"""
import argparse
from contextlib import ExitStack
import importlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

replay = importlib.import_module("run-foundation-replay")
foundation = replay.foundation


def offline_report(script, *inputs, out, chromium):
    command = [sys.executable, Path(__file__).with_name(script), *inputs, "--out", out]
    if chromium:
        command += ["--chromium", chromium]
    result = subprocess.run(command, check=True, text=True, stdout=subprocess.PIPE, timeout=120)
    return json.loads(result.stdout.splitlines()[-1])


def run(args):
    identity = replay.build_identity(args)
    args.out.mkdir(mode=0o700, parents=True)
    journal = args.out / "inspect.json"
    frame = args.out / "first.png"
    second = args.out / "second.png"
    evidence = {}

    with tempfile.TemporaryDirectory() as private, ExitStack() as stack:
        root = Path(private)
        env = foundation.control_env(base=dict(os.environ, XDG_RUNTIME_DIR=private))
        browser = None
        if args.web_bridge:
            from playwright.sync_api import sync_playwright
            playwright = stack.enter_context(sync_playwright())
            instance = playwright.chromium.launch(executable_path=args.chromium)
            stack.callback(instance.close)
            browser = instance.new_context(viewport={"width": args.width, "height": args.height})
            stack.callback(browser.close)

        def drive(*, host, cli, click, capture, snapshots, boots, **_):
            with host():
                click("nav-reader")
                initial, _ = replay.observe(cli)
                started = cli("record", "start", "foundation", "--no-source")["recording"]
                forward = click("article-next")
                after, rendered = replay.observe(cli, forward["sceneRevision"])
                replay.require(initial["article-title"] != after["article-title"], "Reader did not advance")
                capture("first")
                backward = click("article-prev")
                restored, returned = replay.observe(cli, backward["sceneRevision"])
                replay.require(initial["article-title"] == restored["article-title"], "Reader did not return")
                other = cli("capture", "--mode", "render", "--out", str(second))
                second_source = "canvas_readback" if args.web_bridge else "offscreen_scene"
                other_link = other.get("recordingStep")
                replay.require(other["captureSource"] == second_source and other_link
                               and other_link["rec_seq"] == 2 and other_link["scene_revision"] == returned,
                               "Render was not linked to the second Reader action")
                if browser:
                    from foundation_pixels import reader_pixels
                    layout = {}
                    for name in ("indicator-reader", "article-title", "article-body"):
                        hit = cli("query", "--id", name)
                        replay.require(hit["boundsConsistent"] and len(hit["matches"]) == 1
                                       and hit["sceneRevision"] == hit["renderedSceneRevision"] == returned,
                                       "Preview layout changed after the Reader capture")
                        layout[name] = hit["matches"][0]["bounds"]
                    evidence["reader_pixels"] = reader_pixels(second, layout)
                stopped = cli("record", "stop")["recording"]
                replay.require(stopped["recording_id"] == started["recording_id"], "Recording changed")
                # Preserve the full Dev CLI receipt, including its operation version.
                with journal.open("xb") as stream:
                    subprocess.run([args.cli, "--ready-file", root / "ready.json", "record", "inspect",
                                    stopped["recording_id"]], env=env, stdout=stream, check=True, timeout=30)
                inspected = json.loads(journal.read_bytes())["data"]
                # The trusted test entry uses the same observed checkpoints as
                # Foundation replay. Never embed these in the portable file.
                script = replay.click_script(inspected, [forward, backward], [after, restored],
                                             initial=initial, identity=identity)
                replay.write_json(args.out / "recording.json", script)
                evidence["click_script_sha256"] = replay.digest(args.out / "recording.json")
                evidence["checkpoint_sha256"] = [replay.checkpoint_digest(state)
                                                 for state in (initial, after, restored)]
                if browser:
                    manifest = inspected["recording"]["manifest"]
                    boot, = boots
                    replay.require(manifest["execution_mode"] == "web-wasi-worker"
                                   and manifest["engine_version"] == boot["engine"]
                                   and boot["instances"] == 8, "Recording does not match the Web Preview Worker")
                    evidence["web_preview"] = {
                        "browser": browser.browser.version, "engine": boot["engine"],
                        "instances": boot["instances"], "storage": boot["storage"],
                        "execution_mode": manifest["execution_mode"], "renderer": other["gpuRenderer"],
                    }
                data = json.loads(frame.with_suffix(".json").read_bytes())["data"]
                source = "canvas_readback" if args.web_bridge else "window_frame"
                replay.require(data["captureSource"] == source, "Expected a live frame")
                link = data.get("recordingStep")
                replay.require(link and link["rec_seq"] == 1 and link["scene_revision"] == rendered
                               and link["sha256"] == snapshots["first"]["sha256"],
                               "Frame was not linked to the first rendered Reader action")
                evidence.update(recording_id=stopped["recording_id"], steps=stopped["entry_count"],
                                source=source, scene_revision=rendered, capture_step=link["rec_seq"],
                                second_source=second_source, second_scene_revision=returned,
                                second_step=other_link["rec_seq"])

        foundation.verify(args, env, root, browser, driver=drive)

    replay.require(identity == replay.build_identity(args), "Host, CLI, feed or app bundles changed")
    viewed = offline_report("run-trace-viewer.py", journal, frame, "--linked", "--second", second,
                            out=args.out / "offline", chromium=args.chromium)
    report = {"build_sha256": identity, **evidence, "viewer": viewed}
    if args.web_bridge:
        # After both browsers close, aim the test drag at the title's actual
        # pixel bounds. The viewer only imports files, with no live endpoint.
        paired = args.out / "offline" / "both.cavtrace"
        region = report["reader_pixels"]["article-title"]["area"]
        marks = offline_report("run-trace-annotations.py", paired, "--region", *map(str, region),
                               out=args.out / "annotation-check", chromium=args.chromium)
        replay.require(marks["trace_sha256"] == viewed["paired_trace_sha256"]
                       and marks["frame_sha256"] == viewed["second_frame_sha256"]
                       and marks["rgba_sha256"] == viewed["second_rgba_sha256"]
                       and marks["rec_seq"] == report["second_step"]
                       and marks["network_requests"] == viewed["network_requests"] == 0,
                       "Offline annotations diverged from the original Web Preview capture")
        report["annotations"] = marks
    replay.write_json(args.out / "report.json", report)
    print(json.dumps(report))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", required=True, type=Path, help="new private folder, contains raw receipts")
    parser.add_argument("--host", default="target/debug/cavetto-dev-host")
    parser.add_argument("--cli", default="target/debug/cavetto-dev")
    parser.add_argument("--web-bridge")
    parser.add_argument("--chromium", default=shutil.which("chromium"))
    parser.set_defaults(android_serial=None, ios_udid=None, signed=False, profile="release",
                        feed=replay.FEED, width=880, height=680)
    run(parser.parse_args())
