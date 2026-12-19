"""Shared checks for live Rune evidence. Replay old snapshots with their release scripts."""


def require(condition, detail):
    if not condition:
        raise ValueError(detail)


def verify_lifecycle(report):
    events = report["lifecycle"]
    confirmed = [e for e in events if e["operation"] == "first_frame"]
    require([r["version"] for r in confirmed] == [1, 1, 2, 1, 2], "incorrect activation sequence")
    require(bool(confirmed[1]["recovery"]), "no failed-trial recovery")
    require({"installation busy", "invalid signature"} <= {e.get("rejected") for e in events},
            "missing busy or integrity failure")
    staged = [e["result"] for e in events if e["operation"] == "stage" and "result" in e]
    require(len(staged) == 4 and len({s["publisher"] for s in staged}) == 1
            and len({s["installation"] for s in staged}) == 1, "installation identity changed")
    packs = [e["result"] for e in events if e["operation"] == "pack"]
    require(len(packs) == 3 and len({p["digest"] for p in packs}) == 3,
            "expected distinct initial, failing and replacement packages")
    require([s["pending"] for s in staged] == [*packs, packs[-1]], "staged digest mismatch")
    rollback = [e["result"] for e in events if e["operation"] == "rollback"]
    require(len(rollback) == 1 and rollback[0]["pending"] == packs[0]
            and rollback[0]["highest"] == packs[-1], "inconsistent rollback")
    removed = [e["result"] for e in events if e["operation"] == "uninstall" and "result" in e]
    require(len(removed) == 1 and removed[0]["packages_removed"] == 3
            and removed[0]["data_policy"] == "retain", "missing uninstall receipt")
    require(staged[-1]["grant_epoch"] == staged[0]["grant_epoch"] + 1
            and report["restore_verified"] and report["grant_epoch_rotated"], "old grant epoch")
    require(report["save_recovery"] == ["recovered", "unknown", "conflict"],
            "missing save recovery or conflict")


def verify_backend(record, target):
    """Check the connected target independently of command-line expectations."""
    require(record.get("backend") == "rune", "unexpected runtime backend")
    expected = "web-wasi-worker" if target == "web" else "native-window"
    require(record.get("executionMode") == expected, f"expected {expected} execution")
