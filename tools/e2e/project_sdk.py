"""Shared public SDK acceptance path for native and browser development kits."""

import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import time

from dev_credentials import control_env, session_token


def until(check, label, timeout=90):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = check()
        if result:
            return result
        time.sleep(0.15)
    raise TimeoutError("Timed out waiting for " + label)


def require(condition, label):
    if not condition:
        raise AssertionError(label)


def engine_version(events, *, paired=False):
    """Check live engine observations across starts, refreshes and hot reloads."""
    manifest = Path(__file__).resolve().parents[1] / "mozjs_prebuilt_manifest.json"
    expected = "JavaScript-C" + json.loads(manifest.read_text())["version"].split("-")[0]
    generations = {}
    version = None
    for event in events:
        if event["event"] not in ("started", "refreshed", "reloaded"):
            continue
        host = event["target"]
        require(event.get("backend") == "rune", f"{host}: missing Rune backend")
        if host == "native":
            require(event.get("execution_mode") == "native-window", "expected a native Rune window")
            current = event.get("engine")
        else:
            require(host == "web", f"unexpected engine target {host}")
            require(event.get("renderer") in ("cpu", "webgpu"), "missing active Rune renderer")
            proof = event.get("proof")
            require(isinstance(proof, dict), "missing Worker proof")
            require(type(proof.get("instances")) is int and proof["instances"] == 1,
                    "expected one SDK application instance")
            for field in ("nodes", "revision", "frame"):
                value = (proof if field in ("nodes", "revision") else event).get(field)
                require(type(value) is int and value > 0, f"missing positive Web {field}")
            current = proof.get("engine")
        require(isinstance(current, str) and re.fullmatch(r"JavaScript-C[0-9]+(?:\.[0-9]+)+", current),
                f"{host}: missing SpiderMonkey version")
        require(version is None or current == version, f"{host}: engine changed from {version} to {current}")
        version = current
        generation = event.get("generation")
        require(type(generation) is int and generation > 0, f"{host}: invalid generation")
        if event["event"] != "started":
            require(host in generations, f"{host}: engine observation before startup")
        if event["event"] == "reloaded":
            require(generation == generations[host] + 1, f"{host}: reload must advance one generation")
        elif event["event"] == "refreshed":
            require(generation == generations[host], f"{host}: refresh changed the generation")
        generations[host] = generation
    require(generations and (not paired or generations.keys() == {"web", "native"}), "missing host startup evidence")
    require(version == expected, f"expected pinned SpiderMonkey {expected}, got {version}")
    return version


def sha256(path):
    with path.open("rb") as source:
        digest = hashlib.sha256()
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
        return digest.hexdigest()


def _project_site(component):
    """Mirror sourcemap/project.rs for display metadata. Never open a mapped path."""
    raw, line = component.get("source_file"), component.get("source_line")
    if (not isinstance(raw, str) or type(line) is not int or not 0 < line < 2**32
            or re.search(r"[\x00-\x1f\x7f-\x9f\ud800-\udfff\\:]", raw) or len(raw.encode("utf-8")) > 256):
        return None
    path = raw.removeprefix("../")
    parts = path.split("/")
    if (parts[0] == "src" and not any(p in ("", ".", "..", "node_modules") for p in parts)
            and re.fullmatch(r".+\.[jt]sx?", parts[-1])):
        return path, line
    return None


def _scene_id(value):
    return type(value) is int and 0 <= value < 2**64


def source_callers(public_id, line, revision, direct):
    """Check each mount's nearest project site and its SDK entry-point declaration."""
    require(direct["status"] == "resolved" and not direct.get("stale")
            and direct["activeCodeRevision"] == revision == direct["sourcemapRevision"]
            and direct["matches"], "Missing or stale node mapping")
    declaration = ("src/main.tsx", line)
    callers = {}
    for node in direct["matches"]:
        node_id = node.get("nodeId")
        require(node.get("publicId") == public_id and _scene_id(node_id) and node_id not in callers,
                "Wrong or duplicate forward mapping")
        chain = node["components"]
        sites = [_project_site(entry) for entry in chain]
        source = node.get("projectSource")
        index = source.get("ownerIndex") if isinstance(source, dict) else None
        nearest = next((i for i, site in enumerate(sites) if site), None)
        require(type(index) is int and index == nearest and type(source.get("line")) is int
                and (source.get("path"), source["line"]) == sites[index], f"Invalid project owner for {public_id}")
        # A component in another project file can be closer than its caller.
        require(declaration in sites, f"{public_id} did not resolve to src/main.tsx line {line}")
        callers[node_id] = chain[sites.index(declaration)]
    return callers


def reverse_source_ids(public_id, line, revision, reverse):
    require(reverse["status"] == "resolved" and not reverse.get("stale")
            and reverse["activeCodeRevision"] == revision
            and reverse.get("sourceQuery", "src/main.tsx") == "src/main.tsx"
            and type(reverse.get("line")) is int and reverse["line"] == line,
            "Unexpected reverse lookup revision, file or line")
    rows = reverse["sceneNodes"]
    # A line can own several descendants. The runtime emits each mounted node
    # only once, even when several matching components reach that node.
    ids = [node.get("nodeId") for node in rows]
    require(all(_scene_id(value) for value in ids), "Invalid reverse node ID")
    require(len(set(ids)) == len(ids), "Conflicting reverse mapping for the same node")
    return [node["nodeId"] for node in rows if node.get("publicId") == public_id]


class NotesProject:
    """Install the public tarball in an empty directory and use only shipped interfaces."""

    def __init__(self, args, temp, target, versions, report=None, *, existing=None):
        self.temp = temp
        self.target = target
        self.root = temp / "notes"
        self.ready = self.root / f".cavetto/{target}-runtime-ready.json"
        self.source = self.root / "src/main.tsx"
        self.bundle = self.root / "dist/app.debug.js"
        self.home = args.dev_home.resolve(strict=True)
        self.cli = self.home / "bin/cavetto-dev"
        self.output = args.out.resolve()
        if existing is None:
            self.report = {**(report or {}), "target": target, "events": [], "versions": {}}
        else:
            require((self.root, self.home, self.output) == (existing.root, existing.home, existing.output),
                    "the two hosts must share one SDK project, development kit and report")
            self.report = existing.report
            self.report.update(report or {})
            self.report["target"] = "ecosystem"
        for item in versions:
            fingerprint = sha256(self.home / item)
            require(self.report["versions"].setdefault(item, fingerprint) == fingerprint,
                    "development kit changed during test: " + item)
        if existing is not None:
            require(self.report["versions"].get(args.sdk.name) == sha256(args.sdk), "SDK changed during test")
            self.env = existing.env.copy()
            return
        self.env = dict(control_env(), XDG_STATE_HOME=str(temp / "state"), CAVETTO_DEV_HOME=str(self.home))
        if args.offline:
            self.env["npm_config_offline"] = "true"
        sdk = temp / args.sdk.name
        shutil.copyfile(args.sdk, sdk)
        self.report["versions"][sdk.name] = sha256(sdk)
        self.run(["npm", "exec", "--yes", f"--package={sdk}", "--", "cavetto-app", "init", "notes",
                  f"--sdk={sdk}", "--id=org.example.notes", "--name=Cavetto 笔记"], cwd=temp)
        self.run(["npm", "install", "--no-audit", "--no-fund"])
        self.run(["npm", "run", "typecheck"])
        self.run(["npm", "run", "build"])
        require((self.root / "dist/app.js").is_file(), "release build missing")
        self.record("created", release_sha256=sha256(self.root / "dist/app.js"))

    def record(self, event, **detail):
        item = {"event": event, "target": self.target, **detail}
        self.report["events"].append(item)
        print(json.dumps(item, ensure_ascii=False), flush=True)
        (self.output / "summary.json").write_text(json.dumps(self.report, ensure_ascii=False, indent=2) + "\n")

        if event in ("started", "refreshed", "reloaded"):
            engine_version(self.report["events"])

    def run(self, command, cwd=None):
        subprocess.run(command, cwd=cwd or self.root, env=self.env, check=True, timeout=300)

    def control(self, *args, rejected=False):
        response = self.control_reply(*args, rejected=rejected)
        return response["error"] if rejected else response["data"]

    def control_reply(self, *args, rejected=False):
        process = subprocess.run([self.cli, "--ready-file", self.ready, *args], cwd=self.root,
                                 capture_output=True, text=True, env=self.env, timeout=55)
        require(process.stdout.strip(), f"cavetto-dev {args[0]} returned no result")
        response = json.loads(process.stdout)
        error = response.get("error") or {}
        require(response.get("ok") is (not rejected),
                f"cavetto-dev {args[0]} unexpected result {error.get('code') or response.get('summary')}")
        require(process.returncode == (2 if rejected else 0), f"cavetto-dev {args[0]} unexpected exit status")
        return response

    def check_capabilities(self, declared):
        """Check the active SDK declarations separately from host grants."""
        config = json.loads((self.root / "cavetto.json").read_text())
        revision = self.control("app", "update-status")["active_code_revision"]
        project = self.control("cap", "list").get("project")
        require(project == {"app_id": config["id"], "code_revision": revision, "declared": declared},
                f"unexpected active SDK capabilities: {project}")
        self.record("project-capabilities", **project)
        return project

    def watch_result(self, outcome, *, after=None, revision=None):
        """Check the next observed result, including failures, before the next edit."""
        args = [] if after is None else ["--after", after, "--timeout-ms", "50000"]
        failed = outcome in ("build_failed", "reload_failed")
        reply = self.control_reply("watch", *args, rejected=failed)
        if failed:
            require(reply["error"]["code"] == "WATCH_" + outcome.upper(), "unexpected save failure")
        result = reply["data"]
        require(result["outcome"] == outcome, f"expected {outcome}, got {result['outcome']}")
        watch = self.control("app", "status")["telemetry"]["project_watch"]
        require(watch == {"connected": True, "sequence": result["sequence"], "outcome": outcome,
                          "active_code_revision": result["active_code_revision"]},
                "watch and app status disagree")
        active = self.control("app", "update-status")["active_code_revision"]
        require(watch["active_code_revision"] == active and (revision is None or active == revision),
                "watch status disagrees with the active build")
        self.record("project-watch", **watch)
        return result["cursor"]

    def query(self, public_id):
        result = self.control("query", "--id", public_id)
        matches = result["matches"]
        return matches[0] if result.get("boundsConsistent") and len(matches) == 1 else None

    def node(self, public_id):
        return until(lambda: self.query(public_id), public_id)

    def status(self, label):
        def ready():
            item = self.query("note-status")
            return item and item["name"].startswith(label)
        until(ready, "note status " + label)

    def example(self, control):
        """Read the exact TSX shipped in the installed SDK."""
        readme = (self.root / "node_modules/@cavetto/sdk/README.md").read_text()
        examples = [code for code in re.findall(r"~~~tsx\n(.*?)\n~~~", readme, re.S)
                    if f'id="{control}"' in code]
        require(len(examples) == 1, "expected one SDK example containing " + control)
        self.source.write_text(examples[0] + "\n")

    def expect_state(self, control, name, expected):
        until(lambda: (self.query(control) or {}).get("states", {}).get(name) is expected,
              f"{control} {name} = {expected}")

    def check_map(self, public_id="save-note", *, reverse=False, declaration=None, hidden=()):
        result = self.control("source", "--id", public_id)
        revision = json.loads(Path(str(self.bundle) + ".manifest.json").read_text())["code_revision"]
        lines = self.source.read_text().splitlines()
        # Lists can render multiple IDs from the same JSX expression. Require
        # a unique declaration and resolve back to the same mounted node.
        needle = declaration if declaration is not None else f'id="{public_id}"'
        expected = [i for i, line in enumerate(lines, 1) if needle in line]
        require(needle and len(expected) == 1 and lines[expected[0] - 1].count(needle) == 1,
                f"expected one JSX declaration for {public_id}")
        line = expected[0]
        callers = source_callers(public_id, line, revision, result)
        if reverse:
            lookup = self.control("source", "--file", "src/main.tsx", "--line", str(line))
            linked = reverse_source_ids(public_id, line, revision, lookup)
            require(set(linked) == callers.keys(), f"src/main.tsx line {line} did not resolve back to {public_id}")
            require(not any(node.get("publicId") in hidden for node in lookup["sceneNodes"]),
                    f"src/main.tsx line {line} still includes hidden nodes")
        caller = next(iter(callers.values()))
        self.record("source", id=public_id, revision=revision, file=caller["source_file"], line=line, reverse=reverse)
        return revision


def project_artifact(project, profile, app_id="org.example.notes", *, guide=False, version=1):
    """Match on-disk code to the inputs actually consumed by the public build."""
    require(profile in ("debug", "release"), "unknown SDK build profile")
    bundle = project.bundle if profile == "debug" else project.root / "dist/app.js"
    manifest = json.loads(bundle.with_name(bundle.name + ".manifest.json").read_text())
    fingerprint = sha256(bundle)
    require(type(version) is int and 1 <= version < 2**53, "invalid expected SDK version")
    require(manifest["artifact_id"] == app_id and type(manifest["version"]) is int and manifest["version"] == version
            and manifest["build_profile"] == profile and manifest["framework"] == "solid"
            and manifest["artifact_digest"] == fingerprint, "wrong notes build")
    inputs = {"src/main.tsx": sha256(project.source), "cavetto.json": sha256(project.root / "cavetto.json")}
    for name, digest in inputs.items():
        entries = [m["digest"] for m in manifest["modules"] if m["module_id"] == name]
        # The notes scaffold imports its manifest as a module. Standalone
        # guides can use the CLI config without importing it in TypeScript.
        if guide and name == "cavetto.json" and not entries:
            continue
        require(entries == [digest], "wrong source or duplicate module: " + name)
    if guide:
        config = json.loads((project.root / "cavetto.json").read_text())
        require(config["id"] == manifest["artifact_id"] and type(config["version"]) is int
                and config["version"] == manifest["version"]
                and config["name"] == manifest["name"] and config["permissions"] == manifest["capabilities"],
                "guide build does not match cavetto.json")
        mapping = bundle.with_name(bundle.name + ".map")
        require(manifest["code_revision"] == "rev-" + fingerprint[:12], "revision does not identify this bundle")
        if profile == "release":
            require(manifest["sourcemap_file"] is None and manifest["sourcemap_digest"] is None
                    and not mapping.exists() and b"sourceMappingURL=" not in bundle.read_bytes(),
                    "release example contains a source map")
        else:
            require(manifest["sourcemap_file"] == mapping.name and manifest["sourcemap_digest"] == sha256(mapping),
                    "debug example source map missing or stale")
    return dict(source_sha256=inputs["src/main.tsx"], config_sha256=inputs["cavetto.json"],
                bundle_sha256=fingerprint, revision=manifest["code_revision"])


def run_guide(description, control, exercise, *, observer=False):
    """Compile one published SDK example and use its controls on both real hosts."""
    import argparse
    from importlib import import_module
    import tempfile
    from project_x11 import desktop

    parser = argparse.ArgumentParser(description=description)
    for flag in ("dev-home", "sdk", "out"):
        parser.add_argument("--" + flag, type=Path, required=True)
    parser.add_argument("--executable", help="installed Chromium executable")
    parser.add_argument("--offline", action="store_true", help="require cached npm packages")
    parser.set_defaults(ime=False)
    args = parser.parse_args()
    from playwright.sync_api import sync_playwright

    args.out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix="cavetto-guide-") as scratch:
        temp = Path(scratch)
        native = import_module("run-native-project").NativeNotes(args, temp)
        native.example(control)
        source = sha256(native.source)
        config = sha256(native.root / "cavetto.json")
        native.run(["npm", "run", "build"])
        release = project_artifact(native, "release", guide=True)
        require(release["source_sha256"] == source and release["config_sha256"] == config,
                "release guide inputs changed during the build")
        native.record("guide-built", control=control, source_sha256=source,
                      release_sha256=release["bundle_sha256"], config_sha256=release["config_sha256"])
        original_env = native.env
        with desktop(temp, native.env) as env:
            native.env = env
            if observer:
                native.env["CAVETTO_DEV_OBSERVER_TOKEN"] = session_token()
            with native.start("native", 1, False, controls=(control,)):
                exercise(native, native.click, native.window.key, native.window.screenshot)
        native.env = original_env
        debug = project_artifact(native, "debug", guide=True)
        require(debug["source_sha256"] == source and debug["config_sha256"] == release["config_sha256"],
                "native guide inputs changed during the test")
        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=args.executable)
            try:
                web = import_module("run-web-project").Project(args, temp, browser, existing=native)
                if observer:
                    web.env["CAVETTO_DEV_OBSERVER_TOKEN"] = session_token()
                with web.start(False, control=control):
                    exercise(web, web.pointer, web.page.keyboard.press,
                             lambda path: web.page.screenshot(path=path))
            finally:
                browser.close()
        require(project_artifact(web, "debug", guide=True) == debug,
                "the two hosts tested different artifacts")
        require(project_artifact(web, "release", guide=True) == release, "preview replaced release artifacts")
        native.record("same-project-passed", engine=engine_version(native.report["events"], paired=True),
                      source_sha256=source, bundle_sha256=debug["bundle_sha256"],
                      release_sha256=release["bundle_sha256"])
