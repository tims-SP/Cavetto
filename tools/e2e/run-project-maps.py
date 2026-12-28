#!/usr/bin/env python3
"""Reload Notes source maps across a real project edit on Linux and Web Preview."""

import argparse
from importlib import import_module
from pathlib import Path
import shutil
import tempfile

from dev_credentials import session_token
from project_sdk import engine_version, project_artifact, require, sha256


sources = import_module("run-project-sources")
sessions = import_module("run-project-sessions")
BUTTON = "save-note"


def edition_b(original):
    # Leave the old line blank so a reverse lookup there cannot own any component.
    line = sources.jsx_line(original, BUTTON)
    require(original.count('"Saved"') == 1, "unknown Notes save message")
    return "\n" * line + original.replace('"Saved"', '"Saved B"')


def build(project):
    artifact = project_artifact(project, "debug", guide=True)
    line = sources.jsx_line(project.source.read_text(), BUTTON)
    return dict(artifact, line=line, map_sha256=sha256(Path(str(project.bundle) + ".map")))


def lookup(project, current, stage, *, old=None, before=None):
    def reverse(line):
        return project.control("source", "--file", "src/main.tsx", "--line", str(line))

    revision, line = current["revision"], current["line"]
    direct = project.control("source", "--id", BUTTON)
    back = reverse(line)
    pair = sources.check_pair(BUTTON, line, revision, direct, back, True)
    chain = direct["matches"][0]["components"]
    witness = (pair["node_id"], pair["projectSource"], chain)
    require(before is None or witness == before, "map operation changed mounted ownership: " + stage)
    owner = chain[pair["projectSource"]["ownerIndex"]]
    require(back["instances"].count(owner) == 1, "missing or ambiguous reverse owner")
    if old:
        blank = reverse(old["line"])
        require(blank["status"] == "unavailable" and blank["stale"] is False
                and blank["activeCodeRevision"] == revision and blank["sourceQuery"] == "src/main.tsx"
                and blank["line"] == old["line"] and blank["instances"] == [] and blank["sceneNodes"] == [],
                "old JSX line still linked or wrong revision")
    project.record("map-checked", stage=stage, revision=revision, line=line,
                   depth=len(chain), old_line=old and old["line"])
    return witness


def accept(project, mapping, current, *, old=None):
    before = lookup(project, current, "automatic", old=old)
    project.control("acquire", "--ttl-secs", "60")
    reply = project.control("source", "--load-map", mapping)
    require(reply["loaded"] is True and reply["codeRevision"] == current["revision"]
            and reply["artifactDigest"].removeprefix("sha256:") == current["bundle_sha256"]
            and type(reply["sourceCount"]) is int and reply["sourceCount"] == len(reply["sources"])
            and type(reply["mappedLines"]) is int and reply["mappedLines"] > 0
            and any(path.removeprefix("../") == "src/main.tsx" for path in reply["sources"]),
            "wrong active project after explicit map load")
    project.record("map-loaded", revision=current["revision"], mapped_lines=reply["mappedLines"])
    return lookup(project, current, "loaded", old=old, before=before)


def exercise(project, original):
    project.status("No saved note")
    mapping = Path(str(project.bundle) + ".map")
    archived = project.temp / (project.target + "-a.map")
    a = build(project)
    project.record("edition", edition="A", **a)
    shutil.copyfile(mapping, archived)
    generation = sessions.identity(project)[2]
    accept(project, mapping, a)
    project.source.write_text(edition_b(original))
    project.run(["npm", "run", "build", "--", "--profile=debug"])
    b = build(project)
    require(a["config_sha256"] == b["config_sha256"] and b["line"] == 2 * a["line"]
            and all(a[k] != b[k] for k in ("source_sha256", "revision", "bundle_sha256", "map_sha256")),
            "expected two distinct builds of one project")
    project.record("edition", edition="B", **b)
    project.control("acquire", "--ttl-secs", "60")
    reload = project.control("app", "reload")
    require(reload["old_generation"] == f"gen-{generation}"
            and reload["new_generation"] == f"gen-{generation + 1}", "unexpected project reload")
    if project.target == "web":
        project.next_generation(generation)
    else:
        project.record("reloaded", **project.engine_observation())
    project.status("No saved note")
    identity = sessions.identity(project)
    require(identity[2] == generation + 1, "reload did not activate generation B")
    before = accept(project, mapping, b, old=a)
    require(sha256(archived) == a["map_sha256"], "edition A map changed")
    error = project.control("source", "--load-map", archived, rejected=True)
    require(error["code"] == "STALE_SOURCE_MAP", "expected a stale-map refusal")
    project.record("map-refused", edition="A", code=error["code"])
    lookup(project, b, "after-stale", old=a, before=before)
    observer = sources.observer(project)
    denied = observer("debug.sourcemap.load", mapJson=mapping.read_text())
    require(denied["ok"] is False and denied["error"]["code"] == "PERMISSION_DENIED",
            "Observer must not load even an active map")
    project.record("map-refused", edition="B", code=denied["error"]["code"])
    lookup(project, b, "after-observer", old=a, before=before)
    session = sessions.Session(project)
    session.edit(project.target + " edition b")
    (project.click if project.target == "native" else project.pointer)(BUTTON)
    project.status("Saved B")
    session.check()
    lookup(project, b, "after-save", old=a)
    require(sessions.identity(project) == identity and build(project) == b,
            "map checks switched application or build")
    capture = project.output / (project.target + "-saved.png")
    if project.target == "native":
        project.window.screenshot(capture)
    else:
        project.page.screenshot(path=capture)
    project.record("saved", revision=b["revision"], screenshot_sha256=sha256(capture))
    return a, b


def main():
    from playwright.sync_api import sync_playwright
    from project_x11 import desktop

    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ("dev-home", "sdk", "out"):
        parser.add_argument("--" + flag, type=Path, required=True)
    parser.add_argument("--executable", help="installed Chromium executable")
    parser.add_argument("--offline", action="store_true", help="require cached npm packages")
    parser.set_defaults(ime=False)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix="maps-") as scratch:
        temp = Path(scratch)
        native = import_module("run-native-project").NativeNotes(args, temp)
        original = native.source.read_text()
        env = native.env
        with desktop(temp, env) as isolated:
            native.env = isolated
            native.env["CAVETTO_DEV_OBSERVER_TOKEN"] = session_token()
            with native.start("native", 1, False):
                builds = exercise(native, original)
        native.env = env
        native.source.write_text(original)
        with sync_playwright() as pw, pw.chromium.launch(executable_path=args.executable) as browser:
            web = import_module("run-web-project").Project(args, temp, browser, existing=native)
            web.env["CAVETTO_DEV_OBSERVER_TOKEN"] = session_token()
            with sessions.web_window(web, "web"):
                require(exercise(web, original) == builds, "hosts did not test identical A and B artifacts")
        events = native.report["events"]
        require(not any(e["event"] == "browser-error" for e in events), "browser error during map tests")
        native.record("maps-passed", engine=engine_version(events, paired=True))


if __name__ == "__main__":
    main()
