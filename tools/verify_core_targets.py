#!/usr/bin/env python3
"""Cross-check downloaded core-*.zip files without extracting or running binaries.

Pass an expected revision and the evidence archives for one or more jobs.
This checks recorded outcomes, not provenance. Compare the SHA-256 values with
the corresponding GitHub Actions artifacts before relying on a download.
"""
import argparse
import hashlib
import io
import json
from pathlib import Path
import re
import zipfile

from PIL import Image, ImageStat

if __package__:
    from .e2e.foundation_motion import check_navigation, check_reader_progress
    from .e2e.foundation_pixels import reader_pixels
    from .verify_core_evidence import require, verify_lifecycle
else:
    from e2e.foundation_motion import check_navigation, check_reader_progress
    from e2e.foundation_pixels import reader_pixels
    from verify_core_evidence import require, verify_lifecycle


MOBILE = {"android-emulator": "android", "ios-simulator": "ios"}
TARGETS = {"linux", "macos", "windows", "web", *MOBILE}
BROWSERS = ("chromium", "firefox", "webkit")
WELCOME_EXPORT = (193, "568220dc3deb9ba8a0ee44fcbd6a47abee793518dba50ca2d822718f9362d30b")
LEGACY_WELCOME_EXPORT = (194, "8930efcadf1d4e1cdec089a19732b3a7b3814651260198199f8bc4f9cd9451df")
SIGNED_EXPORT = (79, "b10d88e87da15b188e37f69eccaf31542d33eec538a2725e10e302585a2fa01e")
REFERENCE_EXPORTS = [
    (67, "78acea3db99b358c2826cc2bb508024d065f8c83dc33df23b648d18ae0849346"),
    (66, "4e0c0d79c806ec21a283eabbd4a2b500d1022aa6d12e0ebf362141cd8a21b6a1"),
]


def digest(data):
    return hashlib.sha256(data).hexdigest()


def read(z, name):
    return json.loads(z.read(name + ".json"))


def screenshot(z, stem, metadata, system=False):
    raw = z.read(stem + ".png")
    with Image.open(io.BytesIO(raw)) as image:
        require(image.format == "PNG" and max(ImageStat.Stat(image.convert("RGB")).stddev) > 1, stem)
    if not system:
        descriptor = read(z, stem)["data"]["artifact"]
        require(descriptor["byte_size"] == len(raw) and descriptor["sha256"] == digest(raw), stem)
    if "sha256" in metadata:
        require(metadata["sha256"] == digest(raw), stem)
    else:
        require(metadata["bytes"] == len(raw), stem)


def check_inputs(flow, target, name, historical):
    """Check routed controls and capture identities, not only coincidentally equal counts."""
    desktop = target != "web" and target not in MOBILE
    signed = name.startswith("signed-")
    legacy = historical == "four-apps"
    actions = [event[0] for event in flow["actions"]]
    if name.startswith("references-"):
        steps = ("collect nav-reader collect save-as nav-reader nav-files nav-board save-as save-documents "
                 "skin-switch nav-board save-as nav-reader collect save-as save-documents nav-board board-next "
                 "board-remove board-remove nav-files").split()
        frames = {"ref-abandoned", "ref-original", "ref-stale", "ref-revised", "ref-retained"}
    else:
        frames = {"motion-turn", "motion-reverse", "01-reader", "02-board", "03-sidebar", "04-picker",
                  "task-waiting", "task-cancelled", "05-saved"}
        steps = ["nav-board", "nav-reader"]
        if not legacy:
            steps.extend(["article-next", "article-prev"])
        steps.extend(["article-next", "article-prev", "collect"])
        if desktop and not historical:
            frames.add("02-deck")
            # Signed test packages omit the optional separate Deck VM.
            steps.extend(["skin-deck", "nav-reader", "article-next", "article-prev",
                          "skin-deck" if signed else "skin-switch", "nav-board"])
        steps.extend(("skin-switch nav-reader nav-board save-as save-cancel save-as save-documents "
                      "skin-switch nav-reader nav-board save-as skin-switch save-stop "
                      "nav-board save-as save-documents").split())
        if signed:
            frames.update({"06-updated", "07-rolled-back", "08-recovered"})
            steps.extend(["nav-files", "nav-files"])
        elif desktop and not historical:
            frames.add("05-changed")
            steps.append("nav-files")
        steps.extend(["nav-board", "save-as", "save-documents", "nav-board"])
        if signed:
            steps.extend(["nav-files", "nav-board"])
        steps.extend(["nav-board", "save-as", "save-archive"])
        if desktop and not legacy:
            # Earlier reports did not distinguish a clipped button from missing cleanup.
            cleanup = flow.get("cache_cleanup")
            if not historical:
                require(cleanup in ("ui", "cli"), f"{name}: missing cache cleanup route")
            if cleanup == "ui" or (historical and "storage-cleanup-caches" in actions):
                steps.append("storage-cleanup-caches")
        steps.extend(["nav-board", "board-remove"])
    require(actions == steps, f"{name}: unexpected input sequence")
    require(set(flow["captures"]) == frames, f"{name}: missing or unexpected screenshots")


def check_web_boots(flow, name, historical):
    expected = 4 if historical == "four-apps" else 8
    boots = flow["boots"]
    require(name.endswith("-" + flow["browser"]) and len(boots) == (3 if name.startswith("references-") else 5)
            and all(b["instances"] == expected and b["engine"].startswith("JavaScript-C")
                    and b["nodes"] > 0 and b["toHostFrameMs"] > 0 for b in boots),
            f"{name}: expected {expected} live Web instances on every boot")


def verify_mobile(z, prefix, target, flow):
    session = read(z, prefix + "mobile-session")
    require(flow["file_verified"] and len(session["starts"]) == 2
            and session["starts"] == flow["mobile_launches"], "cold start or file")
    require(len(session["routed_inputs"]) == len(flow["actions"]), "mobile inputs")
    for event, action in zip(session["routed_inputs"], flow["actions"]):
        require(event["route"] == "host_input" and [event["id"], event["scene_revision"]] == action,
                "mobile input target or scene")
    for number in (1, 2):
        matrix = read(z, prefix + f"matrix-{number}")
        require(matrix["activeTarget"] == flow["active_target"], "mobile matrix")
    system = flow[MOBILE[target] + "_system"]
    require(system["background_resume"] == "same process", "failed to resume")
    if target == "android-emulator":
        require(system["orientation_restored"] and len(system["points"]) == 2
                and system["landscape_width"] > system["portrait_width"]
                and system["input"] == "adb input tap", "Android system actions")
    else:
        require(system["away_mean_delta"] > 5 and system["resumed_mean_delta"] < 2, "iOS app switch")
        build = read(z, "ios/aarch64-apple-ios-sim-build")
        require(build["platform"] == "IOSSIMULATOR" and build["compiler_defines"]["JS_CODEGEN_NONE"] == "1",
                "iOS compiler and platform")
    return system


def check_save(z, prefix, target, flow, historical):
    require(all(flow[key] for key in ("cancelled", "conflict_preserved", "restarted", "reload")),
            "missing operation")
    receipt = flow["receipt"]
    welcome = LEGACY_WELCOME_EXPORT if historical == "four-apps" else WELCOME_EXPORT
    expected = welcome if target in MOBILE or prefix == "compact/" else SIGNED_EXPORT
    require(receipt["status"] == "saved" and (receipt["bytes"], receipt["sha256"]) == expected
            and receipt["file"] == f"Documents/article-{expected[1][:16]}.txt", "export mismatch")
    # navigation() persists motion.json before the subsequent Reader exercise.
    motion = flow["motion"].copy()
    if historical != "four-apps":
        check_reader_progress(motion.pop("reader_progress", []), count=2)
    check_navigation(motion)
    require(motion["physical_present_ms"] is None and motion == read(z, prefix + "motion"), "motion mismatch")
    watch = flow["task_watch"]
    require(watch["waiting"] == watch["reattached"] and watch["waiting"]["phase"] == "waiting"
            and watch["cancelled"]["phase"] == "finished" and watch["cancelled"]["preparedBytes"] == 0
            and watch["finished"]["preparedBytes"] == receipt["bytes"]
            and watch["finished"]["id"] != watch["waiting"]["id"], "task lifecycle")
    recorded = read(z, prefix + "reader-pixels")
    frame = io.BytesIO(z.read(prefix + "01-reader.png"))
    frame.name = prefix + "01-reader.png"
    pixels = reader_pixels(frame, recorded.pop("layout"))
    require(pixels == flow["reader_pixels"] == recorded, "missing text or changed pixel data")
    result = {"reader_ink": [pixels[key]["ink"] for key in ("article-title", "article-body")],
              "receipt": receipt}
    if target in MOBILE:
        result["system"] = verify_mobile(z, prefix, target, flow)
    elif prefix == "compact/":
        with Image.open(io.BytesIO(z.read(prefix + "03-sidebar.png"))) as image:
            require(image.size == (320, 568), "compact layout size")
    elif target != "web" and historical != "four-apps":
        # The desktop flow now also deletes app data after the restore test.
        *lifecycle, last = flow["lifecycle"]
        verify_lifecycle({**flow, "lifecycle": lifecycle})
        staged = next(e["result"] for e in lifecycle if e["operation"] == "stage" and "result" in e)
        deletion = last.get("result", {})
        require(deletion.get("installation") == staged["installation"]
                and last["operation"] == "uninstall" and deletion.get("data_policy") == "delete"
                and deletion.get("packages_removed") == 1 and deletion.get("app_data_deleted") is True
                and deletion.get("cavetto_home_preserved") is True, "missing app-only deletion receipt")
    else:
        verify_lifecycle(flow)
    return result


def check_flow(z, target, name, require_identity=False, historical=None):
    prefix = name + "/"
    flow = read(z, prefix + "report")
    active = flow["active_target"]
    require(active["engine"] == flow["engine"] == "spidermonkey" and active["framework"] == "foundation"
            and active["os"] == MOBILE.get(target, target), "incorrect engine or target")
    require(flow["physical_present_ms"] is None and len(flow["actions"]) == len(flow["cli_act_round_trip_ms"]),
            "unexpected physical display claim or incomplete timings")
    result = {"inputs": len(flow["actions"]), "screens": len(flow["captures"]), "arch": active["arch"]}
    if require_identity or "engine_checks" in flow:
        checks = flow.get("engine_checks", [])
        expected = 3 if name.startswith("references-") else (5 if name.startswith("signed-") else 2)
        require(len(checks) == expected, "missing Dev CLI engine checks")
        require(all(c["engine"] == "spidermonkey" and c["engine_version"].startswith("JavaScript-C")
                    and c["execution_mode"] == ("web-wasi-worker" if target == "web" else "native-gpui")
                    and c == checks[0] for c in checks), "unexpected engine or changed identity")
        if target == "web":
            require(all(b["engine"] == checks[0]["engine_version"] for b in flow["boots"]),
                    "CLI and Web Worker versions differ")
        result.update(engine_version=checks[0]["engine_version"], verified_launches=len(checks))
    check_inputs(flow, target, name, historical)
    for stem, capture in flow["captures"].items():
        screenshot(z, prefix + stem, capture, target in MOBILE)
    if name.startswith("references-"):
        refs = flow["references"]
        require(refs["stale_reference"] == "denied" and refs["invalid_skin"] == "default"
                and refs["remaining_exports"] == 2
                and [(r["bytes"], r["sha256"]) for r in refs["receipts"]] == REFERENCE_EXPORTS,
                "stale or overwritten article")
    else:
        result.update(check_save(z, prefix, target, flow, historical))
    if target == "web":
        check_web_boots(flow, name, historical)
        result["instances"] = flow["boots"][0]["instances"]
        result.update(version=flow["version"], host_frame_ms=[b["toHostFrameMs"] for b in flow["boots"]])
    return result


def check_uikit(z, target, require_identity=False):
    report = read(z, "uikit-cli-e2e-report")
    shared = report["motion_verified"].get("shared_widths")
    if require_identity or shared:
        require(shared and len(shared) == 3 and shared[0] < shared[1] < shared[2]
                and "hero_in_flight" in report["captures"], "missing live transition")
    prefix = "uikit-cli-screenshots/"
    log = read(z, prefix + "inputs")
    require(report["engine"] == "spidermonkey" and report["overlays_verified"] == 10
            and report["t4_gpu_present_latency_ms"] is None and len(report["captures"]) == (6 if shared else 5)
            and read(z, prefix + "matrix")["activeTarget"]["os"] == target, "UI Kit target")
    actions = log["actions"]
    tween = report["motion_verified"]["tween_lifecycle"]
    split_terminals = require_identity or "terminal_events" in tween
    if split_terminals:
        expected = ["start", "pause", "resume", "finish", "cancel", "start", "cancel"]
        buttons = [e["routedPublicId"] for e in actions if e["routedPublicId"].startswith("showcase-tween-")]
        require(buttons == [f"showcase-tween-{op}-btn" for op in expected], "tween control order")
        require(tween["terminal_events"] == ["track_completed", "track_cancelled"]
                and abs(tween["paused"][0] - 150) <= 1 and abs(tween["resumed"] - 180) <= 1
                and abs(tween["late_cancel"] - 260) <= 1 and abs(tween["restarted"] - 155) <= 1,
                "tween completion and cancellation")
    require(actions == report["routed_inputs"] and len(actions) == (54 if split_terminals else 52)
            and log["scrolls"] == report["scrolls"], "UI Kit input count")
    for event in actions:
        require(event["route"] == "host_input" and event["listenerInvoked"]
                and event["routedPublicId"] == (event["requestedTarget"] or "showcase-dialog"),
                "wrong action target")
    motion = report["motion_verified"]
    require(motion["shared_element_flip"] and motion["virtual_clock_and_trajectory"]
            and motion["motion_spec_report"]["passed"] and motion["transition_and_presence_remount"]
            and abs(tween["paused"][0] - tween["paused"][1]) <= 1
            and abs(tween["finished"] - 260) <= 1 and abs(tween["cancelled"] - 110) <= 1, "animation")
    for entry in report["captures"].values():
        stem = entry["path"].replace(chr(92), "/").rsplit("/", 1)[-1].removesuffix(".png")
        screenshot(z, prefix + stem, entry)
    return {"inputs": len(actions), "scrolls": len(log["scrolls"]), "overlays": report["overlays_verified"],
            "screens": len(report["captures"]), "tween": tween}


def check_replay(z, target):
    base = "host-replay/"
    report = read(z, base + "report")
    recording = z.read(base + "recording.json")
    require(report["matched"] and report["scope"] == "host_input" and not report["fresh_vm_replay"]
            and report["clicks_per_run"] == len(json.loads(recording)["steps"]) == 17
            and report["recording_sha256"] == digest(recording), "wrong replay")
    for mode in ("record", "replay"):
        prefix = base + mode + "/"
        run = read(z, prefix + "run")
        require(run["target"]["os"] == target and run["target"]["engine"] == "spidermonkey"
                and len(run["frames"]) == run["clicks"] == 17
                and all(f["route"] == "host_input" and f["rendered"] >= f["committed"] for f in run["frames"]),
                "unverified replay frames")
        require(len(run["captures"]) == 7, "incomplete replay captures")
        for stem, meta in run["captures"].items():
            require(digest(z.read(prefix + stem + ".png")) == meta["sha256"], "replay screenshot")
        for folder in ("Documents", "Archive"):
            receipt = run["verified_exports"][folder]
            require(receipt["status"] == "saved" and receipt["file"].startswith(folder + "/")
                    and (receipt["bytes"], receipt["sha256"]) == SIGNED_EXPORT, "replay export")
    return {"inputs": 34, "screens": 14, "recording_sha256": digest(recording)}


def verify(path, expected_revision, *, require_identity=False, historical=None):
    require(historical in (None, "four-apps", "eight-apps"), "unknown historical evidence format")
    require_identity = require_identity or historical != "four-apps"
    with zipfile.ZipFile(path) as z:
        require(len(z.namelist()) == len(set(z.namelist())), "duplicate archive entries")
        target = z.read("target.txt").decode().strip()
        revision = z.read("revision.txt").decode().strip()
        require(target in TARGETS and revision == expected_revision, "unexpected target or revision")
        if target in MOBILE:
            names = [MOBILE[target] + "/foundation"]
        else:
            names = [f"{kind}-{host}" for host in (BROWSERS if target == "web" else ("native",))
                     for kind in ("signed", "references")]
        if target == "linux":
            names.append("compact")
        result = {"sha256": digest(path.read_bytes()), "revision": revision,
                  "evidence_format": f"historical-{historical}" if historical else "current",
                  "flows": {name: check_flow(z, target, name, require_identity, historical) for name in names}}
        if target not in MOBILE:
            result["uikit"] = check_uikit(z, target, require_identity)
            result["host_replay"] = check_replay(z, target)
        return target, result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--revision", required=True, help="Expected 40-character Git commit")
    parser.add_argument("--require-identity", action="store_true", help="Require live Dev CLI version checks on every launch")
    parser.add_argument("--historical", choices=("four-apps", "eight-apps"),
                        help="Review archived evidence before Reader progress or desktop Deck tests")
    parser.add_argument("--all", action="store_true", help="Require all six platforms in this run")
    parser.add_argument("files", type=Path, nargs="+")
    args = parser.parse_args()
    if not re.fullmatch("[0-9a-f]{40}", args.revision):
        parser.error("Supply a full Git commit SHA")
    reports = {}
    for path in args.files:
        target, summary = verify(path, args.revision, require_identity=args.require_identity, historical=args.historical)
        require(target not in reports, f"duplicate target: {target}")
        reports[target] = summary
    if args.all:
        require(reports.keys() == TARGETS, f"missing targets: {sorted(TARGETS - reports.keys())}")
    print(json.dumps(reports, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
