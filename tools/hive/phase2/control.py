"""Compose the read pool, isolated development queue and local evidence handoff."""

import argparse
import json
import os
import re
import sqlite3
import subprocess
import sys
import tempfile
from collections import Counter
from functools import partial
from pathlib import Path

from evolve import HERE, ROOT, TARGETS, read

sys.path.insert(0, str(ROOT))
import evidence
import pool
import swarm
import verify
from engine import Invalid, digest, git, save
from tasks import BASE, REPO, TASKS

from contracts import measure
from intake import intake
from policy import pick
from scheduler import CAPS, LIMIT, SEATS, Job, execute, lock

RUNS = HERE / "runs"


def batch_path():
    inputs = (
        code_version() + digest((HERE / "github.json").read_bytes()) + digest((ROOT / "cfg.tsv").read_bytes())
    )
    return RUNS / ("wave-" + (swarm.TRIAL or "main") + "-" + digest(inputs.encode())[:10])


def require(ok, msg):
    if not ok:
        raise Invalid(msg)


def snapshot():
    require(
        git(REPO, "rev-parse", "HEAD") == BASE and not git(REPO, "status", "--porcelain"),
        "pinned checkout changed",
    )
    cat = json.loads(git(REPO, "show", BASE + ":docs/product/catalog.json"))
    view = intake(cat, read(HERE / "github.json"))
    view.update(base=BASE, seats=SEATS, caps=CAPS)
    return view


def plan():
    jobs = pool.plan(REPO, ROOT / "cfg.tsv", "M1-CFG", BASE)
    ident = digest("".join(j["key"] for j in jobs).encode())[:12]
    return jobs, ROOT / "runs" / (BASE[:10] + "-" + ident)


def audit_rows(folder, rows):
    for j in rows:
        record = read(folder / f"{j['id']:03d}.json")
        replay = pool.parse(json.dumps(record, ensure_ascii=False), j)
        require(
            record["base"] == BASE
            and all(record[k] == j[k] for k in ("key", "id", "group", "file", "first", "last", "question"))
            and record["state"] == replay["state"] == "cited"
            and record["matches"] == replay["matches"],
            "stale citation " + str(j["id"]),
        )
    return {"checked": [j["id"] for j in rows]}


def refresh(jobs, folder):
    require(len(jobs) == 48, "recheck read plan")
    if not all((folder / f"{j['id']:03d}.json").exists() for j in jobs):
        from types import SimpleNamespace

        swarm.gate(REPO, SimpleNamespace(paths=sorted({j["file"] for j in jobs})), RUN / "phase0")
        subprocess.run(
            [
                sys.executable,
                "-B",
                "pool.py",
                "run",
                "--jobs",
                str(LIMIT),
                "--limit",
                "48",
                "--timeout",
                "125",
                "--base",
                BASE,
                "--retry",
            ],
            cwd=ROOT,
            check=True,
        )
    audit_rows(folder, jobs)


def classify(view, i):
    # Only explicit links in the canonical source field count as a match.
    rows = view["github"][i::8]
    return [{"number": r["number"], "kind": r["kind"], "source_tasks": r["references"]} for r in rows]


def develop(key, retry):
    if swarm.needs_work(key, retry):
        swarm.work(key)
    row = swarm.row(key)
    if row["state"] != "reviewed":
        raise Invalid("task stopped " + row["note"][:170])
    return {"head": row["head"], "attempt": row["attempt"]}


def report_for(key):
    s = swarm.row(key)
    for r in (swarm.ROOT / key).glob("*/receipt.json"):
        if read(r)["candidate"] == s["head"]:
            return r.parent
    raise Invalid("no receipt")


def tests(key):
    folder = report_for(key)
    task = TASKS[key]
    results = []
    for n, cmd in enumerate(task.probes):
        data = (folder / f"test-{n}.log").read_text()
        lines = data.splitlines()
        require(lines[0] == " ".join(cmd) and lines[1] == "exit=0", "test evidence changed")
        if "-m" in cmd and "unittest" in cmd:
            hit = re.search(r"Ran (\d+) tests?", data)
            require(hit and int(hit[1]) > 0 and lines[-1] == "OK", "missing complete tests")
            results.append(int(hit[1]))
        elif "--preflight-only" in cmd:
            require("ANDROID_BUILD_PREFLIGHT_OK:arm64-v8a,x86_64" in data, "ABI missing")
        elif cmd[0] == "cargo":
            require("Finished " in data, "incomplete cargo check")
    return {"runs": len(task.probes), "unit": sum(results)}


def component(key):
    sha, patch = verify.material(key)
    return {"candidate": sha, "patch": digest(patch.encode())}


def contract(key):
    result = measure(key, {"parse": pool.parse, "valid_review": swarm.valid_review, "pick": pick}[key])
    require(not result["failed"], "regression " + key)
    return result


def receipt():
    return {"tasks": {k: component(k) for k in TASKS}, "merge_approved": False}


def integrate():
    if not swarm.TRIAL or (verify.OUT / "latest.json").is_file():
        evidence.check()
        data = read(verify.OUT / "latest.json")
    else:
        data = verify.assemble()
    require(data["components"] == {k: swarm.row(k)["head"] for k in TASKS}, "stale assembly")
    return {"sha": data["sha"], "ref": data["ref"], "merge_approved": False}


def workflow(view, rows, folder, retry=False):
    jobs = [Job(f"github-{i + 1}", "triage", partial(classify, view, i)) for i in range(8)]
    jobs += [Job(f"citations-{i + 1}", "read", partial(audit_rows, folder, rows[i::12])) for i in range(12)]
    jobs += [Job("contract-" + k, "test", partial(contract, k)) for k in TARGETS]
    prior = tuple(j.key for j in jobs)
    jobs.append(
        Job(
            "intake",
            "integrate",
            lambda: {"wip": "M1-CFG", "citations": len(rows), "open": len(view["github"])},
            prior,
        )
    )
    for k in TASKS:
        jobs.extend(
            [
                Job("work-" + k, "write", partial(develop, k, retry), ("intake",), k),
                Job("tests-" + k, "test", partial(tests, k), ("work-" + k,)),
                Job("receipt-" + k, "review", partial(component, k), ("tests-" + k,)),
            ]
        )
    jobs.append(Job("handoff", "integrate", integrate, tuple("receipt-" + k for k in TASKS)))
    return jobs


def run(retry):
    RUN.mkdir(parents=True, exist_ok=True)
    view = snapshot()
    rows, folder = plan()
    refresh(rows, folder)
    with lock(ROOT / "runs" / "pool.lock"), lock(swarm.LOCK):
        swarm.setup(TASKS)
        swarm.gate(REPO, swarm.CombinedScope(TASKS), Path(tempfile.mkdtemp(dir=RUN, prefix="lead-")) / "lead")
        jobs = workflow(view, rows, folder, retry)
        version = [
            BASE,
            digest((HERE / "github.json").read_bytes()),
            folder.name,
            swarm.TRIAL,
            code_version(),
        ]
        states = execute(RUN, jobs, version, retry=retry)
        if set(states.values()) != {"done"}:
            raise Invalid("incomplete " + str(Counter(states.values())))
        audit_rows(folder, rows)
        summary = receipt()
        for k in TASKS:
            tests(k)
        assembly = read(verify.OUT / "assembly.json")
        require(
            assembly["components"] == {k: v["candidate"] for k, v in summary["tasks"].items()}
            and git(REPO, "rev-parse", assembly["ref"]) == assembly["sha"],
            "handoff changed",
        )
        if not swarm.TRIAL or (verify.OUT / "latest.json").exists():
            evidence.check()
        summary.update(base=BASE, version=version, states=states, assembly=assembly)
        save(RUN / "result.json", summary)
        return summary


def code_version():
    paths = [ROOT / "pool.py", *(ROOT / "phase1").glob("*.py"), *[p for p in HERE.glob("*.py") if p.name != 'board.py']]
    return digest(b"".join(p.read_bytes() for p in sorted(paths)))


RUN = batch_path()


def status():
    print("48 logical seats", SEATS, "local caps", CAPS)
    print("queue", RUN.name)
    if not (RUN / "flow.sqlite").exists():
        return
    c = sqlite3.connect((RUN / "flow.sqlite").as_uri() + "?mode=ro", uri=True)
    try:
        print(dict(c.execute("select state,count(*) from jobs group by state")))
        for k, s, d in c.execute("select id,state,data from jobs where state!='done'"):
            print(k, s, d[:150])
        if (RUN / "result.json").exists():
            r = read(RUN / "result.json")
            print(
                "last completed handoff",
                r["assembly"]["sha"],
                "version matches",
                r["version"][-1] == code_version(),
            )
    finally:
        c.close()


if __name__ == "__main__":
    os.umask(0o077)
    ap = argparse.ArgumentParser()
    ap.add_argument("action", choices=("status", "plan", "run"))
    ap.add_argument("--retry", action="store_true")
    args = ap.parse_args()
    if args.action == "status":
        status()
    else:
        with lock(RUNS / "hive.lock"):
            require(not (RUNS / "transition.json").exists(), "pending rollout")
            if args.action == "plan":
                view = snapshot()
                save(RUNS / "intake.json", view)
                print(view["task_counts"])
                for row in view["pending"][:7]:
                    print(row["id"], row["title"], row["status"])
            else:
                result = run(args.retry)
                print("handoff", result["assembly"]["sha"])
