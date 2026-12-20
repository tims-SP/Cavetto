#!/usr/bin/env python3
"""Trace mounted and removed controls in one public SDK project on Linux and Web Preview.

Requires the tools from run-native-project.py and run-web-project.py. Uses an
isolated X11 server, Chromium, the SDK archive and a packaged development kit.
"""
import json
from pathlib import Path

from project_sdk import require, run_guide, sha256


def jsx_line(source, name):
    lines = [n for n, line in enumerate(source.splitlines(), 1) if f'id="{name}"' in line]
    require(len(lines) == 1, f"Expected one JSX element with id {name}")
    return lines[0]


def check_pair(public_id, line, revision, direct, reverse, visible):
    """Project CLI replies to the provenance needed to audit this one element."""
    require(reverse["status"] == "resolved" and not reverse.get("stale")
            and reverse["activeCodeRevision"] == revision and reverse["line"] == line,
            "Unexpected reverse lookup revision or line")
    linked = [node["nodeId"] for node in reverse["sceneNodes"] if node.get("publicId") == public_id]
    result = {"id": public_id, "revision": revision, "line": line, "reverse_ids": linked}
    if not visible:
        require(direct["status"] == "unavailable" and direct["reason"] == "NODE_NOT_FOUND"
                and not direct["matches"] and not linked, "Detached node still linked")
        return {**result, "reason": direct["reason"]}
    require(direct["status"] == "resolved" and not direct.get("stale")
            and direct["activeCodeRevision"] == revision == direct["sourcemapRevision"]
            and len(direct["matches"]) == 1, "Missing or stale node mapping")
    node = direct["matches"][0]
    require(node["publicId"] == public_id and linked == [node["nodeId"]], "Forward/reverse mismatch")
    chain = node["components"]
    require(chain and any((owner.get("source_file") or "").endswith("src/main.tsx")
                          and owner.get("source_line") == line for owner in chain),
            f"No application JSX owner for {public_id} at line {line}")
    require(all(child["parent_instance_id"] == parent["instance_id"]
                for child, parent in zip(chain, chain[1:])), "Disconnected component chain")
    return {**result, "node_id": node["nodeId"], "components": [
        [entry["component_name"], entry["source_file"], entry["source_line"]] for entry in chain
    ]}


def exercise(project, click, key, capture):
    revision = json.loads(Path(str(project.bundle) + ".manifest.json").read_text())["code_revision"]
    source = project.source.read_text()
    for name in ("picker", "section"):
        project.check_map(name, reverse=True)

    def lookup(public_id, owner, visible=True):
        line = jsx_line(source, owner)
        data = check_pair(public_id, line, revision,
                          project.control("source", "--id", public_id),
                          project.control("source", "--file", "src/main.tsx", "--line", str(line)),
                          visible)
        project.record("lookup", **data)
        return data.get("node_id")

    project.node("preview")
    cached = lookup("preview", "section")
    previous = None
    for cycle in (1, 2):
        click("picker-trigger")
        project.expect_state("picker-trigger", "expanded", True)
        project.node("picker-option-page")
        current = lookup("picker-option-page", "picker")
        require(previous != current, "Expected a fresh node on reopen")
        previous = current
        if cycle == 1:
            capture(project.output / f"{project.target}-opened.png")
        key("Escape")
        project.expect_state("picker-trigger", "expanded", False)
        lookup("picker-option-page", "picker", False)
        click("section-notes")
        project.expect_state("section-notes", "selected", True)
        lookup("preview", "section", False)
        click("section-preview")
        project.expect_state("section-preview", "selected", True)
        project.node("preview")
        require(lookup("preview", "section") == cached, "Cached panel was replaced")
    capture(project.output / f"{project.target}-restored.png")
    project.record("ownership-passed", source_sha256=sha256(project.source), bundle_sha256=sha256(project.bundle))


if __name__ == "__main__":
    run_guide(__doc__, "layout", exercise)
