#!/usr/bin/env python3
"""Extract verified GPUI Render-callback metrics for replay or live Hermes/JSI.

The measured endpoint is a real GPUI Render callback, never GPU Present.
"""
import argparse
import json
import re
from pathlib import Path

_LOGCAT_RE = re.compile(
    r"^\d{2}-\d{2}\s+\d{2}:\d{2}:\d{2}\.\d+\s+(\d+)\s+(\d+)\s+[VDIWEFA]\s+([^\s:]+): (.*)$"
)


def _decode_result_at(raw_lines: list[str], idx: int, prefix: str) -> dict:
    line = raw_lines[idx]
    buf = line[line.index(prefix) + len(prefix):].rstrip("\r\n")
    try:
        return json.loads(buf)
    except json.JSONDecodeError:
        head_match = _LOGCAT_RE.match(line)
        if not head_match:
            raise
        stream_key = (head_match.group(1), head_match.group(2), head_match.group(3))
        for j in range(idx + 1, min(len(raw_lines), idx + 64)):
            nxt = raw_lines[j]
            if (
                prefix in nxt
                or "GPUI_REPLAY_BENCH_PASS:" in nxt
                or "GPUI_LIVE_HERMES_PASS:" in nxt
            ):
                break
            cont_match = _LOGCAT_RE.match(nxt)
            if not cont_match:
                continue
            if (cont_match.group(1), cont_match.group(2), cont_match.group(3)) != stream_key:
                continue
            buf += cont_match.group(4).rstrip("\r\n")
            try:
                return json.loads(buf)
            except json.JSONDecodeError:
                continue
        return json.loads(buf)


def extract(raw: str, framework: str) -> dict:
    prefix = "GPUI_REPLAY_BENCH_RESULT:"
    # macOS/iOS unified logging prepends timestamp, process and subsystem
    # metadata before Rust log payloads, and Android logcat wraps payloads >~4KB
    # across multiple entries with the same (pid, tid, tag).
    raw_lines = raw.splitlines()
    matches = [idx for idx, line in enumerate(raw_lines) if prefix in line]
    if len(matches) != 1:
        raise ValueError(f"expected exactly one real GPUI result, got {len(matches)}")
    data = _decode_result_at(raw_lines, matches[0], prefix)
    if data.get("framework") != framework:
        raise ValueError("framework mismatch")
    if data.get("schema") != "gpui-render-replay/v1":
        raise ValueError("schema mismatch")
    live = data.get("live_hermes_vm") is True and data.get("live_jsi_to_gpui") is True
    replay = data.get("live_jsi_to_gpui") is False and data.get("live_hermes_vm") is False
    if not (live or replay):
        raise ValueError("inconsistent Hermes/JSI source claims")
    if live and data.get("source") != "live-Hermes-HBC-in-process":
        raise ValueError("live Hermes run has an invalid source marker")
    if replay:
        if data.get("source") != "precomputed-Hermes-scene":
            raise ValueError("replay run has an invalid source marker")
        if data.get("driver") != "gpui-timer-internal":
            raise ValueError("replay run did not use the GPUI timer driver")
        if data.get("metric") != "notify_to_render_callback_us_NOT_GPU_present":
            raise ValueError("replay run metric does not end at the Render callback")
    if live:
        if data.get("driver") not in (
            "gpui-timer-repeated-framework-click-hbc",
            "gpui-mobile-timer-repeated-framework-click-hbc",
        ):
            raise ValueError("live run did not use repeated framework HBC events")
        if data.get("metric") != "jsi_mutation_to_render_callback_us_NOT_GPU_present":
            raise ValueError("live run metric does not end at the JSI-to-Render boundary")
        if data.get("interactive_hermes_mutation_batches") != 120:
            raise ValueError("live run must deliver exactly one JSI mutation batch for each of 120 framework events")
        if data.get("hermes_mutation_batches", 0) < data.get("interactive_hermes_mutation_batches", 0):
            raise ValueError("live HBC mutation batch accounting is inconsistent")
        if data.get("gpu_present_latency_ms") is not None or data.get("end_to_end_latency_ms") is not None:
            raise ValueError("live Render callback run must not claim GPU Present or E2E")
    if data.get("scheduled_updates") != 120 or data.get("applied_updates") != 120:
        raise ValueError("incomplete update sequence")
    if data.get("render_callbacks_with_pending_update", 0) < 20:
        raise ValueError("insufficient actually scheduled render callbacks")
    for metric in ("p50_us", "p95_us", "p99_us"):
        if not isinstance(data.get(metric), int) or data[metric] < 0:
            raise ValueError(f"invalid measured {metric}")
    if data["p95_us"] < data["p50_us"] or data["p99_us"] < data["p95_us"]:
        raise ValueError("percentile ordering invalid")
    if "matched_mutation_control" in data:
        ctrl = data["matched_mutation_control"]
        if not isinstance(ctrl, dict) or ctrl.get("iterations") != 60 or ctrl.get("ops_per_step") != 4 or ctrl.get("total_ops") != 240:
            raise ValueError("invalid matched_mutation_control parameters")
        if not isinstance(ctrl.get("render_samples"), int) or ctrl["render_samples"] < 1:
            raise ValueError("matched_mutation_control missing render_samples")
        for metric in ("p50_us", "p95_us", "p99_us"):
            if not isinstance(ctrl.get(metric), int) or ctrl[metric] < 0:
                raise ValueError(f"invalid matched_mutation_control {metric}")
        if not (ctrl["p50_us"] <= ctrl["p95_us"] <= ctrl["p99_us"]):
            raise ValueError("matched_mutation_control percentile ordering invalid")
    if "continuous_stress" in data:
        stress = data["continuous_stress"]
        if not isinstance(stress, dict) or stress.get("batches_submitted") != 120:
            raise ValueError("invalid continuous_stress parameters")
        if not isinstance(stress.get("render_callbacks_observed"), int) or stress["render_callbacks_observed"] < 1:
            raise ValueError("continuous_stress missing render_callbacks_observed")
        if not isinstance(stress.get("max_queue_depth"), int) or stress["max_queue_depth"] < 1:
            raise ValueError("continuous_stress missing max_queue_depth")
        if not isinstance(stress.get("coalesced_updates"), int) or not (0 <= stress["coalesced_updates"] <= 120):
            raise ValueError("continuous_stress invalid coalesced_updates")
        for metric in ("p50_us", "p95_us", "p99_us"):
            if not isinstance(stress.get(metric), int) or stress[metric] < 0:
                raise ValueError(f"invalid continuous_stress {metric}")
        if not (stress["p50_us"] <= stress["p95_us"] <= stress["p99_us"]):
            raise ValueError("continuous_stress percentile ordering invalid")
    if "dynamic_workload_breakdown" in data:
        dyn = data["dynamic_workload_breakdown"]
        if not isinstance(dyn, list) or len(dyn) != 8:
            raise ValueError("dynamic_workload_breakdown must have 8 steps")
        for step in dyn:
            if not isinstance(step, dict) or not isinstance(step.get("op"), str) or not step["op"]:
                raise ValueError("invalid dynamic_workload_breakdown op")
            if not isinstance(step.get("ops_emitted"), int) or step["ops_emitted"] < 1:
                raise ValueError("invalid dynamic_workload_breakdown ops_emitted")
            if not isinstance(step.get("render_lag_us"), int) or step["render_lag_us"] < 0:
                raise ValueError("invalid dynamic_workload_breakdown render_lag_us")
    if "matched_framework_control" in data:
        fw_ctrl = data["matched_framework_control"]
        if not isinstance(fw_ctrl, dict) or fw_ctrl.get("iterations") != 60 or fw_ctrl.get("ops_per_step") != 3 or fw_ctrl.get("total_ops") != 180:
            raise ValueError("invalid matched_framework_control parameters")
        if not isinstance(fw_ctrl.get("render_samples"), int) or fw_ctrl["render_samples"] < 1:
            raise ValueError("matched_framework_control missing render_samples")
        for metric in ("p50_us", "p95_us", "p99_us"):
            if not isinstance(fw_ctrl.get(metric), int) or fw_ctrl[metric] < 0:
                raise ValueError(f"invalid matched_framework_control {metric}")
    if "stress_benchmarks" in data:
        sb = data["stress_benchmarks"]
        if not isinstance(sb, dict) or "timed_burst" not in sb or "immediate_burst" not in sb:
            raise ValueError("stress_benchmarks must include timed_burst and immediate_burst")
        tb, ib = sb["timed_burst"], sb["immediate_burst"]
        if tb.get("batches_submitted") != 60 or ib.get("batches_submitted") != 120:
            raise ValueError("invalid timed_burst or immediate_burst batch count")
        if tb.get("dropped_or_overwritten") != 0 or ib.get("dropped_or_overwritten") != 0:
            raise ValueError("stress_benchmarks dropped_or_overwritten must be 0")
    if "latency_layers" in data:
        ll = data["latency_layers"]
        if not isinstance(ll, dict) or ll.get("t4_gpu_present_latency_ms") is not None or ll.get("end_to_end_latency_ms") is not None:
            raise ValueError("latency_layers must keep t4_gpu_present_latency_ms and end_to_end_latency_ms null")
        for key in ("t0_to_t1_scene_apply_us", "t0_to_t2_jsi_to_render_entry_us", "t2_to_t3_render_body_us", "t0_to_t3_jsi_to_render_complete_us"):
            if not isinstance(ll.get(key), dict) or ll[key].get("count", 0) < 20:
                raise ValueError(f"latency_layers.{key} missing sample summary")
    if "provenance" in data and not isinstance(data["provenance"], dict):
        raise ValueError("provenance must be an object")
    if f"GPUI_REPLAY_BENCH_PASS:{framework}" not in raw:
        raise ValueError("runtime did not assert benchmark passed")
    return data

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--log", required=True, type=Path)
    parser.add_argument("--framework", choices=("svelte", "solid"), required=True)
    parser.add_argument("--platform", choices=("linux", "windows", "macos", "ios", "android"), required=True)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--commit-sha", default="")
    parser.add_argument("--android-variant", default="")
    parser.add_argument("--runner-type", default="")
    parser.add_argument("--device-abi", default="")
    parser.add_argument("--gpu-backend", default="")
    parser.add_argument("--gpui-backend", default="")
    parser.add_argument("--rust-target", default="")
    parser.add_argument("--package-variant", default="")
    parser.add_argument("--require-extended", action="store_true")
    args = parser.parse_args()
    metrics = extract(args.log.read_text(encoding="utf-8"), args.framework)
    if args.require_extended:
        for req_key in (
            "raw_framework_workload",
            "dynamic_workload_breakdown",
            "matched_mutation_control",
            "matched_framework_control",
            "stress_benchmarks",
            "latency_layers",
            "continuous_stress",
            "provenance",
        ):
            if req_key not in metrics:
                raise SystemExit(f"Missing required extended benchmark key: {req_key}")
    prov = dict(metrics.get("provenance") or {})
    for cli_val, key in (
        (args.commit_sha, "commit_sha"),
        (args.android_variant, "android_build_variant"),
        (args.runner_type, "runner_type"),
        (args.device_abi, "device_abi"),
        (args.gpu_backend, "gpu_backend"),
        (args.gpui_backend, "gpui_backend"),
        (args.rust_target, "rust_target_triple"),
        (args.package_variant, "package_variant"),
    ):
        if cli_val:
            if key in prov and prov[key] not in (None, "", cli_val):
                raise SystemExit(f"Provenance mismatch for {key}: runtime={prov[key]!r} cli={cli_val!r}")
            prov[key] = cli_val
    if args.platform == "android" and args.android_variant and prov.get("android_build_variant") != args.android_variant:
        raise SystemExit(f"Expected android_build_variant={args.android_variant!r}, got {prov.get('android_build_variant')!r}")
    if prov:
        metrics["provenance"] = prov
    metrics["platform"] = args.platform
    metrics["status"] = "PASS"
    args.out.parent.mkdir(exist_ok=True, parents=True)
    args.out.write_text(json.dumps(metrics, indent=2, sort_keys=True) + "\n")
    print(f"GPUI_REPLAY_METRICS_VERIFIED:{args.platform}:{args.framework} p50={metrics['p50_us']}us p95={metrics['p95_us']}us")

if __name__ == "__main__":
    main()
