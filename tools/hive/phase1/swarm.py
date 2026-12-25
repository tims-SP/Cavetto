"""Phase 1 local development queue. Produce reviewable branches, never merge or push."""

import argparse
import concurrent.futures as cf
import contextlib
import datetime as dt
import fcntl
import json
import os
import re
import sqlite3
import tempfile
import threading
from dataclasses import replace
from pathlib import Path

from engine import (
    Invalid,
    acceptance,
    approved,
    ask,
    atomic,
    digest,
    edits,
    ensure_paths,
    git,
    question,
    run,
    sandbox,
    save,
)
from tasks import ANDROID, AT, BASE, CARGO, HERE, MOBILE, PY, REPO, RUST, TASKS

TRIAL = os.environ.get("CAVETTO_TRIAL", "")
if TRIAL and not re.fullmatch(r"[a-z][a-z0-9-]{0,24}", TRIAL):
    raise Invalid("invalid trial name")
PRIMARY = HERE / "runs" / BASE[:12]
ROOT = PRIMARY / "trials" / TRIAL if TRIAL else PRIMARY
BRANCH = f"refs/heads/swarm/{BASE[:10]}/" + (f"trials/{TRIAL}/" if TRIAL else "")
LOCK = PRIMARY / "runner.lock"
DB = ROOT / "queue.sqlite"
REVIEW = threading.Lock()
BUILD = threading.Lock()
GIT = threading.Lock()


@contextlib.contextmanager
def db():
    with contextlib.closing(sqlite3.connect(DB, timeout=30)) as con:
        con.row_factory = sqlite3.Row
        with con:
            yield con


def setup(ids):
    ROOT.mkdir(parents=True, exist_ok=True)
    with db() as con:
        con.execute("pragma journal_mode=WAL")
        con.execute(
            "create table if not exists jobs(id text primary key,base text,state text,attempt integer default 0,head text,note text)"
        )
        con.execute(
            "create table if not exists events(seq integer primary key,at text,id text,state text,note text)"
        )
        seen = set()
        for key in ids:
            if seen.intersection(TASKS[key].paths):
                raise Invalid("overlapping task ownership")
            seen.update(TASKS[key].paths)
            con.execute(
                "insert or ignore into jobs(id,base,state,head,note) values(?,?,'queued',?,'')",
                (key, BASE, BASE),
            )


def row(key):
    with db() as con:
        return dict(con.execute("select * from jobs where id=?", (key,)).fetchone())


def event(key, state, note="", head=None, advance=0):
    stamp = dt.datetime.now().astimezone().isoformat(timespec="seconds")
    with db() as con:
        con.execute(
            "update jobs set state=?,note=?,head=coalesce(?,head),attempt=attempt+? where id=?",
            (state, note, head, advance, key),
        )
        con.execute("insert into events(at,id,state,note) values(?,?,?,?)", (stamp, key, state, note))
    print(stamp, key, state, note[:120].replace("\n", " "), flush=True)


def logged(wd, cmd, path, *, isolated=False, must=True):
    env = {
        k: v
        for k, v in os.environ.items()
        if not re.search("TOKEN|PASSWORD|SECRET|API_KEY|CREDENTIAL", k, re.IGNORECASE)
    }
    env["PYTHONDONTWRITEBYTECODE"] = "1"
    lock = BUILD if tuple(cmd) == CARGO else contextlib.nullcontext()
    if tuple(cmd) == CARGO:
        env["CARGO_TARGET_DIR"] = str(REPO / "target")
    with lock, tempfile.TemporaryDirectory(prefix="cvtest-") as temp:
        env["TMPDIR"] = temp
        args = sandbox(cmd, temp) if isolated else cmd
        rc, out, err = run(wd, args, timeout=600, env=env)
    text = " ".join(str(a) for a in cmd) + "\nexit=" + str(rc) + "\n" + out + err
    atomic(path, text)
    if rc and must:
        raise RuntimeError(f"{path.name} exit {rc}: " + text[-280:])
    return rc, text


def gate(wd, task, prefix):
    args = [*PY, "tools/architecture_check.py"]
    paths = [y for f in task.paths for y in ("--path", f)]
    logged(wd, [*args, "plan", "--base", BASE, *paths], Path(str(prefix) + "-plan.log"))
    rc, log = logged(wd, [*args, "audit", "--base", BASE], Path(str(prefix) + "-audit.log"), must=False)
    reviews = [line for line in log.splitlines() if line.startswith("review ")]
    if rc == 2 and reviews:
        return reviews
    if rc:
        raise RuntimeError(f"architecture audit exit {rc}, see {prefix.name}-audit.log")
    return []


def probes(wd, task, folder):
    results = []
    for i, cmd in enumerate(task.probes):
        rc, log = logged(wd, cmd, folder / f"test-{i}.log", isolated=cmd != CARGO, must=False)
        if cmd[2:4] == ("-m", "unittest") and rc == 0:
            tests = re.search(r"Ran (\d+) tests?", log)
            if not tests or "skipped=" in log or "expected failures=" in log:
                raise RuntimeError("unit test execution incomplete")
        results.append((rc, log))
    save(folder / "tests.json", [{"code": rc, "file": f"test-{i}.log"} for i, (rc, _) in enumerate(results)])
    return results


def brief(results):
    out = []
    for rc, log in results:
        keep = [
            s
            for s in log.splitlines()
            if s.startswith(("ERROR:", "FAIL:", "Ran ", "OK", "FAILED", "error[", "ANDROID_BUILD_"))
        ]
        out.append(f"exit={rc} " + "\n".join(keep) + "\n" + (log[-1750:] if rc else ""))
    return "\n".join(out).replace(str(Path.home()), "~")[-3500:]


def tested(results):
    return bool(results) and all(rc == 0 for rc, _ in results)


def prepare(key, task, wd, folder):
    event(key, "preparing")
    if not wd.exists():
        with GIT:
            git(REPO, "worktree", "add", "--detach", str(wd), row(key)["head"])
    if git(wd, "rev-parse", "HEAD") != row(key)["head"] or git(wd, "status", "--porcelain"):
        raise Invalid("uncheckpointed changes found, preserved for manual inspection")
    if (wd / "AGENTS.md").read_text() != (REPO / "AGENTS.md").read_text():
        raise Invalid("different project policy")
    for sub in ("", "tools/node-compat"):
        if not (wd / sub / "node_modules" / "esbuild").exists():
            logged(
                wd / sub,
                ["npm", "ci", "--no-audit", "--no-fund"],
                folder / ("node.log" if sub else "npm.log"),
            )
    gate(wd, task, folder / "before")


def candidate(wd, task):
    if not ensure_paths(wd, task, BASE):
        raise Invalid("empty diff")
    git(wd, "diff", "--check", BASE)
    git(wd, "add", "--", *task.paths)
    tree = git(wd, "write-tree")
    head = git(
        wd,
        "-c",
        "user.name=Cavetto Local Swarm",
        "-c",
        "user.email=swarm@localhost",
        "commit-tree",
        tree,
        "-p",
        BASE,
        "-m",
        task.title,
    )
    git(wd, "update-ref", "HEAD", head, git(wd, "rev-parse", "HEAD"))
    return head


def gaps(key, head):
    if key != "paths":
        return []
    return acceptance(git(REPO, "show", head + ":" + MOBILE))


def needs_work(key, retry_blocked):
    state = row(key)
    if state["state"] == "reviewed":
        if git(REPO, "rev-parse", state["note"]) != state["head"]:
            raise Invalid("reviewed branch was moved")
        errors = gaps(key, state["head"])
        if not errors:
            return False
        event(key, "changes_requested", json.dumps(errors, ensure_ascii=False))
    return state["state"] != "blocked" or retry_blocked


def evaluate(key, wd, task, folder, sha, results):
    patch = git(wd, "diff", BASE, sha) + "\n"
    fingerprint = digest(patch.encode())
    atomic(folder / "candidate.patch", patch)
    with REVIEW:
        event(key, "review", sha)
        findings = gate(wd, task, folder / "review")
        errors = gaps(key, sha)
        if errors:
            obj = {"verdict": "repair", "reason": "验收条件未满足", "limits": [], "blocking": errors}
            save(
                folder / "acceptance.json", {"base": BASE, "sha": sha, "sha256": fingerprint, "opinion": obj}
            )
            return obj
        initial = sorted((ROOT / key).glob("session-*/test-*.log"), key=lambda f: f.stat().st_mtime)
        history = initial[: len(task.probes)] + sorted((ROOT / key).glob("round-*/test-*.log"))
        failures = "\n".join(
            f.read_text()[-650:] for f in history if "exit=0" not in f.read_text().splitlines()[1]
        )
        extra = ""
        if findings:
            extra = ruling_template(findings)
        prompt = f"""你是独立复核子代理，未参与开发。遵守 AGENTS.md。控制器已为本次复核运行 plan 和 audit。
只根据所附差异、上下文和真实测试结果，只读判断是否满足当前局部任务，不能批准合入，不能运行工具或读取文件。不输出思考。判断不能依赖开发者自述，检查是否削弱测试、语义改变、越界或有明确回归。只把需修复的实际问题列入 blocking，未测环境记录在 limits。
BASE {BASE} CANDIDATE {sha} PATCH {fingerprint}
任务 {task.goal}
只返回一个 JSON 对象 {{"verdict":"pass 或 repair","reason":"简要依据","blocking":[],"limits":["未验证范围"]}}。blocking 是具体返修理由的字符串数组。pass 时必须为空。
{extra}
初始失败及历次返修证据（节选） {failures[-2400:].replace(str(Path.home()), "~")}
真实测试 {brief(results)}
差异
{patch}
相关代码
""" + "\n".join(
            f + "\n" + "\n".join((wd / f).read_text().splitlines()[a - 1 : b]) for f, a, b in task.context
        )
        for n in range(2):
            try:
                obj = ask(wd, prompt, folder / f"reviewer-{n}.json", "review")
                if valid_review(obj, findings):
                    break
            except Invalid:
                pass
        else:
            raise RuntimeError("review result unavailable or malformed")
        if git(wd, "status", "--porcelain") or git(wd, "rev-parse", "HEAD") != sha:
            raise Invalid("checkout changed during review")
        save(
            folder / "review.json",
            {"base": BASE, "sha": sha, "sha256": fingerprint, "findings": findings, "opinion": obj},
        )
        return obj


def ruling_template(findings):
    return (
        "必须额外输出 rulings，完整复制以下 JSON 的键（保留开头 review 和空格），值每项仅使用非空字符串，写出独立结论和具体理由，不能用嵌套对象。\n"
        + json.dumps({"rulings": {f: "结论和理由" for f in findings}}, ensure_ascii=False)
    )


def valid_review(obj, findings=()):
    if not isinstance(obj, dict):
        return False
    issues = obj.get('blocking')
    if findings or 'rulings' in obj:
        rulings = obj.get('rulings')
        if not isinstance(rulings, dict) or set(rulings) != set(findings):
            return False
        if any((not isinstance(v, str) or not v.strip() or v.strip() == '结论和理由' for v in rulings.values())):
            return False
    limits = obj.get('limits')
    if not (isinstance(issues, list) and all((isinstance(v, str) and v.strip() for v in issues)) and isinstance(limits, list) and all((isinstance(v, str) and v.strip() for v in limits)) and isinstance(obj.get('reason'), str) and bool(obj['reason'].strip())):
        return False
    return obj.get('verdict') == ('repair' if issues else 'pass')


def deliver(key, wd, task, sha, folder):
    if git(REPO, "rev-parse", "HEAD") != BASE:
        raise Invalid("delivery baseline changed")
    ref = BRANCH + key
    with GIT:
        if git(REPO, "for-each-ref", "--format=%(objectname)", ref) not in ("", sha):
            ref += "-" + sha[:10]
        if git(REPO, "for-each-ref", "--format=%(objectname)", ref) != sha:
            git(REPO, "update-ref", ref, sha, "0" * 40)
    save(
        folder / "receipt.json",
        {
            "base": BASE,
            "candidate": sha,
            "ref": ref,
            "task": key,
            "diff_sha256": digest((folder / "candidate.patch").read_bytes()),
            "status": "reviewed-local",
            "evidence": folder.name,
            "files": task.paths,
            "merge_approved": False,
        },
    )
    event(key, "reviewed", ref, sha)


def work(key, replay=None):
    task = TASKS[key]
    folder = ROOT / key
    folder.mkdir(exist_ok=True)
    wd = folder / "work"
    try:
        s = row(key)
        if s["state"] == "reviewed":
            return
        if s["base"] != BASE:
            raise Invalid("stale task")
        log = Path(tempfile.mkdtemp(prefix="session-", dir=folder))
        prepare(key, task, wd, log)
        current = row(key)["head"]
        results = probes(wd, task, log)
        if current == BASE:
            if tested(results) or not all(
                token in "\n".join(t for _, t in results) for token in task.failure
            ):
                raise Invalid("baseline does not reproduce expected failure")
            event(key, "reproduced", brief(results))
        feedback = brief(results)
        if current != BASE and tested(results):
            review = evaluate(key, wd, task, log, current, results)
            if review["verdict"] == "pass":
                return deliver(key, wd, task, current, log)
            feedback = "独立复核或验收要求返修：" + json.dumps(review, ensure_ascii=False) + "\n" + feedback
            event(key, "changes_requested", feedback)
        budget = (row(key)["attempt"] + 5) if replay or s["state"] in ("blocked", "changes_requested") else 5
        while row(key)["attempt"] < budget:
            first = task.test_first and current == BASE
            if key == "rust" and current != BASE:
                raise Invalid("trusted Rust fix requires a different reviewed source")
            stage = "regression" if first else ("develop" if current == BASE else "repair")
            event(key, stage, "", advance=1)
            attempt = row(key)["attempt"]
            a = folder / f"round-{attempt}"
            a.mkdir()
            proposal = (
                approved(AT if first else ANDROID)
                if key == "android"
                else approved(RUST)
                if key == "rust"
                else None
            )
            author = key == "android" and not first and (TRIAL or ANDROID in ensure_paths(wd, task, BASE))
            scope = task
            if author:
                proposal = None
                scope = replace(
                    task,
                    paths=(ANDROID,),
                    goal="M1-CFG。根据真实失败修复 Android 预检。只在 subprocess 后引入 sys，在 check_local_build 中用一个局部变量依 sys.platform 区分 macOS 和其他系统的预编译目录。保持其余逻辑、路径拼接、异常和测试不变，不允许回退。",
                )
            req = question(wd, scope, BASE, stage, feedback, proposal)
            if first:
                req += "\n本轮只写回归用例。必须先观测旧实现失败，下轮才允许修复。"
            try:
                if replay:
                    source = folder / f"round-{replay}" / "developer.json"
                    replay = None
                    obj = json.loads(source.read_text())
                    save(
                        a / "replay.json",
                        {"source": str(source.relative_to(folder)), "sha256": digest(source.read_bytes())},
                    )
                    save(a / "developer.json", obj)
                else:
                    obj = ask(wd, req, a / "developer.json", stage)
                if obj.get("action") == "block":
                    raise RuntimeError("agent blocked: " + str(obj.get("summary"))[:250])
                if proposal and obj.get("action") == "reuse":
                    rc, _, err = run(wd, ["git", "apply", "--whitespace=error", "-"], stdin=proposal)
                    if rc:
                        raise Invalid("candidate patch did not apply: " + err[:180])
                elif not proposal and obj.get("action") == "edit":
                    edits(wd, task, BASE, obj, allowed=scope.paths)
                else:
                    raise Invalid("invalid action for " + stage)
            except Invalid as e:
                feedback = feedback[:2200] + "\n编辑协议拒绝：" + str(e)
                event(key, "retry", str(e))
                continue
            current = candidate(wd, task)
            event(key, "testing", current, current)
            atomic(a / "candidate.patch", git(wd, "diff", BASE, current) + "\n")
            results = probes(wd, task, a)
            if first and (not results[0][0] or "test_macos_" not in results[0][1]):
                raise Invalid("regression did not expose the Mac issue")
            if not tested(results):
                feedback = brief(results)
                event(key, "test_failed", feedback)
                continue
            review = evaluate(key, wd, task, a, current, results)
            if review["verdict"] == "pass":
                return deliver(key, wd, task, current, a)
            feedback = "独立复核要求返修：" + json.dumps(review, ensure_ascii=False)
            event(key, "changes_requested", feedback)
        raise RuntimeError("attempt budget reached")
    except Exception as e:  # noqa: BLE001 - record one worker failure without abandoning other jobs
        event(key, "blocked", str(e)[:600])


def main():
    os.umask(0o077)
    ap = argparse.ArgumentParser()
    ap.add_argument("action", choices=["run", "status", "cleanup"])
    ap.add_argument("--jobs", type=int, choices=[1, 2], default=2)
    ap.add_argument("--only", nargs="+", choices=TASKS)
    ap.add_argument("--retry-blocked", action="store_true")
    ap.add_argument("--replay-round", type=int)
    args = ap.parse_args()
    ids = args.only or list(TASKS)
    ROOT.mkdir(parents=True, exist_ok=True)
    with LOCK.open("a") as lock:
        if args.action != "status":
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                raise SystemExit("queue already running")
        setup(ids)
        if args.action == "run":
            if git(REPO, "rev-parse", "HEAD") != BASE or git(REPO, "status", "--porcelain"):
                raise SystemExit("expected a clean pinned checkout")
            if args.replay_round is not None:
                s = row("paths")
                if not (
                    ids == ["paths"]
                    and args.retry_blocked
                    and s["state"] == "blocked"
                    and s["head"] == BASE
                    and 0 < args.replay_round <= s["attempt"]
                ):
                    raise Invalid("replay requires a blocked unmodified paths task and an earlier round")
            lead = Path(tempfile.mkdtemp(prefix="lead-", dir=ROOT))
            gate(REPO, CombinedScope(ids), lead / "lead")
            todo = [k for k in ids if needs_work(k, args.retry_blocked)]
            with cf.ThreadPoolExecutor(max_workers=args.jobs) as pool:
                list(pool.map(lambda k: work(k, args.replay_round), todo))
        if args.action == "cleanup":
            for key in ids:
                state = row(key)
                wd = ROOT / key / "work"
                if not wd.exists() or state["state"] != "reviewed":
                    continue
                if (
                    git(wd, "rev-parse", "HEAD") != state["head"]
                    or git(wd, "status", "--porcelain")
                    or git(REPO, "rev-parse", state["note"]) != state["head"]
                ):
                    raise Invalid("preserving modified or unreferenced checkout")
                git(REPO, "worktree", "remove", str(wd))
        for k in ids:
            s = row(k)
            print(k, s["state"], s["attempt"], s["head"], s["note"][:100])
        return int(any(row(k)["state"] != "reviewed" for k in ids) and args.action == "run")


class CombinedScope:
    def __init__(self, ids):
        self.paths = tuple(f for key in ids for f in TASKS[key].paths)


if __name__ == "__main__":
    raise SystemExit(main())
