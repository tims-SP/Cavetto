"""Opt-in source checks for the UI Kit demo. See dev-runtime-control-plane.md §1.2."""
import hashlib
import math
from pathlib import Path
import re
import sys

if __package__:
    from .uikit_anchors import press_point
    from .uikit_remount import BOX, DIALOG, ENDPOINTS, GROUP, SHOWCASE_SOURCE, require
    from .uikit_viewport import check_bounds
else:
    from uikit_anchors import press_point
    from uikit_remount import BOX, DIALOG, ENDPOINTS, GROUP, SHOWCASE_SOURCE, require
    from uikit_viewport import check_bounds


def declaration(jsx, name, tag):
    matches = list(re.finditer(r'<' + tag + r'\s+id="' + re.escape(name) + '"', jsx))
    require(len(matches) == 1, f"Expected a unique {tag} declaration for {name}")
    return jsx.count("\n", 0, matches[0].start()) + 1


def check_live_bounds(members, active):
    """Compare the sampled proxy's pixel edges to the two mapped, window-relative endpoints."""
    names = (active["source_element_id"], active["target_element_id"])
    require(names in (ENDPOINTS, ENDPOINTS[::-1]), "Unknown shared transition direction")
    start, end = (members[name]["bounds"] for name in names)
    progress = active["progress"]
    require(type(progress) in (int, float) and 0 < progress < 1, "Missing in-flight progress")
    for name, bounds in zip(names, (start, end)):
        check_bounds(name, bounds)
        require(bounds.get("coordinateSpace") == "window-logical", "Unexpected endpoint coordinates")

    def edges(box):
        return (round(box["x"]), round(box["y"]), round(box["x"] + box["width"]),
                round(box["y"] + box["height"]))

    # Each remount starts from rest with no prior live session. The four
    # dimensions follow the same spring between the current layout endpoints.
    predicted = {k: start[k] + (end[k] - start[k]) * progress for k in ("x", "y", "width", "height")}
    check_bounds("live proxy", active["proxy_bounds"])
    require(edges(predicted) == edges(active["proxy_bounds"]), "Proxy disagrees with its mapped endpoints")


class SourceChecks:
    """Load the verified map once, then let the runtime refresh ownership for each painted Scene."""

    def __init__(self, rpc, bundle, digest):
        if __package__ == "tools.e2e":
            from ..package_core import verified_bundle
        else:
            sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
            try:
                from package_core import verified_bundle
            finally:
                sys.path.pop(0)
        _, manifest = verified_bundle(bundle)
        source = (bundle.parent.parent / SHOWCASE_SOURCE).read_bytes()
        app_hash = hashlib.sha256(source).hexdigest()
        require(manifest["artifact_id"] == "uikit-showcase:debug" and manifest["build_profile"] == "debug"
                and manifest["code_revision"] == "rev-" + digest[:12] and manifest["artifact_digest"] == digest
                and manifest["sourcemap_file"] == bundle.name + ".map"
                and [m["digest"] for m in manifest["modules"] if m["module_id"] == SHOWCASE_SOURCE] == [app_hash],
                "Wrong UI Kit bundle, map or application source")
        self.rpc = rpc
        jsx = source.decode()
        self.lines = {BOX: declaration(jsx, BOX, "Animated"), DIALOG: declaration(jsx, DIALOG, "Dialog")}
        self.group_line = declaration(jsx, GROUP, "MotionGroup")
        self.live_nodes = set()
        # A standalone --bundle session can have a generation revision without an SDK artifact.
        self.revision = rpc("app", "update-status")["active_code_revision"]
        loaded = rpc("source", "--load-map", str(bundle.with_name(manifest["sourcemap_file"])))
        require(loaded["loaded"] is True and loaded["sources"].count("../" + SHOWCASE_SOURCE) == 1
                and loaded["codeRevision"] == self.revision and self.revision
                and (loaded["artifactDigest"] is None or (loaded["artifactDigest"] == digest
                     and self.revision == manifest["code_revision"])), "Wrong active UI Kit source map")
        self.info = {"bundle_sha256": digest, "file": SHOWCASE_SOURCE, "lines": self.lines, "app_sha256": app_hash,
                     "map_sha256": manifest["sourcemap_digest"], "revision": self.revision}

    def group(self, mounted):
        parent = self.rpc("source", "--file", SHOWCASE_SOURCE, "--line", str(self.group_line))
        require(parent["sourceQuery"] == SHOWCASE_SOURCE and type(parent["line"]) is int
                and parent["line"] == self.group_line and parent["activeCodeRevision"] == self.revision
                and parent["stale"] is False and parent["status"] == ("resolved" if mounted else "unavailable")
                and (mounted or parent["instances"] == parent["sceneNodes"] == []),
                "Stale MotionGroup source mapping")
        return parent

    @staticmethod
    def members(parent):
        members = {}
        for name in (GROUP, BOX, *ENDPOINTS):
            matches = [v for v in parent["sceneNodes"] if v["publicId"] == name]
            require(len(matches) == 1, f"Missing or ambiguous MotionGroup member {name}")
            member = matches[0]
            check_bounds(name, member["bounds"])
            members[name] = {"node": member["nodeId"], "bounds": member["bounds"]}
        ids = [v["node"] for v in members.values()]
        require(all(type(n) is int and n > 0 for n in ids) and len(set(ids)) == len(ids),
                "Invalid MotionGroup member")
        return members

    def offset(self, body):
        """Move the settled group before starting FLIP, keeping its endpoints fully visible."""
        button = "showcase-shared-toggle-btn"
        viewport = body.viewport

        def read(tree):
            members = self.members(self.group(True))
            require(tree.get("showcase-scroll-body") == viewport and
                    all(tree.get(name) == m["bounds"] for name, m in members.items()),
                    "Painted and mapped MotionGroup bounds disagree")
            return members

        current = body.read_tree()
        before = read(current)
        trigger = current.get(button)
        check_bounds(button, trigger)
        # Aim the midpoint at the top edge. Only the lower part may be pressed.
        amount = round(trigger["y"] + trigger["height"] / 2 - viewport["y"])
        require(not body.distance and amount > 0, "Unexpected initial scroll position")
        shifted = body.turn(current, -amount)
        body.original = (GROUP, before[GROUP]["bounds"]["y"])
        body.distance = amount
        visible = shifted.get(button)
        proof = dict(viewport=viewport, before=before, trigger=trigger, visible=visible, distance=amount)
        self.check_offset(proof, read(shifted), press_point(visible, "trigger"))
        return proof

    @staticmethod
    def check_offset(proof, members, point):
        before, viewport = proof["before"], proof["viewport"]
        trigger, visible = proof["trigger"], proof["visible"]
        delta = before[GROUP]["bounds"]["y"] - members[GROUP]["bounds"]["y"]
        require(delta > 0 and abs(delta - proof["distance"]) <= .5, "Wrong parent scroll distance")
        left, top = viewport["x"], viewport["y"]

        def in_body(name, rect):
            check_bounds(name, rect)
            require(rect.get("coordinateSpace") == "window-logical" and rect.get("scaleFactor") == 1
                    and left <= rect["x"] and rect["x"] + rect["width"] <= left + viewport["width"]
                    and top <= rect["y"] and rect["y"] + rect["height"] <= top + viewport["height"],
                    f"Unexpected bounds in scroll body: {name}")

        for name in (GROUP, BOX, *ENDPOINTS):
            old, new = before[name], members[name]
            rect = new["bounds"]
            in_body(name, old["bounds"])
            in_body(name, rect)
            require(new["node"] == old["node"] and rect == dict(old["bounds"], y=rect["y"])
                    and abs(old["bounds"]["y"] - rect["y"] - delta) <= .5,
                    f"MotionGroup member did not follow the parent: {name}")
        for rect in (viewport, trigger, visible):
            in_body("scroll input", rect)
        # On these 1x hosts the scroll body starts on a half pixel, but
        # Rune clips the interactive rectangle to the first whole row.
        clip_top = math.ceil(top)
        remaining = trigger["y"] + trigger["height"] - delta - clip_top
        require(0 < remaining < trigger["height"] and visible["y"] == clip_top
                and abs(visible["height"] - remaining) <= .5
                and visible == dict(trigger, y=clip_top, height=visible["height"])
                and point == press_point(visible, "trigger")
                and visible["x"] <= point[0] < visible["x"] + visible["width"]
                and clip_top <= point[1] < min(trigger["y"], clip_top + visible["height"]),
                "Press must hit the visible part of the clipped trigger")

    def live(self, prior, item, revision, active):
        # Bracket the parent's reverse lookup with matching public and numeric
        # lookups of its animated child at the painted transition revision.
        direct = self.rpc("source", "--id", BOX)
        parent = self.group(True)
        box = self.check(BOX, direct, prior["node"], revision, item)
        require(item["id"] == BOX and box == dict(prior, scene=revision),
                "Live transition replaced its animated owner")
        hit, = direct["matches"]
        parents = [c for c in hit["components"][1:] if c["source_file"] == "../" + SHOWCASE_SOURCE
                   and type(c["source_line"]) is int and c["source_line"] == self.group_line]
        require(len(parents) == 1 and parents == parent["instances"] and parents[0]["instance_id"],
                "Wrong MotionGroup parent")
        members = self.members(parent)
        ids = [v["node"] for v in members.values()]
        require(self.live_nodes.isdisjoint(ids), "Reused MotionGroup member")
        require(members[BOX]["node"] == box["node"] and members[BOX]["bounds"] == item["bounds"] == hit["bounds"],
                "MotionGroup does not contain the painted box")
        check_live_bounds(members, active)
        self.live_nodes.update(ids)
        return {"box": box, "group_line": self.group_line, "members": members}

    def check(self, name, direct, node, revision, item):
        line = self.lines[name]
        reverse = self.rpc("source", "--file", SHOWCASE_SOURCE, "--line", str(line))
        require(self.rpc("source", "--node", str(node)) == direct, f"Conflicting source lookup for {name}")
        nodes, instances = reverse["sceneNodes"], reverse["instances"]
        require(reverse["sourceQuery"] == SHOWCASE_SOURCE and type(reverse["line"]) is int and reverse["line"] == line
                and reverse["activeCodeRevision"] == self.revision and reverse["stale"] is False
                and reverse["status"] == ("resolved" if instances else "unavailable")
                and (instances or not nodes), f"Wrong reverse mapping for {name}")
        # A closed Dialog keeps its wrapper on the same line. Neither the public
        # ID nor the detached numeric ID can survive, even under a different name.
        links = [(n.get("publicId"), n["nodeId"]) for n in nodes if n.get("publicId") == name or n["nodeId"] == node]
        require(all(type(key) is int for _, key in links) and links == ([(name, node)] if item else []),
                f"Conflicting reverse mapping for {name}")
        if item:
            require(direct["status"] == "resolved" and direct["stale"] is False
                    and direct["activeCodeRevision"] == direct["sourcemapRevision"] == self.revision
                    and type(direct["sceneRevision"]) is int and direct["sceneRevision"] == revision
                    and item["instanceId"] == f"scene:{node}:rev:{revision}",
                    f"Stale source mapping for {name}")
            entry, = direct["matches"]
            chain = entry["components"]
            callers = [c for c in chain if c["source_file"] == "../" + SHOWCASE_SOURCE
                       and type(c["source_line"]) is int and c["source_line"] == line]
            require(entry["publicId"] == name and type(entry["nodeId"]) is int and entry["nodeId"] == node
                    and len(callers) == 1 and callers == instances and node in chain[0]["node_ids"]
                    and callers[0]["instance_id"]
                    and all(child["parent_instance_id"] == parent["instance_id"]
                            for child, parent in zip(chain, chain[1:])), f"Wrong component mapping for {name}")
        else:
            # NODE_NOT_FOUND carries no Scene revision. Bracket the reads with the same painted absence.
            if name == BOX:
                self.group(False)
            again = self.rpc("query", "--id", name)
            require(direct["status"] == "unavailable" and direct["reason"] == "NODE_NOT_FOUND"
                    and direct["matches"] == [] and again["sceneRevision"] == again["renderedSceneRevision"] == revision
                    and again["boundsConsistent"] is True and again["totalMatches"] == 0 and not again["matches"],
                    f"Unconfirmed retirement of {name}")
        return {"id": name, "node": node, "scene": revision, "line": line, "revision": self.revision,
                "reverse_ids": [key for _, key in links], "instances": len(instances), "nodes": len(nodes)}
