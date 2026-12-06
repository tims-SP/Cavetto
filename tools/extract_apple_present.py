#!/usr/bin/env python3
"""Extract and validate GPUI_APPLE_PRESENT_PROBE metrics alongside Render replay JSON."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import importlib.util

_PREFIX = "GPUI_APPLE_PRESENT_PROBE:"


def _extract_replay_record(raw_log: str, framework: str) -> dict:
    prefix = "CAVETTO_REPLAY_BENCH_RESULT:"
    records: list[dict] = []
    for line in raw_log.splitlines():
        if prefix not in line:
            continue
        payload = line[line.index(prefix) + len(prefix):].strip()
        rec = json.loads(payload)
        if rec.get("framework") == framework:
            records.append(rec)
    if not records:
        raise ValueError(f"no {prefix} entry found for framework={framework}")
    return records[-1]


def extract_present_probe(raw_log: str) -> dict:
    samples: list[dict] = []
    for line in raw_log.splitlines():
        if _PREFIX not in line:
            continue
        payload = line[line.index(_PREFIX) + len(_PREFIX):].strip()
        samples.append(json.loads(payload))
    if not samples:
        raise ValueError("no GPUI_APPLE_PRESENT_PROBE entries found in log")
    latest = samples[-1]
    for req in (
        "submitted_frames",
        "gpu_completed_callbacks",
        "presented_callbacks",
        "completed_pairs",
        "draw_to_encode_us",
        "draw_to_gpu_complete_us",
        "draw_to_present_handler_us",
        "gpu_complete_to_present_handler_us",
    ):
        if req not in latest:
            raise ValueError(f"missing {req} in GPUI_APPLE_PRESENT_PROBE")
    if latest["submitted_frames"] < 10 or latest["gpu_completed_callbacks"] < 10:
        raise ValueError(
            f"insufficient GPU command-buffer completions: submitted={latest['submitted_frames']} completed={latest['gpu_completed_callbacks']}"
        )
    if latest.get("supports_add_presented_handler", True):
        if latest["completed_pairs"] < 10 or latest["presented_callbacks"] < 10:
            raise ValueError("MTLDrawable addPresentedHandler supported but callbacks did not fire")
    return latest


def build_present_probe_report(
    *,
    raw_log: str,
    framework: str,
    platform: str,
    target_triple: str,
    commit_sha: str,
) -> dict:
    replay = _extract_replay_record(raw_log, framework)
    present = extract_present_probe(raw_log)
    t2_t3 = replay["latency_layers"]["t2_to_t3_render_body_us"]
    t0_t3 = replay["latency_layers"]["t0_to_t3_jsi_to_render_complete_us"]
    draw_gpu = present["draw_to_gpu_complete_us"]
    draw_pres = present["draw_to_present_handler_us"]
    gpu_to_pres = present["gpu_complete_to_present_handler_us"]

    supports_ph = bool(present.get("supports_add_presented_handler", True))
    hw_nonzero = present.get("presented_time_nonzero_count", 0)
    hw_zero = present.get("presented_time_zero_count", 0)
    sched_nonzero = present.get("target_presentation_nonzero_count", 0)
    if not supports_ph and sched_nonzero > 0:
        hw_status = f"simulator_scheduled_target_presentation_only_count_{sched_nonzero}"
    elif not supports_ph:
        hw_status = "unsupported_missing_MTLDrawable_addPresentedHandler_selector"
    elif hw_nonzero > 0:
        hw_status = "hardware_scanout_timestamps_reported"
    else:
        hw_status = f"present_handler_fired_with_zero_presentedTime_count_{hw_zero}"

    return {
        "schema": "gpui-t4-present-probe/v1",
        "platform": platform,
        "target_triple": target_triple,
        "framework": framework,
        "commit_sha": commit_sha,
        "t0_to_t3_render_complete_us": t0_t3,
        "t2_to_t3_render_body_us": t2_t3,
        "metal_present_probe": present,
        "t4_present_handler_supported": supports_ph,
        "scheduled_target_presentation_available": sched_nonzero > 0,
        "distinguishes_render_from_present": bool(
            supports_ph
            and gpu_to_pres.get("p50_us") is not None
            and draw_pres.get("p50_us") is not None
            and draw_gpu.get("p50_us") is not None
            and draw_pres["p50_us"] >= draw_gpu["p50_us"]
        ),
        "hardware_presented_time_available": hw_nonzero > 0,
        "hardware_presented_time_status": hw_status,
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--log", required=True, type=Path)
    parser.add_argument("--framework", required=True, choices=("svelte", "solid"))
    parser.add_argument("--platform", required=True, choices=("macos", "ios"))
    parser.add_argument("--target-triple", required=True)
    parser.add_argument("--commit-sha", default="")
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()

    report = build_present_probe_report(
        raw_log=args.log.read_text(encoding="utf-8"),
        framework=args.framework,
        platform=args.platform,
        target_triple=args.target_triple,
        commit_sha=args.commit_sha,
    )
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    p = report["metal_present_probe"]
    print(
        f"CAVETTO_T4_PROBE_VERIFIED:{args.platform}:{args.framework} "
        f"gpu_cb={p['gpu_completed_callbacks']} "
        f"present_cb={p['presented_callbacks']} "
        f"draw_to_gpu_p50={p['draw_to_gpu_complete_us']['p50_us']}us "
        f"draw_to_present_p50={p['draw_to_present_handler_us']['p50_us']}us "
        f"gpu_to_present_p50={p['gpu_complete_to_present_handler_us']['p50_us']}us "
        f"status={report['hardware_presented_time_status']}"
    )


if __name__ == "__main__":
    main()
