"""Bounded local DAG. One controller per run; SQLite checkpoints survive process exit."""

import concurrent.futures as cf
import fcntl
import json
import sqlite3
import subprocess
import time
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path

import sys
sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from capacity import LIMIT
from policy import pick

SEATS = {"triage": 8, "read": 12, "write": 12, "test": 8, "review": 6, "integrate": 2}
CAPS = {"triage": 4, "read": 6, "write": 2, "test": 3, "review": 1, "integrate": 1}


@dataclass(frozen=True)
class Job:
    key: str
    role: str
    fn: object
    after: tuple = ()
    resource: str = ""


@contextmanager
def lock(path):
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a") as f:
        try:
            fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise RuntimeError("another controller is active")
        yield


def execute(folder, jobs, version, *, limit=LIMIT, retry=False):
    folder = Path(folder)
    jobs = list(jobs)
    byid = {j.key: j for j in jobs}
    if len(byid) != len(jobs) or not 1 <= limit <= LIMIT:
        raise ValueError("duplicate job or invalid limit")
    seen = set()
    while len(seen) < len(jobs):
        frontier = {j.key for j in jobs if j.role in CAPS and set(j.after) <= seen}
        if frontier <= seen:
            raise ValueError("cycle, missing dependency or unknown role")
        seen.update(frontier)
    with lock(folder / "queue.lock"):
        c = sqlite3.connect(folder / "flow.sqlite")
        try:
            c.execute("pragma journal_mode=WAL")
            c.executescript("""create table if not exists meta(manifest text);
            create table if not exists jobs(id text primary key,role text,state text,attempt int,data text);
            create table if not exists events(seq integer primary key,at real,id text,state text,data text);""")
            manifest = json.dumps([version, [(j.key, j.role, j.after, j.resource) for j in jobs]])
            prev = c.execute("select manifest from meta").fetchone()
            if prev and prev[0] != manifest:
                raise ValueError("changed baseline or workload, use a new batch")
            if not prev:
                c.execute("insert into meta values(?)", (manifest,))
            for j in jobs:
                c.execute("insert or ignore into jobs values(?,?,'ready',0,'{}')", (j.key, j.role))
            c.commit()
            state = {k: s for k, s in c.execute("select id,state from jobs")}

            def mark(key, status, data):
                raw = json.dumps(data, ensure_ascii=False)
                with c:
                    c.execute(
                        "update jobs set state=?,attempt=attempt+?,data=? where id=?",
                        (status, int(status == "running"), raw, key),
                    )
                    c.execute(
                        "insert into events(at,id,state,data) values(?,?,?,?)",
                        (time.time(), key, status, raw),
                    )
                state[key] = status
                print(key, status, raw[:140], flush=True)

            for k, s in state.items():
                if s == "running" or (retry and s in ("blocked", "waiting")):
                    mark(k, "ready", {"resume": s})
            futures = {}
            active_seats = {}
            paused = False
            seats = {r: 0 for r in SEATS}
            with cf.ThreadPoolExecutor(max_workers=limit) as workers:
                while True:
                    while not paused and len(futures) < limit:
                        busy = {j.resource for j in futures.values() if j.resource}
                        free = {
                            r: cap - sum(j.role == r for j in futures.values()) for r, cap in CAPS.items()
                        }
                        ready = [
                            {"id": j.key, "role": j.role}
                            for j in jobs
                            if state[j.key] == "ready"
                            and j.resource not in busy
                            and all(state[d] == "done" for d in j.after)
                        ]
                        key = pick(ready, free)
                        if key is None:
                            break
                        if not any(item["id"] == key and free[item["role"]] > 0 for item in ready):
                            raise RuntimeError("invalid slot selection")
                        j = byid[key]
                        seats[j.role] = seats[j.role] % SEATS[j.role] + 1
                        while (j.role, seats[j.role]) in active_seats.values():
                            seats[j.role] = seats[j.role] % SEATS[j.role] + 1
                        active_seats[key] = (j.role, seats[j.role])
                        mark(
                            key, "running", {"seat": f"{j.role}-{seats[j.role]}", "active": len(futures) + 1}
                        )
                        futures[workers.submit(j.fn)] = j
                    if not futures:
                        break
                    finished, _ = cf.wait(futures, return_when=cf.FIRST_COMPLETED)
                    for f in finished:
                        j = futures.pop(f)
                        del active_seats[j.key]
                        try:
                            value = f.result()
                            mark(j.key, "done", value)
                        except Exception as exc:
                            msg = str(exc)[:300]
                            if (
                                "rate limited" in msg
                                or "dsh-agent failed" in msg
                                or isinstance(exc, (TimeoutError, subprocess.TimeoutExpired))
                                or "timed out" in msg
                            ):
                                paused = True
                            mark(j.key, "blocked", {"type": type(exc).__name__, "error": msg})
            for j in jobs:
                if state[j.key] == "ready":
                    mark(
                        j.key,
                        "waiting",
                        {"dependencies": [k for k in j.after if state[k] != "done"], "paused": paused},
                    )
            return state
        finally:
            c.close()
