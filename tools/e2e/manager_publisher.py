"""Generate signed samples in a private directory using only the published SDK and CLI."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

from project_sdk import NotesProject, require, sha256


def window_check(description, check):
    """Run a fresh signed-app test with isolated publisher and GUI account."""
    from manager_x11 import portal_services

    parser = argparse.ArgumentParser(description=description)
    for name in ("desktop", "dev-home", "sdk", "out"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--portal-prefix", type=Path, default=Path("/usr"))
    parser.add_argument("--offline", action="store_true", help="Use a prefilled npm cache")
    args = parser.parse_args()
    try:
        portal_services(args.portal_prefix.resolve())
        args.out.mkdir(mode=0o700, parents=True, exist_ok=False)
    except AssertionError as error:
        parser.error(str(error))
    except OSError:
        parser.error("Provide a fresh output directory")
    try:
        with tempfile.TemporaryDirectory(prefix="cv-publish-") as work, \
             tempfile.TemporaryDirectory(prefix="cv-recipient-") as root:
            check(args, Path(work), Path(root))
    except Exception as error:
        # Do not emit subprocess command lines, private locations or user input.
        summary = args.out / "summary.json"
        report = json.loads(summary.read_text()) if summary.exists() else {"events": []}
        report["events"].append({"event": "failure", "kind": type(error).__name__})
        summary.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
        raise SystemExit("Signed application check failed. See the last recorded action.") from None


def package(cli, cwd, env, operation, *arguments):
    result = subprocess.run([cli, "package", operation, *arguments], cwd=cwd, env=env,
                            text=True, capture_output=True, timeout=90)
    require(result.returncode == 0, f"package {operation} failed")
    data = json.loads(result.stdout)
    require(data["ok"], f"package {operation} rejected")
    return data["data"]


class Publisher(NotesProject):
    """Keep build logs and both throwaway signing keys out of the consumer session."""

    def run(self, command, cwd=None):
        process = subprocess.run(command, cwd=cwd or self.root, env=self.env,
                                 capture_output=True, timeout=600)
        require(not process.returncode, f"{command[0]} {command[1]} failed during SDK setup")

    def sign(self, consumer, *, app_id="org.example.notes", label="Field Journal", alternate=False):
        """Build two real SDK releases and hand only public artifacts to the consumer."""
        publisher = self.temp / "publisher"
        publisher.mkdir(mode=0o700)
        key = publisher / "publisher.pk8"
        public = publisher / "publisher.pub"
        for prefix in ("publisher", "other"):
            identity = package(self.cli, publisher, self.env, "keygen",
                               "--secret", publisher / f"{prefix}.pk8",
                               "--public", publisher / f"{prefix}.pub")
            path = consumer / f"{prefix}.pub"
            shutil.copyfile(publisher / path.name, path)
            require(sha256(path) == identity["publisher"], "Unexpected publisher key digest")
        metadata = self.root / "cavetto.json"
        config = json.loads(metadata.read_text())
        source = self.source.read_text()
        require("Save a short note on this device." in source, "Check the current notes template")
        releases = [(v, f"Journal {v}.cavetto", f"Notebook release {v}") for v in (1, 2)]
        if alternate:
            # Same signed identity, key and version. Only the release content differs.
            releases.append((1, "Changed.cavetto", "Different edition of notebook release 1"))
        for version, name, subtitle in releases:
            config.update(id=app_id, name=label, version=version)
            metadata.write_text(json.dumps(config) + "\n")
            self.source.write_text(source.replace("Save a short note on this device.", subtitle)
                                   .replace('"Saved"', '"Saved locally"'))
            self.run(["npm", "run", "typecheck"])
            self.run(["npm", "run", "build"])
            info = package(self.cli, publisher, self.env, "pack", "--dist", self.root / "dist",
                           "--secret", key, "--out", publisher / name)
            require(info["id"] == app_id and info["version"] == version and info["publisher"] == sha256(public),
                    "Signed release identity mismatch")
            shutil.copyfile(publisher / name, consumer / name)
            self.record("signed", version=version, file=name, sha256=sha256(consumer / name))
