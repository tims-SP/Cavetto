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

The ten-stage DevTools research converges on one goal: enable an Agent to discover, diagnose, reproduce, repair and independently verify actual application defects, including sustained load, concurrent work and compound failures. Section 16 is the single execution roadmap; it replaces the previous overlapping workstream phase schedules. The Product Catalog remains the sole authority for feature status, dependencies, components and evidence.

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

Keep transport, Development Session, target/process/App Instance/Generation, Operation, Test Run/Attempt/Step, Code/Scene/Layout/Presentation revisions and Frame ID distinct. Trace is causal evidence; Recording is immutable input; Replay is independent execution; Scenario is independent assertions; Coverage is a qualifying-evidence projection.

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
| R1.1 | SDK step_end runId/passed and unchecked RPC errors; FTR-IFC-004, FTR-TST-008 | Deliberately failed named step stays failed with actual run/attempt/step and first-failure evidence; missing fields cannot default to pass. Check both TS and shipped index.mjs. |
| R1.2 | Scenario unknown action and commit check; FTR-TST-005 | Unknown operation cannot pass; actual steps/independent assertions have receipts; required evidence loss yields non-pass. |
| R1.3 | Coverage nonempty refs; FTR-TST-007 | Nonexistent, wrong-target, failed, uncommitted and execute-only refs cannot promote verification; valid passing evidence can. |
| R1.4 | Replay recorded hash/revision reused and async/random/timer empty paths; FTR-DEV-007 | Independently observed actual state/Scene; changed input produces divergence; missing boundaries incomplete/unsupported. |
| R1.5 | HostDriver no-op success defaults; FTR-IFC-001, FTR-DEV-005/009/007 | Unimplemented breakpoint/write/override/replay returns unsupported; simulated test drivers explicit. |
| R1.6 | ui.act event construction, locator/hit routing and inferred stages; FTR-INP-001/004, FTR-OBS-003/004 | Distinct direct/semantic/Host/OS routes; actual hit/focus, ID-to-point hit verification; unchanged frame not new frame. |
| R1.7 | Synthetic monotonic time, context, trace filters and stale benchmark sample; FTR-OBS-001/003/004 | Real clock, unique producer sequence, causal async links and correct trace filter; exclude stale/unrelated frames; unavailable T4 stays null. |
| R1.8 | CAS/readback, redaction rollback, revoke/TTL and mock ack; FTR-DEV-009, FTR-TST-002/003 | Actual owner/version, no overwritten concurrent update or redacted placeholder restore; real stop/readback, failed revoke stays visible. |
| R1.9 | Optimistic code revision and Artifact activation; FTR-DEV-010 | Wrong digest, failed/partial activation or unsupported refresh cannot commit identity; clean reload invalidates handles. |
| R1.10 | Native/Web timer parity, real-vs-fake response and evidence loss; FTR-FRM-001, FTR-DEV-008, FTR-OBS-005, FTR-CAP-002 | Actual delay/cancel/order on active profiles; no simulated success for unsupported real path; required evidence failures visible. |

Start R1.1–R1.5 as the first narrow regression batch, then R1.6–R1.10 by independently verifiable slice. Relevant existing paths: dev-runtime lib/protocol/operations/scenario/coverage/test_run/recording/intervention/update; dev-host lib/replay_target/Web bridge; shared/scene.js; SDK; Redux adapter; Hermes native/WASM. Missing support may fail truthfully in R1; full future capability is not a prerequisite.

### R2 — Open development execution

| Task | Outcome and gate |
|---|---|
| R2.1 | Actual target JS execution, result/error and effects through shared CLI/MCP/SDK without new Provider registration. |
| R2.2 | Paused-frame eval, supported variable/object/function edits and dynamic Hook; actual engine proof, no artificial source ban. |
| R2.3 | Dynamic stateful dependency handlers, state mutation, custom observation, Motion/Presentation overrides and real teardown. |
| R2.4 | Full reload with declared recovery state and independent regression; optional Solid module refresh only on need/proof. |

Use FTR-DEV-004/005/006/009/010, FTR-TST-002/003 and FTR-FRM-001. Reuse actual Hermes/Host and existing Intervention.

### R3 — Long jobs, protocol and budgets

| Task | Outcome and gate |
|---|---|
| R3.1 | Shared operation definitions and validation/parity, consistent authentication/authorization; stable request lookup/dedup and conflict/unknown outcomes. |
| R3.2 | Existing development Operation/Test Run/Scenario lifecycle: job outlives 15s transport timeout, reconnects without duplicate execution, confirmed terminal result and cancellation where supported; clean Web late-result handling. |
| R3.3 | Configurable eval, pause, source, page, count, concurrency, duration and memory budgets; large artifacts streamed/paged with digest; no duplicate bulk text. |
| R3.4 | Connection reuse, batch, server-side wait, local script/workload; measure actual calls, bytes and p95 before adding transport complexity. |

FTR-IFC-001/002/003/004, FTR-DEV-001/002/005/009. Do not reuse production Application Task storage as development scheduler.

### R4 — Dynamic Test Control and extreme loads

| Task | Outcome and gate |
|---|---|
| R4.1 | Stateful JS Fake/Mock, large fixtures, multiple fault rules, actual delay/order/cancel/match and cleanup at real call boundary. |
| R4.2 | Open/closed/count/ramp/spike/soak workloads via local scripts or appropriate external generators; configurable budget rather than fixed 240 steps; actual throughput/drops/backpressure/overhead and stop. |
| R4.3 | Reproduce a race and capacity/recovery defect under compound faults in L2, correlate first failure with actual execution and performance evidence. |

FTR-TST-001/002/003/006/007, FTR-DEV-009. A single controller lease does not imply serial application workload. Separate synthetic and real IO.

### R5 — Agent-efficient observation and diagnosis

| Task | Outcome and gate |
|---|---|
| R5.1 | Identity/generation refs, semantic/public-ID/point/hybrid, compact/subtree/delta, stale/ambiguous/actionable errors; compare same workload RPC count/bytes/token estimate/p95. |
| R5.2 | Real source/owner/Scene/style/layout/presentation/frame mapping, clip/transform/occlusion/hit and constraints; raw and annotated same-frame evidence; unavailable fields explicit. |
| R5.3 | Selected state/action/task/network/timer/resource and cross-clock trace; actual owner/generation and lifecycle; separate business volume, Scene nodes and realized elements. |
| R5.4 | Bottleneck-first CPU/wall/queue/layout/paint/GC/available GPU and resource/heap diagnostics; actual Evidence loss/backpressure; measure release/dev-off/basic/deep capture overhead. No physical-present inference or sum of overlapping durations. |

FTR-DEV-002/003/004/006/008, FTR-OBS-001/003/004/005/006, FTR-SCN-003/004. On-demand depth; external specialist tools allowed without native acceptance substitution.

### R6 — Explore, reproduce and regress

| Task | Outcome and gate |
|---|---|
| R6.1 | Existing property/model/semantic/combinatorial tests, schedule perturbation, independent invariants and captured actual order/seed. |
| R6.2 | Strict replay of supported actual boundaries with independent comparison/divergence; immutable recording and distinct authorized branch edits. |
| R6.3 | Shrink operation/data/schedule/fault/load to same failure, retain first attempt and durable independent regression with qualified Coverage. |
| R6.4 | Risk-driven mutation/fuzz tests for uncovered critical behavior, not arbitrary percentage targets. |

FTR-DEV-007/008, FTR-TST-005/007/008. External Agent chooses exploration; no embedded autonomous planner.

### R7 — Integrated acceptance and convergence

Verify L0/L1 then L2 with smallest useful samples. L3/L4 follow available product needs, not mandatory full-app builds. Compare before/after same workload effort, calls, latency, correctness and evidence. Verify affected platform scope. Keep existing development HostDriver distinct from Framework Adapter, GUI Host and platform/GPU backend. Expose real supported capabilities and object/coordinate mappings; no lowest-common-denominator abstraction or speculative backend migration. No new Flutter/ImGui/LVGL implementation, complete graphical DevTools, specialist GPU/audio engine, whole-system simulator, arbitrary heap freeze or universal binary protocol absent demonstrated need.

Remove replaced internal paths and update consumers/tests/catalog per clean-break rules. Stop when native development closed loop and representative gates pass; no new stages merely to continue. Current next action is R1.1: smallest failing SDK/Runtime contract test, correction, real verification. A blocked environment means explicit unverified status and recorded blocker, not a pass.

## 17. DT0–DT7: Native DevTools observation, input and visual verification convergence

**Decision:** accepted implementation direction; not an implementation or verification claim. DT batches refine R0–R7 rather than superseding unrelated work or adding another architecture. R0/DT0 reconcile contracts; R1/DT1–DT3 establish trustworthy evidence; R5/DT4–DT5 improve inspection; R3/DT5 improves workload and transport efficiency; R4/R6/DT6–DT7 reuse stress, intervention, Recording/Replay and durable test capabilities. R2 authorized live development remains in force. The Catalog is status authority. Preserve the detailed R1.1–R1.10 regression order from section 16; DT work is its implementation detail, not a replacement or a reason to delay the next narrow R1.1 regression. DT0 freezes only shared contracts needed for each vertical slice. Full Inspector and all platform readback are not prerequisites.

**Goal:** one running target supports inspect → locate → act or intervene → observe → assert → diagnose → repair → independently reproduce, without a mandatory OS input loop or restart for ordinary development. CLI, MCP, SDK and Scenario use the same Runtime, owner-thread execution, lease, receipts and Evidence Store. Prefer native GPUI capabilities and lowest-cost proof; third-party diagnostic/automation tools remain permitted and do not substitute for native verification.

### DT0 — Protocol and contracts (R0)

- DT0.1 Inventory current methods, consumers, capabilities and schemas; identify duplicates and incompatible behavior.
- DT0.2 Freeze typed Rust request/response payloads and consistent validation; retain working internal JSON RuntimeRequest envelope, MCP JSON-RPC 2.0, JSON Scenario IR and JSONL export. No YAML parallel format or premature Protobuf/CBOR migration.
- DT0.3 Share Target/Locator, Action, InputSequence, ObservationIdentity and receipt types.
- DT0.4 Align structured errors, capability reports, stage states and independent operation/scenario/evidence outcomes.
- DT0.5 Derive/check Rust, JSON Schema, TS and actual MCP tool argument schemas from one authority; replace generic permissive method schemas and validate each operation. Authorized diagnostic JS remains available under the existing development boundary.
- DT0.6 Large PNG/trace/snapshot payloads use Artifact references and paged or binary retrieval, not mandatory inline base64. Keep JSON control and artifact transport logically separate without requiring extra servers.
- DT0.7 Replace obsolete internal fields, action strings, duplicate clients and execution paths together; do not retain compatibility aliases solely for historical code. Known regression: TS ScenarioStep.point is declared while Rust ScenarioStep has no point and run_scenario passes None to dispatch_ui_action (baseline 33973bd). Add a failing coordinate-only Scenario test, then replace these divergent fields/dispatch branches with the shared typed locator/action/sequence operation and run the same target/point/invalid-action/receipt cases through CLI, MCP, TS source + shipped index.mjs, Rust SDK and Scenario. No client or Scenario-specific executor and no silent point discard.
- Gate: CLI/MCP/Rust+TS SDK/Scenario parity for arguments, errors, authorization, execution, evidence and receipts; round-trip and malformed-input tests; catalog/schema/link checks.

### DT1 — Coherent observation and bounded tree/query (R1/R5)

- DT1.1 Define target/app generation/code revision/window identity, observation ID, logical Scene revision, rendered Scene revision, frame ID, clock domain and sample time.
- DT1.2 Publish immutable revision-consistent rendered snapshots from Host layout/paint boundaries; preserve separately the newest committed Scene, not a falsely atomic mixture. GPUI/Hermes owner threads do not block on database or image transfer.
- DT1.3 Expose Scene projection; DT1.4 expose semantic projection with actual supported states/actions; DT1.5 expose layout/presentation geometry, clip and availability; do not infer hit behavior from rectangles.
- DT1.6 Bounded root/depth/filter/field selection, direct indexed lookup, paging and summary/detail/full; avoid rebuilding and returning the full tree for every targeted query.
- DT1.7 Snapshot delta (added/removed/moved/changed node, text, state, geometry) with base/target references; use existing mutation/evidence history where suitable.
- DT1.8 Stable public selectors vs generation-scoped instance handles; explicit ambiguity, stale/missing/unlaid-out errors; virtualized and exit-retained nodes must be accurately classified.
- Gate: dynamic reorder, virtualization, overlay, animation and update races produce coherent or explicitly unavailable snapshots. Measure 100/1,000/10,000-node observation/query latency, allocations and payload bytes against the current full-tree path; choose performance targets from actual baseline, not guessed claims.

### DT2 — Actual Host input and synchronization (R1)

- DT2.1 Separate framework.invoke (explicit direct callback/semantic diagnostic) from host.input (actual in-process Host events); CLI invoke vs act. Do not label direct callback execution as GPUI input.
- DT2.2 ID/semantic locator → current rendered Bounds → anchor/offset; default center, explicitly supported edge/corner anchors. Resolve and validate on the owning Window thread; no implicit scrolling or retries. DT2.3 Explicit window-logical coordinate input, including blank space.
- DT2.4 On the exact pinned GPUI fork, verify and use Window::dispatch_event / PlatformInput through its owner-thread queue; no OS automation in this path and no duplicate geometric hit tester. Keep Cavetto wire types independent from upstream GPUI types.
- DT2.5 Track requested target, resolved point, actual event routing/hit target (null or unavailable if appropriate), listener and focus outcome; never infer hit target from bounds.
- DT2.6 Correlate input/dispatch/event/listener/flush/Scene/layout/frame with operation ID, actual monotonic time and event sequence.
- DT2.7 Truthful per-stage receipts: pending, complete, failed, timed_out, unsupported/unavailable and not_required for genuinely inapplicable stages; a no-op may not create a Scene or frame. Unrelated frames and elapsed time are not causal proof. No physical presentation claim without measurement.
- DT2.8 Move wait to Runtime event/revision/predicate/barrier service; deadline, cancellation, explicit retry and reconnect semantics; no fixed per-action sleeps or repeated full-tree polling.
- DT2.9 Keyboard, focus, text insertion and supported IME semantics. DT2.10 Pointer move/down/up, click/double-click, hover, scroll and drag with actual Host listeners. Validate GPUI click count and actual double-click callback, not merely two independent click calls; add explicit scroll_into_view (never implicit in click). Test anchors/offsets at actual hit boundaries, focus transitions, modifiers, Capture/Target/Bubble ordering where supported, and pointer capture beyond bounds, release/cancel/focus loss/node deletion. A gesture is ordered, not interleaved with unrelated mutating input. Disabled, covered or clipped controls with valid geometry remain valid real-input test targets; dispatch at the requested point and independently assert actual routing and absence of disallowed business effects. Reject stale/missing/unlaid-out/ambiguous locators explicitly; do not treat disabled as a blanket pre-dispatch rejection.
- Gate: ID→point and explicit point hit the same control; covered target receives actual overlay event; blank points work; disabled/covered/clipped targets with valid points are dispatched and their true behavior independently asserted; removed/stale/unlaid-out/ambiguous locators and unsupported actions fail honestly; no-op and async changes have accurate stage evidence; SDK, MCP and Scenario use identical executor. Use in-process GPUI tests and one live Host/Hermes slice; OS/device input is separate acceptance.

### DT3 — Frame capture and Golden (R1/R5)

- DT3.1 Early feasibility spike: inspect exact GPUI fork compositor/renderer readback paths on the selected stable reference environment, including current Metal/DX11/WGPU/backend capability reports; capture a known-color rendered frame and prove identity/orientation/scale. Verify before expanding backend work.
- DT3.2 Separate render-target readback, actual selected-window capture and explicit screen capture; never silently fall back between them. DT3.3 Bind real pixels to a window, generation, rendered revision, frame and capture provenance. Screen capture cannot stand in for an identified render frame.
- DT3.4 Crop element/region from the same captured pixels using matching geometry and physical-pixel transform. Independent component rendering is a different test.
- DT3.5 Source-controlled Expected PNG and profile manifest; actual/diff artifacts in existing Evidence Store. DT3.6 Compare decoded pixels, dimensions, differences and affected regions; default exact on validated stable profile, explicit justified tolerance/masks only.
- DT3.7 Control window size, scale, fonts, theme/skin, locale, assets, fixture, clock, renderer/color-space and backend identity. Do not force pixel parity across six unlike platforms.
- DT3.8 SDK visual/geometry assertions and CLI compare/diff/explicit update; DT3.9 CI failure artifacts and reviewable baseline updates.
- Gate: repeat same render and measure noise, detect deliberate color/position/text/absence defects, reject mismatched profile/frame, no auto-update on failure, persist required evidence before PASS. See [Visual Regression Testing](./product/features/FTR-TST-009-visual-regression-testing.md).

### DT4 — Deep UI Inspector (R5)

- DT4.1–DT4.3 Solid 2.0 component ownership tree and source locations mapped to real Scene nodes; verify compiler/adapter instrumentation feasibility. Bidirectional lookup: Scene/semantic/layout/presentation node → live Component instance → source file/line/column and source location/component → all matching live instances → all produced Scene nodes and rendered regions. Handle zero/many Host nodes, fragments, loops, portals and conditional instances; source/build/module revision identity. Explicit stale/ambiguous/unavailable mapping. No fake source links or forced 1:1 mappings.
- DT4.4 Present effective animation/transform/opacity/clip state from the real Motion/Host. DT4.5 Show declared/resolved style and supported provenance; DT4.6 actual layout constraints, box model, content/viewport, clipping, scroll and overflow; do not recompute a second layout engine.
- DT4.7 Read-only point→actual GPUI hit-test inspection (hit candidates/order, known routing and occlusion, not a synthetic click; actual delivered events only from real input), requested vs hit target; DT4.8 annotated screenshot and Flex/Grid/Transform/Clip Path debug overlays generated from supported real layout/presentation data, separately from unmodified Golden pixels; DT4.9 semantic, geometry, containment/alignment, expected overlap and accessibility assertions. Expose ancestors and constraint source, Margin/Border/Padding/content, declared/effective style with source, Hover/Pressed/Focus/Disabled, Overlay/Portal/Surface logical owner versus visual parent, unsupported property value/source/reason. Do not manufacture layout/debug metrics that the backend cannot expose. A clip or overlap is not automatically a defect.
- Gate: deliberately break a UI style/layout; locate affected component/source and effective bounds from a coherent observation; show diagnostic plus visual/structural evidence and verify source repair. Keep source ownership overhead measurable and development-only where applicable.

### DT5 — Development efficiency and diagnostics (R3/R4/R5)

- DT5.1 Batch/sequence operations on existing Operation/Test Run/Scenario execution, each step inspectable and stoppable; preserve ordered receipts and configurable budgets. DT5.2 Reuse persistent connections, incremental/paged output and request/outcome recovery rather than reconnecting for each step.
- DT5.3 Window resize/scale/safe-area/orientation and DT5.4 environment overrides (theme, locale, reduced motion, input/lifecycle) through existing Host/environment providers. Distinguish simulated values from physical device evidence; record intervention and restore scope.
- DT5.5 Unified diagnostics projection over existing logs/trace/Scene/provider evidence with operation, source and node correlation; no second log system.
- DT5.6 Stage latency, frame timing, queue, GC and other supported telemetry; snapshot → bounded frame/time recording → report → comparable baseline diff, with target/profile, real clock, instrumentation level, sample count/loss and p50/p95/p99 where available. DT5.7 resource and lifecycle counts (nodes, listeners, textures, images/fonts, memory) where measurable; repeated open/close and retained resource comparisons; report unsupported honestly and do not fabricate T4.
- DT5.8 Low-cost flight recorder, deeper snapshots at explicit checkpoints/failures or profiling policy; budgets, paging/backpressure and loss accounting. DT5.9 Summary/detail/full Agent output and relevant references instead of full state every action.
- Gate: fixed representative workload measures observation and operation overhead, batch step failure remains inspectable, responsive environment changes restore correctly, repeated open/close reveals leaked nodes/listeners/resources; use existing Mock/Fake/fixtures for spike/soak/concurrency/compound faults, real clock for performance.

### DT6 — Gestures, animation and reproduction (R4/R6)

- DT6.1 Timestamped typed Host input sequences, time source and device identity; DT6.2 pointer capture and cleanup on up/cancel/focus loss/removal; DT6.3 supported touch/swipe/long-press/pinch/multitouch after exact GPUI/backend verification.
- DT6.4 Golden animation samples at explicit virtual-clock instants; DT6.5 MotionSpec assertions against real PresentationSnapshot and corresponding frame.
- DT6.6 Record actual normalized Host input and resulting routed events, not only high-level intent; DT6.7 associate Recording/Replay with selected target, generation, environment, code and input/clock/dependency provenance.
- DT6.8 Capture first failure cursor, receipt, trace, observations, current state, images/diff and interventions as available; never blindly rerun non-idempotent flow. DT6.9 Live Resume if valid, otherwise Fixture/Checkpoint rebuild, deterministic replay branch or explicit restart; do not promise arbitrary VM/GPU memory restoration.
- DT6.10 Minimize real defect into independent durable regression test in owning source suite, with seed/fixture and independent assertions.
- Gate: drag across boundary, cancellation, gesture interruption and animation keyframe reproduce in supported targets; replay differentiates actual Host input from MotionDomain-only simulation, detects divergence, and preserves first failure evidence. Unsupported gestures remain capability-gated.

### DT7 — Continuous vertical-slice and final acceptance (R7)

Use existing Settings and UI Kit demonstration targets first, then relevant real app flows when available. Each batch runs the lowest-cost tests that prove its changes; do not defer all validation until DT7. Keep existing L0–L6 testing taxonomy.

| Case | Acceptance evidence |
|---|---|
| Button / Input | invoke vs two Host locator modes, keyboard/focus/text and real receipt |
| Dialog / Popover | overlay hit, clip, exit retention, true frame |
| Slider / Resizable | drag, capture, cancellation |
| Virtual List | bounded query, scroll, stale/hidden item identity |
| Responsive page | environment profile, structural/visual assertions |
| Hero / Swipe Back | actual gesture and MotionClock samples |
| Async save | real input, Mock/Fake provenance, state/commit/persistence, compound failure |
| Deliberate UI bug | observe→locate→diagnose→repair→durable regression without needless full-flow reruns |
| Six-target acceptance | capability matrix, backend-specific image evidence, physical OS input separately; no unsupported success claims |

**First vertical slice (highest priority):** DT0 shared types → DT1 coherent rendered observation with bounded tree → DT2 actual GPUI click (ID and explicit point), invoke separation, honest receipt and Runtime wait → DT3.1–DT3.3 verified capture plus the minimal DT3.5–DT3.7 baseline PNG/manifest, decoded pixel comparison and fixed reference profile (and the minimum DT3.8 assertion/report) → one repeatable Golden comparison → Button/Dialog/changed-state diagnostic test. Run readback and Solid-source-map feasibility spikes early in parallel; do not block real input on a complete Inspector. The feature dependency DAG describes full-feature verification, not a requirement to finish every dependency before a focused slice; use existing Test Run/Evidence/Frame/Scene capabilities and assert the narrow slice. DT3.4 component crop, full DT3.9 CI integration, animation and multi-backend coverage follow their own gates. Extend through DT4–DT6 only as concrete gates justify.

**Source audit / replacement scope:** at main baseline 4269c453, the inspected native Host still exposes separate snapshot_scene/layout_bounds/frame_id reads, direct dispatch_ui_action, system screen capture and fixed client wait polling; the Runtime still marks later receipt stages complete based on a Host return, and MCP tool schemas are generic. These are implementation targets to reproduce and fix, not claims that all real GPUI behavior is absent. Re-audit the selected execution revision and each web/mobile HostDriver. Remove replaced direct-click fallback, rectangle-based routing, guessed completion, client-side wait implementations and unqualified default screen capture when the replacement is verified. Keep explicit framework.invoke, MotionDomain simulation and physical-device validation as distinct useful operations. Preserve existing R0–R7 development permissions and earlier evidence, and reassess expanded feature verification without rewriting historical results.

**Definition of done:** focused tests, source-owned regression, validated schemas and all clients, catalog and generated index, required committed evidence, measured overhead and real capability report. Record any failed feasibility gate or platform-specific limitation; no speculative extra modules or stages after the agreed acceptance is met.

### Public command roadmap (DT0 contract freeze)

These are intended command families and example spellings, not current capability claims. Freeze actual typed request/response schemas and names in DT0 with the first consumer slice; use the same Runtime operations for MCP and Rust/TS SDK. Reuse existing command groups where equivalent. Do not build adapter-specific executors or duplicate commands. Commands that mutate target state use the existing Controller lease; observations and read-only queries do not dispatch input.

| Family | Examples and acceptance behavior |
|---|---|
| Observation/tree (DT1) | `observe`; `tree --view semantic\|scene\|layout\|component\|presentation`; `tree --root account-form --depth 3`; `tree --diff obs-102`; `tree --interactive-only`. Bounded fields, filter, cursor/page, logical/rendered revision, explicit evicted base. |
| Query (DT1/DT4) | `query --role button`; `query --point 320,168`; `query --component AccountForm`; query by source location, parent/child or public ID. Resolve in selected window/observation; point inspection is read-only. |
| Inspector (DT4) | `inspect element save-button --ancestors`; source/style/layout/presentation views and Component instance expansion. Reverse source→instances→nodes; no fake or ambiguous mappings. |
| Input (DT2/DT6) | `invoke save-button --action click` (framework.invoke); `act save-button --action click --anchor center --offset 5,0 --window main`; `act --point 320,168 --action click` (both host.input). Explicit scroll_into_view, keyboard, text, drag, scroll, gesture sequence; report actual input outcomes. |
| Wait (DT2) | `wait --id save-button --state enabled`; `wait --operation op-123`; event/revision/frame/Motion/provider conditions and deadline; shared Runtime subscriptions. |
| Capture/Golden (DT3/DT4/DT6) | `capture --window main --observation obs-104 --element save-button`; `capture --highlight save-button` (separate annotated image); region/output/capture-class options; `golden compare settings-page`, `golden diff settings-page`, `golden update settings-page` (explicit reviewed update). |
| Environment (DT5) | `window resize --width 390 --height 844`; `environment set --locale zh-CN`; `environment set --appearance dark`; `environment set --reduce-motion true`. Scope, provenance, readback and cleanup. |
| Perf (DT5) | `perf snapshot`; `perf record --frames 120`; `perf report`; `perf diff baseline.json`. Bounded record/stop, actual time/metrics/profile and resource deltas; compare equivalent workloads, report unsupported. |
| Diagnostics (DT5) | `diagnostics --severity error`; `diagnostics --element save-button`; `diagnostics --operation op-123`. Existing logs/trace/Scene/provider evidence; source and node links. |
| Batch (DT5) | `batch --file operations.json`; per-step identity/receipt, pause on failure, explicit cancellation, reconnect and outcome lookup; no blind retry. |
| Debug-first test (DT6/DT7) | `test inspect run-103`; `test pause`, `test resume`, named checkpoint; reuse current test-run control and evidence; retain first failure, distinguish live resume from rebuilt/replayed attempt. |

Global options for the selected target/window/generation, observation/frame, output detail and artifact format must be consistent, not a second protocol. Read-only historical observations cannot trigger current input unless explicitly re-resolved on the live target. No requirement to add a separate graphical DevTools application.

### Implementation cross-check

Before declaring DT0–DT7 complete, demonstrate all command families through their applicable shared Runtime clients, including actual failed-step propagation, coordinate-only Scenario, old-locator invalidation, actual disabled/occluded input behavior, read-only point inspection, source→live-instance reverse lookup, same-frame raw/annotated image, comparable perf diff, profile-matched Golden and first-failure evidence. Where a platform lacks a required primitive, report capability and test the unsupported result; do not claim the platform passed that feature.
