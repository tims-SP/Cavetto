"""Shared public SDK acceptance path for native and browser development kits."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import time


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

    def __init__(self, args, temp, target, versions, report=None):
        self.temp = temp
        self.root = temp / "notes"
        self.ready = self.root / f".cavetto/{target}-runtime-ready.json"
        self.source = self.root / "src/main.tsx"
        self.bundle = self.root / "dist/app.debug.js"
        self.home = args.dev_home.resolve(strict=True)
        self.cli = self.home / "bin/cavetto-dev"
        self.output = args.out.resolve()
        self.report = {**(report or {}), "target": target, "events": [], "versions": {}}
        for item in versions:
            self.report["versions"][item] = sha256(self.home / item)
        self.env = dict(os.environ, XDG_STATE_HOME=str(temp / "state"), CAVETTO_DEV_HOME=str(self.home))
        for key in ("CAVETTO_DEV_RUNTIME_TOKEN", "CAVETTO_DEV_RUNTIME_ENDPOINT"):
            self.env.pop(key, None)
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
        item = {"event": event, **detail}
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

    def check_map(self, public_id="save-note"):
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
        self.record("source", id=public_id, revision=revision, file=locations[0]["source_file"],
                    line=locations[0]["source_line"])
