# Browser Engine Differential & Extreme Stress Benchmark

> Historical initial benchmark design and workload inventory; current matrix and source define the supported workloads. Preserve benchmark comparability, not retired framework requirements.

## 1. Purpose

Extend Cavetto's existing benchmark system to measure browser-engine differences, the cost of running the pinned Hermes VM as WebAssembly, and the actual capacity/failure boundaries of the complete Cavetto runtime.

This extends the benchmark capability tracked by [FTR-PLT-004](product/features/FTR-PLT-004-layered-benchmark-matrix-gate.md). It is not a second benchmark project and does not replace the six-platform baseline.

The task must answer:

1. How do V8, SpiderMonkey, and JavaScriptCore differ on the same JavaScript workloads?
2. What is the cost of executing the same HBC v99 workload through Hermes WASM inside each browser?
3. How much additional cost comes from Host/JSI calls, Mutation serialization, Rust Scene, and GPUI rendering?
4. At what load does each runtime saturate, lose frames/events, exhaust memory, or fail?
5. After overload, can the Runtime return to a stable state without a restart?

## 2. Scope and boundaries

### In scope

- Browser-native JavaScript baselines on Chrome/V8, Firefox/SpiderMonkey, and real Safari/JavaScriptCore.
- Hermes WASM + HBC v99 execution inside each of those browsers.
- Native Hermes + HBC v99 as a reference group.
- Existing Solid, Svelte, Vue, and React workloads.
- Engine microbenchmarks, framework workloads, full GPUI pipeline benchmarks, animation workloads, and T5 extreme stress tests.
- Unified result collection, evidence, regression checks, and CI scheduling.

### Non-goals

- Replacing the six-platform benchmark system or creating a separate benchmark application/repository.
- Changing the production JS runtime architecture before measurements justify a decision.
- Implementing Static Hermes AOT or a second execution architecture as part of this task.
- Treating Fetch, WebSocket, Storage, WebGL, or WebGPU differences as JavaScript-engine performance. Host API conformance is a separate compatibility dimension.
- Claiming physical GPU presentation latency from a Render callback or a SwiftShader/headless result.

### Existing execution-path evidence that P0 must reconcile

The repository has a substantial benchmark foundation, but several paths must not be conflated:

- The checked-in Web benchmark runner builds the GPUI Web Host for wasm32 and packages the four production framework JavaScript bundles.
- The Web benchmark page loads that GPUI Host WASM and executes the framework bundle in the browser's JavaScript environment.
- The general Web runtime also has a browser JS bundle loader. This path is not, by itself, proof of Hermes VM execution.
- The Node HBC harness exercises a generated Hermes Emscripten module in Node.js. Node execution is useful smoke evidence, but it is not proof that Hermes WASM executes HBC inside Chrome, Firefox, or Safari.
- The project README and FTR-FRM-001 describe a browser Hermes WASM path. The benchmark must verify that claim against the actual browser execution path and build artifacts.

Therefore P0 must identify the actual Hermes WASM artifact, reproducible build source and pinned revision, HBC compiler/bytecode pairing, and browser entry point. A browser cell may only be labelled Hermes-WASM-HBC after code executing inside the browser's Hermes VM emits a verifiable execution marker and the result records the VM/artifact fingerprints. GPUI Host WASM is not Hermes WASM.

## 3. Comparison matrix

Run six browser cells:

| Browser | Browser JS engine | Native JS mode | Hermes WASM mode |
|---|---|---|---|
| Chrome | V8 | Production JS bundle | Hermes WASM + HBC v99 |
| Firefox | SpiderMonkey | Production JS bundle | Hermes WASM + HBC v99 |
| Safari | JavaScriptCore | Production JS bundle | Hermes WASM + HBC v99 |

Add Native Hermes + HBC v99 as a reference cell on the same hardware/OS used for the primary browser comparison where possible.

Browser-native and Hermes modes must use the same source workload, data, framework version, production optimization level, and expected output. Hermes mode must use the same HBC bytes and Hermes WASM artifact across browsers unless a browser capability forces a separately identified build variant. Every variant records its SHA-256 and build flags.

Do not count Edge, Brave, or Opera as additional JS engine families; they primarily share V8. They may be added later as browser compatibility targets.

Safari measurements must run in real Safari on macOS. Playwright WebKit or another WebKit build is not Safari evidence.

## 4. Benchmark layers

Keep the following workload layers separate so the results identify the source of a regression.

### B1 — Engine microbenchmarks

No GPUI, framework renderer, or Rust Scene work. Measure:

- Arithmetic, loops, branches, and function calls.
- Object allocation, property access, object-shape changes, and enumeration.
- Arrays, typed arrays, sorting, and iteration.
- Strings, concatenation, parsing, and encoding.
- JSON serialization/deserialization.
- Promise and microtask scheduling.
- Closure creation and retention.
- Exception creation/catching.
- GC pressure and pause observations where the engine exposes reliable measurements.

This layer isolates engine behavior. Do not infer GC pause duration from unrelated event-loop delay.

### B2 — Framework workloads

Reuse the existing production benchmark apps and all four framework adapters:

- create_1k
- replace_1k
- partial_update_10th
- select_row
- swap_rows
- append_1k
- clear_rows
- uikit_theme_toggle
- immediate_burst_120

Retain existing dynamic-window workloads, including 1,000-row keyed reorder and window/section changes.

For every framework/runtime mode, assert equivalent final state, operation counts, and event delivery. Natural framework workloads may have different operation counts; add matched equal-operation controls for fair engine comparisons.

### B3 — Host/JSI-to-GPUI pipeline

Use the same GPUI Web Host and Mutation contract for browser-native JS and Hermes WASM:

~~~text
Framework / workload
  -> execution engine
  -> Host Function / JSI boundary
  -> Mutation serialization and transfer
  -> Rust Scene apply
  -> GPUI layout and Render
  -> browser canvas
~~~

Measure JavaScript/Hermes execution, Host Function entry/exit, serialization/transfer, Scene apply, queue wait, layout/Render body, and update-to-next-frame callback.

Measure both single-operation and batched modes. Do not substitute console-log parsing or a test-only transport for the production Host Function/Mutation boundary.

Browser-native JS and Hermes WASM must connect to the same Host implementation. Otherwise the result is not an engine comparison.

### B4 — Animation and interactive workloads

Use the real browser frame scheduler and the same Cavetto animation implementation/workloads. Do not use synchronous fake timers or immediate-callback shims as an animation benchmark.

Cover:

- 60 Hz and 120 Hz frame budgets.
- Property/transform animation.
- Spring animation, interruption, and retargeting.
- Timeline and Stagger.
- Concurrent animations and nested tracks.
- Hero/shared-element transition workloads.
- Animation cancellation and component destruction mid-flight.
- High-frequency pointer/keyboard input while animation is active.
- Animation while large component trees are updated.

Record frame-time distributions, missed frame opportunities, long tasks, input-to-update latency, and memory/GC correlation. Keep actual display presentation separate from browser frame callbacks.

## 5. T5 — Extreme & Limit Testing

T5 is a separate stress/limit suite. It is **not** a new latency stage and does not change the existing T0–T3 definitions. Existing T4 physical GPU-present fields remain null unless a genuine hardware measurement is available.

The objective is to find maximum stable load, saturation points, failure boundaries, and recovery behavior—not merely to raise a benchmark count.

### T5.1 — VM execution limits

- High-volume function calls and nested call chains.
- Object/array creation and traversal at increasing scales.
- Large property sets and many distinct object shapes.
- Deep nesting and recursive calls up to a controlled boundary.
- Large strings, JSON payloads, and deeply nested JSON.
- Large Promise/microtask queues and exception bursts.
- Closure creation, retention, and release.

### T5.2 — Memory and GC limits

- Sustained small-object allocation.
- Large-object and mixed-size allocation.
- Rapid allocate/destroy/reallocate cycles.
- Long-lived closures retaining large object graphs.
- ArrayBuffer and TypedArray allocation.
- Repeated GC pressure and post-GC retained memory.
- WASM linear-memory growth, allocation failure, and browser memory-ceiling behavior.

Record separate memory domains when observable: Hermes heap, WASM linear memory, browser process/tab memory, and Native process RSS. Do not compare unlike memory counters as if they were the same measurement. Record measurement source, unit, precision, and unsupported status.

### T5.3 — HBC and module limits

- HBC load/first execution at increasing artifact sizes (initial ladder: 1 MiB, 10 MiB, 50 MiB, 100 MiB where valid artifacts can be generated).
- Increasing module/function counts.
- Large constants, strings, and debug metadata.
- Repeated Runtime creation, HBC load, execution, disposal, and recreation.
- Framework bundle size and startup-memory growth.
- Verification that all HBC artifacts use the pinned bytecode version and paired compiler.

The large-artifact ladder is a stress profile, not a requirement that every PR job allocate 100 MiB.

### T5.4 — Host Function, JSI, and Mutation limits

- Host calls and Mutation operations at increasing rates (initial ladder: 1k, 10k, 100k operations/second where workload and timer precision allow).
- Single-operation calls versus batched calls.
- Increasing batch sizes: 1, 10, 100, 1k, 10k operations.
- Large JSON and binary payloads.
- Queue saturation, backpressure, coalescing, and bounded-queue behavior.
- Event and Mutation interleaving.
- Cancellation during queued and active work.

Every operation must be committed, explicitly rejected, or explicitly cancelled. Silent loss/overwrite is a failure.

### T5.5 — Scene and renderer limits

- Scene node counts: 1k, 10k, 50k, 100k where target memory budgets allow.
- Tree depth: 100, 500, 1k, with controlled generator limits.
- Wide sibling collections and large text content.
- Full-tree updates, reorders, removals, and destroy/recreate cycles.
- Concurrent updates to deep and wide subtrees.
- Layout/Render pressure with unchanged JS work, to isolate renderer saturation.

Separate JS/Scene throughput from GPU/presentation measurements.

### T5.6 — Animation concurrency limits

- Concurrent animation ladders: 100, 500, 1k, and higher where stable.
- Mixed Spring, Timeline, Stagger, and property animation.
- Nested and overlapping animation channels.
- Mass cancellation, retargeting, and component removal.
- Animation under simultaneous Scene and input pressure.

Show the concurrency level where frame deadlines begin to fail, not only average FPS.

### T5.7 — Scheduler and event-loop limits

- Large timer sets.
- Promise/microtask queue growth.
- Long synchronous tasks and event-loop starvation.
- Bursty event delivery.
- Simultaneous animation, input, and async completion.
- Background-tab throttling and foreground recovery.
- Task cancellation and queue draining.

### T5.8 — Soak, failure, and recovery

| Profile | Duration | Purpose |
|---|---:|---|
| Smoke soak | 10 minutes | Detect rapid leaks and unstable queues |
| Extended soak | 2 hours | Observe sustained GC, memory, and latency degradation |
| Endurance soak | 12–24 hours | Find long-term leaks, drift, and unrecoverable state |

Run this progression:

~~~text
baseline load
  -> sustained high load
  -> limit load
  -> controlled overload
  -> stop new work
  -> drain/cancel queued work
  -> allow GC and resource cleanup
  -> restore baseline workload
  -> verify state and latency recovery
~~~

Record whether the Runtime recovered without a page reload or process restart. A restart is a failure boundary, not successful recovery.

## 6. Stress profiles

Every T5 family supports five profiles:

1. **Ramp** — Increase load in bounded steps to find saturation; refine around the transition with smaller steps.
2. **Burst** — Apply a short, high-intensity workload to test peak throughput and queue handling.
3. **Soak** — Hold a defined load to detect leaks and progressive degradation.
4. **Adversarial** — Use deliberately unfavorable but valid inputs: deep/wide trees, high object-shape diversity, large payloads, frequent interruption, and queue pressure.
5. **Recovery** — Reduce load after overload and verify resource, queue, rendering, and input recovery.

Repeat the boundary region at least three times. Preserve every run, including failures. Do not report a single lucky peak as the capacity limit.

## 7. Result model and metrics

Extend existing artifact collection rather than overloading the current six-platform performance-cell identity key (OS + framework). Browser comparisons need explicit browser and runtime-mode dimensions.

The new browser result must identify at least:

~~~json
{
  "schema": "cavetto-browser-benchmark/v1",
  "source": {
    "git_sha": "...",
    "workload_sha256": "...",
    "js_bundle_sha256": "...",
    "hbc_sha256": "...",
    "hermes_wasm_sha256": null
  },
  "browser": {
    "name": "chrome",
    "version": "...",
    "os": "macos",
    "architecture": "arm64",
    "host_engine": "v8"
  },
  "runtime": {
    "mode": "hermes-wasm-hbc",
    "hermes_source_commit": "...",
    "bytecode_version": 99,
    "vm_execution_proof": "..."
  },
  "framework": "solid",
  "profile": "normal",
  "metrics": {
    "cold_start_ms": null,
    "wasm_compile_ms": null,
    "wasm_init_ms": null,
    "vm_init_ms": null,
    "hbc_load_ms": null,
    "first_render_ms": null,
    "throughput_ops_per_sec": null,
    "latency_p50_us": null,
    "latency_p95_us": null,
    "latency_p99_us": null,
    "peak_hermes_heap_bytes": null,
    "peak_wasm_memory_bytes": null,
    "peak_browser_memory_bytes": null,
    "gc_pause_us": null,
    "frame_time_p95_ms": null,
    "missed_frame_count": null,
    "dropped_or_overwritten": null,
    "failure_kind": null,
    "recovery_time_ms": null
  }
}
~~~

This is a schema design sketch; settle exact field names/types during P0/P1. Missing or unobservable measurements are null, never fabricated as zero.

Report throughput and latency distributions (p50/p90/p95/p99/max), startup breakdown, memory by measurement domain/source, GC only when reliably observable, frame-time distributions, missed deadlines, lost events/operations, saturation point, maximum stable load, first failure boundary, failure kind, recovery time, and artifact sizes/SHA-256.

Do not compare absolute timings from different hardware as pure engine differences. Primary browser-engine comparisons run on the same machine/OS in alternating order; cross-platform runs validate product coverage, not isolated engine performance.

## 8. Sampling, safety, and evidence

### Normal benchmark sampling

- Release builds only for performance comparisons.
- At least 10 independent cold starts for startup measurements.
- At least 10 warm-up executions before steady-state samples.
- At least 7 independent measurement rounds, with 100 valid samples per normal workload where practical.
- Randomize/alternate runtime order to reduce thermal and background-load bias.
- Preserve outliers and report distributions rather than only averages.

### Extreme-test safety

- Each destructive limit case runs in an isolated browser process/session or an equivalently disposable environment.
- Apply explicit per-case wall-time, memory, and CPU budgets.
- Use bounded load steps; do not intentionally exhaust the shared CI host.
- Stop escalation on browser unresponsiveness, host memory pressure, runaway queue growth, or configured safety limits.
- Treat OOM, WASM trap, tab crash, process crash, timeout, and event loss as distinct outcomes.
- Save the last successful load, first failed load, logs, fingerprints, resource observations, and recovery result.
- Preserve useful historical benchmark evidence; do not overwrite the current six-platform baseline.

### Browser automation boundary

Independent diagnostic and automation tools are permitted; identify the measured mechanism and avoid substituting an automation result for a native acceptance claim. Reuse existing browser-launch, OS-input, local HTTP result-reporting, and CLI mechanisms. A browser page may execute its workload and submit a structured result to the local collector. Real Safari must run in Safari on macOS; do not substitute Playwright WebKit.

## 9. CI execution profiles

| Profile | Trigger | Coverage |
|---|---|---|
| PR smoke | Pull request | Existing baseline checks, browser runtime-identity smoke on available browser runners, short T5 ramp/burst |
| Full browser matrix | Main push / manual dispatch | All six browser cells, four frameworks, B1–B4 workloads |
| Nightly stress | Scheduled/manual | Full T5 ramp, burst, adversarial, and recovery matrix |
| Endurance | Dedicated scheduled runner | 2-hour and 12–24-hour soak profiles; excluded from ordinary PR critical path |

Use real Safari on macOS for Safari results. If a browser is unavailable on a runner, mark its cell unavailable with a reason; do not infer a result from another browser.

## 10. Implementation phases

### P0 — Audit and prove the current execution paths

- Trace the actual browser HBC execution path from artifact build to VM invocation.
- Reconcile README/FTR-FRM-001 claims with checked-in browser runners, CI steps, and generated artifacts.
- Prove that a known marker emitted from HBC is executed by Hermes WASM inside a real browser.
- Record Hermes source commit, compiler revision, HBC v99, WASM build flags, and artifact SHA-256.
- If the reproducible Hermes WASM build/release path is missing, add the minimal pinned/reproducible artifact path before creating performance results.
- Keep GPUI Host WASM, browser-native JS, Node Hermes WASM, and browser Hermes WASM as four distinct execution identities.

### P1 — Shared browser harness and result schema

- Extend tools/bench and the existing performance workflow.
- Add browser identity/runtime-mode dimensions without breaking or mis-keying existing cavetto-perf-package/v1 cells.
- Reuse workload source, fixtures, and the local result collector.
- Add strict validation for runtime proof, matching SHA, HBC version, duplicate cells, and workload coverage.

### P2 — Browser matrix and B1 microbenchmarks

- Add native-JS and Hermes-WASM runners for Chrome, Firefox, and Safari.
- Add a Native Hermes reference runner on the same primary comparison hardware.
- Run B1 with repeatable inputs and collect startup, throughput, latency, and memory evidence.

### P3 — B2 framework and B3 GPUI pipeline benchmarks

- Reuse all four framework apps and existing workload definitions.
- Run matched-operation controls and actual Host Function/Mutation paths.
- Attribute cost to engine execution, bridge, Scene, and Render separately.

### P4 — B4 animation and interaction benchmarks

- Add real requestAnimationFrame workloads, concurrent animation ladders, interruption, retargeting, and input-under-load tests.
- Keep Render callbacks separate from physical display presentation.

### P5 — T5 extreme, failure, and recovery suite

- Implement the five stress profiles across all eight T5 families.
- Produce safe/stress/failure regions and repeatable saturation/failure boundaries.
- Verify overload recovery and preserve failed-run evidence.

### P6 — Unified reporting and gates

- Extend report generation and CI summaries.
- Preserve the existing six-platform baseline and its T4 null invariant.
- Add browser/runtime comparisons and T5 limit reports as separate, traceable sections.
- Establish regression thresholds only after stable baselines exist; do not pre-assign an arbitrary Hermes-versus-V8 percentage.

## 11. Acceptance criteria

The task is complete only when all of the following are evidenced:

1. Chrome/V8, Firefox/SpiderMonkey, and Safari/JavaScriptCore native-JS cells execute the same workload successfully.
2. All three browsers execute the same pinned Hermes WASM artifact and same HBC v99 bytes inside the browser; each report contains a verifiable in-VM execution proof.
3. Native Hermes + HBC provides a paired reference result.
4. The same framework source, production build settings, inputs, and final-state assertions are used across runtime modes.
5. B1 isolates VM performance; B2 measures framework behavior; B3 attributes Host/Mutation/Scene/Render cost; B4 measures animation/input behavior.
6. T5 records throughput, saturation, maximum stable load, failure boundary, failure kind, and recovery across all eight stress families.
7. Destructive tests are bounded and isolated; failures/crashes are retained as evidence rather than discarded.
8. The result collector rejects mislabeled execution modes, mismatched artifact fingerprints, incomplete cells, and fabricated measurements.
9. Existing six-platform benchmark and packaging gates remain intact; historical evidence is preserved.
10. T4 physical GPU-present metrics remain null unless genuinely measured on supported hardware.

The final report must state which browser/runtime combinations passed, which remain unavailable, measured performance deltas, each runtime's stable operating envelope, and the first observed bottleneck/failure boundary. No architecture decision may be presented as proven before this evidence exists.
