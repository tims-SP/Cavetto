# FTR-PLT-004 — Layered T0–T3 benchmark and matrix acceptance

[Catalog](../catalog.json) · [Platform and Benchmark](../domains/platform-benchmark.md) · [Build and CI runbook](../../specs/devtools-and-ci-runbook.md)

## Comparable inputs

Use one commit for the runner, application assets and inspected Release packages. Record the device or runner, target, architecture, build profile, framework, workload and [Rune](../../specs/rune-backend.md) implementation. The [matrix](../../../tools/matrix_spec.json) distinguishes unsupported targets from checks that still need to run. Compare only equivalent workloads, rendering paths and environments. Keep browser, virtual display, simulator and device results distinct.

## Native workloads

The [native runner](../../../crates/cavetto-bench-runner/src/main.rs::main) starts a [benchmark session](../../../crates/cavetto-bench-core/src/lib.rs::start_bench_session) with a Solid JavaScript bundle and [SpiderMonkey](../../specs/runtime-and-core.md). It waits for the initial window draw and warms up each case before timing. Exercise create and replace of 1,000 rows, update every tenth row, selection, swapping, append, clearing and the [UI Kit](../../ui-kit/README.md) theme toggle. Preserve operation counts so silent no-ops fail validation.

For an ordinary step, the runner waits for the matching [Scene](../../specs/scene-and-host.md) publication and draw. Save the distributions in microseconds for the following phases.

| Field | Observed interval |
|---|---|
| `js_scene` | T0–T1, dispatch through the application update and Scene mutation |
| `queue_wait` | T1–T2, publication through render entry |
| `host_paint` | T2–T3, render entry through the Rune draw callback |
| `frame_total` | T0–T3, complete step through that draw |

The `immediate_burst_120` case executes 120 consecutive JS steps. All must mutate the Scene. Only the final snapshot is published to the renderer. Record each JS sample, total mutations, dropped updates and time through the final draw. This measures burst handling with one flush. It does not provide 120 independent frame latencies.

## Reports and rejection criteria

- Verify package and bundle sizes, cold start, frame sequence, painted revision and measured process memory where available. Keep unknown measurements explicit. Reject malformed inputs, non-Release packages, missing required cases or samples, unexpected backend identities, error payloads and dropped work.
- The [performance collector](../../../tools/collect_perf_baseline.py) consumes native package measurements. The [standard collector](../../../tools/collect_standard_baseline.py) validates separate suite records. The [browser v2 schema](../../../schemas/bench/cavetto-browser-benchmark-v2.schema.json) describes browser measurements. Never reinterpret a historical report as a current result.
- Without a matching baseline, report the comparison as unverified. Measure regressions with the original acceptance limits and retain the input artifacts. A newly collected sample cannot certify its own baseline.
- Ordinary reports require `t4_gpu_present_latency_ms` to be explicitly null. Drawing, capture and GPU readback do not establish physical display time. Record any later hardware presentation experiments separately.
- Link user-facing claims to installed application tests on the same target. The [Host renderer requirements](FTR-SCN-002-cavetto-rune-host-renderer.md) include hit testing, input, focus and error behavior beyond the scope of a performance run.
