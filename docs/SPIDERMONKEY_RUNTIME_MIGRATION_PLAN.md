# SpiderMonkey Runtime migration and verification plan

The accepted target is defined in [Runtime design](SPIDERMONKEY_RUNTIME_DESIGN.md). Progress is recorded in [catalog.json](product/catalog.json), FTR-FRM-010. This plan is an execution and evidence queue, not a second status register. No phase may inherit Hermes verification as SpiderMonkey verification.

Baseline for this decision: Cavetto main caa65ac486a665d41239f23844fe1918a46da97d. Existing Hermes build/version/config and historical evidence remain intact. PR #44 (UI backend) and #45 (Shell/Skin) are separate decisions; reconcile shared documentation on merge, without changing their scope.

The [GitHub Actions probe results](SPIDERMONKEY_RUNTIME_PROBE.md) cover isolated parts of SM0–SM3 and SM5. They leave the product gates open.

The [Linux CLI acceptance run](DEVTOOLS_CLI_ERGONOMICS_LOG.md#spidermonkey-and-linux-cli-acceptance) exercises the existing Rust development protocol against a native SpiderMonkey 128 headless target, including live Solid evaluation, Scene queries and source replacement. This provides partial SM6 control-plane evidence.

The [Foundation Host checks](CORE_VERIFICATION.zh-CN.md) exercise SpiderMonkey 153 with GPUI through the Dev CLI. They cover Host input, application dispatch, layout, motion and persisted file contents. Use each report's specific platform, revision and configuration. SM5 paused debugging of the application, broader SM6 coverage and SM7 product replacement remain open.

## Execution order

| Gate | Problem and action | Observable exit evidence |
|---|---|---|
| SM0 — baseline | Select compatible upstream mozjs/SpiderMonkey revision; inspect real build flags, PBL support and imports; pin versions/ABI/toolchains; record current direct consumers | Reproducible build identity, checksums, artifact inventory, comparison baseline and target matrix; no speculative platform claims |
| SM1 — highest-risk platforms | In independent experiments, use mozjs Rust embedding on Linux Native and WASI, then real Chromium/Firefox/Safari Workers; build iOS ARM64 JITless/PBL and exercise ordinary signed device; run Android embedding | Build and Run separately; actual JS result, no substitute browser JS, verified JITless/PBL configuration and physical iOS result distinguished from simulator; document blockers; no claim of six-end support from static archives |
| SM2 — performance/resources | Compare actual Native JIT, JITless/PBL and WASM runtimes against existing Hermes and available JSC/V8/QuickJS controls | Fixed input/versions, correct output, standard suites, raw time/CPU/memory/size samples, curves and uncertainty; identify actual bottleneck and product relevance |
| SM3 — runtime core | Create/destroy independent Runtime/Realm; Rust callbacks/objects/errors/typed data/ESM/Promise; host-controlled capabilities, interrupts, quotas, OOM and scheduler semantics | Live host-function and async completion results, independent global/module state, cross-app deny tests, termination/recovery and cleanup; no spoofed results or hidden fallback |
| SM4 — install/cache | Compile source to Stencil without target execution; persist, restart, decode and instantiate; verify eager/lazy behavior, updates and invalidation | Compile-time sentinel has no target side effects; independently verify output and real cache hit after destroying compiler/runtime; corrupt/mismatched/changed-source cache rejected, safe regeneration; record compile/load costs |
| SM5 — debug | Use real Debugger API in Native and WASM; integrate existing DevTools via trusted Realm, DAP or existing adapter, paused transport | Actual target breakpoint, frame/locals read/write where supported, step/evaluate/resume; remote command while paused and other app response, disconnect/recovery, authorization and source map checks; no fake frame/state |
| SM6 — integration | Replace Hermes-specific engine execution and bridge behind current application/Host contracts; port Solid, Scene, event routing, Capability, Motion, Redux and dev/eval paths | Real Host input → actual JS → transactional Scene → GPUI Render, async paths, existing regression suites and current protocol behavior; maintain trusted development vs production boundary |
| SM7 — six-end cutover | Verify same-revision packages and actual Build/Run/Render on Windows/Linux/macOS/Android/iOS/Web; update collectors and evidence schemas to name real engine; remove replaced Hermes implementation and obsolete tasks/docs | Same-SHA new-engine gates, artifacts, live application results, explicit physical-device limits; no long-term dual production engine; preserve historical evidence and remove obsolete active dependencies only after replacement verified |

SM1 and SM2 are the first technical work; prototype interrupt, debugger and Stencil alongside them if this resolves a critical unknown cheaply. Do not block useful work on an unrelated missing measurement. If a gate fails, diagnose the actual failure, try the smallest corrective experiment and recheck. If an essential goal cannot be met, document evidence and reopen the decision rather than silently changing engine. Use interactive CI SSH per AGENTS when it improves feedback. Do not add optional work solely to complete a checklist.

## Evidence matrix

For every platform record target/architecture, engine source, Rust binding, build profile, host and execution mode; distinguish build, run, product integration, render and physical presentation. For Web also record browser/version, Worker, WASI imports, WASM instance isolation and cross-origin isolation. For iOS separate simulator from ordinary-signed physical ARM64; never treat a debug entitlement or JIT-capable simulator as production proof. For Android distinguish emulator and physical device. Mark unavailable / unsupported / failed with evidence.

Engine experiments may use the independent [github-actions-lab](https://github.com/tims-SP/github-actions-lab). Pin all inputs. Same-runner interleaved comparisons, actual independent repetitions, fixed comparable work and independent checksums; record environment, flags, engine identity, build logs and raw data. Separate standard-suite results from adapted subsets and synthetic diagnostics. Prefer JetStream JS subsets (clearly labeled when adapted), official compatible suites and Test262 correctness; historical Octane/ARES/SunSpider may be diagnostics, not sole decision criteria.

| Metric family | Required evidence |
|---|---|
| Startup | Process, warm host, new VM/Realm, module init, first result; distinguish cold/warm disk |
| Compile/cache | Compile time and CPU, output bytes, no-execution proof, cache load/hit, invalidation and restart; report amortization |
| Execution | Fixed work, increasing input sizes, calls and time; first execution, warmup curve, steady throughput, tail latency and variability |
| CPU | User/system time, CPU time per work unit, utilization denominator, hardware counters if available |
| Memory | RSS/PSS/USS and peak where supported, heap and external/native memory, time series, GC pause/reclaim, multi-instance slope |
| Size | Runtime binary and required dependencies, actual deploy package, application increment, source/Stencil, WASM plus glue/import dependencies, gzip/Brotli where relevant |
| Stability | Longer running workloads, allocation/GC pressure, interrupt, OOM, memory recovery, independent apps and cancellation |
| Bridge | JS/Rust calls, typed binary transfer, event batching, real app workloads (Solid/Redux and UI path) |

Use enough independent runs and within-run observations for uncertainty; target at least 30 process-start samples and 10 steady/warmup runs when practical, disclose lower coverage. Do not claim reliable P99 with insufficient samples. Separate detailed profiling from primary timings. Do not confuse virtualized CPU time with physical energy; record unavailable counters rather than invent them. No fixed aggregate ranking or requirement to beat every engine. Establish product-relevant budgets against current evidence and report tradeoffs. Only actual SpiderMonkey WASM runtime execution counts for WASM comparison, not a direct AssemblyScript number kernel.

## Scope and exit

Reuse existing app/Scene/Host/DevTools semantics; update actual consumers and matrix contracts when integration changes them. Preserve the current Hermes build and G1–G5 until replacement acceptance. Audit direct catalog dependencies with docs_catalog.py; retain original engine/version on evidence. Do not rename HBC evidence to Stencil or claim verified by inference. Exact paths/crate boundaries and version pins follow working implementation, not guessed in advance.

Optional investigations (Weval, Wizer, PGO, WASI P2, additional Node/Bun API, further compiler optimization) enter only if a measured performance, portability or concrete application gap justifies them. This plan authorizes no unrelated feature redesign, no new multi-engine framework, and no automatic change to public/security contracts. After SM7, remove superseded active Hermes code, packaging and maintenance policy while preserving required historical records. Update catalog only with actually implemented and verified scope.
