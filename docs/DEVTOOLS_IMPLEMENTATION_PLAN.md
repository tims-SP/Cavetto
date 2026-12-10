# Cavetto DevTools & CLI — Current Implementation and Extension Plan

- **Status:** Active implementation and convergence plan. The feature catalog is the sole implementation/verification status authority; prior milestone evidence applies only to the tested scope.
- **Top-level architecture:** [DEVTOOLS_ARCHITECTURE.md](./DEVTOOLS_ARCHITECTURE.md)
- **Control plane:** [DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md](./DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md)
- **Runtime:** [DEV_RUNTIME_DESIGN.md](./DEV_RUNTIME_DESIGN.md)
- **CLI implementation:** [crates/cavetto-dev-cli/src/main.rs](../crates/cavetto-dev-cli/src/main.rs)
- **Recording/Replay:** [DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md](./DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md)
- **Coverage:** [TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md](./TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md)
- **Live development/intervention:** [LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md](./LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md)
- **Debug-first testing:** [DEBUG_FIRST_TESTING_STANDARD.md](./DEBUG_FIRST_TESTING_STANDARD.md)
- **Testing workflow:** [GUI_TESTING_DEBUGGING_ITERATION_PLAN.md](./GUI_TESTING_DEBUGGING_ITERATION_PLAN.md)
- **Iterative workflow:** [ITERATIVE_TESTING_AND_DEBUGGING.md](./ITERATIVE_TESTING_AND_DEBUGGING.md)
- **Evidence Store:** [PERSISTENT_EVIDENCE_STORE_DESIGN.md](./PERSISTENT_EVIDENCE_STORE_DESIGN.md)
- **D0 execution & evidence:** [D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md](./D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md) / [D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md](./D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md)

## 1. Goal and execution rules

The ten-stage DevTools research converges on one goal: enable an Agent to discover, diagnose, reproduce, repair and independently verify actual application defects, including sustained load, concurrent work and compound failures. Sections 16–19 are the single execution roadmap, research decision trace, dependency/verification matrix and delivery rules; they replace the previous overlapping workstream schedules. The Product Catalog remains the sole authority for feature status, dependencies, components and evidence.

Follow AGENTS.md: authorized development execution is open, third-party tools may assist or independently cross-check, native in-scope gaps should be fixed where useful, and resource budgets are configurable. Typed operations are useful for repeatable tests, not required for every exploratory script, state edit, hook or Mock. Keep production authorization and target isolation separate. Do not add duplicate engines or compatibility aliases.

Research source audits used multiple revisions through 4269c45. Planning baseline is 83291b1, including the newer Solid/UI Kit/SDK changes. Reproduce each finding on the actual current path before editing; do not reimplement a fix that already exists. Source observations are not executable failure evidence. No additional broad research gate before R1.

## 2. Foundation to retain

Reuse the existing Development Runtime, Session/lease, Hermes/Solid 2.0/Redux adapters, Scene/GPUI Host/Motion, Inspector, Intervention, Test Control, Test Run, Recording/Replay, Coverage, SQLite Evidence Store, CLI/MCP/Test SDK. Read the actual catalog and CLI source, not a duplicate command inventory. Prior verification applies to the tested scope only.

## 3. Target architecture

~~~text
Developer / Agent
  |-- CLI / MCP / Test SDK -- one typed operation contract
  |-- independent specialist tools -- actual target / external evidence
                 Development Runtime
  Session / execution / observation / intervention
  Test Control / workload / replay / coverage
                         |
      actual Hermes / Solid / Scene / GPUI / Motion
      application-owned Tasks / Resources / Capability
                         |
      existing Evidence Collector / SQLite / artifacts
~~~

One native control authority; external tools remain available. Direct JS, semantic dispatch, Host input and OS input are legitimate routes with different evidence semantics. Development RPC is not a per-frame rendering path. Native calls and owner-thread messages remain native.

## 4. Ownership and identity

Keep transport, Development Session, Project/Target Environment, process/App Instance/Generation, Window/Surface/observation stream, Operation, Test Run/Attempt/Step, Code/Scene/Layout/Presentation revisions and Frame ID distinct. Bind references, pauses, evidence and coordinates to their actual owner; do not advertise a hardcoded single-window identity as general capability. Trace is causal evidence; Recording is immutable input; Replay is independent execution; Scenario is independent assertions; Coverage is a qualifying-evidence projection.

Application Task, Domain Event, Resource and Surface remain provider-owned under [APPLICATION_TASK_EVENT_DESIGN.md](./APPLICATION_TASK_EVENT_DESIGN.md) and [APPLICATION_ECOSYSTEM_ARCHITECTURE.md](./APPLICATION_ECOSYSTEM_ARCHITECTURE.md). Share lifecycle, cancellation and subscription techniques, not business storage or authority. Redux remains a default for application state, not a mandatory owner of editor transactions, audio clocks, textures, native handles or persistent data.

## 5. Recording and replay

Follow [DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md](./DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md). Independently execute the pinned artifact and compare actual observations to recorded expectations; never copy expected hashes/revisions into actual results. Distinguish headless semantic replay, real Host replay and exploratory branches. Capture actual supported async completion, random, timer, clock and dependency inputs; missing inputs/loss means incomplete or unsupported. Suppress real side effects in strict replay. Preserve immutable parent Recording; authorized dynamic JS and edits in branches are allowed but not automatically deterministic.

## 6. Application and framework observation

Reuse Solid and Redux adapters, real source/owner/component-to-Scene mappings, actual Action/task/request IDs, selected state diffs and reactive updates. A redacted/truncated hash is not full state equality. Use custom dynamic observation and hooks on the actual authorized VM. Inspect declared/resolved/effective/measured values with provenance. No mirror layout or per-frame full state dump.

## 7. Generated testing and coverage

Follow [TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md](./TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md). Qualifying evidence must resolve, match target/run/assertion, be committed and demonstrate expected behavior. Execution, assertion, outcome and evidence remain separate. Reuse fast-check, Stryker, combinatorial tooling and targeted fuzz tools where justified. Prefer independent invariants and critical surviving mutants over global scores. Lower-layer tests need not take the slowest OS input route.

## 8. Dependency and scope

R0 is the completed normative baseline (30795ff). R1 fixes false-success risks first in vertical slices. R2/R3 can overlap once relevant boundaries are trustworthy; R4 depends on their execution/job control, R5 iterates with actual workload failures. R6 extends exploration and replay; R7 verifies integrated development. Do not block useful debugging on complete HMR, full deterministic replay, specialty profilers or future backends.

## 9. First closed-loop case

Reuse Settings Redux asynchronous search: attach to normally running app; inspect; install a stateful Fake; drive Search A/B through actual Host input; deliver B then A; detect stale overwrite. Capture actual request/completion order, operation, state, Scene and associated frame. Validate hypothesis via authorized live JS; remove interventions and confirm cleanup. Fix source, build/activate exact artifact, independently verify durable regression. Retain a deliberately failing named step before retry; qualify Coverage from committed evidence. If strict replay is supported, reproduce actual failure and changed ordering; otherwise record missing boundaries.

## 10. Protocol and data

Keep JSON control plane and shared typed operation metadata/validation for CLI/MCP/SDK. External MCP compatibility belongs at its adapter. Stable request identity, actual result lookup, conflicting-reuse detection and explicit unknown outcomes; no promise of exactly-once external side effects. Transport timeout/disconnect is not cancellation. Long operations have configurable budgets, progress, reconnect and actual cancellation where supported. Batch is not automatically a transaction. Small parameters/summaries inline; large code/fixture/build/evidence content via references and paged/binary transfer with integrity checks. Separate executable input and evidence artifact roles while reusing storage primitives. Avoid duplicated bulk Base64. Measure before adding binary structured protocol, WebSocket or shared memory.

## 11. Verification

Reproduce, fix, verify with actual tests. Record target/build, revisions, operation/attempt IDs, seed/config, relevant evidence. Negative controls must reject unsupported/no-op/invalid/stale/missing-evidence paths. Unit/headless tests do not prove real Host input or physical presentation. Verify representative Native/Web first and affected six-platform matrix; explicitly identify unavailable hardware. Catalog status changes require actual evidence; this plan does not change implementation status. Follow generator/check and owning test suites per AGENTS.md.

## 12. Development execution and intervention

Follow [LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md](./LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md) and [CAVETTO_RUNTIME_EVAL_DESIGN.md](./CAVETTO_RUNTIME_EVAL_DESIGN.md). Support authorized target SceneRuntime JS, paused-frame eval, supported variable/object/state/function/Hook/dependency edits, Motion/Presentation override and custom observation on actual owners. No mandatory pre-registration or second VM. Ordinary production HBC and isolated EvalWorker stay separate. Record intent, scope, actual effect and teardown. CAS/readback belong to actual owner/version. Redacted evidence is not rollback data. Revocation stops future effects, not past external effects.

## 13. Artifact update

Verify actual artifact bytes/digest/engine/target identity and actual activation before committing revision/generation. Reliable full reload and declared state restore first; no promise to restore arbitrary VM stacks, IO or GPU handles. Solid 2.0 module accept/dispose/refresh only when measured benefit and executable feasibility justify it. Temporary authorized source evaluation/function replacement is allowed, but does not commit a verified build artifact.

## 14. Workloads and failure preservation

Use [DEBUG_FIRST_TESTING_STANDARD.md](./DEBUG_FIRST_TESTING_STANDARD.md). Reuse Fixture/Mock/Fake/Hook/Fault/Clock/Scenario and dynamic scripts; fixed count, closed concurrency, open arrival rate, ramp, spike, soak. Combine delays, partial effects, cancellation, ordering, lifecycle changes and resource pressure. Measure offered/started/completed/failed/cancelled/dropped/in-flight, latency, backlog, resource and generator overhead, first failure and recovery. Logical-time exploration differs from real-clock performance. Observe actual work and capture loss, source/producer clocks and required durable evidence. VM pause, workload pause, input pause, clock freeze and provider cancellation are different. Reduce failure sequence, data, scheduling and load without changing the defect signature; preserve minimum trigger load or reproducibility probability. Promote durable regressions.

## 15. Integrated acceptance and product boundaries

| Gate | Sample | Required behavior |
|---|---|---|
| L0 | Existing Settings Redux | Actual input, state/Trace, first failure, live experiment, reload, independent regression |
| L1 | UI Kit Showcase | Overlap/clip/transform/focus/virtual list/Motion; actual hit and coherent geometry/frame |
| L2 | Minimal file/AI-stream slices | Stateful Fake, delayed/reordered completions, concurrent load, cancellation/partial effects, backlog and recovery |
| L3 | Small media/text/image samples if available | Clocks, IME/selection, resource/texture and transform diagnostics; separate fake/physical measurements |
| L4 | Actual ecosystem slice when implemented | Provider/caller Generation, Invocation/Surface/Resource/Task ownership and teardown |

Do not develop five full applications merely for DevTools acceptance. Product risks remain with their owners: FTR-CAP-002 native network streaming/cancellation/client reuse (inspected per-hop worker joins and buffers); FTR-INP-001 and FTR-UIK-003/006 complete IME/selection/cursor behavior (inspected append/pop path); FTR-SCN-002 and FTR-UIK-006 data/Scene virtualization (uniform_list alone does not prove data virtualization); ecosystem Task/Resource/Surface. Revalidate current paths and raise scoped owning work if confirmed. DevTools does not replace these production subsystems. Synthetic domains are labeled, not evidence of full production support.

## 16. Agent-first development convergence (R0–R7)

These task IDs locate work and acceptance gates, not a new Feature taxonomy or duplicate status registry. Skip verified already-correct paths; split by actual defects. R0 normative convergence is complete; R1 is the next implementation entry.

### R1 — Correct execution and evidence

| Task | Source-audit target / owner | Exit test |
|---|---|---|
| R1.1 | SDK step_begin/step_end/finish contract, runId/passed and unchecked RPC failures; FTR-IFC-004, FTR-TST-008 | A deliberately failed step/run stays failed with real run/attempt/step and first-failure evidence; missing fields cannot default to pass; rejected begin cannot execute the body. Check TS and shipped index.mjs. Verify actual safe step-boundary pause/resume/abort, not just persisted status; longer in-flight execution belongs to R3.2. |
| R1.2 | Scenario unknown action and commit check; FTR-TST-005 | Unknown operation cannot pass; actual steps/independent assertions have receipts; required evidence loss yields non-pass. |
| R1.3 | Coverage nonempty refs; FTR-TST-007 | Nonexistent, wrong-target, failed, uncommitted and execute-only refs cannot promote verification; valid passing evidence can. |
| R1.4 | Replay recorded hash/revision reused and async/random/timer empty paths; FTR-DEV-007 | Independently observed actual state/Scene; changed input produces divergence; missing boundaries incomplete/unsupported. |
| R1.5 | HostDriver no-op success defaults; FTR-IFC-001, FTR-DEV-005/009/007 | Unimplemented breakpoint/write/override/replay returns unsupported; simulated test drivers explicit. |
| R1.6 | ui.act event construction, locator/hit routing and inferred stages; FTR-INP-001/002/003/004, FTR-OBS-003/004 | Distinct direct/semantic/Host/OS routes; real hit/focus, ID-to-point verification, owner-thread delivery, stale listener disposal and no-change/no-frame distinction; actual target/window/coordinate space and explicit unsupported routes. |
| R1.7 | Synthetic monotonic time, context, trace filters, split observation reads and stale benchmark sample; FTR-OBS-001/002/003/004, FTR-PLT-004 | Real clock, unique producer sequence, causal async links and correct trace filter; coherent Scene/bounds/focus/frame or explicit mismatched revisions; exclude stale/unrelated frames; unavailable T4 stays null. |
| R1.8 | CAS/readback, redaction rollback, revoke/TTL and mock ack; FTR-DEV-009, FTR-TST-002/003 | Actual owner/version, no overwritten concurrent update or redacted placeholder restore; real stop/readback, failed revoke stays visible. |
| R1.9 | Optimistic code revision and Artifact activation; FTR-DEV-010 | Wrong digest, failed/partial activation or unsupported refresh cannot commit identity; clean reload invalidates handles. |
| R1.10 | Native/Web timer parity, real-vs-fake response and evidence loss; FTR-FRM-001, FTR-DEV-008, FTR-OBS-005, FTR-CAP-002 | Actual delay/cancel/order on active profiles; no simulated success for unsupported real path; required evidence failures visible. |

Start R1.1–R1.5 as the first narrow regression batch, then R1.6–R1.10 by independently verifiable slice. Relevant existing paths: dev-runtime lib/protocol/operations/scenario/coverage/test_run/recording/intervention/update; dev-host lib/replay_target/Web bridge; shared/scene.js; SDK; Redux adapter; Hermes native/WASM. Missing support may fail truthfully in R1; full future capability is not a prerequisite.

### R2 — Open development execution

| Task | Outcome and gate |
|---|---|
| R2.1 | Actual target JS execution, result/error and effects through shared CLI/MCP/SDK without new Provider registration. |
| R2.2 | Actual debugger pause/step/continue, stack/scopes, source breakpoints bound to artifact/source-map identity, paused-frame eval and supported variable/object/function edits. Reject stale pause/optimized-out writes honestly; dynamic hooks and conditional breakpoints need no mandatory pre-registration. |
| R2.3 | Dynamic stateful dependency handlers, state mutation, custom observation, Motion/Presentation overrides and real teardown. Agent-supplied predicates watch property/state/event/task/exception/metric changes and select notify/capture/pause at supported safe boundaries; prove actual trigger, scope, before/after and removal, including no-match control. |
| R2.4 | Full reload with declared recovery state and independent regression; optional Solid module refresh only on need/proof. |

Use FTR-DEV-004, FTR-DEV-005, FTR-DEV-006, FTR-DEV-009, FTR-DEV-010, FTR-TST-002, FTR-TST-003 and FTR-FRM-001. Reuse actual Hermes/Host and existing Intervention.

### R3 — Long jobs, protocol and budgets

| Task | Outcome and gate |
|---|---|
| R3.1 | Shared operation definitions, argument/result schemas, target-specific actual capability and tool discovery across CLI/MCP/SDK; consistent authentication/authorization and request lookup/dedup. Verify Ready Descriptor, browser liveness, target/app/window/surface/stream routing where implemented, stale/mismatched targets and explicit unsupported reasons. |
| R3.2 | Existing Operation/Test Run/Scenario lifecycle: job outlives transport timeout, reconnects without duplicate execution, reports actual terminal result/cancellation and late Web results. Pause a test at a safe boundary, inspect/intervene and resume the same live attempt without replaying completed steps, or explicitly branch/reset if state is lost; abort stops new work and reports in-flight outcomes. Verify Controller renewal/transfer/revoke, configurable debugger hold/renew/watchdog, reconnect and process/generation invalidation. |
| R3.3 | Configurable eval, pause, source, page, count, concurrency, duration and memory budgets; large artifacts streamed/paged with digest; no duplicate bulk text. |
| R3.4 | Connection reuse, batch, server-side wait, local script/workload, cursor-based incremental reads and selected subscriptions to state/operation/trace/exception/metric changes. Reconnect from last acknowledged cursor, explicit overflow/gap/loss, unsubscribe, configurable capture without flooding Agent context; measure calls/bytes/p95 before transport complexity. |

FTR-IFC-001/002/003/004, FTR-DEV-001/002/005/009. Do not reuse production Application Task storage as development scheduler.

### R4 — Dynamic Test Control and extreme loads

| Task | Outcome and gate |
|---|---|
| R4.1 | Stateful JS Fake/Mock, large fixtures, multiple fault rules, actual delay/order/cancel/match and cleanup at real call boundary. |
| R4.2 | Open/closed/count/ramp/spike/soak and mixed business/UI/animation/IO/lifecycle loads via scripts or justified external tools. Adjust rate/concurrency/fault conditions during execution where supported, inspect and intervene during load, stop/hold/capture/continue on anomaly, actual throughput/drops/backpressure/overhead and configurable stop; measure post-load resource/queue recovery and diagnostic-store growth. |
| R4.3 | Exercise controlled race, saturation and recovery cases under compound faults in L2; prove detection using a known failing control and a corrected control. Record actual defects when discovered, otherwise report the tested envelope without inventing a defect. Correlate first failure with actual execution and performance evidence. |

FTR-TST-001/002/003/006/007, FTR-DEV-009. A single controller lease does not imply serial application workload. Separate synthetic and real IO.

### R5 — Agent-efficient observation and diagnosis

| Task | Outcome and gate |
|---|---|
| R5.1 | Identity/generation refs, semantic/public-ID/point/hybrid, compact/subtree/delta and selective tool/target discovery, stale/ambiguous/actionable errors; same workload RPC count/bytes/token estimate/p95, readiness/liveness without repeated full snapshots. |
| R5.2 | Real source/owner/reactive/Scene/style/layout/presentation/frame mapping, declared/resolved/effective/measured values and override priority; supported reactive dependency/update reason, actual constraints, ancestor/viewport visibility, clip/transform/occlusion/hit/paint order, focus/listener/event propagation and accessibility semantics. Raw and annotated same-frame evidence; unavailable fields explicit. |
| R5.3 | Selected state/action/task/network/timer/resource and cross-clock trace, Console/structured logs/errors/permission audit, actual owner/generation and lifecycle. Distinguish live observation, recorded facts and derived diagnosis; connect subscriptions/conditional triggers to causal evidence; separate raw authorized inspection/artifacts from redacted persisted summaries. Distinguish business volume, Scene nodes and realized elements. |
| R5.4 | Bottleneck-first CPU/wall/queue/layout/paint/GC/available GPU and resource/heap diagnostics, supported CPU sampling, on-demand Heap Snapshot/reference ownership and retained-resource analysis. Bounded flight recorder with pre/post anomaly capture and actual Evidence loss/backpressure; measure release/dev-off/basic/deep capture overhead. No physical-present inference or sum of overlapping durations. |

FTR-DEV-002/003/004/006/008, FTR-OBS-001/003/004/005/006, FTR-SCN-003/004. On-demand depth; external specialist tools allowed without native acceptance substitution.

### R6 — Explore, reproduce and regress

| Task | Outcome and gate |
|---|---|
| R6.1 | Existing property/model/semantic/combinatorial tests, schedule perturbation, independent invariants and captured actual order/seed. |
| R6.2 | Strict replay of supported actual boundaries with independent comparison/divergence; inspect actual reconstructed historical cursor/checkpoint state, immutable recording and distinct authorized branch edits. Missing inputs/unsupported reconstruction explicit; no expectation echo or claim of arbitrary VM restore. |
| R6.3 | Shrink operation/data/schedule/fault/load to same failure, retain first attempt and durable independent regression with qualified Coverage. |
| R6.4 | Risk-driven mutation/fuzz tests for uncovered critical behavior, not arbitrary percentage targets. |

FTR-DEV-007/008, FTR-TST-005/007/008. External Agent chooses exploration; no embedded autonomous planner.

### R7 — Integrated acceptance and convergence

Verify L0/L1 then L2 with smallest useful samples. L3/L4 follow available product needs, not mandatory full-app builds. Compare before/after same workload effort, calls, latency, correctness and evidence. Verify affected platform scope. Keep existing development HostDriver distinct from Framework Adapter, GUI Host and platform/GPU backend. Expose real supported capabilities and object/coordinate mappings; no lowest-common-denominator abstraction or speculative backend migration. No new Flutter/ImGui/LVGL implementation, complete graphical DevTools, specialist GPU/audio engine, whole-system simulator, arbitrary heap freeze or universal binary protocol absent demonstrated need.

Remove replaced internal paths and update consumers/tests/catalog per clean-break rules. Stop when native development closed loop and representative gates pass; no new stages merely to continue. Current next action is R1.1: smallest failing SDK/Runtime contract test, correction, real verification. A blocked environment means explicit unverified status and recorded blocker, not a pass.

## 17. Research-to-implementation decision trace

The following decisions consolidate the ten research stages into the existing R1–R7 work. References to external products are mechanism comparisons, not proof of Cavetto support or a requirement to integrate their entire stack. No new research phase or duplicate feature catalog is implied.

| Research | Mechanisms retained and decisions | Execution |
|---|---|---|
| 01 — Tool ecosystem (OpenWebF, Lynx, Native Shell, Avalonia, GammaRay) | Actual object relationships, source and render mapping, shared test semantics, conditional observation, developer-friendly discovery. External tools may assist; native capability gaps are independently verified. | R1.5–R1.7, R5.1–R5.3, R7 |
| 02 — Agent efficiency | Generation-scoped stable refs distinct from revision/geometry; interactive/subtree/compact/delta views; actual hit validation; server-side waits, partial batch receipts and result recovery. | R1.6, R3.1–R3.4, R5.1 |
| 03 — UI deep inspection | Source/owner/reactive/Scene/declared-resolved-effective style/actual layout/presentation/frame are projections over actual owners, not eight stored trees. Distinguish ancestor visibility, viewport, clip, occlusion, focus, paint/hit order and virtualized identity. | R1.6, R5.2 |
| 04 — Runtime/business causality | Real monotonic clocks, task context propagation, dependency/permission/result provenance, network/state/UI correlation, selected observations and Evidence health. Keep production Task ownership separate. | R1.7–R1.10, R5.3–R5.4 |
| 05 — Performance/resource diagnosis | Measure real CPU/wall/wait/frame stages, memory domains and object lifecycle; tiered capture and measured instrumentation overhead. Unavailable GPU presentation stays unavailable; no full profiling-engine rewrite. | R1.7, R4.2, R5.4 |
| 06 — Live development | Open authorized live target JS, local/state/function edits, hooks, Mock/Fake and visual experimentation; real effects, truthful rollback/revoke, exact artifact activation, optional proven HMR. | R1.5, R1.8–R1.9, R2 |
| 07 — Failure exploration | Stateful Fake, open/closed arrival load, compound faults, async order perturbation, independent invariants, shrinking, first-failure evidence and durable tests. | R1.1–R1.4, R3, R4, R6 |
| 08 — Protocol/backends | JSON control, binary/paged artifact data, shared operation contract, capability discovery, request dedup/result lookup, configurable long jobs; no speculative renderer migration. | R1.5, R3, R5, R7 |
| 09 — Composite applications | Settings/UI Kit first, file/AI-stream minimum slices, then actual media/editor/ecosystem needs. Production input, networking and virtualization stay with their owners. | L0–L4, R7 |
| 10 — Convergence | One roadmap, actual evidence, remove obsolete internal paths, retain tested capability and stop when acceptance is satisfied. | R0–R7 |

External tools remain available for investigation, implementation, benchmarking and cross-checking. Tool choice is not an acceptance criterion; an external pass is not proof of native Dev-CLI behavior. There is no requirement to build a native clone of a specialist tool.

## 18. Dependency and verification matrix

Dependencies here are execution prerequisites, not new catalog Feature edges. Complete the smallest relevant prerequisite slice; do not block an unrelated repair on an entire phase. Current source findings must be rechecked; earlier research used older commits. The two SDK implementations still contain step-end calls without runId and with status rather than passed at baseline 5e723ad, but executable reproduction is still required.

### 18.1 First repair batch

| Task | Primary source entry (relative to repository root) | Existing verification entry and necessary negative control |
|---|---|---|
| R1.1 | `packages/cavetto-test-sdk/src/index.ts`, `packages/cavetto-test-sdk/index.mjs`, `crates/cavetto-dev-runtime/src/lib.rs`, `crates/cavetto-dev-runtime/src/test_run.rs` | `tests/ts/run-contract-and-parity.ts`, `tests/ts/run-live-intervention-and-replay-e2e.ts`, `crates/cavetto-test-sdk/tests/sdk_and_mcp_e2e.rs`: failing step, missing required ID/outcome, rejected step RPC and successful step. Verify actual Runtime evidence rather than only SDK return value. |
| R1.2 | `crates/cavetto-dev-runtime/src/scenario.rs`, `crates/cavetto-dev-runtime/src/lib.rs` | `tools/e2e/run-sdk-and-replay.mjs`: unknown action with otherwise passing assertions, failed action, missing committed evidence, positive independent assertion. |
| R1.3 | `crates/cavetto-dev-runtime/src/coverage.rs`, `crates/cavetto-evidence-store/src/store.rs` | Runtime/Coverage unit and existing live intervention suite: nonexistent/mismatched/failed/uncommitted evidence, then qualifying passing evidence. |
| R1.4 | `crates/cavetto-dev-host/src/replay_target.rs`, `crates/cavetto-dev-runtime/src/recording.rs` | `tests/ts/run-live-intervention-and-replay-e2e.ts` and real target E2E: deliberately alter recorded expected observation; independent actual result must not follow copied expectation. Unsupported input cannot yield strict verified replay. |
| R1.5 | `crates/cavetto-dev-runtime/src/protocol.rs`, actual Native/Web HostDriver implementations | Runtime unit and SDK/MCP integration: minimal driver lacking capability rejects; real implemented path has positive effect; simulated test driver explicitly declares its behavior. |

R1.1–R1.5 may be independent changes where source ownership permits; use R1.1 first to make subsequent test-step evidence reliable. R1.4 depends on actual observation and supported replay boundaries for the positive strict-replay claim; a narrow false-success repair must not wait for complete R6 replay.

### 18.2 Remaining implementation gates

| Task group | Essential prerequisites | Primary acceptance evidence |
|---|---|---|
| R1.6–R1.7 | Relevant R1.5 defaults and actual input/observation paths | Existing Xvfb Native and Web Chrome E2E; intentional overlap/miss/no-op/no-new-frame, two concurrent causal operations, correct trace filter and sample association |
| R1.8–R1.10 | Relevant actual owner paths and reliable failure receipts | Existing live intervention, Redux and Native/Web tests; CAS conflict, delayed/rejected revoke, expiry, digest mismatch, failed reload, actual timer cancellation and explicit evidence loss |
| R2.1–R2.3 | Relevant R1.5/R1.8/R1.10 truthfulness; R3.3 for large scripts only | Actual target eval, observable state/function/Hook/Fake effects and cleanup without new Provider registration; distinguish unsupported engine behavior from policy |
| R2.4 | R1.9 | Exact full reload and declared state restoration; module refresh only if independently proven and useful |
| R3.1–R3.3 | R1.1/R1.5 and truthful operation identity | Shared schema/client parity, duplicate and conflicting requests, job exceeding transport timeout, reconnect, actual terminal result, artifact digest and adjustable budgets |
| R3.4 | R3.1–R3.2 and R1.6 for GUI batches | Same workload individual vs batch/local execution; actual latency, bytes, calls and partial results; no silent retry |
| R4.1–R4.3 | R2 dynamic execution, R3 budgets/job control; minimum R5 observation needed to diagnose actual workload | Fixed-count and open/closed load, compound faults, measured generator/target throughput and first-failure/recovery evidence; no requirement to manufacture unknown defects |
| R5.1–R5.4 | R1.6–R1.7 for actual UI/trace; R4 representative load for overhead | Same-frame geometry/raw+annotated capture, stale/ambiguous refs, trace of actual async/resource ownership, real measured overhead and missing-metric handling |
| R6.1–R6.4 | R1.1–R1.4, R2/R4 relevant intervention and workload, R5 relevant diagnostics | Known control failure detected, captured order/seed, independently reproduced same defect, smaller durable regression, qualified Coverage; targeted mutation/fuzz only if useful |
| R7 | Relevant gates above, actual target availability | L0/L1/L2 closed loop, before/after workload comparison, affected Native/Web/six-platform verification and explicit unverified capabilities |

R4/R5 are iterative: add minimum necessary observation before a workload, then deepen only when actual results warrant it. R1.1 verifies step-boundary control first; R3.2 completes live job/runner and in-flight lifecycle. Do not block the first SDK contract fix on a general scheduler.

### 18.3 Verification commands and baseline policy

Use the existing repository commands relevant to each change; these are test entry points, not assertions of a passing run:

~~~bash
python3 tools/docs_catalog.py --generate  # when catalog changes
python3 tools/docs_catalog.py --check
python3 -m unittest discover -s tools/tests -v
npm run test:protocol
npm run test:ts
npm run test:redux
cargo test --manifest-path crates/cavetto-dev-runtime/Cargo.toml
cargo test --manifest-path crates/cavetto-test-sdk/Cargo.toml
~~~

Use the actual invocation and platform prerequisites in `tools/e2e/run-xvfb-e2e.py`, `tools/e2e/run-web-chrome-e2e.py`, `tools/e2e/run-uikit-cli-suite.py`, `tools/e2e/run-sdk-and-replay.mjs` and affected platform scripts. Do not invent runner flags; read the owning suite before use. A mock/contract test is not an actual Host test; documentation CI does not establish runtime correctness. Existing property/mutation/fuzz tools are optional for the defects they can actually expose.

For workload comparisons capture workload definition, seed, target/build/profile, actual clock domain, warm-up/sample count, offered/start/complete/error/cancel/drop counts, elapsed time, p50/p95/p99 where supported, queues, resource trends, capture loss and generator/diagnostic overhead. Report unavailable values rather than imputing. Numerical workload sizes are test inputs chosen for the target, not product-wide performance promises. Establish limits from measurements, not predetermined universal throughput thresholds.

### 18.4 Cross-cutting acceptance and regression checks

These gates close the review gaps within existing tasks. Verify existing behavior first; extend only where a gate fails or a concrete need exists.

| Gate | Existing tasks | Verification |
|---|---|---|
| Live Test Run control | R1.1, R3.2, R6.3 | Pause after N steps at an actual safe boundary; retain run/attempt and evidence; inspect/intervene; resume without rerunning completed prefix; abort prevents subsequent new steps and reports already-running work. Persisted status alone is not control. |
| Conditional observation | R2.2/R2.3, R5.3/R5.4 | Condition matches known property/state/event/exception/slow-frame change; capture before/after with real identity and provenance; no-match and removal do not trigger. Notify/capture/pause distinct; VM/runner/workload/provider pause scopes explicit. |
| Target and lifecycle | R1.5/R1.6, R3.1/R3.2, R5.1 | Actual Ready/liveness/capabilities; reject wrong target, stale generation/lease/pause/source map and incorrect window/coordinate selection. Reconnect after controller transfer and process restart restores history, not stale live handles. Where multiple windows/surfaces exist use actual routing; otherwise report unsupported. |
| Incremental observation | R3.4, R5.1–R5.4 | Selected subscriptions or cursor reads under sustained load; reconnect from cursor, loss/resync, unsubscribe; coherent or explicitly versioned partial observations across threads. |
| Interactive stress and recovery | R4.1–R4.3, R5.4 | Change load or fault profile during live workload, observe actual effects, capture first failure, pause/stop/continue by explicit choice, release pressure and measure recovery including evidence/inspector overhead and growth. |
| Replay and durable regression | R6.2/R6.3 | Inspect actual historical reconstruction when supported; preserve parent Recording, label branches and verify same failure/source-controlled regression without copied expectations. |

Regression ownership follows the current catalog. In addition to changed Feature IDs, review affected FTR-DEV-001 (Session/Generation/Lease), FTR-INP-002 (owner thread), FTR-INP-003 (listener lifetime), FTR-OBS-002 (logs/audit), FTR-TST-004 (route/deep-link entry), FTR-IFC-007 (Motion client parity) and FTR-PLT-004 (benchmark/matrix integrity). Distinguish Test Entry from ordinary navigation. Include FTR-SCN-005, FTR-SCN-006 and FTR-OBS-006 when changing Motion/Presentation/compositing evidence. FTR-IFC-005 SSH/CI diagnostics is an allowed independent development tool, not native control acceptance. Do not reopen unaffected verified Features.

## 19. Delivery, scope and stop rules

- Use small independently verifiable PRs, starting with R1.1–R1.5; a planning PR does not implement a runtime repair. Each implementation PR references the owning Feature IDs and roadmap task(s), shows reproduced defect or demonstrated requirement, changed behavior, actual tests, evidence and remaining gaps.
- Retain historical catalog evidence; do not infer regression or expand verified scope from source review alone. Update the existing catalog and regenerate its view when a feature changes or actual evidence changes. Never hand-edit the generated catalog.
- Keep actual Host input, direct JS/semantic operations, actual external IO, synthetic dependency results, strict replay and branch experiments explicitly labeled; all remain useful tools.
- Configuration defaults are not capability ceilings. Avoid mandatory app-level registration for authorized development experiments. Preserve real engine/platform limits, owner-thread semantics, production boundaries and honest unsupported results.
- Product-side networking, complete text editing/IME, virtualization and cross-app Task/Resource/Surface follow their own Feature owners and actual demand. A DevTools PR must not become a requirement to build all these subsystems. No future GUI backend adapter, second runtime, full heap freeze, full visual DevTools or specialist profiler until demonstrated need.
- A task is done when the stated outcome is independently verified, not when a command exists. When existing behavior passes, retain it. When an actual blocker prevents verification, record the exact blocker and remaining test. Do not create more tasks merely to keep implementation moving.

The current implementation entry is R1.1, followed by the narrow R1.2–R1.5 repairs. The ten research stages are closed; additional focused investigation is allowed only when an implementation question or failed experiment requires it.
