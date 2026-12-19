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


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--level", choices=["module", "regression", "acceptance"], default="module")
    parser.add_argument("--output", default=str(ROOT / "docs" / "evidence" / "node-stage-a-local.json"))
    parser.add_argument("--official-report", help="official-baseline report.json to validate and record")
    parser.add_argument("--no-write", action="store_true")
    args = parser.parse_args()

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
        started = time.time()
        try:
            manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))
            report = json.loads(Path(args.official_report).read_text(encoding="utf-8"))
            report_summary = validator.validate_official_report(report, manifest)
            baseline = report_summary["by_cohort"].get("baseline", {})
            # Match the 80% reference health gate used by official-baseline.cjs.
            healthy = bool(baseline.get("total", 0)) and baseline["node_pass"] >= (baseline["total"] * 4 + 4) // 5
            reference_verdict = "HEALTHY" if healthy else "UNHEALTHY"
            suites.append({
                "name": "official-report",
                "status": "PASS" if healthy else "FAIL",
                "exit_code": 0 if healthy else 1,
                "duration_ms": int((time.time() - started) * 1000),
                "detail": f"{report_summary['sample']} cases; baseline node pass {baseline.get('node_pass', 0)}/{baseline.get('total', 0)}",
                "argv": ["internal", "validate-official-report", args.official_report],
            })
        except Exception as exc:  # noqa: BLE001
            suites.append({
                "name": "official-report",
                "status": "FAIL",
                "exit_code": 1,
                "duration_ms": int((time.time() - started) * 1000),
                "detail": f"invalid official report: {exc}"[:400],
                "argv": ["internal", "validate-official-report", args.official_report],
            })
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
        "schema": "cavetto.node-evidence.v1",
        "stage": "A",
        "scope": f"Stage A acceptance entry ({args.level}): cohort manifest, catalog/ledger checks, regression and optional Linux runtime evidence.",
        "version": {"commit": commit, "tree": tree, "runtime_commit": commit},
        "environment": {
            "platform": sys.platform,
            "arch": platform.machine(),
            "runner": "local",
            "engine": "SpiderMonkey 153.9.0 (opt-in node-compat Core)",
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
        "copy_accounting": {"copied_reads": 0, "copied_bytes": 0,
                            "note": "no runtime workload in static levels; runtime stages report cargo/JS atomic counters"},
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
    if not args.no_write:
        out = Path(args.output)
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(json.dumps(envelope, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        validator.validate_envelope(envelope)
        print(f"evidence written: {out}")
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