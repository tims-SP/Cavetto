#!/usr/bin/env python3
"""Linux-first stage A acceptance entry for Node compatibility (plan A03/A06/A08).

Levels (shortest reliable check first; reuse existing scripts instead of a parallel stack):
  --level module      cohort manifest + docs catalog + API ledger static checks
  --level regression  module + Python node-compat unit tests + JS syntax checks
  --level acceptance  regression + Cavetto Core node-compat cargo tests (+ Linux CI when docker exists)

The run emits the unified evidence envelope (see evidence-schema.json) with
actual pass/fail/skip/unverified counts. SKIP/UNVERIFIED are never reported as
PASS; missing prerequisites are recorded as UNVERIFIED with a reason.
"""
from __future__ import annotations

import argparse
import importlib.util
import json
import os
import platform
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
NODE_DIR = ROOT / "tools" / "node-compat"
MANIFEST = NODE_DIR / "official-cohorts.json"
VALIDATOR_PATH = NODE_DIR / "validate-evidence.py"


def load_validator():
    spec = importlib.util.spec_from_file_location("validate_evidence", VALIDATOR_PATH)
    module = importlib.util.module_from_spec(spec)
    assert spec.loader is not None
    spec.loader.exec_module(module)
    return module


def git(*args: str) -> str:
    try:
        return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()
    except Exception:
        return "unknown"


def node_version() -> str | None:
    try:
        return subprocess.run(["node", "--version"], capture_output=True, text=True, check=True).stdout.strip()
    except Exception:
        return None


def run_suite(name: str, argv: list[str], *, env: dict[str, str] | None = None, timeout: int | None = None) -> dict:
    started = time.time()
    merged = os.environ.copy()
    if env:
        merged.update(env)
    try:
        proc = subprocess.run(argv, cwd=ROOT, capture_output=True, text=True, env=merged, timeout=timeout)
        output = (proc.stdout or "") + (proc.stderr or "")
        status = "PASS" if proc.returncode == 0 else "FAIL"
        return {
            "name": name,
            "status": status,
            "exit_code": proc.returncode,
            "duration_ms": int((time.time() - started) * 1000),
            "detail": output.strip().splitlines()[-1][:400] if output.strip() else "",
            "argv": argv,
        }
    except FileNotFoundError as exc:
        return {"name": name, "status": "UNVERIFIED", "exit_code": None,
                "duration_ms": int((time.time() - started) * 1000), "detail": f"tool unavailable: {exc}", "argv": argv}
    except subprocess.TimeoutExpired:
        return {"name": name, "status": "FAIL", "exit_code": None,
                "duration_ms": int((time.time() - started) * 1000), "detail": f"timeout after {timeout}s", "argv": argv}


def validate_manifest() -> dict:
    started = time.time()
    problems: list[str] = []
    try:
        manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))
        seen: set[str] = set()
        total = 0
        for key, spec in manifest["cohorts"].items():
            selection = spec["selection"]
            if spec["denominator"] != len(selection):
                problems.append(f"{key}: denominator {spec['denominator']} != {len(selection)}")
            if len(set(selection)) != len(selection):
                problems.append(f"{key}: duplicate case in cohort")
            for name in selection:
                if name in seen:
                    problems.append(f"sample reused across cohorts: {name}")
                seen.add(name)
            total += spec["denominator"]
        if total != manifest["total_denominator"]:
            problems.append(f"total_denominator {manifest['total_denominator']} != sum {total}")
        frozen = [k for k, v in manifest["cohorts"].items() if v["status"] == "frozen"]
        if manifest["cohorts"].get("baseline", {}).get("denominator") != 56:
            problems.append("baseline denominator must stay 56")
        if len(frozen) < 6:
            problems.append("expected at least six frozen historical cohorts")
        detail = f"{len(manifest['cohorts'])} cohorts, {total} fixed samples"
    except Exception as exc:  # noqa: BLE001 - report exact manifest problem in evidence
        problems.append(str(exc))
        detail = "manifest validation failed"
    return {
        "name": "cohort-manifest",
        "status": "PASS" if not problems else "FAIL",
        "exit_code": 0 if not problems else 1,
        "duration_ms": int((time.time() - started) * 1000),
        "detail": detail if not problems else "; ".join(problems)[:400],
        "argv": ["internal", "official-cohorts.json"],
    }


def assess_official(validator, filename: str) -> tuple[list[dict], str, dict]:
    start = time.monotonic()

    def check(name: str, status: str, detail: str) -> dict:
        return {"name": name, "status": status, "detail": detail[:400],
                "duration_ms": int((time.monotonic() - start) * 1000),
                "exit_code": {"PASS": 0, "FAIL": 1}.get(status),
                "argv": ["internal", "check-current", filename]}

    try:
        summary = validator.assess_current_report(Path(filename))
    except (validator.ValidationError, OSError, json.JSONDecodeError) as exc:
        detail = f"invalid official report: {exc}"
        return [check("official-report", "FAIL", detail)], "NOT_RUN", {"error": detail[:400]}

    baseline = summary["by_cohort"]["baseline"]
    controls = summary["missing_controls"]
    healthy = summary["reference_healthy"] and not controls
    suites = [check("official-node-reference", "PASS" if healthy else "FAIL",
                    f"Node baseline {baseline['node_pass']}/{baseline['total']}, missing controls {controls}")]
    losses = summary["core_regressions"]
    status = "FAIL" if losses else ("PASS" if healthy else "UNVERIFIED")
    suites.append(check("official-core-regression", status,
                        f"paired {summary['confirmed']}/{summary['required']} previously working cases, lost {losses}"))
    if summary["unresolved"]:
        suites.append(check("official-remaining", "UNVERIFIED",
                            f"{summary['unresolved']}/{summary['sample']} without paired PASS, Core {summary['core_counts']}"))
    return suites, "HEALTHY" if healthy else "UNHEALTHY", summary


def publish_evidence(out: Path, envelope: dict) -> None:
    """Link a complete local file without replacing a previous run."""
    out.parent.mkdir(parents=True, exist_ok=True)
    staged = tempfile.NamedTemporaryFile(dir=out.parent, mode="w", encoding="utf-8", delete=False)
    try:
        with staged:
            staged.write(json.dumps(envelope, indent=2, ensure_ascii=False) + "\n")
        os.link(staged.name, out)
    finally:
        Path(staged.name).unlink(missing_ok=True)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--level", choices=["module", "regression", "acceptance"], default="module")
    parser.add_argument("--output", type=Path, default=ROOT / "results" / "node-compat" / f"stage-a-{time.time_ns()}.json",
                        help="new local evidence file, defaults to results/node-compat/stage-a-<timestamp>.json")
    parser.add_argument("--official-report", help="official-baseline report.json to validate and record")
    parser.add_argument("--no-write", action="store_true")
    args = parser.parse_args()
    if not args.no_write and args.output.exists():
        parser.error("evidence exists, select a new --output")

    validator = load_validator()
    nv = node_version()
    suites: list[dict] = [validate_manifest()]

    # Module level: fastest reliable contract checks reused from existing tools.
    suites.append(run_suite("docs-catalog", [sys.executable, "tools/docs_catalog.py", "--check"], timeout=120))
    if nv == "v24.24.0":
        suites.append(run_suite("api-ledger-static", ["node", "tools/node-compat/generate-api-ledger.cjs", "--check"],
                                timeout=120))
    else:
        suites.append({
            "name": "api-ledger-static",
            "status": "UNVERIFIED",
            "exit_code": None,
            "duration_ms": 0,
            "detail": f"generate-api-ledger.cjs --check requires pinned Node v24.24.0 (current: {nv or 'unavailable'})",
            "argv": ["node", "tools/node-compat/generate-api-ledger.cjs", "--check"],
        })

    report_summary = None
    reference_verdict = "NOT_RUN"
    if args.official_report:
        checks, reference_verdict, report_summary = assess_official(validator, args.official_report)
        suites.extend(checks)
    else:
        suites.append({
            "name": "official-report",
            "status": "SKIP",
            "exit_code": None,
            "duration_ms": 0,
            "detail": "not supplied; pass --official-report after running official-baseline.cjs against the pinned Node source checkout",
            "argv": ["internal", "validate-official-report"],
        })

    if args.level in ("regression", "acceptance"):
        suites.append(run_suite("python-node-unit",
                                [sys.executable, "-m", "unittest", "discover", "-s", "tools/tests", "-p", "test_node_*.py"],
                                timeout=300))
        syntax_ok = True
        syntax_detail = []
        for rel in ("official-baseline.cjs", "official-common.cjs", "build.cjs", "generate-api-ledger.cjs"):
            res = run_suite(f"js-syntax:{rel}", ["node", "--check", f"tools/node-compat/{rel}"], timeout=60)
            suites.append(res)
            if res["status"] != "PASS":
                syntax_ok = False
                syntax_detail.append(rel)
        if not syntax_ok:
            suites[-1]["detail"] = ("syntax failed: " + ", ".join(syntax_detail))[:400]

    if args.level == "acceptance":
        cargo = shutil.which("cargo") or str(Path.home() / ".cargo/bin/cargo")
        suites.append(run_suite(
            "cargo-node-tests",
            [cargo, "test", "--locked", "--features", "node-compat",
             "--manifest-path", "crates/cavetto-spidermonkey/Cargo.toml",
             "--lib", "--test", "node_async", "--test", "node_crypto", "--test", "node_fs",
             "--test", "node_p0", "--test", "node_server"],
            timeout=3600,
        ))
        if shutil.which("docker") is None:
            suites.append({
                "name": "linux-ci-workloads",
                "status": "UNVERIFIED",
                "exit_code": None,
                "duration_ms": 0,
                "detail": "docker unavailable on this host; run tools/node-compat/run-linux-ci.sh on a Linux CI runner",
                "argv": ["bash", "tools/node-compat/run-linux-ci.sh"],
            })
        else:
            with tempfile.TemporaryDirectory(prefix="cavetto-node-stage-a-") as tmp:
                suites.append(run_suite(
                    "linux-ci-workloads",
                    ["bash", "tools/node-compat/run-linux-ci.sh"],
                    env={"RUNNER_TEMP": tmp},
                    timeout=3600,
                ))

    tally = {status: sum(1 for s in suites if s["status"] == status) for status in ("PASS", "FAIL", "SKIP", "UNVERIFIED")}
    commit = git("rev-parse", "HEAD")
    tree = git("rev-parse", "HEAD^{tree}")
    envelope = {
        "schema": "cavetto.node-evidence.v2",
        "stage": "A",
        "scope": f"Stage A acceptance entry ({args.level}): cohort manifest, catalog/ledger checks, regression and optional Linux runtime evidence.",
        "version": {"commit": commit, "tree": tree, "runtime_commit": "unknown"},
        "environment": {
            "platform": sys.platform,
            "arch": platform.machine(),
            "runner": "local",
            "engine": "opt-in node-compat Core" if args.level == "acceptance" else "not invoked by static checks",
            "build": "local (" + args.level + ")",
        },
        "parameters": {
            "level": args.level,
            "commands": [{"name": s["name"], "argv": s.get("argv", [])} for s in suites],
            "node_version": nv or "unavailable",
            "official_report": args.official_report,
        },
        "results": {"pass": tally["PASS"], "fail": tally["FAIL"], "skip": tally["SKIP"],
                    "unverified": tally["UNVERIFIED"], "suites": suites},
        "independent_reference": {
            "kind": "official Node v24.24.0 test suite (separate reference verdicts per case)",
            "verdict": reference_verdict,
            "details": report_summary or {"note": "no official report supplied in this run"},
        },
        "performance": {"runs": [], "median": {}, "note": "performance is measured by the stage-specific scripts (e.g. run-r81-perf.py)"},
        "peak_resources": {"note": "captured by stage-specific runtime workloads; see referenced evidence"},
        "copy_accounting": {"measured": False, "copied_reads": None, "copied_bytes": None,
                            "note": "This entry does not import counters from runtime workloads."},
        "authorization_revocation": {"note": "not exercised by static levels; runtime stages record permission and revocation witnesses"},
        "gc_and_close": {"after_gc": {}, "after_close": {},
                         "note": "populated by runtime workloads; see stage-specific evidence"},
        "ci": {"run": None, "url": None, "jobs": [], "artifacts": [],
               "note": "local execution; attach CI run/job/artifact links when promoted"},
        "server_versions": {},
        "notes": [
            "SKIP/UNVERIFIED entries are never counted as PASS.",
            "Official Node reference verdicts and Cavetto Core verdicts stay separate fields.",
        ],
    }
    validator.validate_envelope(envelope)
    if not args.no_write:
        try:
            publish_evidence(args.output, envelope)
        except OSError as exc:
            print(f"FAIL evidence publication: {exc}", file=sys.stderr)
            return 1
        print(f"evidence written: {args.output}")
    # Keep stdout machine-readable. The no-write test entry has no evidence
    # file, so its caller would otherwise lose the name and cause of a failure.
    for suite in suites:
        if suite["status"] == "FAIL":
            detail = suite.get("detail") or f"exit code {suite.get('exit_code')}"
            print(f"FAIL {suite['name']} ({suite['duration_ms']} ms): {detail}", file=sys.stderr)
    print(json.dumps({"level": args.level, **tally}, ensure_ascii=False))
    return 1 if tally["FAIL"] else 0


if __name__ == "__main__":
    raise SystemExit(main())
