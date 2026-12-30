"""Exercise an interrupted live transition, panel removal and a fresh modal, repeatedly.

Spec: docs/specs/motion.md (FTR-SCN-005). A separate acceptance path, not
a substitute for the complete UI Kit suite or the SDK sourcemap workflow.
"""
import hashlib
import json
import re
import time

from PIL import Image, ImageChops

if __package__:
    from .uikit_anchors import click_at, press_point
    from .uikit_remount_trace import MotionArchive
    from .uikit_viewport import uikit_frame
else:
    from uikit_anchors import click_at, press_point
    from uikit_remount_trace import MotionArchive
    from uikit_viewport import uikit_frame


BOX = "showcase-animated-box"
GROUP = "showcase-motion-group"
ENDPOINTS = ("hero-thumb", "hero-detail")
DIALOG = "showcase-dialog"
SHOWCASE_SOURCE = "apps/uikit-showcase/App.tsx"


def require(ok, message):
    if not ok:
        raise AssertionError(message)


def controller_args(cycles):
    """Keep one controller epoch from the first action through the final reload."""
    args = ("acquire", "--role", "controller")
    # A slow host can take tens of seconds per cycle. Leave time for setup
    # and reload, keep short tests on the default, and respect the CLI cap.
    budget = min(3600, 120 + 30 * (cycles or 0))
    return args + ("--ttl-secs", str(budget)) if budget > 600 else args


def check_missing(name, completed):
    """Require an explicit missing target, never an unrelated CLI failure."""
    try:
        reply = json.loads(completed.stdout)
        error = reply["error"]
        if (error["code"] == "PERMISSION_DENIED" and error.get("message") == "controller lease expired"):
            raise AssertionError(f"Cannot check detached target {name}: controller lease expired")
        require(completed.returncode == 2 and reply["ok"] is False
                and error["code"] == "HOST_ACTION_FAILED"
                and error["message"] == f"NODE_NOT_FOUND: id='{name}'",
                f"Missing target {name} was not explicitly rejected")
    except (TypeError, ValueError, KeyError) as exc:
        raise AssertionError(f"No rejection receipt for {name}") from exc
    return {"id": name, "code": error["code"], "reason": "NODE_NOT_FOUND"}


def check_initial_motion(snapshot):
    require(snapshot["active_track_count"] == 0
            and all(track["state"] == "completed" for track in snapshot["tracks"]),
            "Initial UI Kit motion did not settle before the remount test")


def check_graph(graph, mounted):
    groups = [item["group_id"] for item in graph["groups"]]
    identities = [item["element_id"] for item in graph["identities"]]
    tracks = graph["tracks"]
    require(groups == ([GROUP] if mounted else []), f"Unexpected Motion groups {groups}")
    if mounted:
        require(all(identities.count(k) == 1 for k in (BOX, *ENDPOINTS)),
                "Missing or ambiguous mounted Motion owner")
        require([t["group_id"] for t in tracks if t["track_id"] == BOX + "-width"] == [GROUP],
                "Animated width is not linked to its panel group")
    else:
        require(not identities and not tracks, "Detached Motion identities or tracks survived")
    return {"groups": groups, "identities": identities, "tracks": [t["track_id"] for t in tracks]}


def check_transition(frame, endpoints, active, *, archive=None, stage=None):
    view = frame["snapshot"]
    proxies = frame["presentation"]["proxies"]
    require(view["clock_mode"] == "deterministic_test" and len(view["sessions"]) == 1,
            "Missing or duplicated controlled transition")
    if archive is None:
        require(type(view["trace_dropped_events"]) is int and view["trace_dropped_events"] == 0,
                "Motion trace overwritten in a v1 remount")
    else:
        archive.record(stage, view, endpoints)
    session = view["sessions"][0]
    require(session["shared_id"] == "showcase-hero"
            and session["session_id"] == "showcase-hero-transition"
            and (session["source_element_id"], session["target_element_id"]) == endpoints,
            "Representation belongs to a different transition")
    if active:
        require(session["status"] == "active" and session["proxy_kind"] == "live_proxy"
                and 0 < session["progress"] < 1 and session["capability"]["status"] == "supported"
                and len(proxies) == 1 and proxies[0]["kind"] == "live_proxy"
                and proxies[0]["source_element_id"] == endpoints[0]
                and proxies[0]["bounds"] == session["proxy_bounds"]
                and 110 < session["proxy_bounds"]["width"] < 220, "No live in-flight proxy")
    else:
        require(session["status"] == "evicted" and session["eviction_reason"] == "SharedElement unmounted"
                and session["proxy_kind"] is None and session["proxy_bounds"] is None
                and not proxies and view["active_track_count"] == 0 and not view["tracks"]
                and not view["resolved_values"], "Detached transition still owns presentation state")
    return session


def dialog_contrast(bounds, opened, closed):
    x, y, w, h = (bounds[k] for k in ("x", "y", "width", "height"))
    box = (round(x), round(y), round(x + w), round(y + h))
    with Image.open(opened) as first, Image.open(closed) as last:
        require(first.size == last.size and x >= 0 and y >= 0 and w > 0 and h > 0
                and box[2] <= first.width and box[3] <= first.height, "Clipped dialog")
        diff = ImageChops.difference(first.crop(box).convert("RGB"), last.crop(box).convert("RGB"))
        changed = sum(diff.convert("L").histogram()[32:])
        require(changed > diff.width * diff.height * .05, "Dialog pixels did not change on close")
        return changed


def check_proxy_pixels(active, picture):
    # App.tsx uses the source tile's dark secondary / primary fill during
    # the live FLIP. Allow for antialiasing, rounded corners and label ink.
    color = {"hero-thumb": (53, 55, 51), "hero-detail": (130, 157, 137)}[active["source_element_id"]]
    bounds = active["proxy_bounds"]
    x, y, w, h = (bounds[k] for k in ("x", "y", "width", "height"))
    box = (round(x), round(y), round(x + w), round(y + h))
    with Image.open(picture) as frame:
        require(110 < w < 220 and 32 < h < 48 and x >= 0 and y >= 0
                and box[2] <= frame.width and box[3] <= frame.height, "Invalid proxy bounds")
        patch = frame.crop(box).convert("RGB")
    area = patch.width * patch.height
    matches = sum(n for n, rgb in patch.getcolors(area)
                  if all(abs(a - b) <= 3 for a, b in zip(rgb, color)))
    require(matches >= .85 * area, f"Missing proxy pixels at {box}: {matches}/{area}")


def check_sources(info, rows, digest):
    """Reconcile opt-in CLI receipts with the five painted stages in each cycle."""
    require(isinstance(info, dict) and info.get("file") == SHOWCASE_SOURCE and info.get("bundle_sha256") == digest
            and all(isinstance(info.get(k), str) and re.fullmatch("[0-9a-f]{64}", info[k])
                    for k in ("app_sha256", "map_sha256"))
            and isinstance(info.get("revision"), str) and info["revision"], "Missing or mismatched source build")
    lines = info.get("lines", {})
    require(isinstance(lines, dict) and set(lines) == {BOX, DIALOG} and lines[BOX] != lines[DIALOG]
            and all(type(line) is int and line > 0 for line in lines.values()), "Invalid source declarations")
    for row in rows:
        lookups = row.get("source_lookups", [])
        require(isinstance(lookups, list) and len(lookups) == 5 and all(isinstance(item, dict) for item in lookups),
                "Incomplete remount source observations")
        for lookup, index in zip(lookups, (0, 1, 3, 4, 5)):
            name, owner = (BOX, row["owner"]) if index < 4 else (DIALOG, row["dialog_owner"])
            mounted = index in (0, 1, 4)
            ids = lookup.get("reverse_ids")
            require(owner["source"] == "resolved" and owner["reason"] is None and lookup.get("id") == name
                    and lookup.get("revision") == info["revision"]
                    and all(type(lookup.get(k)) is int for k in ("node", "line", "scene", "instances", "nodes"))
                    and (lookup["node"], lookup["line"], lookup["scene"]) ==
                    (owner["node"], lines[name], row["revisions"][index])
                    and isinstance(ids, list) and all(type(n) is int for n in ids)
                    and ids == ([owner["node"]] if mounted else [])
                    and ((mounted or name == DIALOG) and lookup["instances"] == 1 and lookup["nodes"] > 0 or
                         not mounted and lookup["instances"] == lookup["nodes"] == 0),
                    f"Wrong remount source receipt for {name}")


def check_cycles(rows):
    previous = last_frame = 0
    owners = set()
    for i, row in enumerate(rows):
        revs = row["revisions"]
        require(len(revs) == 6 and all(type(r) is int for r in revs)
                and previous < revs[0] and revs == sorted(set(revs)),
                "Replayed or incomplete scene revision")
        previous = revs[-1]
        frames = row["frames"]
        require(len(frames) == 3 and all(type(n) is int for n in frames)
                and last_frame < frames[0] < frames[1] < frames[2],
                "A transition did not reach a new drawn frame")
        last_frame = frames[-1]
        # This Solid scene allocates fresh nodes until the final app reload.
        for key in ("owner", "dialog_owner"):
            node = row[key]["node"]
            require(type(node) is int and node > 0 and node not in owners, "Reused remount owner")
            owners.add(node)
        if i:
            require(rows[i - 1]["widths"][-1] == row["widths"][0],
                    "Animation model reset on mount")
        if i > 1:
            require(row["active"]["proxy_bounds"] == rows[i - 2]["active"]["proxy_bounds"],
                    "Identical clock and direction produced different bounds")


def check_action_frames(rows, actions, target):
    # Remount v1 records the immediate host frame. A pending action can
    # still report the preceding draw, but cannot come from the future.
    require(len(actions) == 3 * len(rows), "Incomplete remount input frames")
    prefix = "web-frame-" if target == "web" else "frame-"
    previous = 0
    for i, row in enumerate(rows):
        prior, painted, retired = row["frames"]
        motion, toggle, overlays = (uikit_frame(event, prefix, legacy=True)
                                    for event in actions[3 * i:3 * i + 3])
        require(previous <= motion <= toggle <= prior and painted <= overlays <= retired,
                f"Remount input frame outside the observed draws in cycle {i + 1}")
        previous = retired


def run_remount(cycles, window, browser, rpc, reject, switch, act, live_draw, capture, directory, rss_kib,
                *, archive_motion_trace=False, sources=None, offset_body=None, scroll_during_transition=False):
    require(not scroll_during_transition or offset_body is not None, "Live scroll requires a shifted parent")
    require(offset_body is None or sources is not None, "A scrolled remount needs source lookups")
    if scroll_during_transition:
        if __package__:
            from .uikit_remount_scroll import scroll_active
        else:
            from uikit_remount_scroll import scroll_active

    def observe(name, *, after=0, width=None, present=True):
        deadline = time.monotonic() + 12
        while time.monotonic() < deadline:
            output = rpc("query", "--id", name)
            rev = output["sceneRevision"]
            if (output["boundsConsistent"] and output["renderedSceneRevision"] == rev and rev > after
                    and output["totalMatches"] == len(output["matches"]) == int(present)):
                if not present:
                    return rev, None
                item = output["matches"][0]
                bounds = item.get("bounds")
                if bounds and (width is None or abs(bounds["width"] - width) < 1):
                    return rev, item
            time.sleep(.08)
        raise AssertionError(f"No coherent painted {name}, present={present}, width={width}")

    def source(name, item, revision, retired=None):
        result = rpc("source", "--id", name)
        if not item:
            require(result["status"] == "unavailable" and result["reason"] == "NODE_NOT_FOUND"
                    and not result["matches"], f"Stale lookup for {name}")
            if sources:
                row["source_lookups"].append(sources.check(name, result, retired, revision, item))
            return result["reason"]
        match = re.fullmatch(r"scene:(\d+):rev:\d+", item["instanceId"])
        require(match and item["id"] == name, "Missing Scene identity")
        owner = int(match[1])
        if result["status"] == "resolved":
            require([n["nodeId"] for n in result["matches"]] == [owner] and not result["stale"],
                    "Stale component ownership")
        else:
            # Standalone examples can expose node ownership without an SDK project map.
            require(result["status"] == "unavailable"
                    and result["reason"] == "NO_SOURCEMAP_OR_COMPONENT_OWNERSHIP"
                    and result["nodeIds"] == [owner], "Unknown scene ownership")
        if sources:
            row.setdefault("source_lookups", []).append(sources.check(name, result, owner, revision, item))
        return {"node": owner, "source": result["status"], "reason": result.get("reason")}

    def grants():
        records = rpc("cap", "list")["capabilities"]
        states = {c["descriptor"]["id"]: c["permission_state"] for c in records}
        require(len(states) == len(records) and "os.health" in states, "Incomplete permission snapshot")
        return states

    def press(name, expected=None):
        _, node = observe(name)
        require(expected is None or node["bounds"] == expected, "Trigger moved before the press")
        point = press_point(node["bounds"], "trigger")
        click_at(window, point, browser)
        return point

    def image(stage):
        path = directory / f"cycle-{len(rows) + 1}-{stage}.png"
        capture(path)
        row["captures"][stage] = {"file": path.name, "sha256": hashlib.sha256(path.read_bytes()).hexdigest()}
        return path

    archive = MotionArchive(rpc) if archive_motion_trace else None
    permissions = grants()
    rows = []
    rpc("clock", "mode", "deterministic_test")
    # The initial Skeleton shimmers for three 650 ms passes. Cancelling it
    # would leave inspector history unrelated to the interrupted Motion panel.
    check_initial_motion(rpc("clock", "advance", "2100")["snapshot"])
    for i in range(cycles):
        row = {"captures": {}}
        endpoints = ENDPOINTS[::(1 if i % 2 == 0 else -1)]
        start, end = (120, 240) if i % 2 == 0 else (240, 120)
        switch("tab-motion-btn", "showcase-motion-panel")
        rpc("clock", "advance", "1500")
        before, box = observe(BOX, width=start)
        row["owner"] = source(BOX, box, before)
        row["mounted"] = check_graph(rpc("motion", "graph")["graph"], True)
        act("showcase-animated-toggle-btn")
        rpc("clock", "advance", "1500")
        toggled, wide = observe(BOX, after=before, width=end)
        require(source(BOX, wide, toggled) == row["owner"], "Animating replaced its owner")
        row["widths"] = [item["bounds"]["width"] for item in (box, wide)]
        if offset_body is not None:
            row["offset"] = sources.offset(offset_body)
        prior = rpc("render", "stats")
        require(prior["render_path"]["drawn_live_proxies"] == 0, "Unexpected prior proxy")
        row["hero_click"] = press("showcase-shared-toggle-btn", row.get("offset", {}).get("visible"))
        live, _ = observe("showcase-shared-toggle-btn", after=toggled)
        row["active"] = check_transition(rpc("clock", "advance", "60"), endpoints, True,
                                         archive=archive, stage="active")
        painted = live_draw(prior)
        require(painted["revision"] >= live, "A different revision painted the proxy")
        check_proxy_pixels(row["active"], image("hero"))
        if sources:
            sampled, live_box = observe(BOX)
            require(sampled == live == painted["revision"], "Source and proxy refer to different Scenes")
            row["live_source"] = sources.live(row["source_lookups"][-1], live_box, live, row["active"])
            if offset_body is not None:
                sources.check_offset(row["offset"], row["live_source"]["members"], row["hero_click"])
        if scroll_during_transition:
            row["live_scroll"] = scroll_active(rpc, sources, offset_body, row["live_source"], row["active"],
                                                live_draw, capture, directory, i + 1, browser is not None)
        switch("tab-overlays-btn", "showcase-overlays-panel")
        gone, _ = observe(BOX, after=live, present=False)
        row["unmounted"] = check_graph(rpc("motion", "graph")["graph"], False)
        row["evicted"] = check_transition(rpc("motion", "snapshot"), endpoints, False,
                                         archive=archive, stage="evicted")
        row["box_removed"] = source(BOX, None, gone, row["owner"]["node"])
        row["rejected"] = [reject("showcase-animated-toggle-btn")]
        check_transition(rpc("clock", "advance", "1500"), endpoints, False,
                         archive=archive, stage="settled")
        retired = rpc("render", "stats")
        require(retired["render_path"]["drawn_live_proxies"] == 0 and retired["revision"] == gone
                and retired["drawn_frames"] > painted["drawn_frames"], "Detached proxy remained visible")
        row["frames"] = [v["drawn_frames"] for v in (prior, painted, retired)]
        row["open_click"] = press("showcase-open-dialog-btn")
        opened, dialog = observe(DIALOG, after=gone)
        row["dialog_owner"] = source(DIALOG, dialog, opened)
        open_path = image("dialog")
        if i % 2:
            row["dismiss"] = "Escape"
            window.key("Escape")
        else:
            row["dismiss"] = press("showcase-close-dialog-btn")
        closed, _ = observe(DIALOG, after=opened, present=False)
        row["dialog_removed"] = source(DIALOG, None, closed, row["dialog_owner"]["node"])
        row["rejected"].append(reject("showcase-close-dialog-btn"))
        receipt, label = observe("showcase-overlay-result")
        row["label"] = label["name"]
        require(receipt == closed and label["name"] == ("dialog:false" if i % 2 else "dialog:closed"),
                "Wrong dialog dismissal or a stale click was dispatched")
        row["dialog_bounds"] = dialog["bounds"]
        row["dialog_delta_pixels"] = dialog_contrast(dialog["bounds"], open_path, image("closed"))
        row["revisions"] = [before, toggled, live, gone, opened, closed]
        require(grants() == permissions, "Unexpected permission change during remount")
        if archive is not None:
            check_transition(rpc("motion", "snapshot"), endpoints, False, archive=archive, stage="closed")
            row["trace"] = archive.save(directory, i + 1)
        row["client_tree_rss_kib"] = rss_kib()
        require(row["client_tree_rss_kib"], "Client disappeared while sampling resident memory")
        rows.append(row)
        (directory / "cycles.json").write_text(json.dumps(rows, indent=2) + "\n")
    check_cycles(rows)
    rpc("clock", "mode", "live_debug")
    reload = rpc("app", "reload")
    require((reload["old_generation"], reload["new_generation"]) == ("gen-1", "gen-2"),
            "Reload did not create the next generation")
    observe("showcase-base-panel")
    reset = rpc("motion", "snapshot")
    require(not reset["snapshot"]["sessions"] and not reset["presentation"]["proxies"]
            and not rpc("motion", "graph")["graph"]["groups"] and grants() == permissions
            and rpc("render", "stats")["generation"] == 2, "Stale state after reload")
    return {"permissions": permissions, "cycles": rows, "reloaded": reload["new_generation"]}
