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
    from .collect_standard_baseline import validate_measurements, validate_suite_cell
    from .e2e.effect_pixels import check_effect_pixels, validate_effect_stats
    from .verify_remount import check_remount, verify_remount_pair
    from .e2e.uikit_anchors import PANELS, verify_press
    from .e2e.uikit_viewport import (
        PICKERS, PICKER_PHASES, chart_pixels, picker_targets, separator_pixels, uikit_frame,
        vector_pixels, verify_controls, verify_picker, verify_selections,
    )
    from .e2e.foundation_exports import REFERENCE_EXPORTS, SIGNED_EXPORT, WELCOME_EXPORT
    from .e2e.foundation_motion import check_navigation, check_reader_progress
    from .e2e.foundation_pixels import reader_pixels
    from .verify_core_evidence import (
        require, verify_backend, verify_canvas_boot, verify_lifecycle, verify_live_draw,
        verify_menu_actions, verify_provider_access,
    )
else:
    from collect_standard_baseline import validate_measurements, validate_suite_cell
    from e2e.effect_pixels import check_effect_pixels, validate_effect_stats
    from verify_remount import check_remount, verify_remount_pair
    from e2e.uikit_anchors import PANELS, verify_press
    from e2e.uikit_viewport import (
        PICKERS, PICKER_PHASES, chart_pixels, picker_targets, separator_pixels, uikit_frame,
        vector_pixels, verify_controls, verify_picker, verify_selections,
    )
    from e2e.foundation_exports import REFERENCE_EXPORTS, SIGNED_EXPORT, WELCOME_EXPORT
    from e2e.foundation_motion import check_navigation, check_reader_progress
    from e2e.foundation_pixels import reader_pixels
    from verify_core_evidence import (
        require, verify_backend, verify_canvas_boot, verify_lifecycle, verify_live_draw,
        verify_menu_actions, verify_provider_access,
    )


MOBILE = {"android-emulator": "android", "ios-simulator": "ios"}
TARGETS = {"linux", "macos", "windows", "web", *MOBILE}
BROWSERS = ("chromium", "firefox", "webkit")


def digest(data):
    return hashlib.sha256(data).hexdigest()


def read(z, name):
    return json.loads(z.read(name + ".json"))


def capture_operation(reply, generation, seen, stem):
    """A screenshot must come from its own completed CLI capture."""
    artifact = reply["data"]["artifact"]
    operation = reply.get("operationId")
    session = reply.get("sessionId")
    require(reply.get("ok") is True and reply.get("status") == "completed"
            and all(isinstance(value, str) and value for value in (operation, session, generation))
            and operation == artifact.get("operation_id") and operation not in seen
            and session == artifact.get("session_id") and generation == artifact.get("generation_id"),
            f"{stem}: invalid or reused capture receipt")
    seen.add(operation)


def screenshot(z, stem, metadata, system=False, operations=None, *, source=None):
    raw = z.read(stem + ".png")
    with Image.open(io.BytesIO(raw)) as image:
        require(image.format == "PNG" and max(ImageStat.Stat(image.convert("RGB")).stddev) > 1, stem)
        dimensions = image.size
        if "size" in metadata:
            require(list(image.size) == metadata["size"], f"{stem}: wrong image size")
    reply = None
    if not system:
        reply = read(z, stem)
        if operations is not None:
            require(metadata.get("capture") == "dev-cli", f"{stem}: expected CLI capture")
            capture_operation(reply, metadata.get("generation"), operations, stem)
        descriptor = reply["data"]["artifact"]
        if source:
            data = reply["data"]
            require(data.get("captureSource") == source and descriptor.get("kind") == "frame_png"
                    and (data.get("width"), data.get("height")) == dimensions,
                    f"{stem}: mismatched UI Kit capture source, kind or dimensions")
        require(descriptor["byte_size"] == len(raw) and descriptor["sha256"] == digest(raw), stem)
    if "sha256" in metadata:
        require(metadata["sha256"] == digest(raw), stem)
    else:
        require(metadata["bytes"] == len(raw), stem)
    return reply


def native_recovery_steps(flow):
    """Bind the Activity follow control to the interrupted task observed after restart."""
    recovery = flow.get("native_recovery")
    task = recovery.get("task") if isinstance(recovery, dict) else None
    require(isinstance(task, str) and re.fullmatch(r"[0-9a-f]{8}", task)
            and recovery.get("outcome") == "unknown" and recovery.get("publication_unchanged") is True,
            "missing or invalid native recovery evidence")
    # Activity requires a unique eight-character label among recent Files tasks.
    # This publication follows a cancelled attempt and a separate, successful retry.
    watch = flow.get("task_watch")
    require(isinstance(watch, dict), "missing save task history")
    for phase in ("waiting", "reattached", "cancelled", "retry", "finished"):
        snapshot = watch.get(phase)
        prior = snapshot.get("id") if isinstance(snapshot, dict) else None
        require(isinstance(prior, str) and len(prior) >= 8 and prior[:8] != task,
                "missing or ambiguous save task history")
    return ["nav-board", "save-as", "save-documents", "nav-activity", "activity-follow-" + task,
            "activity-open-files", "nav-files", "nav-activity", "activity-open-files", "nav-files"]


def check_inputs(flow, target, name):
    """Check routed controls and capture identities, not only coincidentally equal counts."""
    desktop = target != "web" and target not in MOBILE
    signed = name.startswith("signed-")
    require(all(isinstance(event, list) and len(event) == 2 and type(event[1]) is int and event[1] > 0
                for event in flow["actions"]), f"{name}: invalid action revision")
    actions = [event[0] for event in flow["actions"]]
    if name.startswith("references-"):
        steps = ("nav-reader collect nav-reader collect save-as nav-reader nav-files nav-board save-as save-documents "
                 "skin-switch nav-reader nav-board save-as nav-reader collect save-as save-documents "
                 "nav-reader nav-board board-next board-remove board-remove nav-files").split()
        frames = {"ref-abandoned", "ref-original", "ref-stale", "ref-revised", "ref-retained"}
    else:
        frames = {"00-home", "00-apps", "00-activity", "00-control", "00-settings-light",
                  "motion-turn", "motion-reverse", "01-reader", "02-board", "03-sidebar", "04-picker",
                  "task-waiting", "task-cancelled", "05-saved"}
        steps = ("nav-apps nav-activity nav-control nav-settings theme-light theme-dark nav-home nav-reader "
                 "nav-board nav-reader article-next article-prev article-next article-prev collect").split()
        if desktop:
            frames.add("02-deck")
            # Signed test packages omit the optional separate Deck VM.
            steps.extend(["skin-deck", "nav-reader", "article-next", "article-prev",
                          "skin-deck" if signed else "skin-switch", "nav-board"])
        steps.extend("skin-switch nav-reader nav-board save-as save-cancel".split())
        if target == "web":
            steps.extend(["nav-activity", "nav-home", "nav-reader", "nav-board"])
        steps.extend(("save-as save-documents "
                      "skin-switch nav-reader nav-board save-as skin-switch save-stop "
                      "nav-board save-as save-documents").split())
        if signed:
            frames.update({"06-updated", "07-rolled-back", "08-recovered"})
            steps.extend(native_recovery_steps(flow) if desktop else ["nav-files", "nav-files"])
        elif desktop or target == "web":
            frames.add("05-changed")
            steps.append("nav-files")
        steps.extend(["nav-board", "save-as", "save-documents", "nav-board"])
        if signed:
            steps.append("nav-files")
            if desktop:
                verify_provider_access(flow, target)
                frames.add("09-access-denied")
                if target == "linux":
                    frames.add("10-access-restored")
                else:
                    # Save while the v1 consent is valid. Only Linux automates local approval.
                    steps.extend(["nav-board", "save-as", "save-archive"])
            steps.append("nav-board")
            if desktop:
                steps.extend(["nav-apps"] * 3)
        steps.append("nav-board")
        if signed and desktop and target != "linux":
            steps.append("nav-files")
        else:
            steps.extend(["save-as", "save-archive"])
        if desktop:
            cleanup = flow.get("cache_cleanup")
            require(cleanup in ("ui", "cli"), f"{name}: missing cache cleanup route")
            if cleanup == "ui":
                steps.append("storage-cleanup-caches")
        steps.extend(["nav-board", "board-remove"])
    require(actions == steps, f"{name}: unexpected input sequence")
    require(set(flow["captures"]) == frames, f"{name}: missing or unexpected screenshots")


def check_web_boots(flow, name):
    expected = 8
    boots = flow["boots"]
    starts = 2 if name.startswith("development-") else 3 if name.startswith("references-") else 5
    require(name.endswith("-" + flow["browser"]) and len(boots) == starts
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


def check_development(flow, target, saved, changed):
    profile = "web-wasi-debug" if target == "web" else "debug"
    require(flow.get("profile") == "debug" and flow["active_target"].get("buildProfile") == profile
            and "lifecycle" not in flow, "expected unsigned debug host")
    require(saved["sessionId"] == changed["sessionId"]
            and saved["data"]["artifact"]["generation_id"] == "gen-1"
            and changed["data"]["artifact"]["generation_id"] == "gen-2",
            "expected save then edit in the same session")


def check_save(z, prefix, target, flow):
    require(all(flow[key] for key in ("cancelled", "conflict_preserved", "restarted", "reload")),
            "missing operation")
    receipt = flow["receipt"]
    expected = WELCOME_EXPORT if target in MOBILE or prefix == "compact/" else SIGNED_EXPORT
    require(receipt["status"] == "saved" and (receipt["bytes"], receipt["sha256"]) == expected
            and receipt["file"] == f"Documents/article-{expected[1][:16]}.txt", "export mismatch")
    # navigation() persists motion.json before the subsequent Reader exercise.
    motion = flow["motion"].copy()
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
    elif prefix.startswith("development-"):
        check_development(flow, target, read(z, prefix + "05-saved"), read(z, prefix + "05-changed"))
    elif prefix == "compact/":
        with Image.open(io.BytesIO(z.read(prefix + "03-sidebar.png"))) as image:
            require(image.size == (320, 568), "compact layout size")
    elif target != "web":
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


def check_flow(z, target, name):
    prefix = name + "/"
    flow = read(z, prefix + "report")
    active = flow["active_target"]
    verify_backend(active, target)
    require(active["engine"] == flow["engine"] == "spidermonkey" and active["framework"] == "foundation"
            and active["os"] == MOBILE.get(target, target), "incorrect engine or target")
    require(flow["physical_present_ms"] is None and len(flow["actions"]) == len(flow["cli_act_round_trip_ms"]),
            "unexpected physical display claim or incomplete timings")
    result = {"inputs": len(flow["actions"]), "screens": len(flow["captures"]), "arch": active["arch"]}
    checks = flow.get("engine_checks", [])
    expected = 3 if name.startswith("references-") else (5 if name.startswith("signed-") else 2)
    require(len(checks) == expected, "missing Dev CLI engine checks")
    require(all(c["engine"] == "spidermonkey" and c["engine_version"].startswith("JavaScript-C")
                and c.get("backend") == "rune" and c["execution_mode"] == active["executionMode"]
                and c == checks[0] for c in checks), "unexpected engine or changed identity")
    if target == "web":
        require(all(b["engine"] == checks[0]["engine_version"] for b in flow["boots"]),
                "CLI and Web Worker versions differ")
    result.update(engine_version=checks[0]["engine_version"], verified_launches=len(checks))
    check_inputs(flow, target, name)
    operations = set()
    for stem, capture in flow["captures"].items():
        screenshot(z, prefix + stem, capture, target in MOBILE, operations)
    if name.startswith("references-"):
        refs = flow["references"]
        require(refs["stale_reference"] == "denied" and refs["invalid_skin"] == "default"
                and refs["remaining_exports"] == 2
                and [(r["bytes"], r["sha256"]) for r in refs["receipts"]] == REFERENCE_EXPORTS,
                "stale or overwritten article")
    else:
        result.update(check_save(z, prefix, target, flow))
        if name.startswith("signed-"):
            result["pack_inputs"] = [e.get("input_sha256") for e in flow["lifecycle"] if e["operation"] == "pack"]
    if target == "web":
        check_web_boots(flow, name)
        result["instances"] = flow["boots"][0]["instances"]
        result.update(version=flow["version"], host_frame_ms=[b["toHostFrameMs"] for b in flow["boots"]])
    return result


def check_cpu_effects(z, revision):
    """Replay the CPU-only samples against the actual X11 client capture."""
    names = [p for p in z.namelist() if re.fullmatch(r"effects-cpu/linux-[A-Za-z0-9_]+-uikit-full\.json", p)]
    require(len(names) == 1, "missing or ambiguous CPU compositor report")
    name = names[0]
    cell = json.loads(z.read(name))
    require(isinstance(cell, dict) and name == f"effects-cpu/linux-{cell.get('arch')}-uikit-full.json"
            and cell.get("commit_sha") == revision, "wrong X11 CPU run")
    require(cell["os_smoke"]["compositor_e2e"].get("requested_renderer") == "cpu",
            "missing forced CPU selection")
    raw = z.read(name.removesuffix("full.json") + "compositor.png")
    return verify_cpu_capture(cell, raw)


def verify_cpu_capture(cell, raw):
    """Measure a recorded frame. The archive check also compares the expected revision."""
    validate_suite_cell(cell, Path("X11 CPU suite"))
    require(cell.get("status", "passed") == "passed" and cell["platform"] == "linux"
            and cell["framework"] == "uikit" and cell["mode"] == "full"
            and cell["frame_capture_ok"] is True, "missing CPU capture")
    validate_measurements(cell, Path("X11 CPU suite"))
    benchmark = cell["host_benchmark"]
    require(benchmark["steps"] == 20 and benchmark["mode"] == "sdk_ui_act_fallback",
            "incomplete CPU benchmark")
    smoke = cell["os_smoke"]
    effect = smoke["compositor_e2e"]
    # The earliest archived Rune capture predates automatic selection.
    # CI always requires an explicit request before calling this reader.
    require(effect.get("requested_renderer", "cpu") == "cpu", "expected forced CPU selection")
    require(effect["rotated_hit_verified"] is True and effect["untransformed_decoy_missed"] is True
            and smoke["mcp_verified"] is True, "missing X11 input receipt")
    positions = smoke["scroll_stage_y"]
    require(len(positions) == 3 and positions[0] > positions[1]
            and abs(positions[0] - positions[2]) < 1, "scroll did not return to its starting position")
    for stats in (effect["render_stats"], cell["effects_frame"]):
        validate_effect_stats(stats, "cpu")
    require(effect["render_stats"]["generation"] < cell["effects_frame"]["generation"],
            "missing CPU effects after reload")
    require(effect["screenshot"]["sha256"] == digest(raw), "different X11 CPU capture")
    actual = check_effect_pixels(io.BytesIO(raw), effect["sample_bounds"])
    require(json.loads(json.dumps(actual)) == effect["samples"], "different CPU pixel samples")
    return {"filtered_edges": actual["filtered_edges"], "steps": 20}


# The suite routes one click by point (the dialog backdrop). All other
# actions name their control, including intentional repeats and cancellations.
UIKIT_SCHEMA = "cavetto-uikit-cli-acceptance/v4"
UIKIT_ACTIONS = [
    "showcase-slider-inc", "showcase-input", "showcase-checkbox", "showcase-switch",
    "tab-collections-btn", "showcase-calendar-day-{day}", "showcase-datepicker",
    "showcase-datepicker-calendar-next", "showcase-datepicker-calendar-day-9",
    "tab-overlays-btn", "showcase-open-dialog-btn", "showcase-open-dialog-btn",
    "showcase-close-dialog-btn", "showcase-open-dialog-btn", "showcase-dialog",
    "showcase-open-alert-btn", "showcase-alert-confirm-btn", "showcase-open-popover-btn",
    "showcase-close-popover-btn", "showcase-open-tooltip-btn", "showcase-open-tooltip-btn",
    "showcase-open-hovercard-btn", "showcase-close-hovercard-btn",
    "showcase-open-dropdown-btn", "showcase-dropdown-measure", "showcase-open-contextmenu-btn",
    "showcase-context-expand", "showcase-open-drawer-btn", "showcase-close-drawer-btn",
    "showcase-open-toast-btn", "showcase-close-toast-btn", "showcase-open-sheet-btn",
    "showcase-close-sheet-btn",
    "tab-desktop-btn", "tool-inspect-btn", "showcase-splitpane-grow-btn",
    "showcase-treeview-item-host_state", "showcase-bottomtabbar-feed", "showcase-topbar-back",
    "showcase-open-actionsheet-btn", "showcase-actionsheet-profile", "showcase-open-bottomsheet-btn",
    "showcase-bottomsheet-close",
    "tab-motion-btn", "showcase-animated-toggle-btn", "m0-spring-toggle-btn",
    "showcase-shared-toggle-btn",
    "showcase-tween-start-btn", "showcase-tween-pause-btn", "showcase-tween-resume-btn",
    "showcase-tween-finish-btn", "showcase-tween-cancel-btn", "showcase-tween-start-btn",
    "showcase-tween-cancel-btn",
    "showcase-transition-toggle-btn", "showcase-presence-toggle-btn", "showcase-transition-toggle-btn",
    "showcase-presence-toggle-btn",
]
UIKIT_CAPTURES = {
    "separator": "00-separator", "base_inputs": "01-base-inputs", "collections_data": "02-collections-data",
    "overlays_sheet": "03-overlays-sheet", "desktop_mobile": "04-desktop-mobile", "vector": "05-vector",
    "hero_in_flight": "shared-hero", "motion_lab": "05-motion-lab",
}


def check_uikit_actions(report, log, target, draw):
    actions = log["actions"]
    expected = UIKIT_ACTIONS.copy()
    if report["schema"] == UIKIT_SCHEMA:
        require(log.get("bundle_sha256") == report["bundle_sha256"], "UI Kit bundle differs from input log")
        start = expected.index("tab-collections-btn") + 1
        expected.insert(start, "showcase-command-trigger")
        expected[start:start] = [key for component in PICKERS for key in picker_targets(component)]
    require(actions == report["routed_inputs"] and log["scrolls"] == report["scrolls"]
            and len(actions) == len(expected), "UI Kit input log mismatch")
    require(report["reload_generation"] == "gen-2"
            and type(report["trace_event_count"]) is int and report["trace_event_count"] >= 5,
            "missing UI Kit reload or trace")
    prefix = "web-frame-" if target == "web" else "frame-"
    day = verify_selections(actions, report["selected_dates"], report["tab_visits"])
    # Match the logical window used by the pixel checks. The scroll body
    # excludes the header and footer, where some actions are also routed.
    viewport = report["viewport"]
    width = viewport["width"] + 2 * viewport["x"]
    pixels_x, pixels_y = report["captures"]["base_inputs"]["size"]
    height = width * pixels_y / pixels_x
    legacy = report["schema"] == "cavetto-uikit-cli-acceptance/v2"
    revision = frame = 0
    for pattern, event in zip(expected, actions):
        name = pattern.format(day=day)
        backdrop = name == "showcase-dialog"
        require(event["route"] == "host_input" and event["listenerInvoked"] is True
                and event["routedPublicId"] == name and event["requestedTarget"] == (None if backdrop else name)
                and (not backdrop or event["resolvedPoint"] == [5, 5]), f"expected UI Kit input on {name}")
        point = event["resolvedPoint"]
        require(isinstance(point, list) and len(point) == 2
                and all(type(v) in (int, float) and 0 <= v < limit for v, limit in zip(point, (width, height))),
                f"{name}: outside UI Kit window")
        current = event["sceneRevision"]
        drawn = uikit_frame(event, prefix, legacy=legacy, previous=frame)
        require(type(current) is int and current > revision and drawn > frame,
                f"{name}: missing or stale UI Kit revision or frame")
        revision = current if legacy or event["frameChanged"] else event["paint"]["revision"]
        frame = drawn
        if name == "showcase-shared-toggle-btn":
            before, during = draw["before"], draw["during"]
            require(before["revision"] < current <= revision <= during["revision"]
                    and before["drawn_frames"] < frame <= during["drawn_frames"],
                    "shared transition input outside its draw interval")
    return {"x": 0, "y": 0, "width": width, "height": height}


def uikit_capture(z, stem, entry, operations, sessions, source):
    expected = stem.rsplit("/", 1)[-1] + ".png"
    require(entry["path"].replace(chr(92), "/").rsplit("/", 1)[-1] == expected,
            f"{stem}: wrong UI Kit capture role")
    reply = screenshot(z, stem, entry, source=source)
    capture_operation(reply, "gen-1", operations, stem)
    sessions.add(reply["sessionId"])
    require(len(sessions) == 1 and reply["data"]["savedPath"].replace(chr(92), "/").rsplit("/", 1)[-1] == expected,
            f"{stem}: wrong UI Kit session or saved path")
    return reply["data"]["artifact"]["sha256"]


def verify_anchor_frames(z, prefix, result, operations, sessions, source):
    require(isinstance(result, dict) and set(result) == set(PANELS)
            and result == read(z, prefix + "anchored-press"), "missing X11 overlay evidence")
    for kind in PANELS:
        proof = result[kind]
        for state in ("open", "closed"):
            uikit_capture(z, prefix + f"03-{kind}-{state}", proof["captures"][state], operations, sessions, source)
        with Image.open(io.BytesIO(z.read(prefix + f"03-{kind}-open.png"))) as opened, \
                Image.open(io.BytesIO(z.read(prefix + f"03-{kind}-closed.png"))) as closed:
            verify_press(kind, proof, opened, closed)


def check_uikit(z, target, *, legacy=False):
    report = read(z, "uikit-cli-e2e-report")
    allowed = ("cavetto-uikit-cli-acceptance/v2", "cavetto-uikit-cli-acceptance/v3") if legacy else (UIKIT_SCHEMA,)
    require(report["schema"] in allowed, "unexpected UI Kit schema")
    roles = UIKIT_CAPTURES.copy()
    if not legacy:
        bundle = report.get("bundle_sha256")
        require(isinstance(bundle, str) and re.fullmatch("[0-9a-f]{64}", bundle), "invalid UI Kit bundle")
        require(isinstance(report.get("pickers"), dict) and set(report["pickers"]) == set(PICKERS),
                "missing UI Kit picker results")
        for component in PICKERS:
            for phase in PICKER_PHASES:
                stem = f"{component}-{phase}"
                roles[stem] = stem
    verify_backend(report, target)
    shared = report["motion_verified"].get("shared_widths")
    require(shared and len(shared) == 3 and shared[0] < shared[1] < shared[2]
            and "hero_in_flight" in report["captures"], "missing live transition")
    prefix = "uikit-cli-screenshots/"
    draw = read(z, prefix + "shared-draw")
    verify_live_draw(report["motion_verified"], draw)
    log = read(z, prefix + "inputs")
    active = read(z, prefix + "matrix")["activeTarget"]
    verify_backend(active, target)
    require(report["host"] == ("web" if target == "web" else "native")
            and report["engine"] == active["engine"] == "spidermonkey" and active["framework"] == "uikit"
            and report["overlays_verified"] == 10
            and report["t4_gpu_present_latency_ms"] is None
            and set(report["captures"]) == set(roles)
            and active["os"] == target, "UI Kit target")
    window = check_uikit_actions(report, log, target, draw)
    actions = log["actions"]
    operations, sessions = set(), set()
    source = "canvas_readback" if target == "web" else "window_frame"
    if target in ("linux", "web"):
        require(report.get("display") == "Xvfb", "expected private X11 display")
        verify_anchor_frames(z, prefix, report.get("anchored_presses"), operations, sessions, source)
    else:
        require(report.get("anchored_presses") is None, "X11 evidence on non-X11 desktop")
    verify_menu_actions(actions, report["menu_actions"])
    require(report["observed_control_count"] == len(report["observed_controls"]), "UI Kit control count")
    if target == "web":
        verify_canvas_boot(read(z, prefix + "web-boot"), report["worker_proof"])
    else:
        require(report["worker_proof"] is None, "unexpected worker proof on a native desktop")
    tween = report["motion_verified"]["tween_lifecycle"]
    require(tween["terminal_events"] == ["track_completed", "track_cancelled"]
            and abs(tween["paused"][0] - 150) <= 1 and abs(tween["resumed"] - 180) <= 1
            and abs(tween["late_cancel"] - 260) <= 1 and abs(tween["restarted"] - 155) <= 1,
            "tween completion and cancellation")
    motion = report["motion_verified"]
    require(motion["shared_element_flip"] and motion["virtual_clock_and_trajectory"]
            and motion["motion_spec_report"]["passed"] and motion["transition_and_presence_remount"]
            and abs(tween["paused"][0] - tween["paused"][1]) <= 1
            and abs(tween["finished"] - 260) <= 1 and abs(tween["cancelled"] - 110) <= 1, "animation")
    captures = {role: uikit_capture(z, prefix + stem, report["captures"][role], operations, sessions, source)
                for role, stem in roles.items()}
    require(captures["hero_in_flight"] != captures["motion_lab"], "reused motion frame")
    observed = report["observed_controls"]
    require(log["viewport"] == report["viewport"], "UI Kit viewport mismatch")
    verify_controls(observed, report["viewport"], report["scrolls"], legacy=legacy, window=window)
    with Image.open(io.BytesIO(z.read(prefix + "00-separator.png"))) as image:
        require(separator_pixels(image, report["viewport"], observed["showcase-separator"]) == report["separator"],
                "separator pixels do not match the measured bounds")
    with Image.open(io.BytesIO(z.read(prefix + "02-collections-data.png"))) as image:
        require(chart_pixels(image, report["viewport"], observed["showcase-chart"]) == report["chart"],
                "Chart bars do not match the measured bounds")
    with Image.open(io.BytesIO(z.read(prefix + "05-vector.png"))) as image:
        require(vector_pixels(image, report["viewport"], observed["p0-vector-canvas"]) == report["vector"],
                "custom paint output does not match the measured bounds")
    if not legacy:
        ids = [event["routedPublicId"] for event in actions]
        for component in PICKERS:
            start = ids.index(picker_targets(component)[0])
            steps = report["pickers"][component]
            require(actions[start - 1]["sceneRevision"] <= steps["before"]["revision"]
                    and steps["after"]["revision"] < actions[start + 2]["sceneRevision"],
                    f"{component}: picker outside action sequence")
            images = {}
            for phase in PICKER_PHASES:
                with Image.open(io.BytesIO(z.read(f"{prefix}{component}-{phase}.png"))) as image:
                    images[phase] = image.convert("RGB")
            verify_picker(component, steps, actions[start:start + 2], report["viewport"], images)
    anchors = report.get("anchored_presses") or {}
    summary = {"inputs": len(actions), "scrolls": len(log["scrolls"]), "overlays": report["overlays_verified"],
               "xtest_anchor_actions": sum(2 * len(panel["gestures"]) for panel in anchors.values()),
               "screens": len(report["captures"]) + sum(len(panel["captures"]) for panel in anchors.values()),
               "tween": tween}
    if not legacy:
        summary["bundle_sha256"] = bundle
    return summary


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
        verify_backend(run["target"], target)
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


def verify(path, expected_revision):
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
                  "evidence_format": "rune/v2",
                  "flows": {name: check_flow(z, target, name) for name in names}}
        if target not in MOBILE:
            result["uikit"] = check_uikit(z, target)
            result["host_replay"] = check_replay(z, target)
        if target in ("linux", "web"):
            result["remount"] = check_remount(z, target)
            verify_uikit_bundle(result, target)
        if target == "linux":
            result["cpu_effects"] = check_cpu_effects(z, revision)
        return target, result


def verify_uikit_bundle(report, target):
    bundle = report.get("uikit", {}).get("bundle_sha256")
    require(isinstance(bundle, str) and re.fullmatch("[0-9a-f]{64}", bundle)
            and bundle == report["remount"]["bundle_sha256"],
            f"{target}: full suite and remount use different UI Kit bundles")


def verify_pair(reports):
    """Cross-check already validated native and browser archives."""
    missing = {"linux", "web"} - reports.keys()
    require(not missing, f"missing paired targets: {sorted(missing)}")
    linux, web = reports["linux"], reports["web"]
    require(linux["revision"] == web["revision"], "different Linux and Preview revisions")
    versions = {flow["engine_version"] for report in (linux, web) for flow in report["flows"].values()}
    require(len(versions) == 1, "different Linux and Preview engine versions")
    # Compare v1, the failing trial and the corrected v2 in activation order.
    reference = linux["flows"]["signed-native"].get("pack_inputs")
    require(isinstance(reference, list) and len(reference) == 3
            and all(isinstance(d, str) and re.fullmatch("[0-9a-f]{64}", d) for d in reference)
            and len(set(reference)) == 3, "incomplete Foundation pack inputs")
    for name, flow in web["flows"].items():
        if name.startswith("signed-"):
            require(flow.get("pack_inputs") == reference, f"different Foundation pack inputs for {name}")
    verify_remount_pair(reports)
    for target in ("linux", "web"):
        verify_uikit_bundle(reports[target], target)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--revision", required=True, help="Expected 40-character Git commit")
    parser.add_argument("--pair", action="store_true", help="Require both Linux and Web Preview")
    parser.add_argument("--all", action="store_true", help="Require all six platforms in this run")
    parser.add_argument("files", type=Path, nargs="+")
    args = parser.parse_args()
    if not re.fullmatch("[0-9a-f]{40}", args.revision):
        parser.error("Supply a full Git commit SHA")
    reports = {}
    for path in args.files:
        target, summary = verify(path, args.revision)
        require(target not in reports, f"duplicate target: {target}")
        reports[target] = summary
    if args.pair or args.all or {"linux", "web"} <= reports.keys():
        verify_pair(reports)
    if args.all:
        require(reports.keys() == TARGETS, f"missing targets: {sorted(TARGETS - reports.keys())}")
    print(json.dumps(reports, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
