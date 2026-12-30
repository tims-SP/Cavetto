"""Check the two Linux Save observations offline. No Host or application is started."""
import argparse
from hashlib import file_digest, sha256
import json
from pathlib import Path
import tarfile
from xml.etree import ElementTree

PIN = "084070395b7ae60e45df373ecdbeacae133a09d57810453b11e64ccf14c19fc5"
DRIVERS = ("run-linux-save-revocation foundation_x11 foundation_task project_sdk run-linux-board-recovery "
           "run-linux-connections run-linux-save-receipt run-foundation-cli project_x11").split()
CAPTURES = ("first waiting revoked cancelled blocked still-revoked blocked-reopened first-reopened "
            "review-save restored retry retry-reopened").split()
ACTIONS = (
    "nav-reader collect save-as save-documents file-receipt-toggle nav-reader article-next collect "
    "save-as save-archive nav-apps provider-save-revoke nav-files nav-board nav-files",
    "nav-apps nav-board nav-files file-receipt-toggle nav-apps provider-save-allow provider-save-confirm "
    "nav-board save-as save-archive file-receipt-toggle",
    "nav-files file-receipt-toggle",
)


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def verify_file(path, digest):
    with path.open("rb") as stream:
        check(file_digest(stream, "sha256").hexdigest() == digest, path.name + " digest mismatch")


def clicks(common):
    result = []
    for group, actions in zip(common["clicks"], ACTIONS, strict=True):
        previous = 0
        for row, action in zip(group, actions.split(), strict=True):
            control, x, y, before, after, target = row
            check(control == action and all(type(n) is int for n in (x, y, before, after))
                  and 0 < x < common["width"] and 0 < y < common["height"]
                  and 0 < before < after and before >= previous, "input order, point or Scene revision")
            result.append(dict(id=control, point=[x, y], before=before, committed=after, observed=target))
            previous = after
    # The disabled presses have no revision promise. Their centers match the
    # second article's enabled Save as before revocation and after reapproval.
    _, point, restored = [click["point"] for click in result if click["id"] == "save-as"]
    check(restored == point and common["blocked"] == ["save-as"] * 2
          and common["disabledClicks"] == {"blocked": point, "blocked-reopened": point}, "disabled input")
    return result


def check_saves(common):
    off = dict(collect="Allowed", save="Not allowed")
    on = dict(collect="Allowed", save="Allowed")
    check(common["connections"] == {"revoked": off, "still-revoked": off, "restored": on}, "wrong permission")
    receipts = common["receipts"]
    check(receipts["cancelled"] == {"status": "cancelled"}, "cancellation has publication fields")
    for step, folder in (("first", "Documents"), ("retry", "Archive")):
        item = receipts[step]
        name = f"{folder}/article-{item['sha256'][:16]}.txt"
        check(item["status"] == "saved" and item["file"] == name and item["bytes"] > 0
              and receipts[step + "-reopened"] == item, "changed or unconfirmed receipt")
    saves = common["saves"]
    for step, outcome in (("first", "saved"), ("waiting", "waiting"), ("cancelled", "cancelled"), ("retry", "saved")):
        task = saves[step]
        size = receipts["first" if step == "first" else "retry"]["bytes"]
        check(task["outcome"] == outcome and task["revision"] > 0 and task["totalBytes"] == size
              and task["preparedBytes"] == (size if outcome == "saved" else 0), "inconsistent " + step)
    check(saves["waiting"]["revision"] < saves["cancelled"]["revision"], "stale cancellation")


def verify(data):
    common = data["common"]
    check((common["display"], common["input"], common["host"], common["engine"], common["bundleProfile"])
          == ("Xvfb", "X11 XTEST", "native-window", "spidermonkey", "release"), "wrong execution mode")
    check(common["exits"] == [0, 0, 0] and common["scale"] == 1
          and common["clientSizes"] == [[common["width"], common["height"]]] * 3, "incomplete launches")
    check_saves(common)
    events = clicks(common)
    first, second = data["samples"]
    check(first["patch_sha256"] and second["patch_sha256"] is None
          and first["report_sha256"] != second["report_sha256"], "missing patch or repeated report")
    for sample in data["samples"]:
        drivers = {**data["driver_sha256"], "project_sdk.py": sample["project_sdk_sha256"]}
        check(set(drivers) == {name + ".py" for name in DRIVERS}, "unexpected driver list")
        lines = [f"{drivers[name+'.py']}  tools/e2e/{name}.py\n" for name in DRIVERS]
        lines.append(f"{common['inputs']['welcome.xml']}  apps/foundation/welcome.xml\n")
        check(sha256("".join(lines).encode()).hexdigest() == sample["sources_sha256"], "source list mismatch")
        # Restore the observed field order used by json.dumps(..., indent=2).
        hashes = dict(common["captures"], blocked=sample["blocked_png_sha256"])
        check(set(hashes) == set(CAPTURES) and "blocked" not in common["captures"], "capture stages")
        report = dict(common, clicks=events, captures={stage: hashes[stage] for stage in CAPTURES})
        raw = (json.dumps(report, indent=2) + "\n").encode()
        check(sample["exit"] == 0 and sha256(raw).hexdigest() == sample["report_sha256"], "report mismatch")


def verify_source(root, data):
    common = data["common"]
    feed = root / "apps/foundation/welcome.xml"
    verify_file(feed, common["inputs"]["welcome.xml"])
    for item, step in zip(ElementTree.parse(feed).findall("./channel/item"), ("first", "retry"), strict=True):
        content = (item.findtext("title") + "\n\n" + item.findtext("description") + "\n").encode()
        saved = common["receipts"][step]
        check(len(content) == saved["bytes"] and sha256(content).hexdigest() == saved["sha256"], "article mismatch")
    for name, digest in data["driver_sha256"].items():
        verify_file(root / "tools/e2e" / name, digest)
    verify_file(root / "tools/e2e/project_sdk.py", data["samples"][1]["project_sdk_sha256"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, help="assembled source checkout")
    parser.add_argument("--kit", type=Path, help="original Linux DevKit tar.gz")
    parser.add_argument("--dist", type=Path, help="original release JS directory")
    args = parser.parse_args()
    raw = Path(__file__).with_name("summary.json").read_bytes()
    check(sha256(raw).hexdigest() == PIN, "summary digest mismatch")
    data = json.loads(raw)
    verify(data)
    inputs = data["common"]["inputs"]
    if args.source:
        verify_source(args.source, data)
    if args.dist:
        for name, digest in inputs.items():
            if name.endswith(".js"):
                verify_file(args.dist / name, digest)
    if args.kit:
        verify_file(args.kit, data["kit"]["archive_sha256"])
        with tarfile.open(args.kit, "r:gz") as kit:
            for name in ("cavetto-dev", "cavetto-dev-host"):
                with kit.extractfile("cavetto-dev/bin/" + name) as stream:
                    check(file_digest(stream, "sha256").hexdigest() == inputs[name], "DevKit binary mismatch")
    print("Verified both Save reports and source lists. Each covers 3 launches, 28 controls and 2 disabled presses.")


if __name__ == "__main__":
    main()
