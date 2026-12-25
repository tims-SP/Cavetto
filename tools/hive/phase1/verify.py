"""Assemble immutable local receipts and recheck their joint effect."""

import argparse
import fcntl
import json
import os
import tempfile
from pathlib import Path

from engine import Invalid, ask, atomic, digest, git, run, save
from swarm import (
    BRANCH,
    LOCK,
    ROOT,
    TRIAL,
    CombinedScope,
    candidate,
    gaps,
    gate,
    logged,
    row,
    ruling_template,
    valid_review,
)
from tasks import ANDROID_TEST, BASE, CARGO, HERE, PREFLIGHT, PY, REPO, TASKS, WEB_TEST

OUT = ROOT / "combined-web"
WD = OUT / "work"
REF = BRANCH + "combined-web"
SCOPE = CombinedScope(TASKS)
SCOPE.title = "fix(build): restore non-Linux feed compilation and macOS mobile checks"
PATCH = (OUT if TRIAL else HERE) / "cavetto-phase1.patch"


def material(key):
    state = row(key)
    if state["state"] != "reviewed" or state["base"] != BASE:
        raise Invalid("missing reviewed task " + key)
    sha = state["head"]
    ref = state["note"]
    if ref not in (BRANCH + key, BRANCH + key + "-" + sha[:10]) or gaps(key, sha):
        raise Invalid("unmet acceptance criteria " + key)
    if git(REPO, "rev-parse", ref) != sha or git(REPO, "rev-parse", sha + "^") != BASE:
        raise Invalid("stale reference " + key)
    patch = git(REPO, "diff", BASE, sha) + "\n"
    if set(git(REPO, "diff", "--name-only", BASE, sha).splitlines()) != set(TASKS[key].paths):
        raise Invalid("scope mismatch " + key)
    for receipt in (ROOT / key).glob("*/receipt.json"):
        r = json.loads(receipt.read_text())
        review = json.loads(receipt.with_name("review.json").read_text())
        tests = json.loads(receipt.with_name("tests.json").read_text())
        findings = [
            line
            for line in receipt.with_name("review-audit.log").read_text().splitlines()
            if line.startswith("review ")
        ]
        if (
            r["candidate"] == review["sha"] == sha
            and r["base"] == review["base"] == BASE
            and r["task"] == key
            and r["ref"] == ref
            and r["status"] == "reviewed-local"
            and r["diff_sha256"] == review["sha256"] == digest(patch.encode())
            and review.get("findings", []) == findings
            and valid_review(review["opinion"], findings)
            and review["opinion"]["verdict"] == "pass"
            and len(tests) == len(TASKS[key].probes)
            and all(t["code"] == 0 for t in tests)
        ):
            return sha, patch
    raise Invalid("no matching review " + key)


def assemble():
    components = {k: material(k) for k in TASKS}
    if not WD.exists():
        git(REPO, "worktree", "add", "--detach", str(WD), BASE)
    if git(WD, "status", "--porcelain"):
        raise Invalid("preserve uncommitted assembly")
    sha = git(REPO, "for-each-ref", "--format=%(objectname)", REF)
    if sha:
        if git(WD, "rev-parse", "HEAD") == BASE:
            git(WD, "switch", "--detach", sha)
        clean(sha)
    else:
        clean(BASE)
        gate(REPO, SCOPE, OUT / "assembly")
        for _, patch in components.values():
            rc, _, err = run(WD, ["git", "apply", "--index", "-"], stdin=patch)
            if rc:
                raise Invalid(err)
        sha = candidate(WD, SCOPE)
        git(REPO, "update-ref", REF, sha, "0" * 40)
    if git(WD, "rev-parse", sha + "^") != BASE or set(
        git(WD, "diff", "--name-only", BASE, sha).splitlines()
    ) != set(SCOPE.paths):
        raise Invalid("invalid combined scope or parent")
    for k, (source, _) in components.items():
        git(WD, "diff", "--exit-code", source, sha, "--", *TASKS[k].paths)
    patch = git(WD, "diff", BASE, sha) + "\n"
    atomic(PATCH, patch)
    git(REPO, "apply", "--check", str(PATCH))
    record = {
        "base": BASE,
        "sha": sha,
        "ref": REF,
        "sha256": digest(patch.encode()),
        "components": {k: v[0] for k, v in components.items()},
        "merge_approved": False,
    }
    save(OUT / "assembly.json", record)
    print(sha, flush=True)
    return record


def clean(sha):
    if git(WD, "status", "--porcelain") or git(WD, "rev-parse", "HEAD") != sha:
        raise Invalid("assembly changed")


def verify(record):
    sha = record["sha"]
    folder = Path(tempfile.mkdtemp(prefix="check-", dir=OUT))
    record.update(logs=folder.name, results={}, findings=[], status="running")

    def persist():
        save(folder / "report.json", record)
        save(OUT / "latest.json", record)

    persist()

    def probe(name, cmd, wd=WD, architecture=False):
        rc, text = logged(wd, cmd, folder / (name + ".log"), must=False)
        record["results"][name] = rc
        print(name, rc, flush=True)
        if architecture and rc == 2:
            findings = [s for s in text.splitlines() if s.startswith("review ")]
            if findings:
                record["findings"] = list(dict.fromkeys(record["findings"] + findings))
                rc = 0
        if rc:
            record["status"] = "blocked"
        persist()
        return text

    arch = [*PY, "tools/architecture_check.py"]
    exact = ["--base", BASE, "--candidate", sha]
    clean(sha)
    probe("parent", arch + ["check", *exact, "--all"], REPO, True)
    for sub in ("", "tools/node-compat"):
        if not (WD / sub / "node_modules" / "esbuild").exists():
            logged(
                WD / sub,
                ["npm", "ci", "--no-audit", "--no-fund"],
                folder / ("node.log" if sub else "npm.log"),
            )
    gate(WD, SCOPE, folder / "pre-review")
    logs = []
    for name, cmd in [
        ("android", ANDROID_TEST),
        ("preflight", PREFLIGHT),
        ("rust", CARGO),
        ("web", WEB_TEST),
        ("web-full", (*PY, "-m", "unittest", "-v", "tools.tests.test_web_article_pair_removal")),
        (
            "mobile",
            (
                *PY,
                "-m",
                "unittest",
                "-v",
                "tools.tests.test_mobile_spidermonkey",
                "tools.tests.test_ecosystem",
            ),
        ),
        ("docs", (*PY, "tools/docs_catalog.py", "--check")),
        ("js", ("npm", "run", "ci")),
    ]:
        logs.append(probe(name, cmd)[-420:].replace(str(Path.home()), "~"))
    clean(sha)
    probe("candidate", arch + ["audit", *exact], WD, True)
    clean(sha)
    if record["status"] == "blocked":
        raise Invalid("inspect logs before combined review")
    prompt = f"""独立复核 Cavetto 本机组装候选。只读，不调用任何工具，不读取文件。控制器已按 AGENTS.md 执行 plan、audit、父版本 check --all 和精确候选 audit。应用拥有业务、Core 协调、平台适配在宿主。审核组装后的相互影响及越界，逐项判断待审逻辑是否引入新的业务、平台或持久化行为。仅评价本机四个修复，不批准合入。原始退出码 2 代表需复核。
{json.dumps(record, ensure_ascii=False)}
只返回 JSON {{"verdict":"pass 或 repair","blocking":[],"limits":["未验证的范围"],"reason":"理由","rulings":{{"每条 findings 完整原文":"逐项结论及理由"}}}}，阻塞项用具体字符串，只有无阻塞且所有待审项均可接受才允许 pass。不要输出思考。
{ruling_template(record["findings"])}
任务 {",".join(t.goal for t in TASKS.values())}
测试摘要 {logs}
差异 {PATCH.read_text()}
上下文 {chr(10).join((WD / TASKS["rust"].paths[0]).read_text().splitlines()[161:213])}"""
    for i in range(2):
        try:
            obj = ask(WD, prompt, folder / f"reviewer-{i}.json", "combined-review")
            if valid_review(obj, record["findings"]):
                break
        except Invalid:
            pass
    else:
        raise Invalid("missing complete combined review")
    clean(sha)
    if git(REPO, "rev-parse", "HEAD") != BASE or git(REPO, "rev-parse", REF) != sha:
        raise Invalid("base or candidate moved")
    record.update(opinion=obj, status="reviewed-local" if obj["verdict"] == "pass" else "changes-requested")
    persist()
    print(record["status"], flush=True)
    if obj["verdict"] != "pass":
        raise Invalid("changes requested")


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser()
    parser.add_argument("--verify", metavar="TRUSTED_SHA")
    args = parser.parse_args()
    OUT.mkdir(parents=True, exist_ok=True)
    with LOCK.open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        if git(REPO, "rev-parse", "HEAD") != BASE or git(REPO, "status", "--porcelain"):
            raise Invalid("expected pinned clean checkout")
        record = assemble()
        if args.verify:
            if record["sha"] != args.verify:
                raise Invalid("review assembled code first")
            verify(record)
