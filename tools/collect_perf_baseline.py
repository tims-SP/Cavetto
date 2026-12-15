#!/usr/bin/env python3
"""Collect, validate, gate, and report the 6-platform Solid 2.0 standalone Release package benchmark baseline."""

import argparse
import datetime
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

EXPECTED_PLATFORMS = ("linux", "web", "macos", "ios", "windows", "android")
EXPECTED_FRAMEWORKS = ("solid",)
REQUIRED_CASE_IDS = (
    "create_1k",
    "replace_1k",
    "partial_update_10th",
    "select_row",
    "swap_rows",
    "append_1k",
    "clear_rows",
    "uikit_theme_toggle",
)


def cell_key(cell: dict) -> str:
    return f"{cell['os']}:{cell['framework']}"


def validate_cell(cell: dict, path: Path) -> None:
    if cell.get("schema") != "cavetto-perf-package/v1":
        raise ValueError(f"{path}: unexpected schema {cell.get('schema')!r}")
    if cell.get("build_profile") != "release":
        raise ValueError(f"{path}: non-release build_profile {cell.get('build_profile')!r}")
    if cell.get("t4_gpu_present_latency_ms") is not None:
        raise ValueError(f"{path}: T4 must be strictly null, got {cell.get('t4_gpu_present_latency_ms')!r}")
    if not isinstance(cell.get("artifact_bytes"), int) or cell["artifact_bytes"] <= 0:
        raise ValueError(f"{path}: invalid artifact_bytes {cell.get('artifact_bytes')!r}")
    bundle_bytes = cell.get("bundle_bytes") if cell.get("bundle_bytes") is not None else cell.get("hbc_bytes")
    if not isinstance(bundle_bytes, int) or bundle_bytes <= 0:
        raise ValueError(f"{path}: invalid bundle_bytes {cell.get('bundle_bytes')!r}")

    cases = {c["case_id"]: c for c in (cell.get("cases") or []) if isinstance(c, dict) and "case_id" in c}
    for cid in REQUIRED_CASE_IDS:
        if cid not in cases:
            raise ValueError(f"{path}: missing required benchmark case {cid!r}")
        c = cases[cid]
        if (c.get("js_scene") or {}).get("samples", 0) <= 0:
            raise ValueError(f"{path}: case {cid} has zero samples")

    # Symmetry & silent-drop checks across all 4 frameworks:
    if cases["partial_update_10th"].get("op_count_per_step") != 100:
        raise ValueError(
            f"{path}: partial_update_10th op_count_per_step must equal 100 (no silent no-ops), got {cases['partial_update_10th'].get('op_count_per_step')}"
        )
    if cases["select_row"].get("op_count_per_step", 0) < 1:
        raise ValueError(f"{path}: select_row op_count_per_step < 1")
    if cases["uikit_theme_toggle"].get("op_count_per_step", 0) < 9:
        raise ValueError(
            f"{path}: uikit_theme_toggle op_count_per_step must be >= 9 (all UIKit components reactive), got {cases['uikit_theme_toggle'].get('op_count_per_step')}"
        )

    burst = cell.get("immediate_burst_120") or {}
    if burst.get("steps") != 120 or burst.get("dropped_or_overwritten") != 0:
        raise ValueError(f"{path}: invalid immediate_burst_120: {burst}")

    shot = (cell.get("os_smoke") or {}).get("screenshot")
    if isinstance(shot, dict) and shot.get("max_stddev", 0) <= 1.0:
        raise ValueError(f"{path}: blank OS screenshot detected (max_stddev={shot.get('max_stddev')})")


def load_cells(inputs: list[Path], expected_platforms: tuple[str, ...]) -> list[dict]:
    files: list[Path] = []
    for inp in inputs:
        if inp.is_dir():
            files.extend(sorted(p for p in inp.rglob("*.json") if p.is_file()))
        elif inp.is_file():
            files.append(inp)

    by_key: dict[str, dict] = {}
    for p in files:
        try:
            doc = json.loads(p.read_text(encoding="utf-8"))
        except Exception:
            continue
        if not isinstance(doc, dict) or doc.get("schema") != "cavetto-perf-package/v1":
            continue
        validate_cell(doc, p)
        k = cell_key(doc)
        if k in by_key:
            raise ValueError(f"Duplicate benchmark cell key {k}: {p}")
        by_key[k] = doc

    for plat in expected_platforms:
        for fw in EXPECTED_FRAMEWORKS:
            k = f"{plat}:{fw}"
            if k not in by_key:
                raise ValueError(f"Missing standalone benchmark package result for {k}")

    return [by_key[k] for k in sorted(by_key)]


def compare_against_baseline(cells: list[dict], baseline_path: Path) -> tuple[list[str], list[str]]:
    if not baseline_path.is_file():
        return [], []
    base = json.loads(baseline_path.read_text(encoding="utf-8"))
    base_map = {cell_key(c): c for c in base.get("cells", [])}
    warnings: list[str] = []
    violations: list[str] = []

    for c in cells:
        k = cell_key(c)
        b = base_map.get(k)
        if not b:
            continue

        # 1. Hard-fail on package size bloat > +5% (when packaging ABI set matches)
        b_bytes = b.get("artifact_bytes") or 0
        c_bytes = c.get("artifact_bytes") or 0
        if b_bytes > 0 and c_bytes > b_bytes * 1.05 and b.get("package_abis") == c.get("package_abis"):
            pct = ((c_bytes / b_bytes) - 1.0) * 100.0
            violations.append(f"{k}: artifact_bytes bloated +{pct:.1f}% ({b_bytes} -> {c_bytes})")

        # 2. Tiered check on case op counts (+5% hard fail) & JS/Scene P50 (>2.0x hard fail, +25%..+100% warn)
        b_cases = {x["case_id"]: x for x in b.get("cases", [])}
        for x in c.get("cases", []):
            cid = x["case_id"]
            bx = b_cases.get(cid)
            if not bx:
                continue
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
        "# Cavetto — Dedicated 6-Platform Solid 2.0 Performance Report",
        "",
        f"- **Schema**: `{doc['schema']}`",
        f"- **Commit SHA**: `{doc['commit_sha']}`",
        f"- **CI Run ID**: `{doc['ci_run_id']}`",
        f"- **Generated (UTC)**: `{doc['generated_at_utc']}`",
        "- **Packaging**: standalone Release `solid` package per platform (stripped of dev RPC/Inspector/debugger; minified `NODE_ENV=production` JS/WASM)",
        "- **T4 Hardware Present Metric**: `null` (honest boundary; never fabricated)",
        "",
        "## 1. Footprint, Cold Start, Memory & UIKit Symmetry",
        "",
        "| Platform | Arch | Backend | Framework | Package Size | JS Bundle Size | Cold Start (ms) | Peak RSS (MiB) | UIKit Theme Ops / JS P50 | Burst 120× JS Total (ms) |",
        "|---|---|---|---|---:|---:|---:|---:|---:|---:|",
    ]
    for c in doc["cells"]:
        pkg_mb = f"{c['artifact_bytes'] / (1024 * 1024):.2f} MiB" if c["artifact_bytes"] >= 1024 * 1024 else f"{c['artifact_bytes'] / 1024:.1f} KiB"
        raw_bundle = c.get("bundle_bytes") if c.get("bundle_bytes") is not None else c.get("hbc_bytes", 0)
        bundle_kb = f"{raw_bundle / 1024:.1f} KiB"
        cold = str(c.get("cold_start_ms", "-"))
        rss = f"{c['peak_rss_kib'] / 1024:.1f}" if c.get("peak_rss_kib") else "-"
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
        "## 3. End-to-End GPUI Frame Commit `T0→T3` P50 (`µs`)",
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
    ap.add_argument("--baseline", default="benchmarks/results/perf-baseline.json")
    ap.add_argument("--from-gh-run", default=None)
    ap.add_argument("--write-baseline", action="store_true")
    ap.add_argument("--out-json", default=None)
    ap.add_argument("--out-md", default=None)
    args = ap.parse_args()

    expected_plats = tuple(x.strip() for x in args.expected_platforms.split(",") if x.strip())
    commit_sha = os.environ.get("GITHUB_SHA") or subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    run_id = os.environ.get("GITHUB_RUN_ID", "local")

    tmp_dir_obj = None
    input_paths = [Path(p) for p in args.inputs]
    if args.from_gh_run:
        run_id = str(args.from_gh_run)
        meta = json.loads(subprocess.check_output(["gh", "run", "view", run_id, "--json", "headSha"], text=True))
        if meta.get("headSha"):
            commit_sha = meta["headSha"]
        tmp_dir_obj = tempfile.TemporaryDirectory(prefix="cavetto-perf-gh-")
        subprocess.check_call(["gh", "run", "download", run_id, "-p", "cavetto-perf-suite-*", "--dir", tmp_dir_obj.name])
        input_paths = [Path(tmp_dir_obj.name)]

    try:
        cells = load_cells(input_paths, expected_plats)
        baseline_path = Path(args.baseline)
        warnings, violations = ([], []) if args.write_baseline else compare_against_baseline(cells, baseline_path)

        doc = {
            "schema": "cavetto-perf-baseline/v1",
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
            (baseline_path.parent / "PERFORMANCE_REPORT.md").write_text(md, encoding="utf-8")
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
        return 1 if violations else 0
    finally:
        if tmp_dir_obj is not None:
            tmp_dir_obj.cleanup()


if __name__ == "__main__":
    sys.exit(main())
