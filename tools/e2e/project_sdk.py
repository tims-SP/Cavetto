"""Shared public SDK acceptance path for native and browser development kits."""

import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import time

from dev_credentials import control_env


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


def sha256(path):
    with path.open("rb") as source:
        digest = hashlib.sha256()
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
        return digest.hexdigest()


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

    def run(self, command, cwd=None):
        subprocess.run(command, cwd=cwd or self.root, env=self.env, check=True, timeout=300)

    def control(self, *args, rejected=False):
        process = subprocess.run([self.cli, "--ready-file", self.ready, *args], cwd=self.root,
                                 capture_output=True, text=True, env=self.env, timeout=55)
        require(process.stdout.strip(), f"cavetto-dev {args[0]} returned no result")
        response = json.loads(process.stdout)
        require(response.get("ok") is (not rejected), f"cavetto-dev {args[0]} {response.get('summary')}")
        require((process.returncode == 0) is (not rejected), f"cavetto-dev {args[0]} unexpected exit status")
        return response["error"] if rejected else response["data"]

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

    def check_map(self, public_id="save-note", *, reverse=False):
        result = self.control("source", "--id", public_id)
        revision = json.loads(Path(str(self.bundle) + ".manifest.json").read_text())["code_revision"]
        require(result["status"] == "resolved" and not result.get("stale")
                and result["activeCodeRevision"] == revision and result["sourcemapRevision"] == revision,
                "source lookup has stale generation")
        lines = self.source.read_text().splitlines()
        expected = [i for i, line in enumerate(lines, 1) if f'id="{public_id}"' in line]
        require(len(expected) == 1, f"expected one JSX element with id {public_id}")
        components = result["matches"][0]["components"]
        locations = [component for component in components
                     if (component.get("source_file") or "").endswith("src/main.tsx")
                     and component.get("source_line") == expected[0]]
        require(locations, f"{public_id} did not resolve to src/main.tsx line {expected[0]}: {components}")
        if reverse:
            lookup = self.control("source", "--file", "src/main.tsx", "--line", str(expected[0]))
            require(lookup["status"] == "resolved" and not lookup.get("stale")
                    and lookup["activeCodeRevision"] == revision, "reverse lookup has stale generation")
            require(any(node["publicId"] == public_id and node["nodeId"] == result["matches"][0]["nodeId"]
                        for node in lookup["sceneNodes"]),
                    f"src/main.tsx line {expected[0]} did not resolve back to {public_id}")
        self.record("source", id=public_id, revision=revision, file=locations[0]["source_file"],
                    line=locations[0]["source_line"], reverse=reverse)
        return revision
