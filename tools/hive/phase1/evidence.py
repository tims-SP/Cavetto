"""Check the local handoff offline. No build execution, model calls or queue mutation."""

import json

from engine import Invalid, digest, git
from swarm import valid_review
from tasks import BASE, REPO, TASKS
from verify import OUT, PATCH, REF, material


def check():
    record = json.loads((OUT / "latest.json").read_text())
    sha = record["sha"]
    if (
        record["status"] != "reviewed-local"
        or record["merge_approved"]
        or record["ref"] != REF
        or git(REPO, "rev-parse", REF) != sha
        or record["base"] != BASE
        or git(REPO, "rev-parse", sha + "^") != BASE
        or git(REPO, "rev-parse", "HEAD") != BASE
        or git(REPO, "status", "--porcelain")
    ):
        raise Invalid("incomplete or stale local result")
    if (
        digest(PATCH.read_bytes()) != record["sha256"]
        or PATCH.read_text() != git(REPO, "diff", BASE, sha) + "\n"
    ):
        raise Invalid("patch digest or content changed")
    git(REPO, "apply", "--check", str(PATCH))
    for key, task in TASKS.items():
        source, _ = material(key)
        if source != record["components"][key]:
            raise Invalid("component changed: " + key)
        git(REPO, "diff", "--exit-code", source, sha, "--", *task.paths)
    if set(record["results"]) != {
        "parent",
        "android",
        "preflight",
        "rust",
        "web",
        "web-full",
        "mobile",
        "docs",
        "js",
        "candidate",
    }:
        raise Invalid("missing probes")
    folder = OUT / record["logs"]
    findings = set()
    for name, rc in record["results"].items():
        lines = (folder / (name + ".log")).read_text().splitlines()
        if lines[1] != "exit=" + str(rc):
            raise Invalid("result mismatch: " + name)
        if name in ("parent", "candidate"):
            if BASE not in lines[0] or sha not in lines[0]:
                raise Invalid("wrong SHA")
            pending = {line for line in lines if line.startswith("review ")}
            if rc != (2 if pending else 0):
                raise Invalid("architecture gate failed")
            findings.update(pending)
        elif rc:
            raise Invalid("failed: " + name)
    if (
        set(record["findings"]) != findings
        or not valid_review(record["opinion"], findings)
        or record["opinion"]["verdict"] != "pass"
        or json.loads((folder / "report.json").read_text()) != record
    ):
        raise Invalid("missing or mismatched rulings")
    print(
        "Local evidence matches",
        sha,
        len(TASKS),
        "tasks,",
        len(findings),
        "rulings. No merge authorization.",
    )


if __name__ == "__main__":
    check()
