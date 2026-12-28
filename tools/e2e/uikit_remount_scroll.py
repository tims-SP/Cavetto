"""Scroll a painted MotionGroup during a deterministic UI Kit shared transition."""

import hashlib
import re

from PIL import Image

if __package__:
    from .compositor_scroll import check_viewport_receipt
    from .uikit_remount import BOX, ENDPOINTS, GROUP, check_proxy_pixels, require
    from .uikit_viewport import check_bounds
else:
    from compositor_scroll import check_viewport_receipt
    from uikit_remount import BOX, ENDPOINTS, GROUP, check_proxy_pixels, require
    from uikit_viewport import check_bounds

BODY = "showcase-scroll-body"
STEP = 16


def position(data, prefix, scene, code, members, shift):
    """Take frame, viewport and all four identities from one rendered ui.observe."""
    meta, root = data["observation"], data["gcp"]["root"]
    frame = meta["frame_seq"]
    require(data["boundsConsistent"] is meta["bounds_consistent"] is True and meta["truncated"] is False
            and meta["generation_id"] == "gen-1" and meta["code_revision"] == code
            and type(frame) is int and frame > 0 and data["frameId"] == meta["frame_id"] == prefix + str(frame),
            "Missing painted transition frame")
    require(all(type(n) is int and n == scene for n in
                (data["sceneRevision"], data["logicalSceneRevision"], data["renderedSceneRevision"],
                 meta["logical_scene_revision"], meta["rendered_scene_revision"])), "Mixed Scene revisions")
    viewport = re.fullmatch(rf"scene:([1-9][0-9]*):rev:{scene}", root["instanceId"])
    require(viewport and root["id"] == BODY, "Wrong scroll owner")
    check_bounds(BODY, root["bounds"])

    # Traverse the real hierarchy. A flat map of public IDs cannot tell whether
    # the endpoint is still a descendant of this group.
    found = {}
    pending = [(root, False)]
    while pending:
        item, inside = pending.pop()
        name = item["id"]
        if name in members:
            expected = members[name]
            bounds = expected["bounds"]
            require(name not in found and (name == GROUP or inside)
                    and item["instanceId"] == f"scene:{expected['node']}:rev:{scene}"
                    and item.get("bounds") == dict(bounds, y=bounds["y"] + shift),
                    "Lost or displaced MotionGroup member " + name)
            found[name] = dict(node=expected["node"], bounds=item["bounds"])
        pending.extend((child, inside or name == GROUP) for child in item["children"])
    node = int(viewport[1])
    require(found.keys() == {GROUP, BOX, *ENDPOINTS} and node not in [m["node"] for m in found.values()],
            "Incomplete scroll subtree")
    return dict(node=node, bounds=root["bounds"], revision=scene, frame=frame, members=found)


def motion(data, active):
    snap, paint = data["snapshot"], data["presentation"]
    require(snap["clock_mode"] == "deterministic_test" and len(snap["sessions"]) == len(paint["proxies"]) == 1
            and all(type(snap[k]) is type(paint[k]) is int and snap[k] == paint[k] > 0
                    for k in ("frame_index", "timestamp_us")), "Mixed Motion samples")
    session, proxy = snap["sessions"][0], paint["proxies"][0]
    require(all(session[k] == active[k] for k in ("session_id", "shared_id", "source_element_id",
                                                "target_element_id", "status", "proxy_kind"))
            and session["capability"]["status"] == "supported" and proxy["kind"] == "live_proxy"
            and proxy["source_element_id"] == session["source_element_id"]
            and session["proxy_bounds"] == proxy["bounds"] and proxy["proxy_id"], "Stale live proxy")
    check_bounds("live proxy", proxy["bounds"])
    return dict(frame=snap["frame_index"], us=snap["timestamp_us"], proxy=proxy["proxy_id"], bounds=proxy["bounds"])


def advanced(previous, current, target_y, direction):
    """The moving target rebases at the last sample and retains horizontal velocity."""
    before, after = previous["bounds"], current["bounds"]
    require(current["proxy"] == previous["proxy"] and current["frame"] == previous["frame"] + 1
            and current["us"] == previous["us"] + STEP * 1000, "Motion clock or proxy changed")
    require(before["y"] < after["y"] < target_y
            and all((after[k] - before[k]) * direction > 0 for k in ("x", "width", "height")),
            "Proxy stalled, jumped to its target or reversed")


def check_box(image, rect):
    # Check the lower strip that was below the solid Animated Box before this wheel.
    x = round(rect["x"] + rect["width"] - 12)
    y = round(rect["y"] + rect["height"] - 6)
    patch = image.crop((x - 1, y - 1, x + 2, y + 2)).convert("RGB")
    require(all(abs(a - b) <= 3 for _, rgb in patch.getcolors() for a, b in zip(rgb, (130, 157, 137))),
            "Missing pixels in the newly exposed Animated Box strip")


def scroll_active(rpc, sources, body, live, active, live_draw, capture, directory, cycle, web):
    if not __debug__:
        raise RuntimeError("Wheel receipt checks require Python assertions")
    prefix = "web-frame-" if web else "frame-"
    scene = live["box"]["scene"]
    direction = 1 if active["source_element_id"] == ENDPOINTS[0] else -1

    def observe(shift):
        view = position(rpc("observe", "--root-id", BODY), prefix, scene, sources.revision, live["members"], shift)
        require(view["bounds"] == body.viewport, "Viewport moved")
        return view

    def sample():
        return motion(rpc("motion", "snapshot"), active)

    before, previous = observe(0), sample()
    require(previous["bounds"] == active["proxy_bounds"] and body.distance > 3 * STEP, "Wrong scroll baseline")
    proof = dict(viewport=before["node"], frame=before["frame"], initial=previous, steps=[])
    for i in range(1, 4):
        data = rpc("act", BODY, "--anchor", "left", "--action", "scroll", f"--value=[0,{STEP}]")
        moved = observe(i * STEP)
        require(moved["node"] == before["node"], "Wheel replaced its viewport")
        wheel = check_viewport_receipt(data, before, moved, BODY, BODY, prefix)
        body.distance -= STEP
        require(sample() == previous, "Wheel moved a proxy on a stopped clock")
        prior = rpc("render", "stats")
        current = motion(rpc("clock", "advance", str(STEP)), active)
        advanced(previous, current, moved["members"][active["target_element_id"]]["bounds"]["y"], direction)
        drawn = live_draw(prior)
        visible = observe(i * STEP)
        require(drawn["revision"] == scene and visible["node"] == before["node"]
                and visible["frame"] > moved["frame"]
                and sources.members(sources.group(True)) == visible["members"], "Stale post-wheel paint or source")
        picture = directory / f"cycle-{cycle}-scroll-{i}.png"
        capture(picture)
        check_proxy_pixels(dict(active, proxy_bounds=current["bounds"]), picture)
        with Image.open(picture) as image:
            check_box(image, visible["members"][BOX]["bounds"])
        require(sample() == current, "Proxy changed across the capture")
        proof["steps"].append(dict(wheel=wheel, delta=STEP, moved=moved["frame"], painted=visible["frame"],
                                   drawn=drawn["drawn_frames"], members=visible["members"], motion=current,
                                   file=picture.name, sha256=hashlib.sha256(picture.read_bytes()).hexdigest()))
        before, previous = visible, current
    return proof
