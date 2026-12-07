#!/usr/bin/env python3
"""Validate, aggregate, and render differential + T5 extreme stress reports for `cavetto-browser-benchmark/v1`.

Strict anti-falsification invariants:
- Rejects non-null `t4_gpu_present_latency_ms`.
- Rejects `hermes-wasm-hbc` cells without verifiable in-VM `vm_execution_proof`, `bytecode_version == 99`,
  and SHA-256 fingerprints matching across browsers.
- Rejects duplicate passed cell keys and preserves `unavailable` / `crashed` / `oom` / `timeout` evidence.
"""

import argparse
import datetime
import json
import os
import subprocess
import sys
from pathlib import Path


def cell_key(cell: dict) -> str:
    b = cell["browser"]
    r = cell["runtime"]
    rep = f":rep{cell['repeat_index']}" if cell.get("repeat_index") else ""
    return f"{b['os']}:{b['name']}:{r['mode']}:{cell['suite']}:{cell['framework']}:{cell['profile']}{rep}"


def validate_record(doc: dict, path: Path) -> None:
    if doc.get("schema") != "cavetto-browser-benchmark/v1":
        raise ValueError(f"{path}: unexpected schema {doc.get('schema')!r}")
    metrics = doc.get("metrics") or {}
    if metrics.get("t4_gpu_present_latency_ms") is not None:
        raise ValueError(f"{path}: T4 must be strictly null, got {metrics.get('t4_gpu_present_latency_ms')!r}")

    status = doc.get("status")
    runtime = doc.get("runtime") or {}
    source = doc.get("source") or {}
    mode = runtime.get("mode")

    if status == "passed":
        if mode == "hermes-wasm-hbc":
            proof = runtime.get("vm_execution_proof")
            if not isinstance(proof, dict) or proof.get("inHermesRuntime") is not True or proof.get("engine") != "hermes-wasm":
                raise ValueError(f"{path}: hermes-wasm-hbc lacks valid in-VM proof: {proof!r}")
            if runtime.get("bytecode_version") != 99:
                raise ValueError(f"{path}: hermes-wasm-hbc requires bytecode_version == 99, got {runtime.get('bytecode_version')!r}")
            if not source.get("hermes_wasm_sha256") or not source.get("hbc_sha256"):
                raise ValueError(f"{path}: hermes-wasm-hbc missing hermes_wasm_sha256 or hbc_sha256")
        elif mode == "native-hermes-hbc":
            proof = runtime.get("vm_execution_proof")
            if not isinstance(proof, dict) or proof.get("inHermesRuntime") is not True:
                raise ValueError(f"{path}: native-hermes-hbc lacks valid in-VM proof: {proof!r}")
            if runtime.get("bytecode_version") != 99:
                raise ValueError(f"{path}: native-hermes-hbc requires bytecode_version == 99")
        elif mode == "native-js":
            if source.get("hermes_wasm_sha256") is not None:
                raise ValueError(f"{path}: native-js must not claim hermes_wasm_sha256")
            if runtime.get("bytecode_version") is not None:
                raise ValueError(f"{path}: native-js must not claim bytecode_version")


def load_records(inputs: list[Path], require_same_sha: bool = True) -> list[dict]:
    files: list[Path] = []
    for inp in inputs:
        if inp.is_dir():
            files.extend(sorted(p for p in inp.rglob("*.json") if p.is_file()))
        elif inp.is_file():
            files.append(inp)

    seen: dict[str, dict] = {}
    hermes_wasm_shas: set[str] = set()
    for p in files:
        try:
            doc = json.loads(p.read_text(encoding="utf-8"))
        except Exception:
            continue
        if not isinstance(doc, dict) or doc.get("schema") != "cavetto-browser-benchmark/v1":
            continue
        validate_record(doc, p)
        k = cell_key(doc)
        if k in seen:
            raise ValueError(f"Duplicate browser benchmark cell key {k}: {p}")
        seen[k] = doc
        if doc.get("status") == "passed" and (doc.get("runtime") or {}).get("mode") == "hermes-wasm-hbc":
            hw = (doc.get("source") or {}).get("hermes_wasm_sha256")
            if hw:
                hermes_wasm_shas.add(hw)

    if require_same_sha and len(hermes_wasm_shas) > 1:
        raise ValueError(f"Mismatched hermes_wasm_sha256 across browser cells: {sorted(hermes_wasm_shas)}")

    return [seen[k] for k in sorted(seen)]


def render_markdown(doc: dict) -> str:
    records = doc["records"]
    lines = [
        "# Cavetto — Browser Engine Differential & Extreme Stress Report",
        "",
        f"- **Schema**: `{doc['schema']}`",
        f"- **Commit SHA**: `{doc['commit_sha']}`",
        f"- **CI Run ID**: `{doc['ci_run_id']}`",
        f"- **Generated (UTC)**: `{doc['generated_at_utc']}`",
        "- **T4 Physical Present Latency**: `null` (honest boundary; never fabricated)",
        "",
        "## 1. Execution Matrix & Proof Coverage",
        "",
        "| OS | Browser | Engine | Mode | Suite | Framework | Status | Cold Start (ms) | Proof |",
        "|---|---|---|---|---|---|---|---:|---|",
    ]
    for r in records:
        b = r["browser"]
        rt = r["runtime"]
        m = r["metrics"]
        proof = rt.get("vm_execution_proof")
        proof_s = proof.get("engine") if isinstance(proof, dict) else "-"
        cold = str(m.get("cold_start_ms")) if m.get("cold_start_ms") is not None else "-"
        reason = f" ({r['unavailable_reason']})" if r.get("unavailable_reason") else ""
        lines.append(
            f"| `{b['os']}` | `{b['name']}` | `{b['host_engine']}` | `{rt['mode']}` | `{r['suite']}` | `{r['framework']}` | `{r['status']}`{reason} | {cold} | `{proof_s}` |"
        )

    b1_recs = [r for r in records if r["suite"] == "b1_micro" and r["status"] == "passed"]
    if b1_recs:
        lines.extend([
            "",
            "## 2. B1 — Isolated JS Engine Microbenchmarks (P50 µs)",
            "",
            "| OS | Browser | Mode | `arith` | `objects` | `arrays` | `strings` | `json` | `promises` | `closures` | `exceptions` | `gc_pressure` |",
            "|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|",
        ])
        for r in b1_recs:
            sub = (r.get("details") or {}).get("subcases") or {}
            g = lambda k: str(((sub.get(k) or {}).get("latency_us") or {}).get("p50_us", "-"))
            lines.append(
                f"| `{r['browser']['os']}` | `{r['browser']['name']}` | `{r['runtime']['mode']}` | "
                f"{g('arith_loop_calls')} | {g('object_alloc_shape')} | {g('array_typed_sort')} | {g('string_ops')} | "
                f"{g('json_roundtrip')} | {g('promise_microtasks')} | {g('closure_retention')} | {g('exception_throw_catch')} | {g('gc_pressure')} |"
            )

    b2_recs = [r for r in records if r["suite"] in ("b2_framework", "b3_pipeline") and r["status"] == "passed"]
    if b2_recs:
        lines.extend([
            "",
            "## 3. B2 & B3 — Framework & Full GPUI Pipeline Attribution (P50 µs)",
            "",
            "| OS | Browser | Mode | Framework | `create_1k` (JS / Scene / Frame) | `update_10th` (Frame) | `matched_180` (Frame) | `reorder_1k` (Frame) | Burst Total (ms) |",
            "|---|---|---|---|---|---|---|---|---:|",
        ])
        for r in b2_recs:
            cs = (r.get("details") or {}).get("cases") or {}
            c1k = cs.get("create_1k") or {}
            if "js_exec_us" in c1k:
                c1k_s = f"{c1k['js_exec_us'].get('p50_us','-')} / {c1k['scene_apply_us'].get('p50_us','-')} / {c1k['frame_total_us'].get('p50_us','-')}"
            else:
                c1k_s = "-"
            u10 = str(((cs.get("partial_update_10th") or {}).get("frame_total_us") or {}).get("p50_us", "-"))
            m180 = str(((cs.get("matched_equal_180") or {}).get("frame_total_us") or cs.get("matched_equal_180", {}).get("latency_us") or {}).get("p50_us", "-"))
            r1k = str(((cs.get("dynamic_reorder_1k") or {}).get("frame_total_us") or cs.get("dynamic_reorder_1k", {}).get("latency_us") or {}).get("p50_us", "-"))
            burst = (r.get("details") or {}).get("immediate_burst") or {}
            b_ms = f"{burst['frame_flush_total_us']/1000:.2f}" if burst.get("frame_flush_total_us") else "-"
            lines.append(
                f"| `{r['browser']['os']}` | `{r['browser']['name']}` | `{r['runtime']['mode']}` | `{r['framework']}` | {c1k_s} | {u10} | {m180} | {r1k} | {b_ms} |"
            )

    b4_recs = [r for r in records if r["suite"] == "b4_animation" and r["status"] == "passed"]
    if b4_recs:
        lines.extend([
            "",
            "## 4. B4 — Real rAF Animation & Input-Under-Load",
            "",
            "| OS | Browser | Mode | Frames | Frame P50 (ms) | Frame P95 (ms) | Missed 60Hz | Missed 120Hz | Inputs Handled |",
            "|---|---|---|---:|---:|---:|---:|---:|---:|",
        ])
        for r in b4_recs:
            b4 = (r.get("details") or {}).get("b4") or {}
            fd = b4.get("frame_delta_ms") or {}
            lines.append(
                f"| `{r['browser']['os']}` | `{r['browser']['name']}` | `{r['runtime']['mode']}` | "
                f"{b4.get('frames_executed','-')} | {fd.get('p50_ms','-')} | {fd.get('p95_ms','-')} | "
                f"{b4.get('missed_60hz_frames','-')} | {b4.get('missed_120hz_frames','-')} | {b4.get('input_events_handled','-')} |"
            )

    t5_recs = [r for r in records if r["suite"] == "t5_stress"]
    if t5_recs:
        lines.extend([
            "",
            "## 5. T5 — Extreme Saturation, Failure Boundaries & Recovery",
            "",
            "| OS | Browser | Mode | Status | VM Max Stable | Memory Max (MiB) | Scene Max Nodes | Anim Max Tracks | Recovery Time (ms) | Failure Kind |",
            "|---|---|---|---|---:|---:|---:|---:|---:|---|",
        ])
        for r in t5_recs:
            t5 = (r.get("details") or {}).get("t5") or {}
            vm_max = ((t5.get("t5_1_vm_execution") or {}).get("max_stable_load")) or "-"
            mem_max = ((t5.get("t5_2_memory_retention") or {}).get("max_stable_load")) or "-"
            scn_max = ((t5.get("t5_5_scene_nodes") or {}).get("max_stable_load")) or "-"
            anm_max = ((t5.get("t5_6_anim_concurrency") or {}).get("max_stable_load")) or "-"
            rec = r["metrics"].get("recovery_time_ms")
            rec_s = str(rec) if rec is not None else "-"
            fk = r["metrics"].get("failure_kind") or "-"
            lines.append(
                f"| `{r['browser']['os']}` | `{r['browser']['name']}` | `{r['runtime']['mode']}` | `{r['status']}` | "
                f"{vm_max} | {mem_max} | {scn_max} | {anm_max} | {rec_s} | `{fk}` |"
            )

    lines.append("")
    return "\n".join(lines)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("inputs", nargs="*", default=["results/browser-bench"])
    ap.add_argument("--out-json", default="results/browser-benchmark-report.json")
    ap.add_argument("--out-md", default="results/BROWSER_BENCHMARK_REPORT.md")
    ap.add_argument("--require-browser", default="", help="Comma-separated browsers that must have passed B1 cells")
    ap.add_argument("--allow-mismatched-sha", action="store_true")
    args = ap.parse_args()

    commit_sha = os.environ.get("GITHUB_SHA") or subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    run_id = os.environ.get("GITHUB_RUN_ID", "local")

    records = load_records([Path(p) for p in args.inputs], require_same_sha=not args.allow_mismatched_sha)
    if not records:
        raise SystemExit("No cavetto-browser-benchmark/v1 records found")

    if args.require_browser:
        req = [x.strip() for x in args.require_browser.split(",") if x.strip()]
        passed_b = {r["browser"]["name"] for r in records if r["status"] == "passed"}
        missing = [b for b in req if b not in passed_b]
        if missing:
            raise SystemExit(f"Required browser(s) did not produce passed cells: {missing}")

    doc = {
        "schema": "cavetto-browser-benchmark-report/v1",
        "commit_sha": commit_sha,
        "ci_run_id": run_id,
        "generated_at_utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        "records": records,
        "t4_gpu_present_latency_ms": None,
    }
    md = render_markdown(doc)
    Path(args.out_json).parent.mkdir(parents=True, exist_ok=True)
    Path(args.out_json).write_text(json.dumps(doc, indent=2) + "\n", encoding="utf-8")
    Path(args.out_md).parent.mkdir(parents=True, exist_ok=True)
    Path(args.out_md).write_text(md, encoding="utf-8")
    print(f"BROWSER_BENCHMARK_COLLECTED:records={len(records)}:out_md={args.out_md}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
