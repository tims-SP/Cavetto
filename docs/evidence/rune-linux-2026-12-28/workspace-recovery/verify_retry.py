"""Verify archived workspace outcomes without running or modifying a host."""

import hashlib
import json
from datetime import datetime
from pathlib import Path


HERE = Path(__file__).resolve().parent
PIN = "d1fe5a3261683dccf339e609d0e34c0b2306d98d8bba86998eea8323861a0f82"


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def digest(name):
    return hashlib.sha256((HERE / name).read_bytes()).hexdigest()


def verify(report):
    failures = [x["cell"] for x in report["first"] if x["failure"]]
    check(failures == ["O1", "O2"], "first failures")
    preview = report["preview"]
    check(len(preview) == 8 and len({x["sha256"] for x in preview}) == 8, "runs")
    for group in ("new", "confirm"):
        batch = [x for x in preview if x["group"] == group]
        check(sorted(x["cell"] for x in batch) == ["I1", "I2", "O1", "O2"], "four instances")
        check(max(datetime.fromisoformat(x["start"]) for x in batch) <
              min(datetime.fromisoformat(x["end"]) for x in batch), "overlapping runs")
        for run in batch:
            expected = ("OPFS", 77, 26) if run["cell"].startswith("O") else ("IndexedDB", 80, 27)
            check((run["storage"], run["clicks"], run["captures"]) == expected and run["boots"] == 3,
                  "coverage")
            result = run["find"]
            check(result["viewport"] == [320, 568] and result["keyboard"] == ["Tab", "Enter"]
                  and result["opened"] == "settings"
                  and all(result[k] is True for k in ("empty", "escape", "close")), "find")
            rev = result["revisions"]
            check(rev["empty"] < rev["dismissed"] < rev["filtered"] == rev["focused"] < rev["opened"],
                  "scene ordering")

    states = dict(fault="unknown", reopened="recovered", conflict="conflict", interrupted="recovered",
                  cancelled="cancelled", failed="failed", malformed="unknown", edited="unknown",
                  deleted="unknown", **{"wrong-size": "unknown"})
    extra = {"legacy-excerpt": "saved", "same-bytes": "recovered", "bad-kind": "unknown",
             "wrong-target": "unknown"}
    check(len(report["recovery"]) == 4 and len(report["books"]) == 2, "missing recovery run")
    for storage in ("OPFS", "IndexedDB"):
        for name, folder, length, clicks in (("article", "Documents", 29, 20), ("excerpt", "Archive", 163, 29)):
            run, = [x for x in report["recovery"] if x["storage"] == storage and x["kind"] == name]
            check(run["clicks"] == clicks and run["states"] == (states | extra if name == "excerpt" else states),
                  "receipt status")
            row = run["reopened"]
            check(row["status"] == "recovered" and row["bytes"] == length
                  and row["file"] == f"{folder}/{name}-{row['sha256'][:16]}.txt", "recovered path")
        book, = [x for x in report["books"] if x["storage"] == storage]
        toggle, locate = book["locate"]
        check(book["steps"] == (34 if storage == "OPFS" else 41)
              and (toggle["action"], toggle["result"]) == ("file-receipt-toggle", "file-receipt-path")
              and (locate["action"], locate["result"]) == ("file-receipt-locate", "file-list")
              and toggle["frame"] < locate["frame"] and toggle["name"] == locate["name"]
              and locate["name"].startswith("Documents/excerpt-"), "book export")
    linux = report["linux"]
    check(linux["exits"] == [0, 0] and linux["captures"] == 10 and len(linux["clicks"]) == 30, "Linux run")
    check(all(x["committed"] > x["before"] for x in linux["clicks"]), "click revisions")
    check([(x["id"], x["observed"]) for x in linux["clicks"] if x["id"].startswith("file-receipt-")] ==
          [("file-receipt-toggle", "file-receipt-locate"), ("file-receipt-locate", "file-matches")],
          "Linux location")
    receipts = linux["receipts"]
    check([receipts[k]["status"] for k in ("destination", "writer", "cancelled", "retry")] ==
          ["failed", "failed", "cancelled", "saved"] and receipts["retry"] == receipts["reopened"],
          "retry or reopen")
    for name in ("located.png", "saved.png"):
        check(digest(name) == report["screens"][name], name)


if __name__ == "__main__":
    check(digest("retry.json") == PIN, "receipt digest")
    verify(json.loads((HERE / "retry.json").read_text()))
    print("8 Web Preview runs, 48 recovery checks and 3 receipt workflows verified")
