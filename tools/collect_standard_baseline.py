#!/usr/bin/env python3
"""Unified 6-Platform Solid 2.0 + UIKit Standard Baseline Collector & Gate."""

from __future__ import annotations

import argparse
import datetime as dt
import json
import subprocess
import sys
import tempfile
from pathlib import Path

SUITE_SCHEMA = "cavetto-standard-suite/v1"
PARITY_SCHEMA = "cavetto-ts-contract-parity/v1"
BASELINE_SCHEMA = "cavetto-standard-baseline/v1"
VALID_DB5 = {
    "native_sqlite_wal",
    "web_opfs_worker",
    "web_volatile_memory",
    "mobile_sandbox_sqlite",
}


def cell_key(cell: dict) -> str:
    extra = ":volatile" if cell.get("coop_coep") is False else ""
    return f"{cell['platform']}:{cell['arch']}:{cell['framework']}:{cell.get('mode', 'full')}{extra}"


def validate_suite_cell(cell: dict, path: Path) -> None:
    if not isinstance(cell, dict):
        raise ValueError(f"{path}: suite cell must be a JSON object")
    if cell.get("schema") != SUITE_SCHEMA:
        raise ValueError(f"{path}: expected schema {SUITE_SCHEMA!r}, got {cell.get('schema')!r}")
    if cell.get("status") == "unsupported":
        # A browser that cannot satisfy the Web Preview prerequisites records why,
        # and is skipped here instead of being compared as a passing cell.
        if not isinstance(cell.get("unsupported_reason"), str) or not cell["unsupported_reason"]:
            raise ValueError(f"{path}: unsupported cell needs unsupported_reason")
        if cell.get("first_frame_ms") is not None:
            raise ValueError(f"{path}: unsupported cell must not report first_frame_ms")
        return
    if cell.get("t4_gpu_present_latency_ms") is not None:
        raise ValueError(f"{path}: t4_gpu_present_latency_ms must stay strictly null")
    hb = cell.get("host_benchmark")
    if isinstance(hb, dict):
        if hb.get("t4_gpu_present_latency_ms") is not None:
            raise ValueError(f"{path}: host_benchmark.t4_gpu_present_latency_ms must stay strictly null")
        if hb.get("dropped_or_overwritten", 0) != 0:
            raise ValueError(f"{path}: dropped_or_overwritten must be 0, got {hb.get('dropped_or_overwritten')!r}")
    for req_key in ("platform", "arch", "backend", "framework"):
        val = cell.get(req_key)
        if not isinstance(val, str) or not val.strip():
            raise ValueError(f"{path}: missing required string field {req_key!r}")
    for opt_key in ("first_frame_ms", "browser_tree_rss_kib", "ua_memory_bytes"):
        val = cell.get(opt_key)
        if val is None:
            continue
        if isinstance(val, bool) or not isinstance(val, (int, float)) or val <= 0:
            raise ValueError(f"{path}: {opt_key} must be a positive number when present, got {val!r}")
    smoke = cell.get("os_smoke")
    if isinstance(smoke, dict):
        for opt_key in ("first_frame_ms", "browser_tree_rss_kib", "ua_memory_bytes"):
            val = smoke.get(opt_key)
            if val is None:
                continue
            if isinstance(val, bool) or not isinstance(val, (int, float)) or val <= 0:
                raise ValueError(f"{path}: os_smoke.{opt_key} must be a positive number, got {val!r}")
    if cell.get("mode", "full") == "full":
        if cell.get("db5_backend") not in VALID_DB5:
            raise ValueError(f"{path}: invalid db5_backend {cell.get('db5_backend')!r}")


def validate_parity_doc(doc: dict, path: Path) -> None:
    if not isinstance(doc, dict) or doc.get("schema") != PARITY_SCHEMA:
        raise ValueError(f"{path}: expected parity schema {PARITY_SCHEMA!r}")
    if doc.get("t4_gpu_present_latency_ms") is not None:
        raise ValueError(f"{path}: parity t4_gpu_present_latency_ms must stay null")
    if doc.get("uikit_components") != 81:
        raise ValueError(f"{path}: expected 81 UIKit components, got {doc.get('uikit_components')!r}")
    if "solid" not in set(doc.get("frameworks") or []):
        raise ValueError(f"{path}: parity must cover solid")


def compare_against_baseline(
    cells: list[dict],
    baseline: dict,
    warn_only_latency: bool = False,
) -> tuple[list[str], list[str]]:
    base_by_key = {cell_key(c): c for c in baseline.get("cells", [])}
    violations: list[str] = []
    warnings: list[str] = []

    for c in cells:
        k = cell_key(c)
        prev = base_by_key.get(k)
        if not prev:
            continue

        cur_hb = c.get("host_benchmark") or {}
        prev_hb = prev.get("host_benchmark") or {}
        cur_ops = cur_hb.get("matched_op_count")
        prev_ops = prev_hb.get("matched_op_count")
        if isinstance(cur_ops, (int, float)) and isinstance(prev_ops, (int, float)) and prev_ops > 0:
            if cur_ops > prev_ops * 1.05:
                violations.append(f"{k}: matched_op_count inflated {prev_ops} -> {cur_ops} (> +5%)")

        for metric, floor_us in (("p50_us", 20_000), ("p95_us", 20_000)):
            cur_v = cur_hb.get(metric)
            prev_v = prev_hb.get(metric)
            if isinstance(cur_v, (int, float)) and isinstance(prev_v, (int, float)) and prev_v > 0:
                if cur_v > max(prev_v * 2.0, prev_v + floor_us):
                    msg = f"{k}: host_benchmark.{metric} regressed {prev_v}us -> {cur_v}us (> 2.0x)"
                    if warn_only_latency:
                        warnings.append(msg)
                    else:
                        violations.append(msg)
                elif cur_v > max(prev_v * 1.2, prev_v + 2_000):
                    pct = round((cur_v - prev_v) * 100.0 / prev_v, 1)
                    warnings.append(f"{k}: host_benchmark.{metric} +{pct}% ({prev_v}us -> {cur_v}us)")

        cur_rtt = (c.get("sdk_action_rtt_us") or {}).get("p50_us")
        prev_rtt = (prev.get("sdk_action_rtt_us") or {}).get("p50_us")
        if isinstance(cur_rtt, (int, float)) and isinstance(prev_rtt, (int, float)) and prev_rtt > 0:
            if cur_rtt > max(prev_rtt * 2.5, prev_rtt + 200_000):
                msg = f"{k}: sdk_action_rtt_us.p50_us regressed {prev_rtt}us -> {cur_rtt}us (> 2.5x/+200ms)"
                if warn_only_latency:
                    warnings.append(msg)
                else:
                    violations.append(msg)
            elif cur_rtt > max(prev_rtt * 1.25, prev_rtt + 10_000):
                pct = round((cur_rtt - prev_rtt) * 100.0 / prev_rtt, 1)
                warnings.append(f"{k}: sdk_action_rtt_us.p50_us +{pct}% ({prev_rtt}us -> {cur_rtt}us)")

    return violations, warnings


def render_markdown(report: dict) -> str:
    lines = [
        "# Cavetto — Unified 6-Platform Solid 2.0 Standard Baseline",
        "",
        f"- **Schema**: `{report['schema']}`",
        f"- **Commit SHA**: `{report['commit_sha']}`",
        f"- **CI Run ID**: `{report['ci_run_id']}`",
        f"- **Generated (UTC)**: `{report['generated_at_utc']}`",
        f"- **T4 Hardware Present Metric**: `null` (honest boundary; never fabricated)",
        "",
        "> Replaces the retired legacy `BenchView` + `click.js` + `gpui-pre 0.3.6` dual-framework benchmark matrix (`Run 46936065076`). All rows below execute on real `cavetto-gpui-host-renderer` (`Zed v1.30.2`, including `crates/cavetto-gpui-android-backend`) driven by `tests/ts/run-runtime-suite.ts` + thin OS input Smoke launchers.",
        "",
    ]

    parity = report.get("parity")
    if isinstance(parity, dict):
        lines += [
            "## L3 TypeScript Contract & Solid 2.0 Reactive Microbench (Node VM)",
            "",
            "| Framework | UIKit Exports | Demo Flow (ms) | Natural Mutations | Matched Step P50 (µs) | T4 |",
            "|---|---:|---:|---:|---:|---|",
        ]
        for fw in (parity.get("frameworks") or ["solid"]):
            demo_ms = (parity.get("demo_conformance", {}).get(fw) or {}).get("flow_ms", "-")
            rw = parity.get("reactive_workload", {}).get(fw) or {}
            muts = rw.get("mutations", "-")
            p50 = (rw.get("matched_step_latency") or {}).get("p50_us", "-")
            lines.append(f"| `{fw}` | 81/81 | {demo_ms} | {muts} | {p50} | `null` |")
        lines.append("")

    lines += [
        "## L4–L6 Six-Platform Live Host Results",
        "",
        "| Platform | Arch | Backend | Framework | Mode | First Frame (ms) | Action RTT P50 (µs) | Host Bench `T0→T3` P50 / P95 (µs) | 20×/N× Replay Total (ms) | DB5 Backend |",
        "|---|---|---|---|---|---:|---:|---:|---:|---|",
    ]
    for c in sorted(report["cells"], key=cell_key):
        ff = c.get("first_frame_ms")
        ff_s = "-" if ff is None else str(ff)
        rtt = (c.get("sdk_action_rtt_us") or {}).get("p50_us") or "-"
        hb = c.get("host_benchmark") or {}
        if "p50_us" in hb:
            hb_s = f"{hb['p50_us']} / {hb.get('p95_us', '-')}"
        else:
            hb_s = hb.get("mode", "-")
        rep = c.get("scenario_replay")
        rep_s = f"{rep['replays']}× / {rep['total_ms']}" if isinstance(rep, dict) else "-"
        lines.append(
            f"| {c['platform']} | `{c['arch']}` | `{c['backend']}` | `{c['framework']}` | `{c.get('mode', 'full')}` | {ff_s} | {rtt} | {hb_s} | {rep_s} | `{c.get('db5_backend', '-')}` |"
        )

    warnings = report.get("warnings") or []
    violations = report.get("violations") or []
    lines += ["", "## Regression Gate Summary", ""]
    lines.append(f"- **Hard Violations**: `{len(violations)}`")
    lines.append(f"- **Soft VM Jitter Warnings**: `{len(warnings)}`")
    for w in warnings:
        lines.append(f"  - WARN: {w}")
    for v in violations:
        lines.append(f"  - FAIL: {v}")
    lines.append("")
    return "\n".join(lines)


def collect(
    suite_dir: Path,
    parity_json: Path | None,
    baseline_path: Path | None,
    expected_platforms: list[str],
    commit_sha: str,
    ci_run_id: str,
    warn_only_latency: bool = False,
) -> dict:
    json_files = sorted(suite_dir.rglob("*.json"))
    cells: list[dict] = []
    seen: set[str] = set()
    parity_doc: dict | None = None

    for p in json_files:
        doc = json.loads(p.read_text(encoding="utf-8"))
        schema = doc.get("schema")
        if schema == PARITY_SCHEMA:
            validate_parity_doc(doc, p)
            parity_doc = doc
            continue
        if schema != SUITE_SCHEMA:
            continue
        validate_suite_cell(doc, p)
        k = cell_key(doc)
        if k in seen:
            raise ValueError(f"Duplicate cell key {k!r} in {p}")
        seen.add(k)
        cells.append(doc)

    if parity_json is not None and parity_json.is_file():
        parity_doc = json.loads(parity_json.read_text(encoding="utf-8"))
        validate_parity_doc(parity_doc, parity_json)

    if not cells:
        raise ValueError(f"No {SUITE_SCHEMA} result JSONs found under {suite_dir}")

    if expected_platforms:
        by_plat: dict[str, set[str]] = {}
        for c in cells:
            by_plat.setdefault(c["platform"], set()).add(c["framework"])
        required_fws = {"solid", "uikit"}
        for plat in expected_platforms:
            got = by_plat.get(plat, set())
            missing = sorted(required_fws - got)
            if missing:
                raise ValueError(f"Platform {plat!r} missing required frameworks: {missing}")

    violations: list[str] = []
    warnings: list[str] = []
    if baseline_path and baseline_path.is_file():
        baseline = json.loads(baseline_path.read_text(encoding="utf-8"))
        violations, warnings = compare_against_baseline(cells, baseline, warn_only_latency=warn_only_latency)

    return {
        "schema": BASELINE_SCHEMA,
        "commit_sha": commit_sha,
        "ci_run_id": ci_run_id,
        "generated_at_utc": dt.datetime.now(dt.timezone.utc).isoformat(),
        "parity": parity_doc,
        "cells": cells,
        "warnings": warnings,
        "violations": violations,
        "t4_gpu_present_latency_ms": None,
    }


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--suite-dir", default="results/standard-suite")
    ap.add_argument("--parity-json", default=None)
    ap.add_argument("--baseline", default="benchmarks/results/standard-baseline.json")
    ap.add_argument("--no-baseline-check", action="store_true")
    ap.add_argument("--warn-only-latency", action="store_true", help="Emit latency regressions as warnings instead of hard failures")
    ap.add_argument("--expected-platforms", default="")
    ap.add_argument("--commit-sha", default="local-dev")
    ap.add_argument("--ci-run-id", default="local")
    ap.add_argument("--out-json", default="results/standard-acceptance-report.json")
    ap.add_argument("--out-md", default="results/standard-acceptance-report.md")
    ap.add_argument("--write-baseline", action="store_true")
    ap.add_argument("--from-gh-run", default=None, help="Download standard suite artifacts from a GitHub Actions run ID")
    args = ap.parse_args()

    tmp_cleanup = None
    suite_dir = Path(args.suite_dir)
    parity_json = Path(args.parity_json) if args.parity_json else None
    commit_sha = args.commit_sha
    ci_run_id = args.ci_run_id

    try:
        if args.from_gh_run:
            tmp_dir = Path(tempfile.mkdtemp(prefix="cavetto-gh-baseline-"))
            tmp_cleanup = tmp_dir
            subprocess.check_call(
                ["gh", "run", "download", args.from_gh_run, "-D", str(tmp_dir)]
            )
            run_meta = json.loads(
                subprocess.check_output(
                    ["gh", "run", "view", args.from_gh_run, "--json", "headSha,databaseId"],
                    text=True,
                )
            )
            commit_sha = run_meta.get("headSha", commit_sha)
            ci_run_id = str(run_meta.get("databaseId", args.from_gh_run))
            suite_dir = tmp_dir

        expected_plats = [p.strip() for p in args.expected_platforms.split(",") if p.strip()]
        baseline_path = None if (args.no_baseline_check or args.write_baseline) else Path(args.baseline)

        report = collect(
            suite_dir,
            parity_json,
            baseline_path,
            expected_plats,
            commit_sha,
            ci_run_id,
            warn_only_latency=args.warn_only_latency,
        )
        md = render_markdown(report)

        out_json = Path(args.out_json)
        out_json.parent.mkdir(parents=True, exist_ok=True)
        out_json.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")

        out_md = Path(args.out_md)
        out_md.parent.mkdir(parents=True, exist_ok=True)
        out_md.write_text(md, encoding="utf-8")

        if args.write_baseline:
            b_json = Path(args.baseline)
            b_json.parent.mkdir(parents=True, exist_ok=True)
            b_json.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
            (b_json.parent / "README.md").write_text(md, encoding="utf-8")
            print(f"WROTE_STANDARD_BASELINE:{b_json} ({len(report['cells'])} cells)")

        print(f"STANDARD_BASELINE_COLLECTED:cells={len(report['cells'])}:warnings={len(report['warnings'])}:violations={len(report['violations'])}")
        if report["warnings"]:
            for w in report["warnings"]:
                print(f"::warning::{w}")
        if report["violations"]:
            for v in report["violations"]:
                print(f"::error::{v}", file=sys.stderr)
            return 1
        return 0
    finally:
        if tmp_cleanup is not None:
            import shutil
            shutil.rmtree(tmp_cleanup, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
