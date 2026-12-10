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

## 1. Purpose and planning rules

This plan covers the Cavetto DevTools toolchain: the shared Rust Development Runtime, the cavetto-dev CLI, MCP, Test SDK, inspection/debugging, Test Control, Trace/Evidence, Scenario, deterministic Recording/Replay and Coverage.

It is not a plan to rebuild the already existing Runtime/CLI/Host foundation. Current feature status, dependencies, owning components, source paths and verification evidence are read from docs/product/catalog.json. The catalog is the only status authority; this document records the current architecture and remaining extension work.

Rules:

1. Reuse one Rust-owned Dev Runtime and one versioned operation protocol.
2. CLI, MCP and Test SDK remain clients/adapters. They do not own separate locators, inspection, recorders, replay engines, test runners or coverage calculators.
3. Use the real GPUI Host input path for claims about interactive behavior.
4. Keep Trace, Recording, Replay Run, Scenario and Coverage Ledger semantically distinct.
5. Require explicit evidence for every implementation/verification status change.
6. A design document, source audit or planned command is not executable acceptance.
7. Do not preserve an old internal contract solely for backward compatibility; repository clean-break rules in AGENTS.md apply.

## 2. Existing foundation

The current source and test evidence is catalogued under DOM-DEV, DOM-TST, DOM-OBS and DOM-IFC. The existing architecture includes:

- Rust Development Runtime and shared versioned protocol.
- Session/App Generation identity and one hierarchical Observer < Controller < Owner control lease.
- Bounded Inspector, framework inspection adapters and registered Debug Providers.
- Hermes pause/scope debugging where the pinned build supports it.
- Typed Test Control, dependency override/Fault Injection and Scenario IR.
- Causal Trace, Operation receipts, SQLite Evidence Store and artifact references.
- cavetto-dev CLI, MCP adapter and Test SDK over the shared Runtime protocol.
- Actual GPUI Host Renderer and bidirectional Host/Hermes input path.

These are existing repository capabilities, not work to recreate. Use the Product Catalog's per-feature implementation and verification evidence rather than copying status tables into this plan.

### 2.1 Current CLI command baseline

The current CLI source defines these command groups:

- Status, Acquire, Reload.
- Observe, Query, Act, Wait, Capture.
- Inspect.
- Debug.
- Trace.
- Cap.
- Scenario.
- McpStdio and Doctor.

The CLI currently maps them to Runtime methods such as session.status, session.lease.acquire, session.hot_reload, ui.observe/query/act/capture_frame, inspect.*, debug.*, trace.query, capability.* and scenario.run.

This list reflects crates/cavetto-dev-cli/src/main.rs at the current baseline. It does not imply that every optional protocol operation is implemented on every target. New command groups below are planned, not currently runnable.

## 3. Target architecture

Cavetto DevTools remains one control plane:

~~~text
Developer / External Coding Agent
       |
  cavetto-dev / MCP / Test SDK
       |
Versioned Development Runtime Protocol
       |
Rust Cavetto Dev Runtime
  |-- Session / Lease / Target
  |-- Observe / Inspect / Hermes Debugger
  |-- Test Control / Scenario
  |-- Trace / Evidence integration
  |-- Recording / Replay Coordinator
  |-- Coverage Projection
       |
Existing Cavetto Runtime / Hermes / Framework / Scene / GPUI Host
       |
Unified Evidence Collector + SQLite Evidence Store + Artifacts
~~~

A Replay Target is a managed execution target with a fresh VM/application incarnation. It does not create a second Dev Runtime control plane or evidence database. The same Session, lease, operation, Trace and Evidence contracts govern live and replay operations.

## 4. Canonical data model

Keep the following objects distinct:

| Object | Meaning |
|---|---|
| Session / App Generation | Current live development identity and loaded app incarnation |
| Operation / Receipt | One bounded request and its verified execution stages |
| Trace | Causal history of events, spans, observations and links |
| Recording | Immutable replay-input stream pinned to an artifact/environment manifest |
| Replay Run | A new execution of one Recording, with outcome and divergence evidence |
| Replay Cursor | Logical position in a Recording/Replay Run |
| Branch | New replay history with explicit overrides and an immutable parent reference |
| Scenario / Scenario Run | Independent test setup and expected outcomes |
| Coverage Ledger | Projection of declared behaviors and qualifying evidence |

Trace is not a Recording. Recording is not a Scenario. Replay success is not a behavior assertion. Only a passing Scenario with committed required evidence can establish verified behavior coverage.

## 5. Workstream A — Deterministic Recording & Time Travel

The detailed normative design is [DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md](./DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md). Implement it in the following order.

| Phase | Work | Exit evidence |
|---|---|---|
| R0 — Determinism feasibility | Inventory pinned Hermes/JSI, Host input, timers/jobs, Gateway, storage and Native Capability boundaries; classify Replay Policy | Per-target Replay Policy/capability matrix; no unregistered boundary is assumed deterministic |
| R1 — Ordered Recording journal | Manifest, input sequencing, segment writer, checksums, backpressure, loss/incomplete semantics | Recorder proves no silent event loss; finalized segments verify after process restart |
| R2 — Controlled dependency replay | Fresh Hermes VM, exact HBC/engine identity, captured Gateway/storage/native results, side-effect suppression | Known async request race reproduces without live network/storage effects |
| R3 — App/Host replay | Replay normalized input through actual Host route; control supported time/random/timer/task completion; compare Action/State/Scene observations | Same artifact reproduces selected Action and Scene ordering; first divergence is detected |
| R4 — Historical inspection | Logical Replay Cursor, pause/inspect, Redux/Provider watch, scope snapshots where supported, timeline projection | Agent can inspect actual available variables/state at a historical cursor |
| R5 — Branch Replay | Immutable parent, fork cursor and declared input overrides | New branch differs only by declared interventions and never mutates parent Recording |
| R6 — Checkpoint/native research | Investigate restorable VM checkpoint and platform-specific native diagnostics | Only measured, executable restore/native claims are added to supported capability matrix |

R0/R2 are the critical technical gates. Do not build a polished time-line UI or promise exact replay until a fresh Hermes Runtime can reproduce the same HBC using the recorded asynchronous inputs and order.

A CPU instruction-level reverse debugger, generic heap restore, and cross-platform native memory TTD are not prerequisites and remain outside the first implementation.

## 6. Workstream B — First-party Redux state observability

The first-party application default is Redux Toolkit for business/application state. The Runtime itself remains framework- and state-library-agnostic.

Create the first-party adapter described in [TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md](./TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md):

1. Store per logical Application Instance.
2. Action metadata and request/task identity.
3. Bounded selected before/after State diff and hashes.
4. Listener Middleware async task/dependency Span correlation.
5. Redaction and selected Debug Provider exposure.
6. Recording verification checkpoints.

RTK Query must use a Cavetto Network Gateway baseQuery. The adapter is observational; replay must execute the original application path and captured external inputs, not force state by re-dispatching stored Actions.

Acceptance requires actual HBC compatibility, isolated Store lifecycle, bounded overhead, correct async correlation, state redaction and stable replay comparisons. Redux Toolkit's framework-agnostic core does not itself prove compatibility with the pinned Hermes/HBC build; that remains an explicit test gate.

## 7. Workstream C — Coverage Ledger and generative testing

The detailed design is [TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md](./TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md).

| Phase | Work | Exit evidence |
|---|---|---|
| C0 — Coverage key | Define Feature/Behavior IDs, target profiles, dimensions and evidence status | Stable queryable keys; no manually assigned coverage states |
| C1 — Evidence projection | Derive executed/asserted/evidenced/failed/inconclusive/unsupported from Scenario and Evidence records | An executed-only behavior cannot be counted as verified |
| C2 — Property/model testing | Integrate fast-check in Node/TypeScript and Test SDK for properties, independent models, async scheduling and shrinking | Seed and minimal counterexample are reproducible |
| C3 — Test-strength/environment tools | Integrate StrykerJS and PICT in CI; reuse Test Control Fault Injection | Mutation results and actual generated factor combinations become evidence |
| C4 — Differential and Agent-guided exploration | Compare equivalent behavior across frameworks/targets; query gaps for external Agent | Same Scenario/oracles compare normalized behavior; Agent closes a concrete gap |
| C5 — CI policy | Establish per-risk thresholds from observed baselines | No global percentage is used to mask critical uncovered dimensions |

These tools run in native project test/CI layers. They are not embedded into Hermes or the production Runtime.

## 8. Cross-workstream dependency order

1. Reuse and verify the existing Session, Host, Input, Inspector, Debugger, Test Control, Trace and Evidence foundation.
2. Establish **Live Development Session + Runtime Intervention** first, so a developer/Agent can debug a normally running application without creating a Test Run.
3. Establish **Debug-First Test Run/Step and the repository test standard** on top of that same Session/Runtime; no separate test engine is introduced.
4. Establish reliable Artifact identity and Full Reload, then prove Framework Refresh/Module HMR per framework adapter. Do not block live debugging on full HMR.
5. Continue deterministic feasibility/recording/replay (R0–R4) using the now-explicit intervention and step evidence boundaries.
6. C0/C1 Coverage and Redux observation can proceed alongside the Runtime foundations; C2–C4 generated tests follow once tests are debuggable and reproducible.
7. Branch Replay, restorable VM checkpoints, Live Function Edit and native instruction-level debugging remain later, evidence-gated research.

## 9. First end-to-end acceptance scenario

Use one deterministic asynchronous search race:

~~~text
Search A -> Request A
Search B -> Request B
Response B delivered first
Response A delivered second
Old response incorrectly overwrites the latest result
~~~

Required evidence:

- real GPUI Host input;
- exact source/build/HBC/Hermes manifest;
- both requests and responses plus delivery sequence;
- captured clock/timer/scheduler inputs used by the case;
- Redux Action order and selected State hashes;
- Scene revision/frame associations where supported;
- fresh-VM Replay Run with real external effects suppressed;
- first divergence report, or proof of identical reproduction;
- time-travel inspection at the faulty update;
- Branch Replay with a changed response/completion order;
- independent Scenario assertions that verify the correct final behavior;
- committed evidence and Coverage Ledger update.

The original Recording stays immutable. The regression Scenario starts from its own declared initial conditions and verifies the product contract independently.

## 10. CLI and protocol roadmap

The shared protocol remains the only execution contract. The following command groups are planned after their service gates:

~~~bash
cavetto-dev record start
cavetto-dev record stop
cavetto-dev record list
cavetto-dev record show <recording-id>

cavetto-dev replay open <recording-id>
cavetto-dev replay seek <sequence>
cavetto-dev replay inspect
cavetto-dev replay diff
cavetto-dev replay fork
cavetto-dev replay close

cavetto-dev coverage report
cavetto-dev coverage gaps
cavetto-dev coverage explain <feature-or-behavior>
~~~

Do not add command handlers before the corresponding typed Runtime operations, schemas, authorization, receipts and Evidence semantics are accepted. MCP and Test SDK expose the same operations; neither implements a separate backend.

## 11. Acceptance and status reporting

A capability may be marked implemented only after its actual source paths and callers exist. It may be marked verified only after its declared tests/evidence pass.

For Recording/Replay, acceptance must include capture loss/crash cases, artifact mismatch, async ordering, side-effect suppression, first divergence and supported Inspector snapshots.

For Coverage, acceptance must include evidence-derived state transitions, target profile scoping, false-success prevention, deterministic seeds, shrink reproduction, independent model oracles and mutation-report semantics.

For CLI, acceptance must include command-to-RPC mapping, MCP/Test SDK parity, Lease enforcement, typed failures and committed evidence. A documented command is not an implemented command.

Current implementation and verification statuses are kept only in docs/product/catalog.json and the generated docs/product/feature-catalog.md.

## 12. Workstream D — Live Development & Runtime Intervention

The detailed contract is [LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md](./LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md). This workstream makes Cavetto useful while an application is running normally, without requiring a Test Run.

| Phase | Work | Exit evidence |
|---|---|---|
| L0 — Capability inventory | Compare actual Runtime/RPC/CLI/Host/Hermes source with advertised capabilities | One target capability report; no planned operation appears as implemented |
| L1 — Intervention contract | Typed intervention identity, scope, permission, lifecycle, provenance and receipts | Validation, lease denial, write-before-apply, expiry and conflict tests |
| L2 — Provider/Store edits | Registered editable Provider fields and normal Store Action dispatch | Schema/CAS/readback/redaction tests; no generic heap setter |
| L3 — Interactive Test Control | Use existing Fixture/Stub/Fake/Spy/Fault mechanisms from a live Dev Session and a Test Run | CLI, MCP and Test SDK parity; Session/Test Run scope teardown |
| L4 — Hermes variable write feasibility | Prove pinned Hermes local/closure write safety before exposing it | Executable exact-engine proof or an explicit unsupported result; not a blocker for L0–L3 |

The first vertical slice is a running Settings/Retry application: attach with CLI, inspect a stuck Save operation, install a Session-scoped storage Fake/Fault, observe the real UI response, inspect Trace/State, remove the intervention and confirm clean behavior.

## 13. Workstream E — Application Update Protocol

The detailed contract is in [LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md](./LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md).

| Phase | Work | Exit evidence |
|---|---|---|
| U0 — Artifact identity | Immutable Build Artifact, source/HBC/Hermes/compiler/module/source-map manifest | Artifact mismatch rejected before activation |
| U1 — Full Reload transaction | Apply an exact Artifact, advance App Generation, invalidate stale handles and record an update receipt | Reload identity and stale-reference tests pass |
| U2 — Framework update contract | Per-framework module accept/dispose and state outcome contract | Svelte/Solid first, then Vue/React; unsupported cases explicit |
| U3 — Module HMR | Apply verified changed modules and dependency updates within a Code Revision | New code runs in same App Generation only where proven; otherwise safe reload |
| U4 — Recovery | Fail update at each transaction stage and recover from complete Artifact | No partial update reported committed; prior/new Artifact identity retained |
| U5 — Live Function Edit research | Investigate paused-function replacement against exact pinned Hermes | Documented capability matrix and proof; never a general `eval` endpoint |

Do not treat the current `session.hot_reload` operation as proof of module HMR. It must be audited against exact Artifact, generation and update receipt semantics.

## 14. Workstream F — Debug-First Test Run and Durable Test Suites

The normative rule is [DEBUG_FIRST_TESTING_STANDARD.md](./DEBUG_FIRST_TESTING_STANDARD.md). Tests remain source-controlled language-native test code; Test SDK uses the shared Runtime rather than owning another test engine.

| Phase | Work | Exit evidence |
|---|---|---|
| T0 — Test Run/Step identities | Bind test source/run/attempt/step/source location to Development Session and operation IDs | A long GUI test can be inspected at every named step |
| T1 — Step-aware Test SDK | Typed step scopes, barriers, checkpoints, assertions and failure hooks | SDK maps to shared Runtime receipts; MCP/CLI can inspect the same Run |
| T2 — Failure preservation | Capture first failure before retry: state, Trace, operation stages, source, interventions and frames/scopes where supported | Injected mid-flow defect yields a useful failure bundle without rerunning the prefix |
| T3 — Pause/inspect/resume | Attach Agent to a running Test Run and inspect both test source context and application state | Agent can identify and inspect the failing step and safely continue/abort |
| T4 — Durable regression promotion | Reduce a discovered issue into a minimal committed test and sanitized fixture | Test is independently runnable and linked to the defect evidence |
| T5 — CI enforcement | Require debug metadata and durable reports for critical GUI suites | CI preserves each attempt and never hides flakes behind silent retries |

A Test Run is an execution record attached to a Development Session. It is not a new application Runtime or autonomous Agent.

## 15. First debug-first acceptance scenario

Use the asynchronous search race already defined in Workstream A, but first validate the Live Debug/Test Run integration:

1. Start the application normally and attach through `cavetto-dev`; do not create a Test Run yet.
2. Inspect the search UI and registered application state.
3. Install a Session-scoped typed network Fake that can control response order.
4. Drive Search A and Search B through real GPUI Host input.
5. Deliver B then A and inspect dependency spans, state transitions, Scene revision and the final UI.
6. Remove the intervention and confirm the live Session reflects the cleanup.
7. Promote the defect into a repository-owned Test SDK test with named steps and independent assertions.
8. Inject a failure at an intermediate step; verify the Test Run preserves the failure cursor and evidence before any retry.
9. Fix the source, update/reload the application, and run a new independent test attempt.
10. Verify committed evidence and the target-scoped Coverage Ledger result.

This sequence proves that normal live debugging, interventions and durable tests are consumers of one Runtime—not disconnected tools.

## 16. Agent-first development convergence (R0–R7)

The accepted direction is development freedom, native Dev-CLI capability improvement rather than tool exclusivity, debug-first experimentation, real evidence and proactive failure discovery under complex workloads. Production authorization and target isolation remain separate. Reuse existing Runtime, Host, Inspector, Intervention, Test Control, Recording and Evidence services; these stages are workstreams, not new engines or crates.

| Stage | Scope and acceptance gate |
|---|---|
| R0 | Reconcile AGENTS.md, active contracts, domains, catalog and generated view; preserve historical evidence and mark expanded or suspect verification scope honestly. |
| R1 | Verify and correct actual Host input/hit path and stage receipts; correlate operation/Scene/frame, use actual monotonic time, propagate async Trace Context; verify timer parity, real/mock separation, CAS/readback, override teardown/expiry, artifact activation and unsupported defaults. Direct JS, semantic dispatch, Host input and OS input are distinct evidence categories. |
| R2 | Complete live target JS execution, paused-frame writes, temporary function/Hook/Mock/state edits, Motion/Presentation intervention and on-demand deep inspection. Reuse actual Hermes/Host; report supported capability and partial effects. |
| R3 | Replace fixed development ceilings with task-configurable budgets, artifact/paged output, progress, reconnect, actual cancellation and result recovery using existing Operation/Test Run/Scenario/Task boundaries where possible. Verify jobs outlive transport timeouts without duplicate execution. |
| R4 | Expand Test Control to stateful dynamic handlers, scalable fixtures, compound faults, concurrent load, spike/soak/capacity and recovery tests; correlate workload and first failure with Trace, Profiler, resource and evidence health. Separate real and synthetic dependencies and real/virtual timing. |
| R5 | Improve native query/ref/snapshot/delta and component/source/style/layout/clip/hit-test diagnostics; add targeted async/network/state/CPU/GC/GPU/resource observations driven by measured failures. Measure diagnostic overhead and never fabricate unavailable presentation metrics. |
| R6 | Agent-guided property/model/fuzz/concurrency/fault exploration, failure minimization, recording/branch replay and independent durable regression tests. No embedded autonomous planner. |
| R7 | Verify representative file manager, AI conversation and music-player flows from discovery through diagnosis, temporary experiment, source repair and regression. Remove redundancy and stop when agreed acceptance criteria are met. |

R0 precedes implementation. R1 is the evidence foundation; R2/R3 may proceed together, R4/R5 iterate together, then R6/R7. Continue the remaining research stages before freezing implementation details. Source risks are investigation targets, not established runtime failures until reproduced. Catalog status is actual implementation evidence, not roadmap completion.
