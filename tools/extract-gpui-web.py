#!/usr/bin/env python3
"""Validate actual Chromium DOM mutations from GPUI Web Wasm execution.

The GPUI Web application publishes JSON into a hidden <pre> after its own
real Entity updates and Render callbacks. Parse the browser's DOM output,
never a script literal or a fabricated benchmark.
"""
import argparse
import json
from html.parser import HTMLParser
from pathlib import Path

EXPECTED_LIVE_SCENE_OPS = {
    "svelte": 53215,
    "solid": 47137,
}


class BenchMarker(HTMLParser):
    def __init__(self):
        super().__init__()
        self.nodes = []
        self.active = None

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if tag == "pre" and attrs.get("id") == "gpui-bench-result":
            self.active = {"attrs": attrs, "text": ""}
            self.nodes.append(self.active)

    def handle_data(self, data):
        if self.active is not None:
            self.active["text"] += data

    def handle_endtag(self, tag):
        if tag == "pre":
            self.active = None


def extract(html: str, framework: str) -> dict:
    doc = BenchMarker()
    doc.feed(html)
    if len(doc.nodes) != 1:
        raise ValueError(f"expected one live GPUI result node, found {len(doc.nodes)}")
    marker = doc.nodes[0]
    if marker["attrs"].get("data-status") != "pass":
        raise ValueError("GPUI did not assert replay complete")
    metrics = json.loads(marker["text"])
    if metrics.get("schema") != "gpui-render-replay/v1" or metrics.get("platform") != "web":
        raise ValueError("wrong benchmark schema")
    if metrics.get("framework") != framework:
        raise ValueError("wrong framework")
    if metrics.get("scheduled_updates") != 120 or metrics.get("applied_updates") != 120:
        raise ValueError("partial web scene updates")
    if metrics.get("render_callbacks_with_pending_update", 0) < 20:
        raise ValueError("render callback evidence insufficient")
    is_live_vm = metrics.get("live_hermes_vm")
    is_live_bridge = metrics.get("live_jsi_to_gpui")
    if not isinstance(is_live_vm, bool) or not isinstance(is_live_bridge, bool):
        raise ValueError("invalid live bridge flags")
    if is_live_vm != is_live_bridge:
        raise ValueError("mismatched live_hermes_vm and live_jsi_to_gpui flags")
    if is_live_vm:
        if metrics.get("source") != "live-Hermes-WASM-in-browser":
            raise ValueError("unverified live bridge claim without live-Hermes-WASM-in-browser source")
        if metrics.get("initial_hermes_mutation_batches") != 7:
            raise ValueError("unexpected initial_hermes_mutation_batches for live web")
        if metrics.get("interactive_hermes_mutation_batches") != 120:
            raise ValueError("unexpected interactive_hermes_mutation_batches for live web")
        if metrics.get("scene_operations") != EXPECTED_LIVE_SCENE_OPS[framework]:
            raise ValueError(
                f"unexpected scene_operations for {framework}: {metrics.get('scene_operations')}"
            )
        if metrics.get("gpu_present_latency_ms") is not None:
            raise ValueError("gpu_present_latency_ms must remain null")
        if metrics.get("end_to_end_latency_ms") is not None:
            raise ValueError("end_to_end_latency_ms must remain null")
    if not all(isinstance(metrics.get(k), int) for k in ("p50_us", "p95_us", "p99_us")):
        raise ValueError("missing measured latency quantiles")
    if not (0 <= metrics["p50_us"] <= metrics["p95_us"] <= metrics["p99_us"]):
        raise ValueError("invalid p50/p95/p99")
    if "matched_mutation_control" in metrics:
        ctrl = metrics["matched_mutation_control"]
        if not isinstance(ctrl, dict) or ctrl.get("iterations") != 60 or ctrl.get("ops_per_step") != 4 or ctrl.get("total_ops") != 240:
            raise ValueError("invalid matched_mutation_control parameters")
        if not isinstance(ctrl.get("render_samples"), int) or ctrl["render_samples"] < 1:
            raise ValueError("matched_mutation_control missing render_samples")
        for metric in ("p50_us", "p95_us", "p99_us"):
            if not isinstance(ctrl.get(metric), int) or ctrl[metric] < 0:
                raise ValueError(f"invalid matched_mutation_control {metric}")
        if not (ctrl["p50_us"] <= ctrl["p95_us"] <= ctrl["p99_us"]):
            raise ValueError("matched_mutation_control percentile ordering invalid")
    if "continuous_stress" in metrics:
        stress = metrics["continuous_stress"]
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
    if "dynamic_workload_breakdown" in metrics:
        dyn = metrics["dynamic_workload_breakdown"]
        if not isinstance(dyn, list) or len(dyn) != 8:
            raise ValueError("dynamic_workload_breakdown must have 8 steps")
        for step in dyn:
            if not isinstance(step, dict) or not isinstance(step.get("op"), str) or not step["op"]:
                raise ValueError("invalid dynamic_workload_breakdown op")
            if not isinstance(step.get("ops_emitted"), int) or step["ops_emitted"] < 1:
                raise ValueError("invalid dynamic_workload_breakdown ops_emitted")
            if not isinstance(step.get("render_lag_us"), int) or step["render_lag_us"] < 0:
                raise ValueError("invalid dynamic_workload_breakdown render_lag_us")
    if "matched_framework_control" in metrics:
        fw_ctrl = metrics["matched_framework_control"]
        if not isinstance(fw_ctrl, dict) or fw_ctrl.get("iterations") != 60 or fw_ctrl.get("ops_per_step") != 3 or fw_ctrl.get("total_ops") != 180:
            raise ValueError("invalid matched_framework_control parameters")
        if not isinstance(fw_ctrl.get("render_samples"), int) or fw_ctrl["render_samples"] < 1:
            raise ValueError("matched_framework_control missing render_samples")
        for metric in ("p50_us", "p95_us", "p99_us"):
            if not isinstance(fw_ctrl.get(metric), int) or fw_ctrl[metric] < 0:
                raise ValueError(f"invalid matched_framework_control {metric}")
    if "stress_benchmarks" in metrics:
        sb = metrics["stress_benchmarks"]
        if not isinstance(sb, dict) or "timed_burst" not in sb or "immediate_burst" not in sb:
            raise ValueError("stress_benchmarks must include timed_burst and immediate_burst")
        tb, ib = sb["timed_burst"], sb["immediate_burst"]
        if tb.get("batches_submitted") != 60 or ib.get("batches_submitted") != 120:
            raise ValueError("invalid timed_burst or immediate_burst batch count")
        if tb.get("dropped_or_overwritten") != 0 or ib.get("dropped_or_overwritten") != 0:
            raise ValueError("stress_benchmarks dropped_or_overwritten must be 0")
    if "latency_layers" in metrics:
        ll = metrics["latency_layers"]
        if not isinstance(ll, dict) or ll.get("t4_gpu_present_latency_ms") is not None or ll.get("end_to_end_latency_ms") is not None:
            raise ValueError("latency_layers must keep t4_gpu_present_latency_ms and end_to_end_latency_ms null")
        for key in ("t0_to_t1_scene_apply_us", "t0_to_t2_jsi_to_render_entry_us", "t2_to_t3_render_body_us", "t0_to_t3_jsi_to_render_complete_us"):
            if not isinstance(ll.get(key), dict) or ll[key].get("count", 0) < 20:
                raise ValueError(f"latency_layers.{key} missing sample summary")
    if "provenance" in metrics and not isinstance(metrics["provenance"], dict):
        raise ValueError("provenance must be an object")
    return metrics


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--dom", required=True, type=Path)
    ap.add_argument("--framework", required=True, choices=("svelte", "solid"))
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--require-live", action="store_true")
    ap.add_argument("--require-extended", action="store_true")
    ap.add_argument("--commit-sha", default="")
    ap.add_argument("--runner-type", default="")
    ap.add_argument("--device-abi", default="")
    ap.add_argument("--gpu-backend", default="")
    ap.add_argument("--hermes-engine-digest", default="")
    ap.add_argument("--rust-target", default="")
    ap.add_argument("--package-variant", default="")
    opts = ap.parse_args()
    record = extract(opts.dom.read_text(encoding="utf-8"), opts.framework)
    if opts.require_live and not record.get("live_hermes_vm"):
        raise SystemExit("Expected live_hermes_vm=true but got replay metrics")
    if opts.require_extended:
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
            if req_key not in record:
                raise SystemExit(f"Missing required extended benchmark key: {req_key}")
    prov = dict(record.get("provenance") or {})
    for cli_val, key in (
        (opts.commit_sha, "commit_sha"),
        (opts.runner_type, "runner_type"),
        (opts.device_abi, "device_abi"),
        (opts.gpu_backend, "gpu_backend"),
        (opts.hermes_engine_digest, "hermes_engine_digest"),
        (opts.rust_target, "rust_target_triple"),
        (opts.package_variant, "package_variant"),
    ):
        if cli_val:
            if key in prov and prov[key] not in (None, "", cli_val):
                raise SystemExit(f"Provenance mismatch for {key}: runtime={prov[key]!r} cli={cli_val!r}")
            prov[key] = cli_val
    if prov:
        record["provenance"] = prov
    record["status"] = "PASS"
    record["browser_measurement_note"] = "DOM and screenshot captured in the same Playwright session"
    opts.out.parent.mkdir(exist_ok=True, parents=True)
    opts.out.write_text(json.dumps(record, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    mode = "LIVE" if record.get("live_hermes_vm") else "REPLAY"
    print(
        f"GPUI_WEB_{mode}_METRICS_VERIFIED:{opts.framework} "
        f"p50={record['p50_us']}us p95={record['p95_us']}us"
    )


if __name__ == "__main__":
    main()
