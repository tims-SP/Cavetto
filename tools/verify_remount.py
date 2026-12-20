"""Offline verification for the paired Rune Linux and Preview remount gate.

Spec: docs/specs/devtools-and-ci-runbook.md (FTR-SCN-005).
"""
import hashlib
import io
import json
import re

from PIL import Image, ImageStat

if __package__:
    from .e2e.uikit_remount import (
        BOX, ENDPOINTS, GROUP, check_action_frames, check_cycles, check_proxy_pixels, dialog_contrast,
    )
    from .verify_core_evidence import require, verify_backend, verify_canvas_boot
else:
    from e2e.uikit_remount import (
        BOX, ENDPOINTS, GROUP, check_action_frames, check_cycles, check_proxy_pixels, dialog_contrast,
    )
    from verify_core_evidence import require, verify_backend, verify_canvas_boot


def check_handoff(row, index, actions):
    """Check the old element, its interrupted proxy, and the fresh modal independently."""
    directions = ENDPOINTS[::-1] if index % 2 else ENDPOINTS
    width = [240, 120] if index % 2 else [120, 240]
    require(row["widths"] == width, "motion model was not preserved")
    graph = row["mounted"]
    require(graph["groups"] == [GROUP] and graph["tracks"].count(BOX + "-width") == 1
            and all(graph["identities"].count(k) == 1 for k in (BOX, *ENDPOINTS))
            and row["unmounted"] == {"groups": [], "tracks": [], "identities": []},
            "missing or stale motion ownership")
    active, gone = row["active"], row["evicted"]
    for session in (active, gone):
        require(session["session_id"] == "showcase-hero-transition" and session["shared_id"] == "showcase-hero"
                and (session["source_element_id"], session["target_element_id"]) == directions,
                "wrong shared transition")
    require(active["status"] == "active" and active["proxy_kind"] == "live_proxy"
            and active["capability"]["status"] == "supported" and 0 < active["progress"] < 1
            and 110 < active["proxy_bounds"]["width"] < 220
            and gone["status"] == "evicted" and gone["eviction_reason"] == "SharedElement unmounted"
            and gone["progress"] == active["progress"] and gone["proxy_bounds"] is None
            and gone["proxy_kind"] is None, "proxy was not interrupted and retired")
    for owner in (row["owner"], row["dialog_owner"]):
        require(type(owner["node"]) is int and owner["node"] > 0
                and (owner["source"] == "resolved" or
                     (owner["source"] == "unavailable" and owner["reason"] == "NO_SOURCEMAP_OR_COMPONENT_OWNERSHIP")),
                "invalid scene node ownership")
    require(row["box_removed"] == row["dialog_removed"] == "NODE_NOT_FOUND"
            and row["rejected"] == [{"id": item, "code": "HOST_ACTION_FAILED", "reason": "NODE_NOT_FOUND"}
                                    for item in ("showcase-animated-toggle-btn", "showcase-close-dialog-btn")],
            "detached action not rejected")
    buttons = ("tab-motion-btn", "showcase-animated-toggle-btn", "tab-overlays-btn")
    revisions = row["revisions"]
    for event, name, number in zip(actions, buttons, (0, 1, 3), strict=True):
        require(event["requestedTarget"] == event["routedPublicId"] == name and event["frameId"]
                and event["listenerInvoked"] is True and event["route"] == "host_input"
                and event["sceneRevision"] == revisions[number], "wrong remount action or revision")
    require(row["label"] == ("dialog:false" if index % 2 else "dialog:closed")
            and (row["dismiss"] == "Escape") == bool(index % 2), "wrong modal dismissal")
    points = [row["hero_click"], row["open_click"]]
    if not index % 2:
        points.append(row["dismiss"])
    require(all(isinstance(p, list) and len(p) == 2 and all(type(x) is int and x >= 0 for x in p)
                for p in points), "missing physical remount input")
    require(type(row["client_tree_rss_kib"]) is int and row["client_tree_rss_kib"] > 0,
            "missing client RSS")


def verify_remount_pair(reports):
    if "linux" in reports and "web" in reports:
        a, b = (reports[target]["remount"] for target in ("linux", "web"))
        require(a["bundle_sha256"] == b["bundle_sha256"] and a["cycles"] == b["cycles"],
                "Linux and Web remount reports cover different inputs")


def check_remount(archive, target):
    """Re-read the CLI receipts and recompute the modal change inside its painted bounds."""
    def read(name):
        return json.loads(archive.read("remount/" + name + ".json"))

    report = read("report")
    active = read("screens/matrix")["activeTarget"]
    verify_backend(report, target)
    verify_backend(active, target)
    require(target in ("linux", "web") and active["os"] == target and active["framework"] == "uikit"
            and report["schema"] == "cavetto-uikit-remount/v1" and report["display"] == "Xvfb"
            and report["host"] == ("web" if target == "web" else "native")
            and report["engine"] == active["engine"] == "spidermonkey" and report["reloaded"] == "gen-2"
            and type(report["lease_epoch"]) is int and report["lease_epoch"] > 0
            and report["permissions"].get("os.health") == "granted"
            and re.fullmatch(r"[0-9a-f]{64}", report["bundle_sha256"]), "wrong remount target")
    if target == "web":
        verify_canvas_boot(read("screens/web-boot"), report["worker_proof"])
    else:
        require(report["worker_proof"] is None, "Web worker on native target")
    rows, actions = report["cycles"], report["routed_inputs"]
    require(rows == read("screens/cycles") and len(rows) >= 3 and len(actions) == 3 * len(rows)
            and actions == read("screens/inputs")["actions"], "incomplete remount cycles")
    check_cycles(rows)
    check_action_frames(rows, actions, target)
    sessions, operations = set(), set()
    for index, row in enumerate(rows):
        check_handoff(row, index, actions[index * 3:index * 3 + 3])
        pictures = {}
        for stage in ("hero", "dialog", "closed"):
            name = f"cycle-{index + 1}-{stage}"
            receipt = read("screens/" + name)
            data = receipt["data"]
            artifact = data["artifact"]
            raw = archive.read(f"remount/screens/{name}.png")
            sha = hashlib.sha256(raw).hexdigest()
            require(receipt["ok"] is True and receipt["status"] == "completed"
                    and receipt["operationId"] == artifact["operation_id"] and receipt["operationId"]
                    and receipt["sessionId"] == artifact["session_id"] and receipt["sessionId"]
                    and artifact["generation_id"] == "gen-1" and artifact["kind"] == "frame_png"
                    and data["captureSource"] == ("window_frame" if target == "linux" else "canvas_readback")
                    and len(raw) == artifact["byte_size"] and sha == artifact["sha256"]
                    and row["captures"][stage] == {"file": name + ".png", "sha256": sha},
                    f"invalid remount capture receipt: {name}")
            sessions.add(receipt["sessionId"])
            operations.add(receipt["operationId"])
            pictures[stage] = io.BytesIO(raw)
            with Image.open(pictures[stage]) as image:
                require(image.format == "PNG" and image.size == (data["width"], data["height"])
                        and max(ImageStat.Stat(image.convert("RGB")).stddev) >= 6,
                        f"invalid remount canvas: {name}")
        check_proxy_pixels(row["active"], pictures["hero"])
        require(dialog_contrast(row["dialog_bounds"], pictures["dialog"], pictures["closed"])
                == row["dialog_delta_pixels"], "wrong modal pixel count")
    require(len(sessions) == 1 and len(operations) == 3 * len(rows), "restarted session or duplicate capture")
    return {"cycles": len(rows), "screens": len(operations), "bundle_sha256": report["bundle_sha256"]}
