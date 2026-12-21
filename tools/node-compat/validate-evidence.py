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
import hashlib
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
    version2 = data.get("schema") == "cavetto.node-evidence.v2"
    _require(version2 or data.get("schema") == "cavetto.node-evidence.v1", "unknown Node evidence schema")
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
    if version2:
        _require(isinstance(copies.get("measured"), bool), "copy_accounting.measured must be boolean")
    for key in ("copied_reads", "copied_bytes"):
        if version2 and not copies["measured"]:
            _require(key in copies and copies[key] is None, f"unmeasured copy_accounting.{key} must be null")
        else:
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


# The last checked-in 142-case run is an immutable regression floor. Read the
# named pairs from it rather than reproducing another list of supported cases.
FLOOR = ROOT / "docs" / "evidence" / "node-official-baseline-v24.24.0.json"
FLOOR_SHA256 = "277c348bf9aa3d12c2b2ea97727779c577700b266e14a032c16c48927a44eec2"
NODE_VERDICTS = {"PASS", "FAIL", "TIMEOUT", "SKIP", "REFERENCE_FLAG_UNSUPPORTED"}
CORE_VERDICTS = {"PASS", "FAIL", "TIMEOUT", "SKIP", "HARNESS_UNSUPPORTED", "BUNDLE_UNSUPPORTED", "FAIL_RESOURCE"}


def _case_set(value: object, name: str) -> set[str]:
    _require(isinstance(value, list) and value and all(_nonempty_str(v) for v in value),
             f"{name} must be a non-empty list of filenames")
    _require(len(set(value)) == len(value), f"{name} contains duplicates")
    return set(value)


def _check_selection(report: dict, manifest: dict, actual: dict, *, current: bool) -> None:
    _require(report.get("node_source") == manifest["node_source_commit"],
             "report node_source differs from pinned official-cohorts.json commit")
    _require(report.get("node_version") == "v" + manifest["reference_node_version"],
             "report node_version differs from the pinned reference")
    declared = dict(manifest["cohorts"])
    embedded = report.get("cohorts_manifest")
    if not current and "r82" not in actual and not report.get("r82_selected"):
        # Preserve 128-case artifacts for historical analysis, never a current gate.
        declared.pop("r82", None)
    _require(actual.keys() == declared.keys(), "unexpected or missing official cohorts")
    counts = {}
    for key, spec in declared.items():
        planned = _case_set(spec["selection"], f"manifest.{key}")
        _require(actual[key] == planned, f"cohort {key}: cases differ from frozen selection")
        _require(len(planned) == spec["denominator"], f"cohort {key}: invalid fixed denominator")
        counts[key] = len(planned)
        field = key + "_selected"
        if current or field in report:
            _require(_case_set(report.get(field), field) == planned, f"{field} differs from frozen selection")
    if current or embedded is not None:
        _require(isinstance(embedded, dict) and embedded.get("denominators") == counts
                 and embedded.get("total_denominator") == sum(counts.values()),
                 "embedded official cohort counts differ from frozen selection")
    if current:
        _require(sum(counts.values()) == manifest["total_denominator"], "wrong current sample size")


def validate_official_report(report: dict, manifest: dict | None = None, *, current: bool = False) -> dict:
    """Recount independent verdicts and exact membership, ignoring supplied aggregate scores."""
    _require(isinstance(report, dict), "official report must be a JSON object")
    selected = _case_set(report.get("selected"), "report.selected")
    rows = report.get("results")
    _require(isinstance(rows, list) and all(isinstance(row, dict) for row in rows),
             "report.results must be a list of objects")
    _require(_case_set([row.get("name") for row in rows], "report.results") == selected,
             "report.results cases must match report.selected exactly")

    node_counts: dict[str, int] = {}
    core_counts: dict[str, int] = {}
    by_cohort: dict[str, dict[str, int]] = {}
    actual: dict[str, set[str]] = {}
    for row in rows:
        name, key = row["name"], row.get("cohort")
        _require(_nonempty_str(key), f"{name}: missing cohort label")
        actual.setdefault(key, set()).add(name)
        for engine, allowed, counts in (("node", NODE_VERDICTS, node_counts), ("core", CORE_VERDICTS, core_counts)):
            item = row.get(engine)
            verdict = item.get("verdict") if isinstance(item, dict) else None
            _require(_nonempty_str(verdict) and verdict in allowed, f"{name}: invalid {engine}.verdict")
            counts[verdict] = counts.get(verdict, 0) + 1
        node_pass = row["node"]["verdict"] == "PASS"
        core_pass = row["core"]["verdict"] == "PASS"
        if core_pass and current:
            core, result = row["core"], row["core"].get("result")
            _require(_nonneg_int(core.get("status")) and core["status"] == 0
                     and isinstance(result, dict) and result.get("verdict") == result.get("status") == "PASS",
                     f"{name}: Core PASS lacks a successful process and harness result")
        bucket = by_cohort.setdefault(key, {"total": 0, "node_pass": 0, "core_pass": 0, "paired_pass": 0})
        bucket["total"] += 1
        bucket["node_pass"] += int(node_pass)
        bucket["core_pass"] += int(core_pass)
        bucket["paired_pass"] += int(node_pass and core_pass)
    if manifest is not None:
        _check_selection(report, manifest, actual, current=current)
    return {"sample": len(rows), "node_counts": node_counts, "core_counts": core_counts, "by_cohort": by_cohort}


def _sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(65536), b""):
            digest.update(chunk)
    return digest.hexdigest()


def assess_current_report(path: Path, *, runtime: Path | None = None) -> dict:
    """Gate new executions against the fixed working pairs, never a moving pass count."""
    manifest = json.loads(MANIFEST.read_bytes())
    raw = path.read_bytes()
    report = json.loads(raw)
    summary = validate_official_report(report, manifest, current=True)
    inputs = report.get("input_sha256")
    files = {name: MANIFEST.with_name(name)
             for name in ("official-cohorts.json", "official-common.cjs", "official-baseline.cjs")}
    files["node_async"] = runtime
    files["bootstrap.js"] = MANIFEST.parent / "dist/bootstrap.js" if runtime else None
    for key, source in files.items():
        value = inputs.get(key) if isinstance(inputs, dict) else None
        _require(isinstance(value, str) and bool(re.fullmatch("[0-9a-f]{64}", value)), f"missing input digest: {key}")
        if source is not None:
            _require(_sha256(source) == value, f"changed official input: {key}")

    previous = FLOOR.read_text(encoding="utf-8").encode()
    _require(hashlib.sha256(previous).hexdigest() == FLOOR_SHA256, "official regression floor changed")
    floor = json.loads(previous)
    validate_official_report(floor, manifest, current=True)
    required = {row["name"] for row in floor["results"] if row["node"]["verdict"] == row["core"]["verdict"] == "PASS"}
    cases = {row["name"]: row for row in report["results"]}
    paired = {name for name, row in cases.items() if row["node"]["verdict"] == row["core"]["verdict"] == "PASS"}
    node_lost = {name: cases[name]["node"]["verdict"] for name in sorted(required)
                 if cases[name]["node"]["verdict"] != "PASS"}
    core_lost = {name: cases[name]["core"]["verdict"] for name in sorted(required)
                 if cases[name]["core"]["verdict"] != "PASS"}
    baseline = summary["by_cohort"]["baseline"]
    # Same 80% reference health requirement as official-baseline.cjs. Missing
    # controls for a previously paired test also prevent confirming that pair.
    healthy = baseline["node_pass"] * 5 >= baseline["total"] * 4
    summary.update(
        report_sha256=hashlib.sha256(raw).hexdigest(), input_sha256=inputs,
        floor_sha256=FLOOR_SHA256, required=len(required), confirmed=len(required & paired),
        reference_healthy=healthy, missing_controls=node_lost, core_regressions=core_lost,
        new_pairs=sorted(paired - required), unresolved=len(cases) - len(paired),
    )
    return summary


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("evidence", nargs="?", help="evidence envelope JSON path")
    parser.add_argument("--official-report", help="official-baseline report.json path")
    parser.add_argument("--manifest", default=str(MANIFEST))
    parser.add_argument("--check-current", action="store_true", help="require current inputs and all retained pairs")
    parser.add_argument("--runtime", type=Path, help="recheck node_async and local bootstrap bytes with --check-current")
    args = parser.parse_args()
    if args.runtime and not args.check_current:
        parser.error("--runtime requires --check-current")
    if args.check_current and (not args.official_report or Path(args.manifest) != MANIFEST):
        parser.error("--check-current needs --official-report and the checked-in manifest")
    if not args.evidence and not args.official_report:
        parser.error("provide an evidence path or --official-report")
    try:
        if args.evidence:
            validate_envelope(json.loads(Path(args.evidence).read_text(encoding="utf-8")))
            print(f"OK: evidence envelope valid: {args.evidence}")
        if args.check_current:
            summary = assess_current_report(Path(args.official_report), runtime=args.runtime)
            print(json.dumps(summary, ensure_ascii=False))
            return int(not summary["reference_healthy"] or bool(summary["missing_controls"] or summary["core_regressions"]))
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
