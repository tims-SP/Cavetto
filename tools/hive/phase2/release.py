"""Local rollout of reviewed pure functions. Do not allow generated code to edit this supervisor."""

import json
import os
import re
import stat
import sys
import tempfile
from contextlib import ExitStack
from pathlib import Path

from evolve import HERE, ROOT, TARGETS, check, fragment, read, valid_review, validate
from engine import Invalid, atomic, digest, run, save
from swarm import LOCK

from scheduler import lock

JOURNAL = HERE / "runs" / "transition.json"


def verify_bundle(folder, reverse):
    actions = []
    for name, (path, _) in TARGETS.items():
        dest = ROOT / path
        d = folder / name
        before = (d / "original.py").read_text()
        if dest.is_symlink() or dest.resolve() != dest:
            raise Invalid("not a managed file")
        if not read(d / "baseline.json")["failed"]:
            if before != dest.read_text():
                raise Invalid("unchanged source drifted")
            continue
        after = (d / "candidate.py").read_text()
        record = read(d / "review.json")
        old = fragment(before, name)
        function = fragment(after, name)
        if (
            not valid_review(record["opinion"])
            or record["opinion"]["verdict"] != "pass"
            or read(d / "reviewer.json") != record["opinion"]
            or record["sha"] != digest(after.encode())
            or record["base"] != digest(before.encode())
            or before.replace(old, validate(function, old, name), 1) != after
        ):
            raise Invalid("review or scope mismatch: " + name)
        with tempfile.TemporaryDirectory() as tmp:
            candidate = Path(tmp) / "code.py"
            candidate.write_text(function)
            result = check(d, name, candidate)
            if result["failed"] or result != record["tests"]:
                raise Invalid("failed acceptance " + name)
        start, end = (after, before) if reverse else (before, after)
        if dest.read_text() not in (start, end):
            raise Invalid("preserving concurrent changes " + path)
        actions.append((dest, start, end))
    return actions


def fingerprint(actions):
    return digest(
        json.dumps([(str(p.relative_to(ROOT)), digest(t.encode())) for p, _, t in actions]).encode()
    )


def guard(folder):
    for label, wd, cmd in [
        ("pool", ROOT, ["-m", "unittest", "test_pool"]),
        ("worker", ROOT / "phase1", ["-m", "unittest", "test_phase1"]),
        ("evidence", ROOT / "phase1", ["evidence.py"]),
        ("phase2", HERE, ["-m", "unittest", "test_flow"]),
    ]:
        rc, out, err = run(wd, [sys.executable, "-B", *cmd])
        atomic(folder / (label + ".log"), out + err)
        if rc:
            raise Invalid("post-rollout check failed " + label)


def install(path, src):
    mode = stat.S_IMODE(path.stat().st_mode)
    atomic(path, src)
    path.chmod(mode)


def switch(folder, expected, reverse=False):
    with ExitStack() as ctx:
        for f in [HERE / "runs" / "hive.lock", ROOT / "runs" / "pool.lock", LOCK, folder / "queue.lock"]:
            ctx.enter_context(lock(f))
        actions = verify_bundle(folder, reverse)
        key = fingerprint(actions)
        if not expected:
            print("reviewed target", key)
            return
        if key != expected:
            raise Invalid("different rollout digest")
        transaction = {"batch": folder.name, "digest": key, "reverse": reverse}
        if JOURNAL.exists() and read(JOURNAL) != transaction:
            raise Invalid("resume the pending transition first")
        if not JOURNAL.exists() and any(p.read_text() != a for p, a, b in actions):
            if all(p.read_text() == b for p, a, b in actions):
                return
            raise Invalid("mixed installation, manual edits preserved")
        dest = folder / ("rollback" if reverse else "rollout")
        dest.mkdir(exist_ok=True)
        save(JOURNAL, transaction)
        try:
            for p, a, b in actions:
                if p.read_text() == a:
                    install(p, b)
                elif p.read_text() != b:
                    raise Invalid("changed during transaction")
            guard(dest)
            save(
                dest / "result.json",
                {**transaction, "files": [str(p.relative_to(ROOT)) for p, a, b in actions], "passed": True},
            )
        except BaseException:
            for p, a, b in actions:
                if p.read_text() == b:
                    install(p, a)
            JOURNAL.unlink()
            raise
        JOURNAL.unlink()
        print("activated", key)


if __name__ == "__main__":
    os.umask(0o077)
    import argparse

    p = argparse.ArgumentParser()
    p.add_argument("batch")
    p.add_argument("--digest")
    p.add_argument("--rollback", action="store_true")
    args = p.parse_args()
    if not re.fullmatch("[a-z0-9-]{1,24}", args.batch):
        p.error("invalid batch")
    switch(HERE / "runs" / args.batch, args.digest, args.rollback)
