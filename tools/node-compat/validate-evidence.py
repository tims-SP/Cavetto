#!/usr/bin/env python3
"""Validate unified Node compatibility evidence envelopes and official reports (plan A03/A08).

Usage:
    python3 tools/node-compat/validate-evidence.py docs/evidence/node-stage-a-local.json
    python3 tools/node-compat/validate-evidence.py --official-report results/node-compat/official/report.json

The validator is intentionally dependency-free so it can run in CI and locally.
It never treats SKIP/UNVERIFIED as PASS and checks that the official Node
reference verdict and the Cavetto Core verdict remain separate fields.
"""
from __future__ import annotations

import argparse
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
MANIFEST = ROOT / "tools" / "node-compat" / "official-cohorts.json"
STATUSES = {"PASS", "FAIL", "SKIP", "UNVERIFIED"}
REFERENCE_VERDICTS = {"HEALTHY", "UNHEALTHY", "NOT_RUN"}
COMMIT_RE = re.compile(r"^(?:[0-9a-f]{40}|unknown)$")


class ValidationError(Exception):
    pass


def _require(cond: bool, message: str) -> None:
    if not cond:
        raise ValidationError(message)


def _nonempty_str(value: object) -> bool:
    return isinstance(value, str) and bool(value.strip())


def _nonneg_int(value: object) -> bool:
    return isinstance(value, int) and not isinstance(value, bool) and value >= 0


def validate_envelope(data: dict) -> None:
    _require(isinstance(data, dict), "evidence must be a JSON object")
    _require(data.get("schema") == "cavetto.node-evidence.v1", "schema must be cavetto.node-evidence.v1")
    _require(_nonempty_str(data.get("stage")), "stage must be a non-empty string")
    _require(_nonempty_str(data.get("scope")), "scope must be a non-empty string")

    version = data.get("version")
    _require(isinstance(version, dict), "version section is required")
    for key in ("commit", "tree", "runtime_commit"):
        value = version.get(key)
        _require(isinstance(value, str) and COMMIT_RE.match(value), f"version.{key} must be a 40-hex commit or 'unknown'")

    env = data.get("environment")
    _require(isinstance(env, dict), "environment section is required")
    for key in ("platform", "arch", "runner", "engine", "build"):
        _require(_nonempty_str(env.get(key)), f"environment.{key} must be a non-empty string")

    params = data.get("parameters")
    _require(isinstance(params, dict), "parameters section is required")
    _require(_nonempty_str(params.get("level")), "parameters.level must be a non-empty string")
    _require(isinstance(params.get("commands"), list), "parameters.commands must be a list")
    for command in params["commands"]:
        _require(isinstance(command, dict) and _nonempty_str(command.get("name")) and isinstance(command.get("argv"), list),
                 "each parameters.commands entry needs name and argv")

    results = data.get("results")
    _require(isinstance(results, dict), "results section is required")
    suites = results.get("suites")
    _require(isinstance(suites, list) and len(suites) > 0, "results.suites must be a non-empty list")
    tally = {status: 0 for status in STATUSES}
    for suite in suites:
        _require(isinstance(suite, dict), "each results.suites entry must be an object")
        _require(_nonempty_str(suite.get("name")), "suite.name must be a non-empty string")
        status = suite.get("status")
        _require(status in STATUSES, f"suite {suite.get('name')}: invalid status {status!r}")
        tally[status] += 1
    for key in ("pass", "fail", "skip", "unverified"):
        _require(_nonneg_int(results.get(key)), f"results.{key} must be a non-negative integer")
    _require(results["pass"] == tally["PASS"], "results.pass must equal the number of PASS suites")
    _require(results["fail"] == tally["FAIL"], "results.fail must equal the number of FAIL suites")
    _require(results["skip"] == tally["SKIP"], "results.skip must equal the number of SKIP suites")
    _require(results["unverified"] == tally["UNVERIFIED"], "results.unverified must equal the number of UNVERIFIED suites")

    ref = data.get("independent_reference")
    _require(isinstance(ref, dict), "independent_reference section is required")
    _require(_nonempty_str(ref.get("kind")), "independent_reference.kind must be a non-empty string")
    _require(ref.get("verdict") in REFERENCE_VERDICTS, "independent_reference.verdict must be HEALTHY/UNHEALTHY/NOT_RUN")
    _require(isinstance(ref.get("details"), dict), "independent_reference.details must be an object")

    perf = data.get("performance")
    _require(isinstance(perf, dict) and isinstance(perf.get("runs"), list) and isinstance(perf.get("median"), dict),
             "performance requires runs (list) and median (object)")

    _require(isinstance(data.get("peak_resources"), dict), "peak_resources must be an object")

    copies = data.get("copy_accounting")
    _require(isinstance(copies, dict), "copy_accounting must be an object")
    for key in ("copied_reads", "copied_bytes"):
        _require(_nonneg_int(copies.get(key)), f"copy_accounting.{key} must be a non-negative integer")

    _require(isinstance(data.get("authorization_revocation"), dict), "authorization_revocation must be an object")

    gc = data.get("gc_and_close")
    _require(isinstance(gc, dict) and isinstance(gc.get("after_gc"), dict) and isinstance(gc.get("after_close"), dict),
             "gc_and_close requires after_gc and after_close objects")

    ci = data.get("ci")
    _require(isinstance(ci, dict), "ci section is required")
    for key in ("run", "url", "jobs", "artifacts"):
        _require(key in ci, f"ci.{key} is required (may be null/empty for local evidence)")
    _require(isinstance(ci["jobs"], list) and isinstance(ci["artifacts"], list), "ci.jobs and ci.artifacts must be lists")


def validate_official_report(report: dict, manifest: dict | None = None) -> dict:
    """Validate that Node reference and Core verdicts are independent and complete."""
    _require(isinstance(report, dict), "official report must be a JSON object")
    selected = report.get("selected")
    rows = report.get("results")
    _require(isinstance(selected, list) and len(selected) > 0, "report.selected must be a non-empty list")
    _require(isinstance(rows, list) and len(rows) > 0, "report.results must be a non-empty list")
    _require(len(set(selected)) == len(selected), "report.selected contains duplicates")
    row_names = [row.get("name") for row in rows]
    _require(len(set(row_names)) == len(row_names), "report.results contains duplicate cases")
    _require(set(row_names) == set(selected), "report.results cases must match report.selected exactly")

    node_counts: dict[str, int] = {}
    core_counts: dict[str, int] = {}
    for row in rows:
        node = row.get("node")
        core = row.get("core")
        _require(isinstance(node, dict) and _nonempty_str(node.get("verdict")), f"{row.get('name')}: missing node.verdict")
        _require(isinstance(core, dict) and _nonempty_str(core.get("verdict")), f"{row.get('name')}: missing core.verdict")
        _require("verdict" in core and "verdict" in node, f"{row.get('name')}: verdicts must be separate fields")
        node_counts[node["verdict"]] = node_counts.get(node["verdict"], 0) + 1
        core_counts[core["verdict"]] = core_counts.get(core["verdict"], 0) + 1
        _require(row.get("cohort"), f"{row.get('name')}: missing cohort label")

    by_cohort: dict[str, dict[str, int]] = {}
    for row in rows:
        cohort = row["cohort"]
        bucket = by_cohort.setdefault(cohort, {"total": 0, "node_pass": 0, "core_pass": 0})
        bucket["total"] += 1
        bucket["node_pass"] += int(row["node"]["verdict"] == "PASS")
        bucket["core_pass"] += int(row["core"]["verdict"] == "PASS")

    if manifest is not None:
        declared = manifest["cohorts"]
        embedded = report.get("cohorts_manifest")
        for key, spec in declared.items():
            if key == "r82" and not report.get("r82_selected") and "r82" not in by_cohort:
                # Historical evidence predates the predeclared R8.2 cohort; it stays valid for its own denominators.
                continue
            _require(by_cohort.get(key, {}).get("total") == spec["denominator"],
                     f"cohort {key}: report total does not match fixed denominator {spec['denominator']}")
            if embedded and embedded.get("denominators", {}).get(key) is not None:
                _require(embedded["denominators"][key] == spec["denominator"],
                         f"cohort {key}: embedded denominator differs from official-cohorts.json")
        _require(report.get("node_source") == manifest["node_source_commit"],
                 "report node_source differs from pinned official-cohorts.json commit")
    return {
        "sample": len(rows),
        "node_counts": node_counts,
        "core_counts": core_counts,
        "by_cohort": by_cohort,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("evidence", nargs="?", help="evidence envelope JSON path")
    parser.add_argument("--official-report", help="official-baseline report.json path")
    parser.add_argument("--manifest", default=str(MANIFEST))
    args = parser.parse_args()
    if not args.evidence and not args.official_report:
        parser.error("provide an evidence path or --official-report")
    try:
        if args.evidence:
            validate_envelope(json.loads(Path(args.evidence).read_text(encoding="utf-8")))
            print(f"OK: evidence envelope valid: {args.evidence}")
        if args.official_report:
            manifest = json.loads(Path(args.manifest).read_text(encoding="utf-8"))
            summary = validate_official_report(json.loads(Path(args.official_report).read_text(encoding="utf-8")), manifest)
            print("OK: official report valid: " + json.dumps(summary, ensure_ascii=False))
    except (ValidationError, OSError, json.JSONDecodeError) as exc:
        print(f"INVALID: {exc}")
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())