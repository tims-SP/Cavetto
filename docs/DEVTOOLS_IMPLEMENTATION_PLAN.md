# Cavetto DevTools & CLI — Current Implementation and Extension Plan

- **Status:** Active plan; implementation status is authoritative in docs/product/catalog.json
- **Top-level architecture:** [DEVTOOLS_ARCHITECTURE.md](./DEVTOOLS_ARCHITECTURE.md)
- **Control plane:** [DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md](./DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md)
- **Runtime:** [DEV_RUNTIME_DESIGN.md](./DEV_RUNTIME_DESIGN.md)
- **CLI implementation:** [crates/cavetto-dev-cli/src/main.rs](../crates/cavetto-dev-cli/src/main.rs)
- **Recording/Replay:** [DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md](./DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md)
- **Coverage:** [TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md](./TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md)
- **Testing workflow:** [GUI_TESTING_DEBUGGING_ITERATION_PLAN.md](./GUI_TESTING_DEBUGGING_ITERATION_PLAN.md)
- **Evidence Store:** [PERSISTENT_EVIDENCE_STORE_DESIGN.md](./PERSISTENT_EVIDENCE_STORE_DESIGN.md)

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

1. Existing Session, Host, Input, Inspector, Debugger, Test Control, Trace and Evidence foundation is reused.
2. R0 determinism feasibility starts first.
3. C0/C1 Coverage keys/projection and Redux adapter design can proceed in parallel with R0/R1 because they use existing evidence boundaries.
4. R1/R2 prove deterministic capture and fresh-VM replay before historical seek/branch UI.
5. R3/R4 integrate actual Host replay and Hermes inspection.
6. C2–C4 expand coverage generation using the now-verified Recording/Replay capability where useful.
7. R5/R6 remain after strict replay works; no checkpoint/native feature is added without a measured need and executable proof.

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
