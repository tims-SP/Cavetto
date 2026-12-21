#!/usr/bin/env python3
"""Collect, validate, gate, and report the 6-platform Solid 2.0 standalone Release package benchmark baseline."""

import argparse
import datetime
import json
import subprocess
import sys
import tempfile
from pathlib import Path

if __package__:
    from .bench.benchmark_evidence import (
        BASELINE_SCHEMA, BROWSER_SCHEMA, EXPECTED_FRAMEWORKS, EXPECTED_PLATFORMS,
        ITERATIONS, source_identity, validate_cell,
    )
else:
    from bench.benchmark_evidence import (
        BASELINE_SCHEMA, BROWSER_SCHEMA, EXPECTED_FRAMEWORKS, EXPECTED_PLATFORMS,
        ITERATIONS, source_identity, validate_cell,
    )

REQUIRED_CASE_IDS = tuple(ITERATIONS)


def cell_key(cell: dict) -> str:
    return f"{cell['os']}:{cell['framework']}"


def _index(candidates, expected_platforms, source=None) -> dict[str, dict]:
    if (not expected_platforms or len(set(expected_platforms)) != len(expected_platforms)
            or set(expected_platforms) - set(EXPECTED_PLATFORMS)):
        raise ValueError(f"Unknown or duplicate platforms: {expected_platforms}")
    by_key = {}
    digests = set()
    for cell, path in candidates:
        validate_cell(cell, path)
        actual = (cell["commit_sha"], cell["ci_run_id"])
        if source is None:
            source = actual
        if source != actual:
            raise ValueError(f"{path}: source {actual} differs from expected {source}")
        digests.add(cell["bundle_sha256"])
        key = cell_key(cell)
        if key in by_key:
            raise ValueError(f"Duplicate benchmark cell key {key}: {path}")
        by_key[key] = cell
    if len(digests) > 1:
        raise ValueError("Package results used different Solid workloads")
    expected = {f"{p}:{fw}" for p in expected_platforms for fw in EXPECTED_FRAMEWORKS}
    if set(by_key) != expected:
        raise ValueError(f"Unexpected matrix, missing {sorted(expected - by_key.keys())}, extra {sorted(by_key.keys() - expected)}")
    return by_key


def load_cells(inputs: list[Path], expected_platforms: tuple[str, ...], source=None) -> list[dict]:
    candidates = []
    for inp in inputs:
        files = sorted(inp.rglob("*.json")) if inp.is_dir() else [inp]
        for path in files:
            cell = json.loads(path.read_text(encoding="utf-8"))
            # The browser also emits the portable, differential benchmark document.
            if isinstance(cell, dict) and cell.get("schema") == BROWSER_SCHEMA:
                continue
            candidates.append((cell, path))
    by_key = _index(candidates, expected_platforms, source)
    return [by_key[key] for key in sorted(by_key)]


def compare_against_baseline(cells: list[dict], baseline_path: Path) -> tuple[list[str], list[str]]:
    base = json.loads(baseline_path.read_text(encoding="utf-8"))
    if (not isinstance(base, dict) or base.get("schema") != BASELINE_SCHEMA or base.get("violations") != []
            or not isinstance(base.get("cells"), list) or base.get("t4_gpu_present_latency_ms", 1) is not None):
        raise ValueError(f"{baseline_path}: expected a complete Rune performance reference")
    previous = (base.get("commit_sha"), base.get("ci_run_id"))
    base_map = _index(((cell, baseline_path) for cell in base["cells"]), EXPECTED_PLATFORMS, previous)
    _index(((cell, Path("current")) for cell in cells), tuple(cell["os"] for cell in cells))
    current = (cells[0]["commit_sha"], cells[0]["ci_run_id"])
    if current == previous or (current[1] != "local" and current[1] == previous[1]):
        raise ValueError("Current run cannot be its own performance baseline")
    warnings: list[str] = []
    violations: list[str] = []

    for c in cells:
        k = cell_key(c)
        b = base_map[k]
        for identity in ("arch", "abi", "package_abis", "execution_env"):
            if b.get(identity) != c.get(identity):
                raise ValueError(f"{k}: incomparable {identity}, establish an independent reference")

        # 1. Hard-fail on package size bloat > +5% (when packaging ABI set matches)
        b_bytes = b.get("artifact_bytes") or 0
        c_bytes = c.get("artifact_bytes") or 0
        if b_bytes > 0 and c_bytes > b_bytes * 1.05 and b.get("package_abis") == c.get("package_abis"):
            pct = ((c_bytes / b_bytes) - 1.0) * 100.0
            violations.append(f"{k}: artifact_bytes bloated +{pct:.1f}% ({b_bytes} -> {c_bytes})")

        # VM jitter: warn above 25%, hard fail for extreme median or minimum regressions.
        b_cases = {x["case_id"]: x for x in b.get("cases", [])}
        for x in c.get("cases", []):
            cid = x["case_id"]
            bx = b_cases[cid]
            b_ops = bx.get("op_count_per_step", 0)
            c_ops = x.get("op_count_per_step", 0)
            if b_ops > 0 and c_ops > b_ops * 1.05:
                violations.append(f"{k}.{cid}: op_count_per_step bloated {b_ops} -> {c_ops}")

            b_p50 = (bx.get("js_scene") or {}).get("p50_us", 0)
            c_p50 = (x.get("js_scene") or {}).get("p50_us", 0)
            b_min = (bx.get("js_scene") or {}).get("min_us", 0)
            c_min = (x.get("js_scene") or {}).get("min_us", 0)
            p50_extreme = b_p50 >= 1000 and c_p50 > max(b_p50 * 3.5, b_p50 + 60_000)
            min_regressed = b_min >= 1000 and c_min > max(b_min * 2.5, b_min + 25_000)
            if p50_extreme or min_regressed:
                violations.append(
                    f"{k}.{cid}: js_scene extreme regression (p50 {b_p50}us->{c_p50}us, min {b_min}us->{c_min}us)"
                )
            elif b_p50 >= 1000 and c_p50 > b_p50 * 1.25:
                pct = ((c_p50 / b_p50) - 1.0) * 100.0
                warnings.append(f"{k}.{cid}: js_scene P50 +{pct:.1f}% ({b_p50}us -> {c_p50}us)")

    return warnings, violations


def render_markdown(doc: dict) -> str:
    lines = [
        "# Cavetto — Rune Solid 2.0 Performance Report",
        "",
        f"- **Comparison** `{doc['comparison_status']}`",
        f"- **Schema**: `{doc['schema']}`",
        f"- **Commit SHA**: `{doc['commit_sha']}`",
        f"- **CI Run ID**: `{doc['ci_run_id']}`",
        f"- **Generated (UTC)**: `{doc['generated_at_utc']}`",
        "- **Packaging**: standalone Release `solid` package per platform (stripped of dev RPC/Inspector/debugger; minified `NODE_ENV=production` JS/WASM)",
        "- **T4 Hardware Present Metric**: `null` (honest boundary; never fabricated)",
        "",
        "## 1. Footprint, Cold Start, Memory & UIKit Symmetry",
        "",
        "| Platform | Arch | Backend | Framework | Package Size | JS Bundle Size | Cold Start (ms) | Peak RSS or WASM memory (MiB) | UIKit Theme Ops / JS P50 | Burst 120× JS Total (ms) |",
        "|---|---|---|---|---:|---:|---:|---:|---:|---:|",
    ]
    for c in doc["cells"]:
        pkg_mb = f"{c['artifact_bytes'] / (1024 * 1024):.2f} MiB" if c["artifact_bytes"] >= 1024 * 1024 else f"{c['artifact_bytes'] / 1024:.1f} KiB"
        raw_bundle = c["bundle_bytes"]
        bundle_kb = f"{raw_bundle / 1024:.1f} KiB"
        cold = str(c.get("cold_start_ms", "-"))
        rss = f"{c['peak_rss_kib'] / 1024:.1f}" if c.get("peak_rss_kib") else f"WASM {c['peak_wasm_memory_kib'] / 1024:.1f}"
        cases = {x["case_id"]: x for x in c["cases"]}
        uik = cases["uikit_theme_toggle"]
        uik_s = f"{uik['op_count_per_step']} ops / {uik['js_scene']['p50_us']} µs"
        burst_ms = f"{c['immediate_burst_120']['js_scene_total_us'] / 1000:.2f}"
        lines.append(
            f"| {c['os']} | `{c['arch']}` | `{c['backend']}` | `{c['framework']}` | {pkg_mb} | {bundle_kb} | {cold} | {rss} | {uik_s} | {burst_ms} |"
        )

    lines.extend([
        "",
        "## 2. Standard 7 List Benchmark Operations (JS+Scene `T0→T1` P50 / `CV%`, `µs`)",
        "",
        "| Platform | Framework | `create_1k` | `replace_1k` | `update_10th` | `select_row` | `swap_rows` | `append_1k` | `clear_rows` |",
        "|---|---|---:|---:|---:|---:|---:|---:|---:|",
    ])
    for c in doc["cells"]:
        cases = {x["case_id"]: x for x in c["cases"]}
        fmt = lambda cid: f"{cases[cid]['js_scene']['p50_us']} ({cases[cid]['js_scene']['cv_pct']}%)"
        lines.append(
            f"| {c['os']} | `{c['framework']}` | {fmt('create_1k')} | {fmt('replace_1k')} | {fmt('partial_update_10th')} | {fmt('select_row')} | {fmt('swap_rows')} | {fmt('append_1k')} | {fmt('clear_rows')} |"
        )

    lines.extend([
        "",
        "## 3. End-to-End Rune Frame Commit `T0→T3` P50 (`µs`)",
        "",
        "| Platform | Framework | `create_1k` | `replace_1k` | `update_10th` | `select_row` | `swap_rows` | `append_1k` | `clear_rows` |",
        "|---|---|---:|---:|---:|---:|---:|---:|---:|",
    ])
    for c in doc["cells"]:
        cases = {x["case_id"]: x for x in c["cases"]}
        fmt = lambda cid: f"{cases[cid]['frame_total']['p50_us']}"
        lines.append(
            f"| {c['os']} | `{c['framework']}` | {fmt('create_1k')} | {fmt('replace_1k')} | {fmt('partial_update_10th')} | {fmt('select_row')} | {fmt('swap_rows')} | {fmt('append_1k')} | {fmt('clear_rows')} |"
        )

    lines.extend([
        "",
        "## 4. Regression Gate Summary",
        "",
        f"- **Hard Violations**: `{len(doc['violations'])}`",
        f"- **Soft VM Jitter Warnings**: `{len(doc['warnings'])}`",
    ])
    for w in doc["warnings"]:
        lines.append(f"  - WARN: {w}")
    for v in doc["violations"]:
        lines.append(f"  - FAIL: {v}")
    lines.append("")
    return "\n".join(lines)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("inputs", nargs="*", default=["results/perf-suite"])
    ap.add_argument("--expected-platforms", default=",".join(EXPECTED_PLATFORMS))
    ap.add_argument("--baseline", default="benchmarks/results/rune-perf-baseline-v2.json")
    ap.add_argument("--from-gh-run", default=None)
    ap.add_argument("--write-baseline", action="store_true")
    ap.add_argument("--out-json", default=None)
    ap.add_argument("--out-md", default=None)
    args = ap.parse_args()

    expected_plats = tuple(x.strip() for x in args.expected_platforms.split(",") if x.strip())
    if args.write_baseline and set(expected_plats) != set(EXPECTED_PLATFORMS):
        ap.error("A performance baseline requires all six platforms")
    commit_sha, run_id = source_identity()

    tmp_dir_obj = None
    input_paths = [Path(p) for p in args.inputs]
    if args.from_gh_run:
        run_id = str(args.from_gh_run)
        meta = json.loads(subprocess.check_output(["gh", "run", "view", run_id, "--json", "headSha"], text=True))
        commit_sha = meta["headSha"]
        tmp_dir_obj = tempfile.TemporaryDirectory(prefix="cavetto-perf-gh-")
        subprocess.check_call(["gh", "run", "download", run_id, "-p", "cavetto-perf-suite-*", "--dir", tmp_dir_obj.name])
        input_paths = [Path(tmp_dir_obj.name)]

    try:
        cells = load_cells(input_paths, expected_plats, (commit_sha, run_id))
        baseline_path = Path(args.baseline)
        if any(value and Path(value).resolve() in {baseline_path.resolve(), baseline_path.with_suffix(".md").resolve()}
               for value in (args.out_json, args.out_md)):
            ap.error("Output must not overwrite the reference")
        if args.write_baseline and baseline_path.exists():
            ap.error("Keep prior evidence, use a new baseline path")
        warnings, violations = [], []
        status = "unverified"
        if not args.write_baseline and baseline_path.is_file():
            warnings, violations = compare_against_baseline(cells, baseline_path)
            status = "failed" if violations else "passed"
        elif not args.write_baseline:
            warnings.append("No independent Rune baseline available")

        doc = {
            "schema": BASELINE_SCHEMA,
            "comparison_status": status,
            "commit_sha": commit_sha,
            "ci_run_id": run_id,
            "generated_at_utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
            "cells": cells,
            "warnings": warnings,
            "violations": violations,
            "t4_gpu_present_latency_ms": None,
        }
        md = render_markdown(doc)

        if args.write_baseline:
            baseline_path.parent.mkdir(parents=True, exist_ok=True)
            baseline_path.write_text(json.dumps(doc, indent=2) + "\n", encoding="utf-8")
            baseline_path.with_suffix(".md").write_text(md, encoding="utf-8")
            print(f"WROTE_PERF_BASELINE:{baseline_path} ({len(cells)} cells)")

        if args.out_json:
            Path(args.out_json).parent.mkdir(parents=True, exist_ok=True)
            Path(args.out_json).write_text(json.dumps(doc, indent=2) + "\n", encoding="utf-8")
        if args.out_md:
            Path(args.out_md).parent.mkdir(parents=True, exist_ok=True)
            Path(args.out_md).write_text(md, encoding="utf-8")

        for w in warnings:
            print(f"PERF_GATE_WARNING:{w}", file=sys.stderr)
        for v in violations:
            print(f"PERF_GATE_VIOLATION:{v}", file=sys.stderr)

        print(f"PERF_BASELINE_COLLECTED:cells={len(cells)}:warnings={len(warnings)}:violations={len(violations)}")
        if status == "unverified":
            print("PERF_GATE_UNVERIFIED: comparison requires an independent reference", file=sys.stderr)
            return 0 if args.write_baseline else 2
        return 1 if violations else 0
    finally:
        if tmp_dir_obj is not None:
            tmp_dir_obj.cleanup()


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError) as error:
        sys.exit(f"PERF_GATE_ERROR: {error}")
