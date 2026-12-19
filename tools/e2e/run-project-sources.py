#!/usr/bin/env python3
"""Trace mounted and removed controls in one public SDK project on Linux and Web Preview.

Requires the tools from run-native-project.py and run-web-project.py. Uses an
isolated X11 server, Chromium, the SDK archive and a packaged development kit.
"""
import argparse
from importlib import import_module
import json
from pathlib import Path
import tempfile

from project_sdk import require, sha256
from project_x11 import desktop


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


def exercise(project, click, escape, capture):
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
        escape()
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ("dev-home", "sdk", "out"):
        parser.add_argument("--" + flag, type=Path, required=True)
    parser.add_argument("--executable", help="installed Chromium executable")
    parser.add_argument("--offline", action="store_true", help="require cached npm packages")
    parser.set_defaults(ime=False)
    args = parser.parse_args()
    from playwright.sync_api import sync_playwright

    args.out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix="cavetto-sources-") as scratch:
        temp = Path(scratch)
        native = import_module("run-native-project").NativeNotes(args, temp)
        native.example("layout")
        original_env = native.env
        with desktop(temp, native.env) as env:
            native.env = env
            with native.start("native", 1, False, controls=("layout",)):
                exercise(native, native.click, lambda: native.window.key("Escape"), native.window.screenshot)
        native.env = original_env
        inputs = sha256(native.source), sha256(native.bundle)
        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=args.executable)
            try:
                web = import_module("run-web-project").Project(args, temp, browser, existing=native)
                with web.start(False, control="layout"):
                    exercise(web, web.pointer, lambda: web.page.keyboard.press("Escape"),
                             lambda path: web.page.screenshot(path=path))
            finally:
                browser.close()
        require(inputs == (sha256(web.source), sha256(web.bundle)), "The two hosts tested different artifacts")
        native.record("same-project-passed", source_sha256=inputs[0], bundle_sha256=inputs[1])


if __name__ == "__main__":
    main()
