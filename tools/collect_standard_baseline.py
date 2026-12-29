#!/usr/bin/env python3
"""Unified 6-Platform Solid 2.0 + UIKit Standard Baseline Collector & Gate."""

from __future__ import annotations

import argparse
import datetime as dt
import json
import math
import re
import subprocess
import sys
import tempfile
from pathlib import Path

SUITE_SCHEMA = "cavetto-standard-suite/v2"
PARITY_SCHEMA = "cavetto-ts-contract-parity/v1"
BASELINE_SCHEMA = "cavetto-standard-baseline/v2"
VALID_DB5 = {
    "native_sqlite_wal",
    "web_opfs_worker",
    "web_volatile_memory",
    "mobile_sandbox_sqlite",
}


def cell_key(cell: dict) -> str:
    browser = cell.get("browser", "chromium")
    extra = f":{browser}" if browser != "chromium" else ""
    if cell.get("coop_coep") is False:
        extra += ":volatile"
    return f"{cell['platform']}:{cell['arch']}:{cell['framework']}:{cell['mode']}{extra}"


def positive(value: object) -> bool:
    return type(value) in (int, float) and 0 < value < math.inf


def reject_errors(data: dict, path: Path) -> None:
    if data.get("error") or data.get("errors"):
        raise ValueError(f"{path}: result contains errors")


def validate_suite_cell(cell: dict, path: Path) -> None:
    if not isinstance(cell, dict):
        raise ValueError(f"{path}: suite cell must be a JSON object")
    reject_errors(cell, path)
    if cell.get("schema") != SUITE_SCHEMA:
        raise ValueError(f"{path}: expected schema {SUITE_SCHEMA!r}, got {cell.get('schema')!r}")
    for key in ("platform", "arch", "backend", "framework"):
        val = cell.get(key)
        if not isinstance(val, str) or not val.strip():
            raise ValueError(f"{path}: missing required string field {key!r}")
    if cell["backend"] != "rune":
        raise ValueError(f"{path}: unexpected UI backend {cell['backend']!r}")
    if cell.get("mode") not in ("full", "bench"):
        raise ValueError(f"{path}: invalid suite mode {cell.get('mode')!r}")
    if cell["framework"] not in ("solid", "uikit", "redux"):
        raise ValueError(f"{path}: unknown framework {cell['framework']!r}")
    if "browser" in cell and (cell["platform"] != "web" or cell["browser"] not in ("chromium", "firefox", "webkit")):
        raise ValueError(f"{path}: invalid browser {cell['browser']!r}")
    if "coop_coep" in cell and type(cell["coop_coep"]) is not bool:
        raise ValueError(f"{path}: coop_coep must be a boolean")
    if cell.get("status", "passed") not in ("passed", "unsupported"):
        raise ValueError(f"{path}: unsuccessful suite status {cell['status']!r}")
    if cell.get("t4_gpu_present_latency_ms", ...) is not None:
        raise ValueError(f"{path}: t4_gpu_present_latency_ms must stay strictly null")
    hb = cell.get("host_benchmark")
    smoke = cell.get("os_smoke")
    if hb is not None:
        if not isinstance(hb, dict) or hb.get("t4_gpu_present_latency_ms", ...) is not None:
            raise ValueError(f"{path}: host_benchmark.t4_gpu_present_latency_ms must stay strictly null")
        reject_errors(hb, path)
        if type(hb.get("dropped_or_overwritten")) is not int or hb["dropped_or_overwritten"] != 0:
            raise ValueError(f"{path}: dropped_or_overwritten must be 0")
    if smoke is not None and (not isinstance(smoke, dict) or smoke.get("t4_gpu_present_latency_ms") is not None):
        raise ValueError(f"{path}: invalid os_smoke or non-null T4")
    for result in (smoke, (smoke or {}).get("release_smoke"),
                   cell.get("sdk_action_rtt_us"), cell.get("scenario_replay")):
        if isinstance(result, dict):
            reject_errors(result, path)
    if cell.get("status") == "unsupported":
        if not isinstance(cell.get("unsupported_reason"), str) or not cell["unsupported_reason"].strip():
            raise ValueError(f"{path}: unsupported cell needs unsupported_reason")
        if cell.get("first_frame_ms") is not None or (smoke or {}).get("first_frame_ms") is not None:
            raise ValueError(f"{path}: unsupported cell must not report first_frame_ms")
        if hb is not None or cell.get("sdk_action_rtt_us") is not None or cell.get("scenario_replay") is not None:
            raise ValueError(f"{path}: unsupported cell must not claim benchmark results")
        return
    required_mode = "web-wasi-worker" if cell["platform"] == "web" else "native-window"
    if cell.get("execution_mode") != required_mode:
        raise ValueError(f"{path}: expected execution_mode {required_mode!r}")
    for prefix, data in (("", cell), ("os_smoke.", smoke or {})):
        for key in ("first_frame_ms", "browser_tree_rss_kib", "ua_memory_bytes"):
            val = data.get(key)
            if val is not None and not positive(val):
                raise ValueError(f"{path}: {prefix}{key} must be a positive number when present, got {val!r}")
    if cell["mode"] == "full" and cell.get("db5_backend") not in VALID_DB5:
        raise ValueError(f"{path}: invalid db5_backend {cell.get('db5_backend')!r}")


def validate_sdk_frames(cell: dict, path: Path) -> None:
    """A zero-drop SDK loop needs one distinct committed frame per action."""
    benchmark = cell["host_benchmark"]
    frames = benchmark.get("confirmed_frames")
    expected_mode = "sdk_ui_act_fallback" if cell["framework"] == "uikit" else "sdk_host_input_fallback"
    if benchmark["mode"] != expected_mode or benchmark.get("framework") != cell["framework"]:
        raise ValueError(f"{path}: SDK benchmark identity mismatch")
    if not isinstance(frames, list) or len(frames) != benchmark["steps"]:
        raise ValueError(f"{path}: missing SDK frame confirmations")
    previous = {"event_sequence": 0, "store_sequence": 0, "scene_revision": -1}
    seen = set()
    for frame in frames:
        if not isinstance(frame, dict) or not positive(frame.get("rtt_us")):
            raise ValueError(f"{path}: invalid SDK frame latency")
        for field in previous:
            value = frame.get(field)
            if type(value) is not int or value <= previous[field]:
                raise ValueError(f"{path}: missing or stale SDK frame {field}")
            previous[field] = value
        name = frame.get("frame_id")
        if not isinstance(name, str) or not name.strip() or name in seen:
            raise ValueError(f"{path}: missing or repeated SDK frame ID")
        seen.add(name)


def validate_measurements(cell: dict, path: Path) -> None:
    """Require actual timings before counting or comparing a complete suite result."""
    def latency(stats, key):
        if not all(positive(stats.get(field)) for field in ("p50_us", "p95_us")) or stats["p95_us"] < stats["p50_us"]:
            raise ValueError(f"{path}: invalid {key} latency percentiles")

    def count(data, key):
        if type(data.get(key)) is not int or data[key] <= 0:
            raise ValueError(f"{path}: expected a positive {key}")

    hb = cell.get("host_benchmark")
    if not isinstance(hb, dict):
        raise ValueError(f"{path}: missing host_benchmark")
    count(hb, "steps")
    mode = hb.get("mode")
    if mode in ("interactive_host_action", "matched_workload_step"):
        if hb.get("framework") != cell["framework"]:
            raise ValueError(f"{path}: host_benchmark framework mismatch")
        count(hb, "matched_op_count")
        latency(hb, "host_benchmark")
    elif mode not in ("sdk_host_input_fallback", "sdk_ui_act_fallback") or cell["mode"] == "bench":
        raise ValueError(f"{path}: invalid host_benchmark mode {mode!r}")
    if cell["mode"] == "full":
        rtt = cell.get("sdk_action_rtt_us")
        if not isinstance(rtt, dict):
            raise ValueError(f"{path}: missing sdk_action_rtt_us")
        count(rtt, "samples")
        latency(rtt, "sdk_action_rtt_us")
        if mode.startswith("sdk_"):
            if rtt["samples"] < hb["steps"]:
                raise ValueError(f"{path}: too few SDK fallback samples")
            validate_sdk_frames(cell, path)
    replay = cell.get("scenario_replay")
    if replay is not None:
        if not isinstance(replay, dict) or not positive(replay.get("total_ms")):
            raise ValueError(f"{path}: invalid scenario_replay")
        count(replay, "replays")


def validate_android_smoke(cell: dict) -> None:
    """Keep non-debuggable launch evidence separate from the controlled test session."""
    smoke = cell.get("os_smoke")
    release = smoke.get("release_smoke") if isinstance(smoke, dict) else None
    key = cell_key(cell)
    if not isinstance(release, dict) or release.get("apk_variant") != "release" or smoke.get("apk_variant") != "debug":
        raise ValueError(f"{key}: expected separate release and debug APK evidence")
    library = release.get("library_sha256")
    if (not isinstance(library, str) or not re.fullmatch(r"[0-9a-f]{64}", library)
            or library != smoke.get("library_sha256")):
        raise ValueError(f"{key}: Android APK native library hashes must match")
    if (not all(release.get(k) is True for k in ("run_as_denied", "focused", "draw"))
            or type(release.get("pid")) is not int or release["pid"] <= 0):
        raise ValueError(f"{key}: missing non-debuggable release launch and drawing proof")
    for variant in (release, smoke):
        png = variant.get("screenshot")
        if (not isinstance(png, dict) or not isinstance(png.get("sha256"), str)
                or not re.fullmatch(r"[0-9a-f]{64}", png["sha256"])
                or type(png.get("width")) is not int or png["width"] < 400
                or type(png.get("height")) is not int or png["height"] < 600
                or not positive(png.get("max_stddev")) or png["max_stddev"] <= 1):
            raise ValueError(f"{key}: invalid {variant['apk_variant']} screenshot evidence")
    tap = smoke.get("real_input_tap")
    if (not isinstance(tap, list) or len(tap) != 2
            or not all(type(value) is int and 0 <= value < smoke["screenshot"][axis]
                       for value, axis in zip(tap, ("width", "height")))):
        raise ValueError(f"{key}: missing in-bounds Android input")


def validate_web_smoke(cell: dict) -> None:
    """Check the browser report separately from the native bridge's storage backend."""
    smoke = cell.get("os_smoke")
    if (not isinstance(smoke, dict) or cell.get("wasm_rune_web") is not True
            or cell.get("spidermonkey_worker") is not True or smoke.get("engine") != "spidermonkey-worker"
            or smoke.get("browser") != cell["browser"] or smoke.get("coop_coep") is not True
            or smoke.get("browser_db5_backend") != "web_opfs_worker"
            or smoke.get("first_frame_ms") != cell["first_frame_ms"]):
        raise ValueError(f"{cell_key(cell)}: missing or inconsistent Web Worker evidence")
    # The three-framework workflow runs the gateway and page reload only on Solid.
    if cell["framework"] == "solid":
        for key in ("db5_reload_persisted", "fetch_gateway_verified"):
            if cell.get(key) is not True or smoke.get(key) is not True:
                raise ValueError(f"{cell_key(cell)}: missing Web {key} proof")


def validate_targets(cells: list[dict], expected_platforms: list[str], *, ci_gate: bool) -> None:
    matrix = json.loads(Path(__file__).with_name("matrix_spec.json").read_text(encoding="utf-8"))
    if matrix.get("schema") != "cavetto-runtime-matrix-spec/v2":
        raise ValueError("expected Rune runtime matrix v2")
    targets = {(t["os"], t["arch"]): t["backend"] for t in matrix["targets"]
               if t["support_status"] == "supported_build_package_run"}
    targets_seen: dict[tuple[str, str], set[tuple[str, str]]] = {}
    for cell in cells:
        platform = cell["platform"]
        # The Windows and macOS launchers report platform.machine().lower().
        arch = {"amd64": "x86_64", "arm64": "aarch64"}.get(cell["arch"], cell["arch"])
        backend = cell["backend"]
        if targets.get((platform, arch)) != backend:
            raise ValueError(f"{cell_key(cell)}: unsupported runtime target or unexpected backend {backend!r}")
        # Browser trials and volatile storage never replace the isolated Chromium suite.
        if (cell.get("browser", "chromium") != "chromium" or cell.get("coop_coep") is False
                or cell.get("db5_backend") == "web_volatile_memory"):
            continue
        if ci_gate:
            if not positive(cell.get("first_frame_ms")):
                raise ValueError(f"{cell_key(cell)}: CI requires first_frame_ms")
            if platform == "web" and (cell.get("browser") != "chromium" or cell.get("coop_coep") is not True):
                raise ValueError(f"{cell_key(cell)}: missing isolated Chromium proof")
            if platform == "web" and cell["mode"] == "full":
                validate_web_smoke(cell)
            if platform == "android" and cell["mode"] == "full":
                validate_android_smoke(cell)
            if cell["mode"] == "full" and cell["framework"] == "solid":
                replay = cell.get("scenario_replay") or {}
                min_replays = 5 if platform == "web" else 20
                if (replay.get("replays", 0) < min_replays or type(replay.get("events_recorded")) is not int
                        or replay["events_recorded"] < replay["replays"]):
                    raise ValueError(f"{cell_key(cell)}: missing {min_replays} recorded replays")
        targets_seen.setdefault((platform, arch), set()).add((cell["framework"], cell["mode"]))
    for platform in expected_platforms:
        required = {("solid", "full"), ("uikit", "full")}
        if ci_gate and platform in ("linux", "macos", "windows"):
            required.add(("solid", "bench"))
        if ci_gate and platform == "web":
            required.add(("redux", "full"))
        if not any(os == platform and required <= results for (os, _), results in targets_seen.items()):
            raise ValueError(f"Platform {platform!r} missing required full suite on one runtime target: {sorted(required)}")


def validate_parity_doc(doc: dict, path: Path) -> None:
    if not isinstance(doc, dict) or doc.get("schema") != PARITY_SCHEMA:
        raise ValueError(f"{path}: expected parity schema {PARITY_SCHEMA!r}")
    reject_errors(doc, path)
    if doc.get("t4_gpu_present_latency_ms", ...) is not None:
        raise ValueError(f"{path}: parity t4_gpu_present_latency_ms must stay null")
    if doc.get("status", "passed") != "passed":
        raise ValueError(f"{path}: unsuccessful parity status")
    if doc.get("uikit_components") != 81:
        raise ValueError(f"{path}: expected 81 UIKit components, got {doc.get('uikit_components')!r}")
    if not isinstance(doc.get("frameworks"), list) or "solid" not in doc["frameworks"]:
        raise ValueError(f"{path}: parity must cover solid")


def validate_ci_reference(report: dict, path: Path, current_run: str, expected_platforms: list[str]) -> None:
    """A --write-baseline report has no previous comparison, but must be complete on its own."""
    run, commit = report.get("ci_run_id"), report.get("commit_sha")
    if (report.get("source_matched") is not True or not isinstance(run, str)
            or not run.isdecimal() or run == current_run or not isinstance(commit, str)
            or not re.fullmatch("[0-9a-f]{40}", commit)):
        raise ValueError(f"{path}: expected independently recorded CI baseline")

    def check_source(record: dict) -> None:
        if (not isinstance(record, dict) or record.get("commit_sha") != commit
                or record.get("ci_run_id") != run):
            raise ValueError(f"{path}: expected independently recorded CI baseline")

    seen = set()
    for cell in report["cells"]:
        check_source(cell)
        if cell.get("status") == "unsupported":
            raise ValueError(f"{path}: unsupported result in measured baseline cells")
        seen.add(cell_key(cell))
    reject_errors(report, path)
    if (report.get("t4_gpu_present_latency_ms", ...) is not None or report.get("violations") != []
            or report.get("comparison_status") not in ("unverified", "compared")):
        raise ValueError(f"{path}: expected a complete standard reference without violations")
    unsupported = report.get("unsupported", [])
    if not isinstance(unsupported, list):
        raise ValueError(f"{path}: invalid unsupported results")
    for cell in unsupported:
        check_source(cell)
        validate_suite_cell(cell, path)
        if cell.get("status") != "unsupported" or cell_key(cell) in seen:
            raise ValueError(f"{path}: conflicting unsupported baseline result")
        seen.add(cell_key(cell))
    parity = report.get("parity")
    if parity is not None:
        check_source(parity)
        validate_parity_doc(parity, path)
    elif "linux" in expected_platforms:
        raise ValueError(f"{path}: missing Linux parity result")
    validate_targets(report["cells"], expected_platforms, ci_gate=True)


def compare_against_baseline(
    cells: list[dict],
    baseline: dict,
    warn_only_latency: bool = False,
    *,
    path: Path = Path("baseline"),
    ci_run_id: str | None = None,
    expected_platforms: list[str] | None = None,
) -> tuple[list[str], list[str]]:
    base_by_key = {}
    for previous in baseline.get("cells", []):
        validate_suite_cell(previous, path)
        if previous.get("status") == "unsupported":
            continue
        validate_measurements(previous, path)
        key = cell_key(previous)
        if key in base_by_key:
            raise ValueError(f"Duplicate baseline cell {key}")
        base_by_key[key] = previous
    if ci_run_id is not None:
        validate_ci_reference(baseline, path, ci_run_id, expected_platforms or [])
    violations: list[str] = []
    warnings: list[str] = []

    for c in cells:
        if c.get("status") == "unsupported":
            continue
        k = cell_key(c)
        prev = base_by_key.get(k)
        if not prev:
            if c.get("browser", "chromium") == "chromium" and c.get("coop_coep") is not False:
                violations.append(f"{k}: no matching baseline cell")
            continue

        cur_hb = c.get("host_benchmark") or {}
        prev_hb = prev.get("host_benchmark") or {}
        if ci_run_id is not None and any(cur_hb[field] != prev_hb[field] for field in ("mode", "steps")):
            violations.append(f"{k}: incomparable host benchmark mode or step count")
            continue
        if cur_hb.get("mode") != prev_hb.get("mode"):
            warnings.append(f"{k}: host measurement changed from {prev_hb.get('mode')} to {cur_hb.get('mode')}")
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
        f"- **Regression comparison**: `{report['comparison_status']}`",
        f"- **Commit SHA**: `{report['commit_sha']}`",
        f"- **CI Run ID**: `{report['ci_run_id']}`",
        "- **Producer SHA and CI run IDs** " + ("matched" if report.get("source_matched") else "unverified"),
        f"- **Generated (UTC)**: `{report['generated_at_utc']}`",
        f"- **T4 Hardware Present Metric**: `null` (honest boundary; never fabricated)",
        "",
        "> Host timing stops at T3. SDK fallback measurements report action round trips separately.",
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
        target = c["platform"] + (f" ({c['browser']})" if "browser" in c else "")
        lines.append(
            f"| {target} | `{c['arch']}` | `{c['backend']}` | `{c['framework']}` | `{c.get('mode', 'full')}` | {ff_s} | {rtt} | {hb_s} | {rep_s} | `{c.get('db5_backend', '-')}` |"
        )

    if report.get("unsupported"):
        lines += ["", "## Unsupported targets excluded from coverage and regression checks", ""]
        for cell in sorted(report["unsupported"], key=cell_key):
            lines.append(f"- `{cell_key(cell)}` {cell['unsupported_reason']}")

    warnings = report.get("warnings") or []
    violations = report.get("violations") or []
    lines += ["", "## Regression Gate Summary", ""]
    lines.append(f"- **Hard Violations**: `{len(violations)}`")
    lines.append(f"- **Measurement warnings**: `{len(warnings)}`")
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
    *,
    ci_gate: bool = False,
) -> dict:
    cells: list[dict] = []
    unsupported: list[dict] = []
    seen: set[str] = set()
    parity_doc: dict | None = None
    source_complete = bool(re.fullmatch("[0-9a-f]{40}", commit_sha) and ci_run_id.isdecimal())
    if ci_gate and not source_complete:
        raise ValueError("Expected the full CI commit SHA and numeric run ID")
    files = sorted(suite_dir.resolve().rglob("*.json"))
    if parity_json is not None:
        parity_json = parity_json.resolve()
    if parity_json is not None and parity_json not in files:
        files.append(parity_json)
    for path in files:
        doc = json.loads(path.read_text(encoding="utf-8"))
        schema = doc.get("schema") if isinstance(doc, dict) else None
        if path == parity_json and schema != PARITY_SCHEMA:
            raise ValueError(f"{path}: expected parity schema {PARITY_SCHEMA!r}")
        if schema not in (PARITY_SCHEMA, SUITE_SCHEMA):
            if isinstance(schema, str) and schema.startswith("cavetto-standard-suite/"):
                raise ValueError(f"{path}: incompatible suite schema {schema!r}")
            continue
        for key, expected in (("commit_sha", commit_sha), ("ci_run_id", ci_run_id)):
            if key not in doc and not ci_gate:
                source_complete = False
            elif doc.get(key) != expected:
                raise ValueError(f"{path}: missing or mismatched {key}, expected {expected!r}")
        if schema == PARITY_SCHEMA:
            validate_parity_doc(doc, path)
            if parity_doc is not None:
                raise ValueError(f"{path}: duplicate parity result")
            parity_doc = doc
            continue
        validate_suite_cell(doc, path)
        key = cell_key(doc)
        if key in seen:
            raise ValueError(f"Duplicate cell key {key!r} in {path}")
        seen.add(key)
        if doc.get("status") == "unsupported":
            unsupported.append(doc)
            continue
        validate_measurements(doc, path)
        cells.append(doc)

    if not cells and not unsupported:
        raise ValueError(f"No {SUITE_SCHEMA} result JSONs found under {suite_dir}")
    validate_targets(cells, expected_platforms, ci_gate=ci_gate)
    if ci_gate and not cells:
        raise ValueError("No measured suite results")
    if ci_gate and "linux" in expected_platforms and parity_doc is None:
        raise ValueError(f"Missing {PARITY_SCHEMA} result from the Linux job")

    violations: list[str] = []
    warnings: list[str] = []
    comparison = "unverified"
    if baseline_path is not None and baseline_path.exists():
        baseline = json.loads(baseline_path.read_text(encoding="utf-8"))
        if (not isinstance(baseline, dict) or baseline.get("schema") != BASELINE_SCHEMA
                or not isinstance(baseline.get("cells"), list) or not baseline["cells"]):
            raise ValueError(f"{baseline_path}: missing or invalid standard baseline")
        violations, warnings = compare_against_baseline(
            cells, baseline, warn_only_latency=warn_only_latency,
            path=baseline_path, ci_run_id=ci_run_id if ci_gate else None, expected_platforms=expected_platforms,
        )
        if cells:
            comparison = "failed" if violations else "compared"
    elif baseline_path is not None:
        warnings.append(f"Missing {baseline_path}. Regression comparison is unverified.")

    return {
        "schema": BASELINE_SCHEMA,
        "commit_sha": commit_sha,
        "ci_run_id": ci_run_id,
        "source_matched": source_complete,
        "comparison_status": comparison,
        "generated_at_utc": dt.datetime.now(dt.timezone.utc).isoformat(),
        "parity": parity_doc,
        "cells": cells,
        "unsupported": unsupported,
        "warnings": warnings,
        "violations": violations,
        "t4_gpu_present_latency_ms": None,
    }


def same_destination(left: Path, right: Path) -> bool:
    return left.resolve() == right.resolve() or (left.exists() and right.exists() and left.samefile(right))


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--suite-dir", default="results/standard-suite")
    ap.add_argument("--parity-json", default=None)
    ap.add_argument("--baseline", default="benchmarks/results/rune-standard-baseline-v2.json")
    ap.add_argument("--no-baseline-check", action="store_true")
    ap.add_argument("--warn-only-latency", action="store_true", help="Emit latency regressions as warnings instead of hard failures")
    ap.add_argument("--expected-platforms", default="")
    ap.add_argument("--ci-gate", action="store_true",
                    help="Require producer commit and run IDs, measured frames, replays and workflow workloads")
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
                ["gh", "run", "download", args.from_gh_run, "-p", "cavetto-standard-suite-*", "-D", str(tmp_dir)]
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
        reference = Path(args.baseline)
        protected = [reference, reference.with_suffix(".md")]
        if args.write_baseline:
            if same_destination(*protected) or any(p.exists() or p.is_symlink() for p in protected):
                ap.error("Keep prior evidence, use a new baseline path")
            expected_plats = ["linux", "web", "macos", "ios", "windows", "android"]
        baseline_path = None if (args.no_baseline_check or args.write_baseline) else reference

        # Check both destinations before writing either report, even when comparison is disabled.
        out_json, out_md = Path(args.out_json), Path(args.out_md)
        if parity_json is not None:
            protected.append(parity_json)
        if out_json.exists() or out_md.exists():
            protected.extend(suite_dir.resolve().rglob("*.json"))
        for output in (out_json, out_md):
            if any(same_destination(output, path) for path in protected):
                ap.error("Report outputs must be distinct from each other, inputs and the baseline")
            protected.append(output)

        report = collect(
            suite_dir,
            parity_json,
            baseline_path,
            expected_plats,
            commit_sha,
            ci_run_id,
            warn_only_latency=args.warn_only_latency,
            ci_gate=args.ci_gate or args.write_baseline,
        )
        md = render_markdown(report)

        out_json.parent.mkdir(parents=True, exist_ok=True)
        out_json.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")

        out_md.parent.mkdir(parents=True, exist_ok=True)
        out_md.write_text(md, encoding="utf-8")

        if args.write_baseline:
            reference.parent.mkdir(parents=True, exist_ok=True)
            reference.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
            reference.with_suffix(".md").write_text(md, encoding="utf-8")
            print(f"WROTE_STANDARD_BASELINE:{reference} ({len(report['cells'])} cells)")

        print(f"STANDARD_BASELINE_COLLECTED:cells={len(report['cells'])}:unsupported={len(report['unsupported'])}:warnings={len(report['warnings'])}:violations={len(report['violations'])}")
        if report["warnings"]:
            for w in report["warnings"]:
                print(f"::warning::{w}")
        if report["violations"]:
            for v in report["violations"]:
                print(f"::error::{v}", file=sys.stderr)
            return 1
        if args.ci_gate and baseline_path is not None and report["comparison_status"] == "unverified":
            print("::error::No independent Rune baseline for regression acceptance", file=sys.stderr)
            return 2
        return 0
    finally:
        if tmp_cleanup is not None:
            import shutil
            shutil.rmtree(tmp_cleanup, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
