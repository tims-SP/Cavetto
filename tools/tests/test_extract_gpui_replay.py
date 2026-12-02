import json
import unittest
from pathlib import Path
import importlib.util

root = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("metrics", root / "extract-gpui-replay.py")
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)

def log(**updates):
    d = {"schema": "gpui-render-replay/v1", "framework": "svelte",
         "live_jsi_to_gpui": False, "live_hermes_vm": False,
         "source": "precomputed-Hermes-scene", "driver": "gpui-timer-internal",
         "metric": "notify_to_render_callback_us_NOT_GPU_present",
         "scheduled_updates": 120, "applied_updates": 120,
         "render_callbacks_with_pending_update": 115,
         "p50_us": 350, "p95_us": 800, "p99_us": 1200}
    d.update(updates)
    return "GPUI_WINDOW_CREATED\nGPUI_REPLAY_BENCH_RESULT:" + json.dumps(d) + "\nGPUI_REPLAY_BENCH_PASS:svelte\n"

class TestExtract(unittest.TestCase):
    def test_positive(self):
        self.assertEqual(mod.extract(log(), "svelte")["p50_us"], 350)
    def test_missing_marker(self):
        with self.assertRaises(ValueError): mod.extract("GPUI_WINDOW_CREATED", "svelte")
    def test_wrong_framework(self):
        with self.assertRaises(ValueError): mod.extract(log(), "solid")
    def test_incomplete(self):
        with self.assertRaises(ValueError): mod.extract(log(applied_updates=119), "svelte")
    def test_claim_falsification(self):
        with self.assertRaises(ValueError): mod.extract(log(live_jsi_to_gpui=True), "svelte")
    def test_no_render(self):
        with self.assertRaises(ValueError): mod.extract(log(render_callbacks_with_pending_update=0), "svelte")
    def test_repeated_results(self):
        with self.assertRaises(ValueError): mod.extract(log()+log(), "svelte")
    def test_ios_unified_logging_prefix(self):
        # iOS/macOS unified logging adds timestamp/process metadata before
        # the Rust payload. The result record must still be parsed strictly.
        raw = log()
        raw = "\n".join(
            "2026-11-24 12:00:00.000 Df GpuiExample[123:456] [INFO] " + line
            if line.startswith("GPUI_REPLAY_BENCH_RESULT:") else line
            for line in raw.splitlines()
        )
        self.assertEqual(mod.extract(raw, "svelte")["p50_us"], 350)
    def test_missing_replay_source_rejected(self):
        with self.assertRaises(ValueError): mod.extract(log(source="precomputed-Hermes-JSON"), "svelte")
    def test_valid_live_hbc_jsi_record(self):
        live = log(
            source="live-Hermes-HBC-in-process",
            driver="gpui-timer-repeated-framework-click-hbc",
            metric="jsi_mutation_to_render_callback_us_NOT_GPU_present",
            live_jsi_to_gpui=True, live_hermes_vm=True,
            initial_hermes_mutation_batches=7,
            interactive_hermes_mutation_batches=120,
            hermes_mutation_batches=127,
            gpu_present_latency_ms=None, end_to_end_latency_ms=None)
        self.assertTrue(mod.extract(live, "svelte")["live_jsi_to_gpui"])
    def test_valid_mobile_live_hbc_jsi_record(self):
        live = log(
            source="live-Hermes-HBC-in-process",
            driver="gpui-mobile-timer-repeated-framework-click-hbc",
            metric="jsi_mutation_to_render_callback_us_NOT_GPU_present",
            live_jsi_to_gpui=True, live_hermes_vm=True,
            initial_hermes_mutation_batches=7,
            interactive_hermes_mutation_batches=120,
            hermes_mutation_batches=127,
            gpu_present_latency_ms=None, end_to_end_latency_ms=None)
        self.assertTrue(mod.extract(live, "svelte")["live_jsi_to_gpui"])
    def test_live_record_requires_mutation_batches(self):
        live = log(
            source="live-Hermes-HBC-in-process",
            driver="gpui-timer-repeated-framework-click-hbc",
            metric="jsi_mutation_to_render_callback_us_NOT_GPU_present",
            live_jsi_to_gpui=True, live_hermes_vm=True,
            initial_hermes_mutation_batches=7,
            interactive_hermes_mutation_batches=119,
            hermes_mutation_batches=126)
        with self.assertRaises(ValueError): mod.extract(live, "svelte")

    def _extended_live(self, **overrides):
        base = dict(
            source="live-Hermes-HBC-in-process",
            driver="gpui-timer-repeated-framework-click-hbc",
            metric="jsi_mutation_to_render_callback_us_NOT_GPU_present",
            live_jsi_to_gpui=True, live_hermes_vm=True,
            initial_hermes_mutation_batches=7,
            interactive_hermes_mutation_batches=120,
            hermes_mutation_batches=127,
            gpu_present_latency_ms=None, end_to_end_latency_ms=None,
            matched_mutation_control={
                "iterations": 60, "ops_per_step": 4, "total_ops": 240,
                "render_samples": 60, "p50_us": 120, "p95_us": 220, "p99_us": 300,
            },
            matched_framework_control={
                "iterations": 60, "ops_per_step": 3, "total_ops": 180,
                "render_samples": 60, "p50_us": 140, "p95_us": 240, "p99_us": 320,
            },
            stress_benchmarks={
                "timed_burst": {"batches_submitted": 60, "dropped_or_overwritten": 0},
                "immediate_burst": {"batches_submitted": 120, "dropped_or_overwritten": 0},
            },
            latency_layers={
                "t0_to_t1_scene_apply_us": {"count": 120, "p50_us": 15},
                "t0_to_t2_jsi_to_render_entry_us": {"count": 120, "p50_us": 200},
                "t2_to_t3_render_body_us": {"count": 120, "p50_us": 80},
                "t0_to_t3_jsi_to_render_complete_us": {"count": 120, "p50_us": 280},
                "t4_gpu_present_latency_ms": None,
                "end_to_end_latency_ms": None,
            },
            continuous_stress={
                "batches_submitted": 120, "render_callbacks_observed": 24,
                "max_queue_depth": 5, "coalesced_updates": 96,
                "p50_us": 400, "p95_us": 900, "p99_us": 1400,
            },
            dynamic_workload_breakdown=[
                {"op": op, "ops_emitted": 4, "render_lag_us": 250}
                for op in ("counter", "theme_dark", "window_slide", "keyed_reorder_1000",
                           "collapse", "theme_light", "window_restore", "counter_restore")
            ],
            provenance={"rust_profile": "release", "android_build_variant": None},
        )
        base.update(overrides)
        return log(**base)

    def test_extended_live_record_ok(self):
        parsed = mod.extract(self._extended_live(), "svelte")
        self.assertEqual(parsed["matched_mutation_control"]["total_ops"], 240)
        self.assertEqual(parsed["matched_framework_control"]["total_ops"], 180)
        self.assertEqual(len(parsed["dynamic_workload_breakdown"]), 8)

    def test_extended_rejects_bad_control_ops(self):
        with self.assertRaises(ValueError):
            mod.extract(self._extended_live(matched_mutation_control={
                "iterations": 60, "ops_per_step": 4, "total_ops": 120,
                "render_samples": 60, "p50_us": 100, "p95_us": 200, "p99_us": 300,
            }), "svelte")

    def test_extended_rejects_non_null_t4_gpu_present(self):
        with self.assertRaises(ValueError):
            mod.extract(self._extended_live(latency_layers={
                "t0_to_t1_scene_apply_us": {"count": 120},
                "t0_to_t2_jsi_to_render_entry_us": {"count": 120},
                "t2_to_t3_render_body_us": {"count": 120},
                "t0_to_t3_jsi_to_render_complete_us": {"count": 120},
                "t4_gpu_present_latency_ms": 1.5,
                "end_to_end_latency_ms": None,
            }), "svelte")

    def test_extended_rejects_bad_stress_coalesce(self):
        with self.assertRaises(ValueError):
            mod.extract(self._extended_live(continuous_stress={
                "batches_submitted": 120, "render_callbacks_observed": 10,
                "max_queue_depth": 3, "coalesced_updates": 121,
                "p50_us": 100, "p95_us": 200, "p99_us": 300,
            }), "svelte")

    def test_extended_rejects_wrong_dynamic_step_count(self):
        with self.assertRaises(ValueError):
            mod.extract(self._extended_live(dynamic_workload_breakdown=[
                {"op": "counter", "ops_emitted": 4, "render_lag_us": 250}
            ]), "svelte")

if __name__ == "__main__": unittest.main()
