"""Local contract audit. Never execute this runner on an untrusted candidate."""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
INDEX = ROOT / "tools/architecture_rules.json"
PY = sys.executable
DOC_TEST = "tools.tests.test_docs_catalog.TestDocsCatalog"
# tier, suite type, test source, expected minimum, argv
PROBES = {}


def register(name, tier, kind, path, count, *cmd):
    if name in PROBES:
        raise ValueError(name)
    PROBES[name] = (tier, kind, path, count, list(cmd))


register("gate", "quick", "python", "tools/architecture_tests.py", 35, PY, "tools/architecture_tests.py")
for key, module, count in [
    ("rune", "rune_dependencies", 4), ("targets", "verify_core_targets", 18),
    ("physical", "foundation_access", 3), ("motionEvidence", "foundation_motion", 5),
    ("replay", "foundation_replay", 9), ("pickerEvidence", "linux_picker", 4),
    ("webPackage", "package_web", 5), ("remount", "uikit_remount", 13),
    ("pair", "web_article_pair_removal", 9), ("expiry", "reader_control_expiry", 9),
    ("trace", "export_trace", 8), ("release", "desktop_release", 13),
    ("ledger", "node_api_ledger", 7), ("nodeCases", "node_stage_a", 25),
    ("agents", "agents_md", 5), ("history", "catalog_history", 4),
]:
    register(key, "full" if key in ("nodeCases", "release", "history", "webPackage", "remount", "pair") else "quick",
             "python", f"tools/tests/test_{module}.py", count, PY, "-m", "unittest", f"tools.tests.test_{module}")
register("scope", "quick", "python", "tools/tests/test_docs_catalog.py", 4, PY, "-m", "unittest",
         *[DOC_TEST + ".test_" + test for test in (
             "decision_requires_every_host_and_scoped_evidence",
             "product_and_six_platform_gates_do_not_inherit_linux_or_preview",
             "delivery_rejects_verified_task_with_an_unverified_prerequisite",
             "delivery_rejects_untraceable_work_and_false_completion")])
register("arch", "full", "python", "tools/tests/test_docs_catalog.py", 33,
         PY, "-m", "unittest", DOC_TEST, "-k", "test_arch_policy")
for key, module, count in [
    ("access", "builtin_access", 21), ("storage", "web_app_storage", 6), ("offer", "web_board_offer", 1),
    ("capture", "preview_recording_capture", 1), ("dev", "dev_core", 4), ("startup", "web_startup", 9),
    ("drag", "carousel_drag", 4), ("sdk", "sdk_build", 12), ("isolation", "", 1),
]:
    path = f"tools/tests/test_{module}.mjs" if module else "tools/architecture_isolation.mjs"
    extra = ["--experimental-vm-modules"] if key == "startup" else []
    register(key, "full" if key == "sdk" else "quick", "node", path, count,
             "node", *extra, "--test", "--test-reporter=tap", path)
LATE_RECEIPT = "tools/tests/test_image_item_late_receipt.ts"
register("lateReceipt", "full", "node", LATE_RECEIPT, 1,
         "node", "--experimental-strip-types", "--test", "--test-reporter=tap", LATE_RECEIPT)
for key, name in [("foundation", "foundation-shell"), ("viewport", "reader-viewport"),
                  ("readerBody", "reader-body-selection"), ("readerFindFocus", "reader-find-focus"),
                  ("readerFindState", "reader-find-state"), ("readerCache", "reader-subscription-cache"),
                  ("readerSubscriptions", "reader-subscriptions"),
                  ("booksExport", "books-export"), ("webBooksImport", "web-books-import-formats"),
                  ("mounted", "mounted-files"), ("reader", "reader-online-subscriptions"),
                  ("readerSource", "reader-read-save-source"), ("remoteSave", "files-remote-save"),
                  ("picker", "files-picker-identity"), ("properties", "redux-property-tests")]:
    path = f"tests/ts/run-{name}.ts"
    register(key, "full", "ts", path, 1, "node", "tools/run-ts.mjs", path)
register("types", "full", "types", "tsconfig.json", 1, "node", "node_modules/typescript/bin/tsc",
         "-p", "tsconfig.json", "--noEmit", "--listFiles")
for key, package, target, test in [
    ("lifecycle", "core", "lifecycle", ""), ("resume", "core", "task_resume", ""),
    ("taskLifecycle", "core", "", "tasks::tests::"),
    ("drafts", "core", "signed_apps", "signed_drafts_follow_the_provider_when_surface_slots_swap"),
    ("shell", "core", "", "shell_switch_and_provider_retirement_release_only_affected_roots"),
    ("motion", "scene-mutation", "motion_ownership", ""),
    ("nativeAccess", "capability-gateway", "app_gateway", ""),
    ("platforms", "capability-gateway", "platform_providers", ""),
    ("recording", "runtime", "", "recording_segments_fresh_vm_replay_divergence_branch_and_coverage_ledger"),
    ("confirmed", "capability-gateway", "", "confirmed_read_"),
    ("controller", "runtime", "", "controller_cannot_issue_or_record_picker_consent"),
    ("stencil", "spidermonkey", "runtime", "sm4_stencil_compile_persist_reload_and_invalidation"),
    ("network", "spidermonkey", "node_application", "managed_http_scope_revokes_network_capability"),
]:
    directory = f"crates/cavetto-{package}"
    args = ["cargo", "test", "--locked", "--offline", "--manifest-path", directory + "/Cargo.toml"]
    if key == "network":
        args.extend(["--features", "node-compat"])
    args.extend(["--test", target] if target else ["--lib"])
    if test:
        args.append(test)
    source = "tests/" + target + ".rs" if target else {
        "shell": "src/presentation.rs", "taskLifecycle": "src/tasks.rs", "recording": "src/lib.rs",
        "confirmed": "src/app_gateway/confirmed_read/tests.rs",
        "controller": "src/lib.rs"}[key]
    register(key, "rust", "rust", directory + "/" + source, 1, *args)


def validate_policy(rows=None):
    if rows is None:
        rows = json.loads(INDEX.read_text(encoding="utf-8"))
    if [r["id"] for r in rows] != [f"{i:02}" for i in range(1, 33)]:
        raise ValueError("expected ordered rules 01..32 exactly once")
    used = set()
    for row in rows:
        if not all(row[k].strip() for k in ("title", "source", "remaining")) or type(row["derived"]) is not bool:
            raise ValueError("missing provenance or scope for " + row["id"])
        probes = row["probes"]
        if not probes or len(set(probes)) != len(probes) or set(probes) - PROBES.keys():
            raise ValueError("missing or unknown regression for " + row["id"])
        used.update(probes)
    if used != PROBES.keys():
        raise ValueError("unbound probes " + str(PROBES.keys() - used))
    return rows


def protected_inputs(rows):
    return {PROBES[p][2] for row in rows for p in row["probes"]} | {
        "tools/architecture_rules.json", "tools/architecture_rules.py", "tools/run-ts.mjs",
        "tests/ts/foundation-bundle.ts"}


def verdict(kind, output, rc, minimum):
    if "ModuleNotFoundError:" in output or "ERR_MODULE_NOT_FOUND" in output:
        return "incomplete", 0
    if kind == "rust" and rc and "test result: FAILED" not in output:
        return "incomplete", 0
    if rc:
        return "fail", 0
    if kind == "python":
        match = re.search(r"^Ran (\d+) tests? in ", output, re.M)
        count = int(match[1]) if match and re.search(r"^OK\s*$", output, re.M) else 0
    elif kind == "node":
        totals = dict(re.findall(r"^# (pass|tests|skipped|todo|cancelled|fail) (\d+)$", output, re.M))
        count = int(totals.get("pass", 0))
        if str(count) != totals.get("tests") or any(totals.get(k) != "0" for k in ("skipped","todo","cancelled","fail")):
            count = 0
    elif kind == "rust":
        count = sum(map(int, re.findall(r"test result: ok\. (\d+) passed; 0 failed; 0 ignored;", output)))
    else:
        count = int(bool(output.strip()))
    return ("pass" if count >= minimum else "incomplete"), count


def ts_workspace(directory):
    # Compiled app fixtures write to dist. Never overwrite a developer's build.
    # Reader progress bundles the Web coordinator and its local imports.
    for name in ("apps", "packages", "shared", "renderers", "tests", "tools", "assets/brand", "platforms/web"):
        shutil.copytree(ROOT/name, directory/name, ignore=shutil.ignore_patterns(
            "node_modules", "target", ".git", "__pycache__", "dist"))
    for name in ("package.json", "tsconfig.json"):
        shutil.copyfile(ROOT/name, directory/name)
    (directory/"node_modules").symlink_to(ROOT/"node_modules", target_is_directory=True)


def run(key, cwd):
    tier, kind, path, minimum, command = PROBES[key]
    result = dict(command=command, tier=tier, source=path)
    start = time.monotonic()
    try:
        p = subprocess.run(command, cwd=cwd, env={**os.environ, "PYTHONDONTWRITEBYTECODE":"1", "NO_COLOR":"1"},
                           capture_output=True, text=True, errors="replace", timeout=600 if kind == "rust" else 120)
        output = p.stdout + "\n" + p.stderr
        status, count = verdict(kind, output, p.returncode, minimum)
        if kind == "types" and status == "pass":
            included = {Path(x).resolve() for x in p.stdout.splitlines() if x}
            missing = [str(f.relative_to(ROOT)) for d in ("apps", "packages", "shared", "renderers")
                       for f in (ROOT/d).rglob("*") if f.suffix in (".ts", ".tsx") and
                       not {"node_modules", "dist", "target"}.intersection(f.parts) and f.resolve() not in included]
            if (ROOT/LATE_RECEIPT).resolve() not in included:
                missing.append(LATE_RECEIPT)
            if missing:
                status, output = "incomplete", "outside root tsconfig; check owner and alternate config: " + str(missing)
        result.update(status=status, passed=count, exit=p.returncode)
        if status != "pass":
            pos = re.search(r"(?m)^(not ok |FAIL:|ERROR:|error\[)", output)
            result["diagnostic"] = (output[pos.start():][:1400] if pos else output[-1400:]).strip()
    except (OSError, subprocess.TimeoutExpired) as e:
        result.update(status="incomplete", diagnostic=str(e))
    result["seconds"] = round(time.monotonic()-start, 3)
    return result


def registrations(payload, revision):
    """Check active pre-insertion registrations, not provider class names."""
    if payload["revision"] != revision or payload["stage"] != "before-insert":
        raise ValueError("provider snapshot must precede insertion and match this revision")
    if not isinstance(payload["active"], list) or not payload["active"]:
        raise ValueError("empty provider snapshot")
    groups = {}
    for row in payload["active"]:
        fields = ("platform", "profile", "assembly", "domain", "capability", "provider", "policy")
        if not all(isinstance(row[k], str) and row[k].strip() for k in fields):
            raise ValueError("missing provider dimension")
        if row["platform"] not in {"Linux","Windows","macOS","Android","iOS","Web"}:
            raise ValueError("unknown platform")
        key = tuple(row[k] for k in fields[:5])
        groups.setdefault(key, []).append(row)
    issues = []
    for key, rows in sorted(groups.items()):
        policies = {r["policy"] for r in rows}
        ids = {r["provider"] for r in rows}
        problems = []
        if len(ids) != len(rows):
            problems.append("duplicate active provider")
        if len(policies) != 1:
            problems.append("inconsistent policy")
        elif policies == {"authoritative_source"}:
            primary = {r.get("primary") for r in rows}
            if len(primary) != 1 or not primary <= ids:
                problems.append("missing or conflicting authority")
        elif policies not in ({"aggregation"}, {"field_composition"}):
            problems.append("unresolved selection")
        if problems:
            issues.append({"scope": key, "problems": problems})
    return issues


def summarize(row, results):
    probes = row["probes"]
    states = {p:results[p]["status"] if p in results else "not-run" for p in probes}
    status = next((s for s in ("fail", "incomplete") if s in states.values()), None)
    if not status:
        status = "partial" if "pass" in states.values() else "not-run"
    return dict(**row, status=status, results=states)


def require_clean_candidate(gate, revision):
    if gate.resolve("HEAD") != revision or gate.work_changes(revision):
        raise ValueError("expected clean checkout of the exact candidate, including untracked files")


def audit(args):
    import architecture_gate as gate
    commit = gate.resolve(args.candidate) if args.candidate else None
    if commit:
        require_clean_candidate(gate, commit)
    base = gate.resolve(args.base or "HEAD")
    rows = validate_policy()
    missing = sorted(x for x in protected_inputs(rows) if not (ROOT/x).is_file() or not (ROOT/x).stat().st_size)
    if missing:
        raise ValueError("missing regression sources: " + str(missing))
    if args.rule:
        rows = [r for r in rows if r["id"] in args.rule]
    needed = {p for row in rows for p in row["probes"]}
    start = time.monotonic()
    command = [PY, "tools/architecture_check.py", "check", "--base", base, "--json"]
    if commit:
        command.extend(["--candidate", commit])
    if args.full:
        command.append("--all")
    proc = subprocess.run(command, cwd=ROOT, text=True, capture_output=True)
    if proc.returncode not in (0,1,2):
        raise ValueError("architecture check incomplete: " + proc.stderr[-1200:])
    checks = json.loads(proc.stdout)
    results = {}
    if args.providers:
        if args.rule and "05" not in args.rule:
            raise ValueError("--providers requires rule 05")
        if checks["changed"]:
            raise ValueError("provider snapshots require a clean committed tree")
        issues = registrations(json.loads(args.providers.read_text()), gate.resolve("HEAD"))
        results["registrations"] = dict(status="fail" if issues else "pass", tier="artifact",
                                      diagnostic=json.dumps(issues, ensure_ascii=False))
        for row in rows:
            if row["id"] == "05":
                row["probes"].append("registrations")
    with tempfile.TemporaryDirectory(prefix="cavetto-contracts-") as temp:
        folder = Path(temp)
        for key, (tier, kind, *_) in PROBES.items():
            if key not in needed or (tier == "rust" and not args.rust):
                continue
            if tier == "full" and not (args.full or args.rule):
                continue
            if kind == "ts" and not (folder/"apps").exists():
                ts_workspace(folder)
            results[key] = run(key, folder if kind == "ts" else ROOT)
    if commit:
        require_clean_candidate(gate, commit)
    if not results:
        print("INCOMPLETE: no executable probe selected; use --rust for native tests", file=sys.stderr)
    status = {r["status"] for r in results.values()}
    code = 1 if checks["errors"] or "fail" in status else 3 if not results or "incomplete" in status else 2 if checks["review"] else 0
    return dict(head=gate.resolve("HEAD"), basis="exact-candidate" if commit else "local-worktree", static=checks, suites=results,
                rules=[summarize(row, results) for row in rows], exit=code,
                seconds=round(time.monotonic()-start, 3))


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", help="trusted parent commit (default: HEAD for worktree)")
    parser.add_argument("--candidate", help="require a clean checkout of this exact commit and run all local suites")
    parser.add_argument("--rule", action="append", choices=[f"{i:02}" for i in range(1,33)])
    parser.add_argument("--full", action="store_true", help="include full scan, builds and slower contracts")
    parser.add_argument("--rust", action="store_true", help="add offline Cargo tests using local dependencies")
    parser.add_argument("--providers", type=Path, help="active provider snapshot for this clean HEAD")
    parser.add_argument("--json", action="store_true")
    parser.add_argument("--list", action="store_true")
    args = parser.parse_args(argv)
    if args.candidate:
        if not args.base or args.rule or args.list:
            parser.error("--candidate requires --base and cannot be narrowed with --rule or --list")
        args.full = True
    try:
        if args.list:
            for row in validate_policy():
                print(row["id"], row["title"], ",".join(row["probes"]), "待核", row["remaining"])
            return 0
        report = audit(args)
    except (OSError, ValueError, TypeError, KeyError, ImportError, subprocess.CalledProcessError) as exc:
        print(f"INCOMPLETE: {exc}", file=sys.stderr)
        return 3
    if args.json:
        print(json.dumps(report, ensure_ascii=False, indent=2))
    else:
        print("工作树", report["head"], "基线", report["static"]["base"], report["seconds"], "s")
        for key in ("errors", "review", "info"):
            for item in report["static"][key]:
                print(key, *item)
        for key, value in report["suites"].items():
            if value["status"] != "pass":
                print(key, value["status"], value.get("diagnostic",""))
        for row in report["rules"]:
            print(row["id"], row["title"], " ".join(f"{k}={v}" for k,v in row["results"].items()),
                  "待核", row["remaining"])
        print("本次检查退出码", report["exit"], "仅限所运行的检查，未认证真实 Host 或人工决策")
    return report["exit"]
