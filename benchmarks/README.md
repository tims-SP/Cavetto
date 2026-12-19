# Six-platform benchmark evidence

Generate the unified 24-cell performance baseline or 30-cell standard runtime report from GitHub Actions artifacts:

```bash
python3 tools/collect_perf_baseline.py --inputs artifacts/ --out-json benchmarks/results/perf-baseline.json --out-md benchmarks/results/PERFORMANCE_REPORT.md
```

Each platform/framework row records source CI run, render proof and any measured
GPUI timer-driven update->Render callback latency. Missing values stay null.
The historical R01–R11 snapshot is preserved in `benchmarks/results/latest.json`
and `benchmarks/results/live-hermes.json`; active baseline outputs live in
`benchmarks/results/standard-baseline.json` and `benchmarks/results/perf-baseline.json`.
Do not confuse these callback timings with GPU presentation (`T4`, strictly `null`) or full
Hermes/JSI end-to-end latency.

Tests: `python3 -m unittest discover -s tools/tests -p 'test_*.py'`.

## Evidence boundary

The retired `click.hbc` + native `BenchView` R01–R11 harness verified framework callback → JSI → Rust Scene updates without real GPUI hit testing; active Cavetto runtime & benchmark targets run on `cavetto-gpui-host-renderer` with real host input and `tests/ts/run-runtime-suite.ts`. See [the iterative testing and debugging guide](../docs/specs/devtools-and-ci-runbook.md).

## Real Hermes Mutation → Rust apply stage

[CI run 45247776226](https://github.com/tims-SP/Cavetto/actions/runs/45247776226)
passed seven independent Rust applications of actual Hermes-exported batches.
The verified source data is `benchmarks/results/hermes-rust-apply.json`.
This includes transactional cloning of the entire scene for each batch. It
excludes JS propagation, JSI host invocation, GPU rendering and presentation.
Workloads emit different operation counts and are **not an equal-operations
framework performance comparison**. On this runner, Svelte P50 was 219279 µs
(53095 operations) and Solid P50 was 326665 µs (47017 operations).

## Motion on a native GPUI window

[Motion Host evidence](results/motion-host/README.md) records B4 and T5.6 on
one Linux machine. The runner captures actual browser frame commands and
plays them through Scene, Motion and GPUI paint. It records X11 clicks, command
gaps and diagnostic trace evictions separately. The six-platform CI baseline
keeps its original revision and measurement scope.

## Multi-application desktop and renderer diagnostics

- [Panel cost](panel-cost/README.md) compares one placement with twenty across eight Core identities and checks suspension, release and input routing.
- [Concurrent surface effects](surface-effects/README.md) compares plain, blurred and blended animated roots with pixel and X11 routing checks.
- [Host responsiveness](../docs/evidence/RESPONSIVENESS_IMPLEMENTATION.md) documents publication costs, worker stalls, scrolling, image decoding, input and animation recovery across IR01–IR20.

These are local diagnostics. Compare only measurements from equivalent stages, profiles and workloads.
