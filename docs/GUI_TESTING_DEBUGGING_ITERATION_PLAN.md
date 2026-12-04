# GUI Testing, Debugging and Iterative Development Plan

- **Status:** Accepted plan; implementation not started by this document
- **Version:** 0.3
- **Scope:** Agent-controlled testing, inspection, debugging and iterative development of GPUI-hosted framework applications
- **Parent architecture:** [Agent-Native GPUI Runtime](./AGENT_GUI_RUNTIME_ARCHITECTURE.md)
- **Runtime design:** [Development Runtime Design](./DEVELOPMENT_RUNTIME_DESIGN.md)
- **Persistent evidence:** [Persistent Evidence Store Design](./PERSISTENT_EVIDENCE_STORE_DESIGN.md)
- **Implementation plan:** [Agent GUI Runtime Plan](./AGENT_GUI_RUNTIME_PLAN.md)
- **Operating guide:** [Iterative Testing and Debugging](./ITERATIVE_TESTING_AND_DEBUGGING.md)
- **Remote transport:** [Remote Debugging Design](./REMOTE_DEBUGGING_DESIGN.md)

## 1. Goal

Make a running GPUI application observable, controllable, testable and replayable by a developer or external Agent. The target experience should have the composability and inspectability associated with CLI programs, while preserving the real GUI execution path.

The objective is not to build an automatic clicking tool. It is to expose the boundaries that are otherwise implicit in GUI execution: host input, hit testing, focus, framework callbacks, reactive updates, Scene commits, layout, frame rendering and external side effects.

A successful system allows an Agent to:
1. discover and attach to an explicitly selected application;
2. inspect its current UI, supported application state and runtime capabilities;
3. locate controls by stable identity or semantic information;
4. operate the actual GPUI host and receive stage-aware operation receipts;
5. wait on explicit conditions instead of relying on arbitrary sleeps;
6. control declared dependencies and test fixtures without bypassing the UI under test;
7. correlate actions with state changes, Scene revisions, frames and diagnostics;
8. turn a useful exploratory trace into an independently replayable regression Scenario;
9. use the same operation semantics through CLI, MCP and Test SDK.

## 2. Architecture and ownership

All capabilities extend one Rust Development Runtime. Do not create separate GUI Test Runner, Inspector, Debugger or Scenario engines.

```text
Developer / Agent
  |-- CLI
  |-- MCP client (remote Streamable HTTP over HTTPS)
  |-- Test SDK
          |
          v
  One versioned Runtime protocol
          |
          v
  Rust Development Runtime
    |-- Target / Session / Generation
    |-- Observe / Inspect
    |-- Input / Synchronize
    |-- Test Control
    |-- Trace / Change Tracking
    |-- Persistent Evidence Store (SQLite)
    |-- Scenario / Replay
          |
          v
  Actual GPUI Host
    -> hit test / focus / event dispatch
    -> Hermes event bridge
    -> Svelte / Solid / Vue / React
    -> shared Scene commit
    -> GPUI layout and frame rendering
```

Ownership rules:
- GPUI Host is the authoritative path for real GUI input, layout and rendering.
- Hermes owns framework JavaScript execution and listener callbacks.
- Each framework retains its own state and lifecycle semantics.
- Rust Development Runtime owns cross-cutting sessions, permissions, observation, input, synchronization, test controls, trace, scenarios and the persistent evidence store.
- CLI, MCP and Test SDK are clients/adapters only. They must not implement separate state, locator, debugger or test engines.
- Remote Agent connectivity uses MCP Streamable HTTP over HTTPS. SSH is not a remote-debugging transport or fallback.
- The native benchmark summary view is not a production Host Renderer and cannot be used as evidence of complete GUI rendering.

## 3. Runtime contract

Define and version these core objects before expanding client APIs:

| Object | Responsibility |
|---|---|
| `Project` | Source project and selected working tree |
| `Target Environment` | Execution destination such as macOS, Android device, iOS Simulator or browser profile |
| `Runtime Process Instance` | One Development Runtime process lifetime |
| `App Generation` | One loaded application build/incarnation within a Runtime Process Instance |
| `Session` | Logical development/test activity; may span App Generations and Runtime Process Instances when explicitly resumed |
| `Observation` | Point-in-time UI, state, layout and frame evidence |
| `Operation` | Typed query, input, wait or test-control action |
| `Receipt` | Accepted/executed stage results and failure reason |
| `Trace` | Correlated event and state-change history |
| `Scenario` | Independently initialized actions, synchronization and assertions |

Every operation/evidence record should correlate where applicable:
- `project_id`
- `target_environment_id`
- `runtime_process_instance_id`
- `session_id`
- `generation_id`
- `operation_id`
- `scene_revision`
- `frame_id`
- event sequence / parent event identity

Do not reuse stale element references after a Scene or app generation changes. Return an explicit stale-reference error or require a fresh query. Session Controller/Owner lease acquisition and renewal are atomic Store operations with a monotonically increasing fencing token, so a stale Runtime Process Instance cannot continue controlling the Session.

### 3.1 Stage-aware operation receipts

A host click receipt should distinguish at least:
- accepted;
- input dispatched;
- hit test resolved;
- event delivered;
- framework flush/commit completed;
- Scene committed;
- frame rendered;
- physical GPU completion or display presentation, only when independently measured and supported.

These stages are not interchangeable. Input dispatch does not prove callback delivery; callback delivery does not prove a state update; Scene commit does not prove a frame was rendered; GPU completion does not prove physical display presentation.

The receipt must report pending, unsupported, unavailable, timed out and failed stages honestly. Never infer completion from a nearby log or substitute T3/render completion for T4/presentation.

### 3.2 Independent result dimensions

Keep three states independent; do not overload the Agent Operation Result `status` or `ok` fields:

| Dimension | What it describes | Values |
|---|---|---|
| Operation Status | Whether the requested operation completed | `accepted`, `running`, `completed`, `failed`, `cancelled` |
| Scenario Outcome | Whether the tested behavior satisfied its expectations | `passed`, `failed`, `inconclusive`, `unsupported`, `timed_out`, `infrastructure_failed` |
| Evidence Status | Whether required Runtime evidence was persisted | `pending`, `committed`, `incomplete`, `failed` |

Examples: an application Save may complete while a required evidence write fails, yielding Operation `completed`, Scenario `inconclusive`, Evidence `failed`. A Save may complete and all evidence may commit while an expected assertion fails, yielding Operation `completed`, Scenario `failed`, Evidence `committed`.

Scenario `passed` requires all declared assertions to pass and all required evidence plus the Scenario result to be committed. `queued` is not committed. Failure to persist required evidence must never be converted to PASS. The Agent operation-result 0.1 schema remains unchanged; use the versioned 0.2 envelope and Development Runtime result schemas for the separated dimensions.

## 4. Testing model

Use the lowest-cost test layer that proves the current behavior. Keep framework-owned component tests in their native ecosystems.

| Layer | Responsibility | Examples |
|---|---|---|
| L0 Business logic | Pure Rust/TypeScript logic | transformations, rules, reducers |
| L1 Framework adapter | Framework-to-host conformance | node lifecycle, mutations, listener registration |
| L2 Scene / Layout | Shared Scene and layout semantics | tree operations, layout values, bounds |
| L3 GPUI Host | Real host integration | hit test, focus, pointer/key/text dispatch |
| L4 Application E2E | Complete user behavior | save, navigation, persistence, errors |
| L5 Visual / Performance | Actual rendered output and timing | frame capture, pixel diff, latency |
| L6 Agent evaluation | Agent task behavior | task success, tool sequence, failure localization |

Do not build a replacement for Svelte/Vue/React/Solid unit or component-testing frameworks. The project's Test SDK is a client of the shared Rust Runtime protocol, not an in-Hermes widget-testing framework.

### 4.1 Assertion oracles

Support distinct evidence classes:
- **State:** framework/application provider reports a value.
- **Semantic UI:** Host reports role, name, label, visibility, enabled/selected state.
- **Event:** trace proves a declared event or side effect occurred.
- **Persistence:** storage provider proves the persisted value.
- **Visual:** actual captured frame and pixel comparison.
- **Performance:** measured stage timestamps and distributions.

An assertion declares its evidence source. A success message on screen does not prove persistence. A Scene commit does not prove a frame was presented. Missing evidence is inconclusive, not pass.

Test outcomes distinguish pass, assertion failure, insufficient evidence, unsupported capability, timeout and infrastructure failure. Application persistence and Development Runtime evidence persistence are separate assertions: a committed evidence row does not prove that the application saved its data, and an application success message does not prove that the evidence was durably recorded. A Scenario may report PASS only after its required independent evidence and assertion result have been committed to the Persistent Evidence Store; otherwise the result is inconclusive or an explicit storage/infrastructure failure.

## 5. Element discovery and real input

Element discovery preference:
1. stable public element ID;
2. semantic query (role, name, label and state);
3. constrained parent/child relationship;
4. current rendered bounds;
5. coordinates as a last resort.

The host should generate semantic information from actual host elements and accessibility metadata wherever possible. Do not require developers to add redundant test-only labels to every ordinary control.

Keep two operations distinct:
- `framework.invoke`: a low-level framework callback/state-path test; useful for adapter smoke tests, but not proof of real GUI input.
- `host.input`: actual GPUI host input through hit testing/focus/event dispatch and the Hermes listener bridge; required for Host Integration and E2E acceptance.

“Real host input” means the actual GPUI window and host event path. It does not claim physical OS mouse/touch input. Physical device validation remains a separate platform acceptance activity.

### 5.1 Synchronization

Wait is a first-class operation. Support bounded waits for:
- operation stage completion;
- event occurrence;
- state predicate;
- Scene revision;
- target semantic state;
- frame completion.

Prefer event/revision/barrier based synchronization. Fixed sleeps may be used only as explicit timing experiments, not as the primary synchronization contract.

## 6. Test Control

Provide controlled dependency boundaries:
- Fixture: deterministic initial application data;
- Network Mock: controlled request/response;
- Storage Fake: controlled persistence outcomes;
- Fake Clock: Runtime-managed timers and time;
- Random Seed: reproducible random inputs;
- Fault Injection: network/storage/declared dependency failures;
- Spy: side-effect and call-count evidence;
- Hook / Provider: observation and dependency registration at explicit boundaries.

Mocks replace declared dependencies, not the UI or framework behavior under test. Button input still goes through GPUI Host; framework state still changes through the framework's normal update path.

State inspection is read-only by default. Initial state is established through fixtures; runtime state changes through real operations. Do not expose arbitrary mutation of application variables as a test-control shortcut.

Determinism is tiered:
- D1 dependency determinism: fixed data, network, storage and random seed;
- D2 logical-time determinism: control Runtime-managed clocks and timers;
- D3 scheduling determinism: control Runtime-managed task completion order.

Do not promise control over OS window management, GPU drivers, external processes, system notifications or physical-device timing.

## 7. Trace, inspection and debugger

Trace is a causal evidence stream, not just text logging. Correlate, where supported:
`host input -> hit test -> framework listener -> state change -> Scene commit -> layout -> frame -> external side effect`.

Records should include event sequence, operation/parent IDs, app generation, Scene revision, frame ID, target identity, before/after value or diff, duration, and failure stage.

Separate ordinary Inspection from Hermes Debugger.

**Inspection** covers:
- UI semantics and geometry;
- registered application/framework providers;
- supported object/state snapshots;
- watch/diff and change origin;
- operation history and trace.

**Hermes Debugger** covers:
- active call stack and frame;
- lexical scopes and locals;
- pause, step and continue;
- later, source breakpoints where source/bundle identity is verified.

Do not require pausing Hermes merely to read an application state provider. Do not promise arbitrary access to every local in optimized Release builds. Debugger capability must be explicit and tied to the actual VM/HBC build metadata.

The existing Hermes D0 scope-debugger feasibility experiment remains a separate gate. D0 is not interactive pause control and does not block ordinary Host input, Trace or provider-based Inspection.

## 8. Trace-to-Scenario workflow

Trace records what happened; Scenario defines what must happen on a fresh run.

A candidate Scenario includes:
- initial state and preconditions;
- app/build/target capability requirements;
- fixtures and dependency overrides;
- actions;
- synchronization barriers;
- explicit expected outcomes;
- evidence requirements and lifecycle policy.

Workflow:

```text
Agent exploration
  -> Trace and evidence
  -> identify behavior / defect
  -> author minimal Scenario with explicit expectations
  -> initialize independent state
  -> replay repeatedly
  -> promote to regression suite
```

Exploration success does not automatically create a regression test. A candidate must run from independent initial state and verify its own postconditions. Initial stability gate: 20 consecutive runs under the same declared controlled environment. This is a basic stability gate, not proof of all-platform reliability. Preserve every run's trace when a replay differs.

## 9. Implementation order and mapping to P0-P9

This section is the accepted execution-order amendment to the existing [P0-P9 plan](./AGENT_GUI_RUNTIME_PLAN.md). It changes sequencing, not the meaning of existing P-phase IDs.

| Order | Existing phase | Focus | Exit evidence |
|---|---|---|---|
| A | P0 | Freeze Host Contract and core identity/revision semantics | every required node/property/event mapped or explicitly unsupported |
| B | P1 | Real GPUI Framework Host Renderer | complete Solid Scene rendered (`NodeHostState`, bounds, frame evidence) |
| C | P2 | Bidirectional Hermes event bridge | real host click invokes original Solid callback and produces state/Scene/frame update |
| D | P3 | Solid then Svelte conformance | same host and semantic operations work in both |
| E | P5 | Rust Agent Runtime observation/action | Rust client observes and operates real app with stage-aware receipts |
| F | P6 | CLI, session lifecycle and Test Control | composable CLI query/input/wait/assert; fixtures and dependency controls |
| G | P8 + Development Runtime | Trace, Inspection, Scenario and debugger integration | causal trace and independently replayed scenario |
| H | P7 | MCP adapter and remote Streamable HTTP | same protocol, permissions and receipts remotely |
| I | P4, P9 | Vue/React and additional target platforms | framework/platform conformance and explicit capability evidence |

**Sequencing decision:** complete the first **Solid-first, Svelte-second** Runtime vertical slice (`Button -> Input -> Dialog` UI Kit primitives + Settings/Retry Demo) before implementing Vue and React. The four-framework target remains unchanged; those adapters are not prerequisites for proving the shared Runtime. This avoids expanding the first integration/debugging surface prematurely.

MCP is added after the local protocol and CLI behavior are stable. Remote debugging is not implemented as a separate engine or transport. It uses the target-side MCP Streamable HTTP adapter over HTTPS, mapped to the same Runtime operations. SSH is excluded.

## 10. First vertical slice and acceptance

Create and use a small real GPUI **Settings / Retry / Capability Demo** (`apps/settings-solid` primary, `apps/settings-svelte` second conformance, separate from the `apps/svelte` / `apps/solid` G1–G5 benchmark apps). It combines real form controls (`input`, `checkbox`/`switch`, `button`, `list`, `dialog` overlay), an asynchronous storage/network action with retry, and Capability/Network Gateway authorization.

### Slice 1: real interaction round trip

1. Render a complete Solid Settings Scene in GPUI.
2. Query a Save button by stable ID/semantics.
3. Trigger input through the actual GPUI Host.
4. Deliver the original registered Solid listener in Hermes.
5. Verify Solid reactive state change.
6. Verify a new Scene revision.
7. Verify the corresponding actual GPUI frame.
8. Return a stage-aware receipt and correlated evidence.

### Slice 2: asynchronous persistence, network & failure

1. Load a declared default Settings Fixture.
2. Install controllable Storage and Network Dependency Providers (`D4`) alongside Capability/Gateway scope checks.
3. Click Save/Sync through GPUI Host.
4. Wait for the persistence/network event.
5. Assert persisted value, Capability audit event, and call count.
6. Repeat with an injected failure.
7. Verify error UI and retry behavior.
8. Save the resulting evidence as a candidate Scenario and replay from independent initial state.

### Initial Runtime acceptance gates

| Gate | Pass condition |
|---|---|
| Host Render | complete framework Scene is rendered by GPUI, not summary extraction |
| Input Round Trip | real host event reaches original framework listener |
| State / Scene | reactive update commits a new Scene revision |
| Frame Evidence | corresponding frame is captured or explicitly unsupported |
| Receipt Integrity | no stage is marked complete without evidence |
| Stale Reference | old generation/revision references fail explicitly |
| Test Control | fixtures, mocks and fault injection have declared scope/lifecycle |
| Trace | operation can be correlated across available stages |
| Evidence Durability | after app restart and Runtime process restart, a committed operation can be queried with its trace, invocation spans, receipts, Test Control provenance, assertions and artifact references; concurrent Runtime Process Instances do not corrupt or silently lose writes; required evidence write failure never becomes PASS |
| Scenario | independent initialization, replay and explicit assertions |
| Client Parity | Rust client, CLI and later MCP share validation and operation semantics |

Scenario promotion starts with 20 consecutive successful replays in the same controlled environment. Track Flake Rate, Failure Localization and False Success. Do not claim physical display/presentation acceptance from virtualized CI.

## 11. Explicit non-goals

- No replacement for framework-native unit/component test ecosystems.
- No third-party DevTools, CDP, Playwright, Selenium or Appium product dependency.
- No arbitrary JavaScript/Rust evaluation exposed to Agent.
- No arbitrary application-state mutation as a test shortcut.
- No separate Test Runner / Inspector / Debugger engine.
- No claim that screenshot or Scene commit alone proves full behavior.
- No all-platform implementation before the first vertical slice.
- No SSH remote-debugging path or fallback.

## 12. Repository status and implementation boundary

This document records the accepted plan only. It does not mean Host Renderer, bidirectional event bridge, Rust Development Runtime, CLI, MCP server, Test Control, Trace, Scenario or interactive Hermes debugger have been implemented.

Existing G1-G5 platform/benchmark acceptance remains separate. Existing D0 Hermes scope-debugger source/API audit and execution plan remain separate. The first implementation task is to align the P0 Host Contract with the core identity, revision and operation-receipt model, then execute the real Svelte Host render/input vertical slice. Persistent evidence identity, per-process writer ownership and DB0–DB5 phase mapping are defined in [Persistent Evidence Store Design](./PERSISTENT_EVIDENCE_STORE_DESIGN.md).
