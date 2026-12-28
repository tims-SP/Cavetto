"""Validate the scoped recovery evidence using only the standard library."""
from hashlib import sha256
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent


def require(condition, label):
    if not condition:
        raise ValueError(label)


def verify():
    samples = json.loads((HERE / "summary.json").read_bytes())
    inputs = samples["input"]
    require(samples["updatedBoard"] != samples["earlierBoard"], "separate application builds")
    for name, digest in samples["screens"].items():
        require(name in {"linux-restored.png", "web-repaired.png", "web-rejected.png"}, "unexpected image")
        require(sha256((HERE / name).read_bytes()).hexdigest() == digest, name)
    require(len(set(samples["screens"].values())) == 3, "missing screen")
    for key, clicks, processes in (("linuxRestore", 18, 2), ("linuxRecovery", 38, 3)):
        row = inputs[key]
        require(row["input"] == "X11 XTEST" and row["exits"] == [0] * processes and row["clicks"] == clicks, key)
    require(inputs["linuxRestore"]["restoredPosition"] == "2 / 2", "restored selection")
    for backend, clicks in (("OPFS", 77), ("IndexedDB", 80)):
        reader = inputs["reader" + backend]
        require(reader["storage"] == [backend] and reader["instances"] == [8] * 4
                and reader["clicks"] == 22 and reader["sessionIsolation"]["externalRequests"] == 0, "reader")
        row = inputs[backend]
        require(row["storage"] == [backend] and row["instances"] == [8] * 3 and row["clicks"] == clicks, backend)
        require(row["firstSwitchAfterMs"] >= 31000 and row["find"]["escape"] is True
                and row["find"]["opened"] == "settings", "real input")
        require(row["readerCheckpoint"] == {"source": "local", "article": 2, "page": 0}
                and row["resume"] == ["article-title"], "checkpoint")
        require(row["recovery"]["preservedMalformed"] is True and row["recovery"]["restored"] == ["board", "books"]
                and row["retries"] == ["shell-status", "board-title"], "repair")
    adapter = json.loads((HERE / "adapter.json").read_bytes())
    for name in ("chromium", "firefox"):
        guard = samples["guards"][name]
        require(guard["adapter"] == adapter["adapter_sha256"] and guard["backends"] == ["OPFS", "IndexedDB"], name)
        require([line.split()[0] for line in guard["revocation"]] == ["close", "write"], "revocation")
        for kind in ("storage", "fixed-access-guard"):
            require(adapter["runs"][f"{kind}-{name}-1"]["exit"] == 0, kind)
    require(adapter["runs"]["fixed-access-guard-webkit-1"]["exit"] != 0, "WebKit gap omitted")
    for target in ("linux", "web"):
        cases = samples["earlierFoundation"][target]
        for key in ("F", "Task", "Sign"):
            require(all(cases[key][k] is True for k in ("cancelled", "restarted", "reload", "conflict_preserved")), key)
        task = cases["Task"]
        require(task["sameWaitingTask"] and task["newRetry"] and task["prepared"] == [0, 0, 0, 0, 79], "retry")
        require(cases["Ref"]["stale_reference"] == "denied" and cases["Ref"]["remaining_exports"] == 2, "stale")
        signed = cases["Sign"]
        require(signed["versions"] == [1, 1, 2, 1, 2] and signed["restore_verified"] is True
                and signed["grant_epoch_rotated"] is True, "signed application")
    print("Verified Board recovery, Web storage, reader isolation and signed lifecycle samples")


if __name__ == "__main__":
    verify()
