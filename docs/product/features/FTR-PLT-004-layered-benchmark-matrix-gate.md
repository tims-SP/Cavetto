# FTR-PLT-004 — Layered T0-T3 Benchmark & G1-G5 Matrix Gate

- **Catalog Record (SSOT):** [`catalog.json`](../catalog.json) (`FTR-PLT-004`)
- **Domain:** [`Platform & Benchmark`](../domains/platform-benchmark.md)

> Do not duplicate status, dependency lists, component paths, or CI evidence tables in this file; [`catalog.json`](../catalog.json) is the sole source of truth for metadata.

## 1. Purpose

Provide reproducible, same-SHA cross-platform performance measurement and strict acceptance gating (`G1–G5`) across Linux, Windows, macOS, Web/WASM, iOS Simulator, and Android AVD without fabricating unmeasured display-scanout (`T4`) metrics or conflating benchmark summaries with the actual Host Renderer.

## 2. Actors & Scenarios

- **Six-Platform CI Matrix (historical R01–R11 `.github/workflows/six-platform-matrix.yml`, superseded by `.github/workflows/cavetto-cross-platform-runtime.yml`)**: Builds Release packages from `HEAD` (`G1`), verifies binary/archive integrity (`G2`), runs the current supported benchmark workloads (`G3–G5`), and aggregates results (historically `tools/collect_matrix.py`; active collectors below).
- **Performance & Architecture Reviewers**: Historical comparisons include Svelte 5 (`53,215` natural ops) vs Solid (`47,137` natural ops) alongside equal-volume matched controls (`180` framework ops, `240` Rust-only ops) and burst saturation behavior.

## 3. Preconditions

- All target definitions and backend tiers conform to [`tools/matrix_spec.json`](../../../tools/matrix_spec.json).
- Live runners execute JS/[SpiderMonkey](../../specs/runtime-and-core.md#1-spidermonkey-js-运行时单一现行引擎) bundles ([`FTR-FRM-010`](../feature-catalog.md#ftr-frm-010)) into [`Scene`](../../../crates/cavetto-scene-mutation/src/lib.rs::Scene) ([`FTR-SCN-001`](FTR-SCN-001-scene-mutation-engine.md)) (historically compiled `v99` HBC inside Hermes VMs).

## 4. Behavior & Lifecycle

Every live benchmark runner executes five explicitly separated measurement phases:
1. **Raw Framework Workload (`120/120` batches)**: Synchronized framework callback updates preserving natural mutation counts.
2. **Dynamic [GPUI](../../specs/gpui-backend.md) Window Workload (`8` steps)**: Counter, theme toggle, slide window, 1000-row keyed reorder, and collapse/expand.
3. **Matched Equal-Volume Controls**:
   - `matched_framework_control`: `60 × 3 = 180` identical ops through the supported application renderer.
   - `matched_mutation_control`: `60 × 4 = 240` direct Rust `cavetto-scene-mutation` ops.
4. **Split Stress Benchmarks**: `timed_burst` (`60` timer-driven 2 ms batches) vs `immediate_burst` (`120` zero-delay synchronous batches tracking `max_queue_depth`, `coalescing_rate`, and `dropped_or_overwritten == 0`).
5. **Layered Latency Recording**: Records `T0→T1` (`t0_to_t1_scene_apply_us`), `T1→T2` (`t1_to_t2_queue_to_render_entry_us`), `T0→T2` (`t0_to_t2_jsi_to_render_entry_us`), `T2→T3` (`t2_to_t3_render_body_us`), and `T0→T3` (`t0_to_t3_jsi_to_render_complete_us`).

## 5. Inputs / Outputs

- **Inputs**: Per-target JSON logs/artifacts from native, Web, iOS Simulator, and Android AVD runners plus verified package manifests.
- **Release packaging**: Include both Android ABIs. Copy the NDK C++ runtime into staging without DWARF and retain dynamic exports. On iOS Simulator and device, keep argument and environment parsing and omit terminal formatting and suggestions. Count the entire resulting package against the original size baseline.
- **Outputs**: Validated `benchmarks/results/live-hermes.json` (historical) and active perf baseline reports containing `p50_us`, `p90_us`, `p95_us`, `p99_us`, `max_us`, `mean_us`, `stddev_us`, `outliers_gt_50ms`, and `null` `T4` fields for required current workload/target cells. Historical reports retain their original cell counts.

## 6. Failure Semantics & Constraints

- **Strict `T4=null` Enforcement**: [`tools/collect_standard_baseline.py`](../../../tools/collect_standard_baseline.py) and [`tools/collect_perf_baseline.py`](../../../tools/collect_perf_baseline.py) (and historically `tools/collect_matrix.py`) reject any cell reporting non-`null` `gpu_present_latency_ms`, `end_to_end_latency_ms`, or `t4_gpu_present_latency_ms`.
- **Same-SHA & Anti-Falsification**: Rejects mismatched `GITHUB_SHA`, missing required target/workload cells, `live_hermes_vm != true`, `live_jsi_to_gpui != true`, fewer than `120` mutations/renders, non-Release builds, or malformed JSON.
- **Explicit Boundary**: The retired R01–R11 `BenchView` and `click.hbc` measured benchmark rendering and JS callback dispatch without claiming P1 Host Renderer ([`FTR-SCN-002`](FTR-SCN-002-cavetto-gpui-host-renderer.md)) or P2 real GPUI input ([`FTR-INP-001`](../feature-catalog.md#ftr-inp-001)).

## 7. Acceptance Criteria

- The applicable current collectors pass required G1–G5 checks and exact target/workload/artifact inventory for a single HEAD SHA; see [Acceptance](../../specs/devtools-and-ci-runbook.md).
- All active Python unit tests in `tools/tests/` (`test_verify_and_collect_matrix.py`, `test_collect_standard_baseline.py`, `test_collect_perf_baseline.py`) pass.
