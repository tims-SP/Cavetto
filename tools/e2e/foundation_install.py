"""A temporary local publisher and registry for the actual release CLI tests."""
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import time


class Installation:
    def __init__(self, cli, root):
        self.cli = cli
        self.root = root
        self.registry = root / "registry"
        self.public = root / "test.pub"
        self.secret = root / "test.pk8"
        self.options = ["--installation", self.registry, "--publisher-key", self.public]
        self.events = []
        self.command("keygen", "--public", self.public, "--secret", self.secret)
        self.first = self.pack(1)
        self.identity = self.stage(self.first)["installation"]
        assert self.status()["active"] is None

    def command(self, name, *args, rejected=None):
        cmd = [self.cli, "release", name]
        if name not in ("keygen", "pack"):
            cmd.extend(["--installation", self.registry])
            if name != "status":
                cmd.extend(["--public", self.public])
        p = subprocess.run([*cmd, *args], capture_output=True, text=True, timeout=30)
        if rejected:
            assert p.returncode != 0 and rejected in p.stderr, (name, p.stdout, p.stderr)
            self.events.append({"operation": name, "rejected": rejected})
            return
        assert not p.returncode, (name, p.stdout, p.stderr)
        data = json.loads(p.stdout)["data"]
        if name not in ("status", "keygen"):
            self.events.append({"operation": name, "result": data})
        return data

    def pack(self, version, fault=False):
        tag = f"v{version}" + ("-fault" if fault else "")
        output = self.root / f"{tag}.cavetto"
        dist = self.root / tag
        dist.mkdir()
        for app in ("shell", "feed-reader", "staging-board", "file-manager", "home", "images", "books", "video"):
            for ext in (".js", ".js.manifest.json"):
                shutil.copyfile(Path("dist", app + ext), dist / (app + ext))
        # A real signed source change, visible via Rune and Dev CLI.
        js = dist / "shell.js"
        source = js.read_text()
        assert source.count('"Top tabs"') == 1
        source = source.replace('"Top tabs"', f'"Top tabs v{version}"')
        if fault:
            source = 'throw Error("trial-boot-failure");\n' + source
        js.write_text(source)
        path = dist / "shell.js.manifest.json"
        manifest = json.loads(path.read_text())
        manifest["artifact_digest"] = hashlib.sha256(js.read_bytes()).hexdigest()
        path.write_text(json.dumps(manifest))
        # Each run uses a fresh publisher key. Compare the actual source and
        # manifest inputs to the CLI independently of the resulting signature.
        inputs = {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in sorted(dist.iterdir())}
        self.command("pack", "--secret", self.secret, "--dist", dist, "--version", str(version), "--out", output)
        self.events[-1]["input_sha256"] = hashlib.sha256(json.dumps(inputs, sort_keys=True).encode()).hexdigest()
        return output

    def stage(self, path):
        return self.command("stage", "--package", path)

    def status(self):
        return self.command("status")

    def confirmed(self, version):
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            data = self.status()
            if data["active"] and data["active"]["version"] == version and not data["trial"]:
                assert data["installation"] == self.identity
                self.events.append({"operation": "first_frame", "version": version,
                                    "recovery": data["recovery"]})
                return data
            time.sleep(.1)
        raise AssertionError(data)

    def reject_change(self):
        damaged = self.root / "modified.cavetto"
        damaged.write_bytes(self.first.read_bytes() + b"corruption")
        self.command("stage", "--package", damaged, rejected="invalid signature")
        assert self.status()["active"]["version"] == 1
