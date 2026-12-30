"""Check the Linux M5 fixture receipts, optionally against the original captures."""
import argparse
import hashlib
import json
from pathlib import Path
import re

RUNS = {
    "catalog5": ("M5-CATALOG", 83, 37),
    "integrity2": ("M5-CATALOG", 29, 14),
    "recover1": ("M5-REPAIR", 95, 36),
    "interrupted1": ("M5-REPAIR", 71, 28),
    "disconnect1": ("M5-REPAIR", 49, 16),
    "rollback1": ("M5-REPAIR", 58, 24),
}
REVISION = "38534cf7f33e95603ac70acca93c749ed4f908f6"
ELF = "76c2a0ae8a27d1d4f09bc482155fdb07ce6940638d7f549ccf9ed003cea5b56f"

def require(ok, label):
    if not ok:
        raise ValueError(label)

def sha(file):
    with file.open("rb") as data:
        return hashlib.file_digest(data, "sha256").hexdigest()

def public_events(report):
    """Keep only synthetic test data. Never include a per-profile record digest."""
    events = []
    first = None
    for row in report["events"]:
        public = {k: v for k, v in row.items() if k not in ("target", "selection_sha256")}
        if "selection_sha256" in row:
            first = first or row["selection_sha256"]
            public["selection_unchanged"] = first == row["selection_sha256"]
        for k, v in public.items():
            if isinstance(v, str):
                require(not any(x in v for x in ("/", chr(92), "://", "@", chr(10))), k)
        events.append(public)
    return events

def verify(root, original=None, desktop=None, repository=None, frames=None):
    doc = json.loads((root / "m5-linux.json").read_text(encoding="utf-8"))
    require(doc["revision"] == REVISION and doc["desktop_sha256"] == ELF, "different release")
    require(set(doc["runs"]) == set(RUNS), "missing run")
    if desktop:
        require(sha(desktop) == ELF, "desktop ELF mismatch")
    if repository:
        for path, checksum in doc["source_sha256"].items():
            require(re.fullmatch(r"tools/e2e/[a-z0-9_-]+\.py", path), "unexpected source")
            require(sha(repository / path) == checksum, path)
    releases = doc["samples"]
    require(len(releases) == 7 and len({r["publisher"] for r in releases}) == 3, "publication set")
    v1, v2 = [next(r["digest"] for r in releases if r["folder"] == "primary" and r["file"] == "Journal %d.cavetto" % v) for v in (1, 2)]
    require(len({r["digest"] for r in releases}) == 7, "sample collisions")
    approved = [r for r in releases if r["digest"] in (v1,v2)]
    require(len({r["publisher"] for r in approved}) == 1, "different update publishers")
    if original:
        for name, checksum in doc["fixture_sha256"].items():
            require(re.fullmatch(r"[a-z0-9_]+\.(py|sh)", name), "unexpected driver")
            require(sha(original / name) == checksum, name)
        for release in releases:
            require(release["folder"] in ("primary", "neighbor", "alternate"), "sample group")
            require(release["file"] in ("Journal 1.cavetto","Journal 2.cavetto","Changed.cavetto"), "sample path")
            folder = original / "verify1/public" / release["folder"]
            require(sha(folder / release["file"]) == release["digest"], "published file")
            require(sha(folder / "publisher.pub") == release["publisher"], "publisher file")
    count = 0
    selected = 0
    for name, (task, n, images) in RUNS.items():
        run = doc["runs"][name]
        events = run["events"]
        def many(kind):
            return [e for e in events if e["event"] == kind]
        def one(kind):
            (e,) = many(kind)
            return e
        require(run["task"] == task and run["exit"] == 0 and len(events) == n, name)
        require(one("complete") == events[-1] and events[-1]["desktop_exit"] == 0 and not many("failure"), name)
        require(one("isolated-profile")["fresh"], name)
        receipts = {r["image"]:r["sha256"] for r in many("frame")}
        require(len(receipts) == images == len(many("frame")), "missing frame")
        require(all(re.fullmatch(r"[a-zA-Z0-9_.-]+\.png", f) and re.fullmatch(r"[0-9a-f]{64}", h) for f,h in receipts.items()), "invalid receipt")
        if original:
            folder = original / name
            require((folder / "status").read_text().strip() == "0", name)
            require(sha(folder / "summary.json") == run["report_sha256"], "raw report")
            report = json.loads((folder / "summary.json").read_text())
            require(report["version"] == REVISION and report["desktop_sha256"] == ELF, "capture version")
            require(report["versions"] == doc["kit_sha256"] and report["input"] == "XTEST", "driver")
            require(public_events(report) == events, "changed event sequence")
            for file, checksum in receipts.items():
                require(sha(folder / file) == checksum, name + "/" + file)
        examples = run["examples"]
        require(len(examples) == len(set(examples)) and set(examples) <= receipts.keys(), "invalid examples")
        selected += len(examples)
        if frames:
            for file in examples:
                require(sha(frames / name / file) == receipts[file], name + "/" + file)
        count += images
        if name == "catalog5":
            require([r["digest"] for r in many("verified-on-screen")] == [v1,v2,v2,v2], "on-screen identity")
            require(one("second-manager-refused")["exit"] != 0 and len(many("running-lease-protected")) == 4, "application leases")
            require(one("published-cli-upgrade-during-review")["digest"] == v2, "upgrade")
            require(one("updated-selection-rejected-old-pin")["old"] == v1, "old release")
            require(one("old-permission-review-rejected")["current"] == 2, "pending decision")
            require(one("denied")["digest"] == one("storage-restored")["digest"] == v2, "permission")
            require(receipts["v2-before-block-opened.png"] == receipts["v2-access-restored-opened.png"], "restored pixels")
        if name == "integrity2":
            require(one("changed-local-file")["same_size"] and one("changed-local-file")["selection_unchanged"], "same size")
            require(one("omitted-with-warning")["open_controls"] == 0 and one("visible-after-repair")["open_controls"] == 1, "visible controls")
            require(one("visible-after-repair")["digest"] == v1 and one("complete")["original_note"], "note")
        if name in ("recover1","interrupted1","disconnect1"):
            require(one("damaged")["original_sha256"] == one("repaired")["digest"] == v1 and not one("repaired")["enabled"], "exact disabled repair")
            require(not one("private-login")["previous_portal"] and all(e["pid_matches"] for e in many("owned-service")), "private services")
        if name == "recover1":
            expected = ["alternate/Journal 1.cavetto","primary/Journal 2.cavetto","primary/Changed.cavetto"]
            actual = {r["digest"]:r["folder"]+"/"+r["file"] for r in releases}
            require([actual[e["digest"]] for e in many("rejected")] == expected and all(e["unchanged"] for e in many("rejected")), "rejected replacements")
            require([r["enabled"] for r in many("unaffected-management")] == [False,True], "healthy neighbor")
            require(one("damaged")["bytes"] == 33554497 and one("complete")["both_notes_restored"], "large damaged file")
        if name == "interrupted1":
            pending = [one(k) for k in ("initial-verified","closed-unapproved","reopened-unapproved","neighbor-saved","retry-verified")]
            require(all(r["selection_unchanged"] and not r["enabled"] for r in pending), "pending repair")
            require(len({e["damaged_sha256"] for e in pending}) == 1 and one("complete")["both_notes_restored"], "interrupted")
        if name == "disconnect1":
            require(one("portal-offline")["own_process"] and len(many("file-chooser-ready")) == 2, "file chooser restart")
            offline = one("offline-safe")
            require(offline["selection_unchanged"] and not offline["verified"] and offline["stale_package_removed"] and one("complete")["original_note"], "retry")
        if name == "rollback1":
            repaired = one("cli-repaired")
            require(repaired["digest"] == v1 and repaired["record_unchanged"] and not repaired["enabled"], "rollback repair")
            require(one("complete")["version"] == 1 and one("complete")["highest"] == 2 and one("complete")["updated_note_restored"], "version floor")
        print(task, name, n, "events", images, "frame receipts")
    require(selected == 16, "incomplete frame selection")
    print(len(RUNS), "runs", count, "frame receipts")
    if original:
        print(count, "original PNGs verified")
    if frames:
        print(selected, "selected PNGs verified")

if __name__ == "__main__":
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("--original", type=Path, help="optional directory containing the original six runs and verified SDK samples")
    args.add_argument("--frames", type=Path, help="optional directory containing the selected original frames")
    args.add_argument("--desktop", type=Path, help="optional path to the tested Linux executable")
    args.add_argument("--repository", type=Path, help="optional checkout at the tested revision")
    verify(Path(__file__).resolve().parent, **vars(args.parse_args()))
