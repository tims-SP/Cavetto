#!/usr/bin/env python3
"""Unified same-SHA CI artifact collector and G1-G5 acceptance matrix generator (R08 + R09)."""
import argparse
import json
from pathlib import Path


def build_report(
    spec: dict,
    metrics_files: list[Path],
    package_files: list[Path],
    expected_sha: str,
    run_id: str,
) -> dict:
    cells = []
    for path in sorted(metrics_files):
        doc = json.loads(path.read_text(encoding="utf-8"))
        prov = doc.get("provenance") or {}
        if expected_sha and prov.get("commit_sha") != expected_sha:
            raise ValueError(
                f"SHA mismatch in {path}: expected {expected_sha}, got {prov.get('commit_sha')!r}"
            )
        if doc.get("gpu_present_latency_ms") is not None or doc.get("end_to_end_latency_ms") is not None:
            raise ValueError(f"Unmeasured hardware latency must stay null in {path}")
        cells.append(doc)

    packages = []
    for path in sorted(package_files):
        packages.append(json.loads(path.read_text(encoding="utf-8")))

    # Group paired Svelte vs Solid results by (platform, rust_target_triple, package_variant)
    grouped: dict[tuple[str, str, str], dict[str, dict]] = {}
    for c in cells:
        prov = c.get("provenance") or {}
        key = (
            c.get("platform", "unknown"),
            prov.get("rust_target_triple") or prov.get("device_abi") or "unknown",
            prov.get("package_variant") or "default",
        )
        grouped.setdefault(key, {})[c["framework"]] = c

    paired_comparisons = []
    for (plat, target, pkg_var), fws in sorted(grouped.items()):
        sv = fws.get("svelte")
        so = fws.get("solid")
        entry = {
            "platform": plat,
            "rust_target": target,
            "package_variant": pkg_var,
            "svelte_raw_p50_us": sv.get("p50_us") if sv else None,
            "solid_raw_p50_us": so.get("p50_us") if so else None,
            "svelte_matched_fw_p50_us": (sv.get("matched_framework_control") or {}).get("p50_us") if sv else None,
            "solid_matched_fw_p50_us": (so.get("matched_framework_control") or {}).get("p50_us") if so else None,
            "svelte_rust_ctrl_p50_us": (sv.get("matched_mutation_control") or {}).get("p50_us") if sv else None,
            "solid_rust_ctrl_p50_us": (so.get("matched_mutation_control") or {}).get("p50_us") if so else None,
            "svelte_p99_us": sv.get("p99_us") if sv else None,
            "solid_p99_us": so.get("p99_us") if so else None,
            "svelte_outliers_gt_50ms": len(sv.get("outliers_gt_50ms") or []) if sv else None,
            "solid_outliers_gt_50ms": len(so.get("outliers_gt_50ms") or []) if so else None,
        }
        paired_comparisons.append(entry)

    # Evaluate G1-G5 gates against spec
    def pkg_matches(t: dict, p: dict) -> bool:
        plat = p.get("platform")
        os_name = t["os"]
        arch = t["arch"]
        if os_name in ("linux", "windows"):
            return plat == os_name and p.get("arch") == arch
        if os_name == "macos":
            arches = p.get("arches") or []
            return plat == "macos" and (("arm64" in arches) if arch == "aarch64" else (arch in arches))
        if os_name == "ios":
            if plat != "ios":
                return False
            arches = p.get("arches") or []
            variant = (p.get("variant") or p.get("archive_name") or "").lower()
            is_device = "device" in variant or variant.endswith(".ipa")
            if arch == "arm64-sim":
                return "arm64" in arches and not is_device
            if arch == "x86_64-sim":
                return "x86_64" in arches and not is_device
            if arch == "arm64-device":
                return "arm64" in arches and is_device
            return False
        if os_name == "android":
            return plat in ("android-apk", "android-aab") and (
                p.get("abi") == arch or arch in (p.get("abis") or {})
            )
        if os_name == "web":
            return plat == "web" and p.get("arch") == "wasm32"
        return False

    target_rows = []
    for t in spec["targets"]:
        matching_cells = [
            c for c in cells
            if (c.get("provenance") or {}).get("rust_target_triple") == t["rust_target"]
            or (t["os"] == "web" and c.get("platform") == "web")
        ]
        matching_pkgs = [p for p in packages if pkg_matches(t, p)]
        if t["support_status"] == "unsupported":
            g1 = "UNSUPPORTED"
            g2 = "UNSUPPORTED"
        else:
            g1 = "PASS" if (matching_cells or matching_pkgs) else "PENDING"
            g2 = "PASS" if matching_pkgs else "PENDING"
        target_rows.append({
            "id": t["id"],
            "os": t["os"],
            "arch": t["arch"],
            "rust_target": t["rust_target"],
            "gpui_backend": t["gpui_backend"],
            "backend_tier": t["backend_tier"],
            "support_status": t["support_status"],
            "unsupported_reason": t.get("unsupported_reason"),
            "g1_build_and_target": g1,
            "g2_package_verified": g2,
            "g3_live_run_cells": len(matching_cells),
            "g5_architecture_tier": t["backend_tier"],
        })

    return {
        "schema": "gpui-g1-g5-acceptance/v1",
        "commit_sha": expected_sha,
        "ci_run_id": run_id,
        "gates": {
            "g1_targets_defined": len(spec["targets"]),
            "g2_packages_verified": len(packages),
            "g3_live_cells_passed": len(cells),
            "g4_gpu_present_measured": 0,
            "g5_official_zed_v1_30_2_platforms": ["linux", "windows", "macos", "ios", "web"],
            "g5_independent_backend_platforms": ["android (gpui-pre 0.3.6 GLES)"],
        },
        "target_matrix": target_rows,
        "paired_comparisons": paired_comparisons,
        "cells": cells,
        "packages": packages,
    }


def render_markdown(report: dict) -> str:
    lines = [
        "# GPUI Runtime Lab — Unified Same-SHA Acceptance Report (G1–G5)",
        "",
        f"- **Commit SHA**: `{report['commit_sha']}`",
        f"- **CI Run ID**: `{report['ci_run_id']}`",
        f"- **G2 Verified Packages**: `{report['gates']['g2_packages_verified']}`",
        f"- **G3 Live Hermes → Render Cells Passed**: `{report['gates']['g3_live_cells_passed']}`",
        f"- **G4 GPU Present / E2E Hardware**: `0` (`null`, excluded from non-hardware scope)",
        "",
        "## G1 / G2 / G3 / G5 Architecture & Package Matrix",
        "",
        "| Target ID | OS | Arch | Rust Target | Support Status | G1 Build | G2 Pkg | G3 Live Cells | Backend Tier |",
        "|---|---|---|---|---|---|---|---:|---|",
    ]
    for row in report["target_matrix"]:
        lines.append(
            f"| {row['id']} | {row['os']} | {row['arch']} | `{row['rust_target']}` | "
            f"{row['support_status']} | {row['g1_build_and_target']} | {row['g2_package_verified']} | "
            f"{row['g3_live_run_cells']} | {row['backend_tier']} |"
        )
    lines.extend([
        "",
        "## G4 Paired Framework Comparison (T0 -> T2 Entry, µs)",
        "",
        "| Platform | Target | Svelte/Solid Raw P50 | Svelte/Solid Matched-Renderer P50 | Svelte/Solid Rust-Control P50 | Svelte/Solid P99 | Outliers >50ms |",
        "|---|---|---:|---:|---:|---:|---:|",
    ])
    for p in report["paired_comparisons"]:
        lines.append(
            f"| {p['platform']} | `{p['rust_target']}` | "
            f"{p['svelte_raw_p50_us']} / {p['solid_raw_p50_us']} | "
            f"{p['svelte_matched_fw_p50_us']} / {p['solid_matched_fw_p50_us']} | "
            f"{p['svelte_rust_ctrl_p50_us']} / {p['solid_rust_ctrl_p50_us']} | "
            f"{p['svelte_p99_us']} / {p['solid_p99_us']} | "
            f"{p['svelte_outliers_gt_50ms']} / {p['solid_outliers_gt_50ms']} |"
        )
    lines.append("")
    return "\n".join(lines)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--spec", required=True, type=Path)
    ap.add_argument("--artifacts-dir", required=True, type=Path)
    ap.add_argument("--expected-sha", default="")
    ap.add_argument("--run-id", default="")
    ap.add_argument("--out-json", required=True, type=Path)
    ap.add_argument("--out-md", required=True, type=Path)
    ap.add_argument("--require-complete", action="store_true")
    args = ap.parse_args()

    spec = json.loads(args.spec.read_text(encoding="utf-8"))
    metrics_files = list(args.artifacts_dir.rglob("*-metrics.json"))
    package_files = list(args.artifacts_dir.rglob("*-package.json"))
    report = build_report(spec, metrics_files, package_files, args.expected_sha, args.run_id)
    args.out_json.parent.mkdir(parents=True, exist_ok=True)
    args.out_json.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    args.out_md.write_text(render_markdown(report), encoding="utf-8")
    print(f"GPUI_MATRIX_COLLECTED:cells={len(report['cells'])}:packages={len(report['packages'])}:sha={args.expected_sha}")
    if args.require_complete:
        failures = []
        for row in report["target_matrix"]:
            if row["support_status"] in ("supported_build_package", "supported_build_package_run"):
                if row["g2_package_verified"] != "PASS":
                    failures.append(f"{row['id']}: g2_package_verified={row['g2_package_verified']}")
            if row["support_status"] == "supported_build_package_run":
                if row["g3_live_run_cells"] < 2:
                    failures.append(f"{row['id']}: g3_live_run_cells={row['g3_live_run_cells']} (expected 2)")
        if failures:
            raise SystemExit("Incomplete same-SHA acceptance matrix:\n  " + "\n  ".join(failures))


if __name__ == "__main__":
    main()
