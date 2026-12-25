from agents import *
here=I
out=I/"logs"
BASE=B
from swarm import ruling_template
import subprocess as sp, tempfile

def trusted_base():
    """Prepare the exact parent independently of the candidate before running --all."""
    sys.path.insert(0, str(I.parent / 'flow'))
    from certify import checkout
    if BASE != (I / "current-sha").read_text().strip():
        raise ValueError("unexpected review baseline")
    return checkout("baseline-" + BASE, BASE)


def verify(tree, tag, logs, dispatch=None):
    repo = trusted_base()
    target = here / tree
    sha = git(target, "rev-parse", "HEAD")
    assert git(repo, "rev-parse", "HEAD") == BASE and not git(repo, "status", "--porcelain")
    assert not git(target, "status", "--porcelain")
    folder = out / (tag + "-" + sha[:10])
    folder.mkdir(exist_ok=True)
    patch = sp.check_output(["git", "diff", BASE, sha], cwd=target)
    (folder / "candidate.patch").write_bytes(patch)
    findings = []
    for name, cwd, args in [
        ("plan", target, []),
        ("audit", target, ["--candidate", sha]),
        ("check", repo, ["--candidate", sha, "--all"]),
    ]:
        command = [sys.executable, "-B", "tools/architecture_check.py", name, "--base", BASE, *args]
        with (folder / (name + ".log")).open("w") as f:
            run = sp.run(
                command,
                cwd=cwd,
                stdout=f,
                stderr=sp.STDOUT,
                env=dict(
                    os.environ,
                    TMPDIR=os.path.realpath(tempfile.gettempdir()),
                ),
            )
        result = (folder / (name + ".log")).read_text()
        issues = [s for s in result.splitlines() if s.startswith("review ")]
        print(tag, name, run.returncode, issues, flush=True)
        if run.returncode and not (run.returncode == 2 and issues):
            raise RuntimeError(name)
        findings.extend(issues)
    findings = sorted(set(findings))
    def excerpt(p):
        value=p.read_text(errors="replace")
        return p.name+"\n"+(value if len(value)<640 else value[:100]+"\n…\n"+value[-520:])
    history = (dispatch.history(sha,logs) if callable(getattr(dispatch,'history',None))
               else "\n".join(excerpt(out / x) for x in logs))
    if dispatch is not None or len(patch)>62000:
        from parts import review_parts
        obj=review_parts(target,folder,tag,patch,history,findings,sha,dispatch=dispatch)
    else:
        prompt = f"""你是独立的 Cavetto 复核代理，不参与开发。主控已执行 plan/audit/check。只读判断变更有无实际阻塞性缺陷，核对验收断言独立性、治理及回归；只审局部修复，不能批准合入或关闭产品任务。外部环境和缺失的实窗或发布证据放入 limits。不要读取其他文件或运行命令。仅输出 JSON {{"verdict":"pass 或 repair","blocking":[],"reason":"简短依据","limits":["未验证范围"]}}，只有真实需修复代码问题才放入 blocking，pass 必须为空。
{ruling_template(findings)}
BASE {BASE} 候选 {sha} SHA256 {digest(patch)}
首败和复测节选
{history}
实际变更
{patch.decode()}"""
        for i in range(2):
            try:
                obj = ask(target, prompt, folder / f"reviewer-{i}.json", "review")
                if valid_review(obj, findings):
                    break
            except (Invalid, sp.TimeoutExpired):
                pass
        else:
            raise Invalid("invalid review")
    assert sha == git(target, "rev-parse", "HEAD") and not git(target, "status", "--porcelain")
    save(
        folder / "review.json",
        dict(base=BASE, sha=sha, sha256=digest(patch), findings=findings, opinion=obj),
    )
    print(tag, obj["verdict"], obj["blocking"])
    return obj["verdict"] == "pass"


if __name__ == "__main__":
    sys.exit(not verify(sys.argv[1], sys.argv[2], sys.argv[3:]))
