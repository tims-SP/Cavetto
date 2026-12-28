#!/usr/bin/env python3
"""Trace mounted and removed controls in one public SDK project on Linux and Web Preview.

Requires the tools from run-native-project.py and run-web-project.py. Uses an
isolated X11 server, Chromium, the SDK archive and a packaged development kit.
"""
import http.client
import json
import math
import re
from pathlib import Path

from project_sdk import require, run_guide, sha256, until


def jsx_line(source, name):
    lines = [n for n, line in enumerate(source.splitlines(), 1) if f'id="{name}"' in line]
    require(len(lines) == 1, f"Expected one JSX element with id {name}")
    return lines[0]


def check_pair(public_id, line, revision, direct, reverse, visible, *, detached_id=None):
    """Project CLI replies to the provenance needed to audit this one element."""
    require(reverse["status"] == "resolved" and not reverse.get("stale")
            and reverse["activeCodeRevision"] == revision and reverse["line"] == line,
            "Unexpected reverse lookup revision or line")
    linked = [node["nodeId"] for node in reverse["sceneNodes"] if node.get("publicId") == public_id]
    result = {"id": public_id, "revision": revision, "line": line, "reverse_ids": linked}
    if not visible:
        require(direct["status"] == "unavailable" and direct["reason"] == "NODE_NOT_FOUND"
                and not direct["matches"] and not linked, "Detached node still linked")
        if detached_id is not None:
            require(not any(row.get("nodeId") == detached_id for row in reverse["sceneNodes"]),
                    "Detached node still linked under another public ID")
        return {**result, "reason": direct["reason"]}
    require(direct["status"] == "resolved" and not direct.get("stale")
            and direct["activeCodeRevision"] == revision == direct["sourcemapRevision"]
            and len(direct["matches"]) == 1, "Missing or stale node mapping")
    node = direct["matches"][0]
    require(node["publicId"] == public_id and linked == [node["nodeId"]], "Forward/reverse mismatch")
    # Siblings can share a JSX line, but the same scene node has only one public ID.
    require([row.get("publicId") for row in reverse["sceneNodes"] if row.get("nodeId") == node["nodeId"]]
            == [public_id], "Conflicting reverse mapping for the same node")
    chain = node["components"]
    # The guide has one source module. Its map can be relative to dist/.
    # A library can have the same basename and line number as the caller.
    source = node.get("projectSource")
    index = source.get("ownerIndex") if isinstance(source, dict) else None
    nearest = next(((i, owner["source_line"]) for i, owner in enumerate(chain)
                    if owner.get("source_file") in ("src/main.tsx", "../src/main.tsx")
                    and type(owner.get("source_line")) is int and owner["source_line"] > 0), None)
    require(type(index) is int and nearest == (index, line)
            and source.get("path") == "src/main.tsx"
            and type(source.get("line")) is int and source["line"] == line,
            f"Invalid project owner for {public_id}")
    require(all(child["parent_instance_id"] == parent["instance_id"]
                for child, parent in zip(chain, chain[1:])), "Disconnected component chain")
    return {**result, "node_id": node["nodeId"], "projectSource": source, "components": [
        [entry["component_name"], entry["source_file"], entry["source_line"]] for entry in chain
    ]}


def check_preview_update(control, before, hidden_zoom, restored):
    require(before["source"] == restored["source"], "Cached panel or source mapping changed")
    values = (before["zoom"], hidden_zoom, restored["zoom"], before["height"], restored["height"])
    require(all(type(v) in (int, float) and math.isfinite(v) and v > 0 for v in values),
            "Invalid preview zoom or height")
    direction = {"zoom-inc": 1, "zoom-dec": -1}[control]
    require((hidden_zoom - before["zoom"]) * direction > 0 and restored["zoom"] == hidden_zoom,
            "Hidden zoom change did not survive remount")
    require((restored["height"] - before["height"]) * direction > 0,
            "Remounted preview did not reflect the hidden zoom change")


def observer(project):
    """Use the isolated SDK host directly, without proxying or following redirects."""
    url = json.loads(project.ready.read_text())["mcp_url"]
    match = re.fullmatch(r"http://127[.]0[.]0[.]1:([0-9]+)/mcp", url)
    require(match, "expected a local guide host")
    headers = {"Content-Type": "application/json",
               "Authorization": "Bearer " + project.env["CAVETTO_DEV_OBSERVER_TOKEN"]}

    def request(method, params):
        client = http.client.HTTPConnection("127.0.0.1", int(match[1]), timeout=15)
        try:
            body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
            client.request("POST", "/mcp", body, headers)
            response = client.getresponse()
            require(response.status == 200, "unexpected MCP status")
            return json.loads(response.read())["result"]
        finally:
            client.close()

    request("initialize", {})
    schemas = {tool["name"]: tool["inputSchema"] for tool in request("tools/list", {})["tools"]}
    for tool, fields in (("ui.inspect_node", {"nodeId", "publicId"}),
                         ("source.lookup", {"sourceFile", "line"}), ("ui.hit_test_inspect", {"x", "y"})):
        require(fields <= schemas[tool]["properties"].keys(), "missing MCP selectors for " + tool)
    for tool, option in (("capability.grant", "scope"), ("capability.revoke", "osRevoke")):
        schema = schemas[tool]
        require(schema["additionalProperties"] is False and schema["required"] == ["capabilityId"]
                and set(schema["properties"]) == {"leaseEpoch", "capabilityId", option},
                "unexpected runtime permission selectors for " + tool)
    return lambda tool, **args: request("tools/call", {"name": tool, "arguments": args})["structuredContent"]


def exercise(project, click, key, capture):
    call = observer(project)
    expected = project.check_capabilities(json.loads((project.root / "cavetto.json").read_text())["permissions"])
    listing = call("capability.list")
    require(listing["ok"] and listing["data"].get("project") == expected,
            "Observer and CLI disagree about the active project")
    revision = json.loads(Path(str(project.bundle) + ".manifest.json").read_text())["code_revision"]
    jsx = project.source.read_text()
    for name in ("picker", "section"):
        project.check_map(name, reverse=True)

    def lookup(public_id, owner, *, detached_id=None):
        visible = detached_id is None
        line = jsx_line(jsx, owner)
        if visible:
            inspected = call("ui.inspect_node", publicId=public_id)
            require(inspected["ok"], "observer could not inspect " + public_id)
        direct = project.control("source", "--id", public_id)
        reverse = project.control("source", "--file", "src/main.tsx", "--line", str(line))
        data = check_pair(public_id, line, revision, direct, reverse, visible, detached_id=detached_id)
        if visible:
            require(inspected["data"]["source"] == direct, "first MCP inspection differs from CLI")
        project.record("lookup", **data)
        return data

    def preview():
        height = project.node("preview")["bounds"]["height"]
        return {"height": height, "zoom": project.node("zoom")["value"], "source": lookup("preview", "section")}

    cached = preview()
    previous = None
    for cycle, control in enumerate(("zoom-inc", "zoom-dec"), 1):
        click("picker-trigger")
        project.expect_state("picker-trigger", "expanded", True)
        project.node("picker-option-page")
        current = lookup("picker-option-page", "picker")["node_id"]
        require(previous != current, "Expected a fresh node on reopen")
        previous = current
        if cycle == 1:
            capture(project.output / f"{project.target}-opened.png")
        key("Escape")
        project.expect_state("picker-trigger", "expanded", False)
        lookup("picker-option-page", "picker", detached_id=current)
        click("section-notes")
        project.expect_state("section-notes", "selected", True)
        lookup("preview", "section", detached_id=cached["source"]["node_id"])
        # The slider stays mounted while its cached preview is detached.
        click(control)

        def changed_zoom():
            value = (project.query("zoom") or {}).get("value")
            return value if value != cached["zoom"] else None

        hidden_zoom = until(changed_zoom, f"{control} while preview is hidden")
        project.expect_state("section-notes", "selected", True)
        lookup("preview", "section", detached_id=cached["source"]["node_id"])
        capture(project.output / f"{project.target}-hidden-{cycle}.png")
        click("section-preview")
        project.expect_state("section-preview", "selected", True)
        restored = preview()
        check_preview_update(control, cached, hidden_zoom, restored)
        project.record("hidden-preview", cycle=cycle, control=control, node_id=restored["source"]["node_id"],
                       zoom=[cached["zoom"], hidden_zoom, restored["zoom"]],
                       heights=[cached["height"], restored["height"]])
        if cycle == 1:
            capture(project.output / f"{project.target}-zoomed.png")
        cached = restored
    capture(project.output / f"{project.target}-restored.png")

    # Exercise real host input with the controller after a read-only client is refused.
    trigger = "picker-trigger"
    denied = call("host.input", action="click", targetId=trigger)
    require(not denied["ok"] and denied["error"]["code"] == "PERMISSION_DENIED", "observer could act")
    project.expect_state(trigger, "expanded", False)
    project.control("acquire")
    project.control("act", "layout-line")
    project.expect_state("layout-line", "checked", True)
    project.control("act", trigger)
    project.expect_state(trigger, "expanded", True)
    option = "picker-option-page"
    option_id = lookup(option, "picker")["node_id"]
    project.control("act", option)
    project.expect_state("layout-page", "checked", True)
    project.expect_state(trigger, "expanded", False)
    lookup(option, "picker", detached_id=option_id)
    project.record("agent-selected", observer_denied=True, checked="layout-page")
    project.record("ownership-passed", source_sha256=sha256(project.source), bundle_sha256=sha256(project.bundle))


if __name__ == "__main__":
    run_guide(__doc__, "layout", exercise, observer=True)
