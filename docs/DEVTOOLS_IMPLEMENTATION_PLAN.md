# Agent-Native GPUI Framework Runtime — Implementation Plan

- **Status:** Historical P0–P9 / D0–D8 / CAP0–CAP2 baseline implemented & verified (see [`docs/product/catalog.json`](./product/catalog.json) `52/52` and [`docs/EXECUTION_STATUS.md`](./EXECUTION_STATUS.md)); active follow-on integration deltas are tracked in [`DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md`](./DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md) and [`docs/product/feature-inbox.md`](./product/feature-inbox.md)
- **Architecture:** [DEVTOOLS_ARCHITECTURE.md](./DEVTOOLS_ARCHITECTURE.md)
- **Control-plane integration:** [DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md](./DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md)
- **Development Runtime design:** [DEV_RUNTIME_DESIGN.md](./DEV_RUNTIME_DESIGN.md)
- **Persistent evidence store:** [PERSISTENT_EVIDENCE_STORE_DESIGN.md](./PERSISTENT_EVIDENCE_STORE_DESIGN.md)
- **Testing and debugging workflow:** [ITERATIVE_TESTING_AND_DEBUGGING.md](./ITERATIVE_TESTING_AND_DEBUGGING.md)
- **Accepted GUI testing/debugging plan:** [GUI_TESTING_DEBUGGING_ITERATION_PLAN.md](./GUI_TESTING_DEBUGGING_ITERATION_PLAN.md)
- **Version:** 0.7
- **D0 execution plan:** [Hermes Scope Debugger Execution Plan](./D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md)
- **D0 evidence:** [Hermes Scope Debugger Feasibility Report](./D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md)
- **Goal:** Turn the existing Hermes + shared Scene + GPUI benchmark pipeline into a real four-framework GPUI host and Agent-controlled live development loop.
- **Rule:** Do not implement Agent APIs on top of a summary-only benchmark view. First complete the actual framework-to-GPUI render and event round trip.

## 1. Completion criteria

An external Agent can:
1. start or attach to a live Hermes + GPUI application;
2. observe the actual framework-generated UI, not a benchmark summary;
3. locate controls by stable semantics or actual rendered geometry;
4. interact with the live GPUI host and deliver the event to the correct framework callback in Hermes;
5. observe framework reactive updates, Scene commit and the corresponding GPUI frame;
6. freely choose the next operation based on the new result;
7. modify code using normal coding tools, rebuild/reload and continue;
8. export evidence linking operations, Scene revisions, frame IDs and app/build generations;
9. optionally promote useful behavior into an independently replayed regression scenario;
10. inspect supported framework and application state through a self-owned, typed Inspection API;
11. inspect active Hermes execution scopes only where the pinned VM proves that capability;
12. trace an operation across GPUI input, framework callback, state change, Scene commit and frame;
13. configure typed fixtures, dependency overrides, hooks and route providers without bypassing real UI actions;
14. run the same control operations through CLI, MCP and Test SDK with equivalent receipts.

No fixed test script is required for exploration. The common contract must support all four frameworks, but the first vertical slice may use existing Svelte and Solid adapters.

## 2. Existing baseline and gaps

### Existing
- Hermes VM integration with JSI mutation sink.
- Rust typed Mutation and transactional Scene.
- Shared non-DOM JS Scene graph.
- Svelte 5 custom renderer.
- SolidJS universal renderer.
- Listener closures remain in JS; Rust Scene stores listener-presence metadata.
- Native GPUI benchmark view consumes selected Scene data and renders a separate summary.
- Web/WASM GPUI path and mobile integration work.

### Missing
- Vue and React custom renderer adapters.
- Cavetto GPUI Host Renderer for the complete Scene.
- Bounded host element/property/layout contract.
- Stable public semantics and Scene-to-GPUI geometry mapping.
- Reverse GPUI-to-Hermes event bridge.
- Safe Hermes owner-thread command queue and framework commit/flush completion.
- Actual frame capture tied to Scene/frame revision.
- Rust Agent Runtime, persistent session and external control endpoint.
- CLI and MCP.
- Exploration trace and regression promotion.
- Shared Development Runtime inspection core, module registry and bounded object inspector.
- Framework Inspection Adapters and application Debug Providers.
- Hermes execution-scope debugging (feasibility not yet demonstrated).
- Typed change tracking, operation-correlated trace and stage-aware barriers.
- Shared Fixture / Mock / Hook / Route Test Control.
- Versioned Scenario IR and uniform CLI / MCP / Test SDK protocol.

### Important distinction

The JS dispatchEvent helper directly calls a JS listener and is useful only as a low-level framework callback smoke path. It does not prove that the real GPUI host received input, hit-tested the rendered Scene node or completed the GPUI-to-Hermes event round trip.

The native benchmark view is a benchmark/summary view, not the framework Host Renderer. Do not use it as evidence that a real framework UI is already rendered.

## 3. Phases and gates

### P0 — Freeze the Framework Host Contract

**Problem:** Framework adapters emit a generic Scene, but no complete contract describes which elements, properties, layout, semantics and events GPUI can render.

**Work:**
- inventory actual Scene node types, attributes, mutation operations and listener registration for Svelte/Solid;
- inspect React and Vue custom renderer requirements without implementing adapters yet;
- define host node catalog and supported properties;
- define text, container, control, image, scroll and repeated-child behavior;
- define layout/style value types and unsupported-property diagnostics;
- define semantic role/name/label/states and stable public ID rules;
- define event types and listener registration/removal lifecycle;
- define framework commit boundary and mutation batch semantics.

**Deliverables:**
- docs/FRAMEWORK_HOST_CONTRACT.md;
- versioned host element/property schema;
- adapter conformance checklist for Svelte, Vue, React and Solid.

**Gate:**
- Every required node/property/event maps unambiguously or is explicitly unsupported.
- Contract does not assume browser DOM or complete CSS compatibility.
- Same contract can be implemented by all four adapters.

### P1 — Implement Cavetto GPUI Host Renderer

**Problem:** Current native BenchView renders a separate summary, not the framework Scene.

**Work:**
- add reusable Rust Host Renderer consuming committed Scene revisions;
- map supported Scene nodes to actual GPUI elements and controls;
- preserve hierarchy, ordering, text, properties and supported styling/layout;
- attach Scene node identity to rendered GPUI elements;
- collect final layout bounds in the actual GPUI layout/prepaint path;
- invalidate/rebuild on Scene commit;
- report unsupported nodes/properties and layout states;
- keep benchmark instrumentation separate from production Host Renderer.

**Deliverables:**
- a dedicated Rust crate/module, proposed name `cavetto-gpui-host-renderer`, inside the unified Zed `v1.30.2` Cargo workspace;
- native live app renders a complete **Solid** Scene using GPUI with persistent Rust-side `NodeHostState` (focus, scroll, input epoch guard, exit-retained overlays, animation tracks, and `CustomPaint`/`Surface` nodes);
- Scene revision to GPUI geometry map.

**Gate:**
- Visible interface corresponds to the complete framework Scene.
- Text, nested containers, button, input, `virtual_list`, overlay, and scroll behavior render correctly.
- Bounds correspond to actual rendered elements and correct Scene revision.
- No benchmark-specific hardcoded field extraction exists in the Host Renderer.

### P2 — Implement the bidirectional Hermes Event Bridge

**Problem:** Existing JSI bridge sends mutations Hermes → Rust only. Listener closures remain in Hermes, and direct JS dispatch bypasses actual GPUI host input.

**Work:**
- design typed GPUI host event → Scene node → Hermes event command (Target + Bubble with pointer capture and versioned `Mutation::Event`);
- preserve listener add/remove, node disposal, and Generation-scoped teardown;
- route events from actual GPUI host elements;
- implement thread-affine Hermes command queue to prevent runtime re-entry while HBC evaluation is active, plus the TypedArray/binary side-channel for high-frequency events/streams/animations alongside JSON batches;
- define pointer, keyboard, text, focus, scroll and form event normalization;
- define framework flush/commit completion signal;
- return event delivery and Scene commit receipts;
- invoke the framework's registered listener, not a synthetic state setter.

**Deliverables:**
- Rust/C++/JS event bridge;
- event registry and queue;
- documented callback lifecycle and thread ownership.

**Gate:**
- Clicking a GPUI-rendered Solid button invokes its original Solid callback in Hermes.
- Solid reactive state changes and emits Scene mutations.
- Rust commits a new Scene revision.
- GPUI renders the updated value.
- Acceptance path does not call the direct JS `dispatchEvent` helper.

### P3 — Framework Host conformance: Solid first, Svelte second

**Problem:** Validate the shared Host contract against more than one framework before freezing the boundary.

**Work:**
- implement a real Solid application (and UI Kit conformance components) against Host Renderer;
- verify mount/update/unmount, listener lifecycle, nested layout, form controls, overlays, `virtual_list`, and list insert/move/remove;
- port the same app/interaction cases to Svelte;
- compare behavior and diagnostics without framework internals in Agent Runtime.

**Deliverables:** Solid (primary) and Svelte (second) live applications on the same GPUI Host and shared conformance evidence.

**Gate:** Same semantic observations and user actions work in both frameworks. No framework-specific code is added to Agent Runtime or GPUI Host Renderer.

### P4 — Integrate Vue and React adapters

**Problem:** The project target is four frameworks; only Svelte and Solid currently have adapters.

**Work:**
- add Vue custom renderer adapter;
- add React reconciler host-config adapter, with reconciler API version pinned and isolated;
- map framework operations to the same Host Contract;
- test mount/update/unmount, event lifecycle, keyed movement and form controls.

**Deliverables:** Vue and React adapters plus four-framework conformance report.

**Gate:** All four frameworks render through the same Rust Host Renderer. The Agent operation contract has no framework-specific branches.

### P5 — Build Agent Runtime observation and action

**Problem:** No shared external Agent control surface exists.

**Work:**
- add the in-process Rust Agent Runtime as the single control core;
- define Session, application generation, Observer / Controller / Owner lease and authorization;
- implement observe, semantic query, bounded inspection and actual-frame capture capability reporting;
- define versioned typed operations, errors, deadlines, cancellation and stage-aware receipts;
- implement typed pointer, keyboard, text, scroll and drag actions through the real GPUI host;
- expose one shared service boundary for Inspection, Change Tracking, Test Control and Scenario Engine;
- keep framework and application inspection behind typed provider/adapter interfaces.

**Deliverables:** cavetto-dev-runtime Rust library, shared Development Runtime protocol and the capability contracts specified in DEV_RUNTIME_DESIGN.md.

**Gate:** An internal Rust client can observe and operate a real framework-generated app. Read-only inspection, permissions and operation receipts have explicit semantics. Operations correlate to listener delivery, Scene revision and rendered frame. Capture is proven with real pixels or explicitly unsupported.

### P6 — CLI, session control and development loop

**Problem:** Runtime is not accessible to an external Agent and does not preserve development context across rebuilds.

**Work:**
- implement DB0–DB1 of the Runtime-owned Persistent Evidence Store: freeze Project + Target Environment identity, lifecycle, multi-process writer serialization and Session Lease/fencing contract, then deliver the Native SQLite writer/read path;
- add native in-process authenticated loopback endpoint for the shared protocol;
- implement CLI session discovery, attach, observe, inspect, action, wait, logs, Test Control and artifacts;
- implement the Test SDK as a client of the same protocol, not as an in-Hermes widget-testing framework;
- add app launch/restart/build orchestration while source editing remains in normal coding tools;
- preserve a logical Development Session across Runtime Process Instance restarts when explicitly resumed; create a new Runtime Process Instance and App Generation, and reacquire leases/control ownership;
- add deadlines, cancellation, leases and bounded outputs.

**Deliverables:** cavetto-dev CLI, Test SDK client, persistent live development session and shared Runtime queries over SQLite-backed evidence.

**Gate:** CLI and Test SDK operations use the same validation, permissions, execution semantics and receipts. The Agent can explore, operate, rebuild/restart and continue against the new generation. DB0 identity/lifecycle rules are explicit, DB1 survives concurrent Runtime Process Instances and process restart, and Operation Status is not used as a Scenario verdict.

### P7 — MCP adapter

**Problem:** MCP-capable Agents need structured tools without a separate GUI implementation.

**Work:**
- expose session, observe, query, inspect, act, wait, logs, events, Test Control, Scenario and trace operations through MCP;
- map each tool to the same Rust endpoint and versioned protocol used by CLI and Test SDK;
- use concise default output and artifact references for large content;
- enforce the same Session Lease and permissions across every entry point.

**Deliverables:** Cavetto MCP server.

**Gate:** Equivalent CLI, MCP and Test SDK requests produce equivalent authorization decisions, execution results and receipts. MCP contains no separate locator, input, session, inspection or test-control implementation.

### P8 — Exploration trace and regression promotion

**Problem:** Agent exploration must be useful for debugging and future regression without forcing exploration into a fixed sequence.

**Work:**
- append-oriented, typed trace of operations, target IDs, origin, coordinates, App Generation, state changes, Scene revisions, frame IDs, Mock/Hook activity and diagnostics, persisted through the shared SQLite evidence store; historical payloads remain immutable while retained and authorized retention is audited;
- expose Invocation as a typed Span and Execution Graph as a query projection over Operations, Spans, Trace records and explicit causal links; keep Behavior Contract as Scenario assertions;
- correlate actions with GPUI dispatch, framework flush, dependency calls, state changes, Scene commits and frame completion where evidence exists;
- define stage-aware barriers, operation receipts and failure categories;
- define the shared Scenario IR with preconditions, fixtures, dependency overrides, hooks, route setup, actions, synchronization, Outcome Groups, evidence and lifecycle;
- allow Agent to author a candidate scenario from selected trace evidence, while requiring explicit expected outcomes;
- replay using the declared lifecycle policy and independent initial state;
- integrate DB4 artifact indexing, consistent evidence export, validation and retention for trace/scenario diagnostics;
- require repeated stable runs before promotion.

**Deliverables:** SQLite-backed trace/evidence queries and export, DB4 diagnostic/artifact bundle support, Scenario IR validation, replay and promotion.

**Gate:** Exploration traces are not automatically tests. Promoted scenarios execute independently, collect independent outcome failures and verify their own postconditions. CLI, MCP and Test SDK use the same trace and Scenario semantics.

### P9 — Reuse across GPUI execution targets

**Problem:** Same Rust Agent Runtime must be usable on native, Web/WASM and mobile configurations.

**Work:**
- retain one operation model, semantic contract, Scene/Host renderer and trace format;
- reuse GPUI platform APIs wherever they already cover the capability;
- add only transport adaptation where process/network constraints require it;
- verify capture, lifecycle and DB5 persistence capability per execution target;
- keep Native SQLite baseline semantics separate from Android/iOS/Web/WASM physical storage guarantees;
- do not fork GUI input or observation logic by platform.

**Boundary clarification:** this shared P9 operation model is the Agent Runtime's own control/observation protocol. It does not require application-facing TS/JS APIs for networking, storage, devices or OS services to be unified. Those APIs follow [Host-First Platform API Design](./PLATFORM_NATIVE_API_DESIGN.md); application HTTP/HTTPS egress follows [Network Gateway Design](./NETWORK_GATEWAY_DESIGN.md).

**Deliverables:** Target capability matrix and integration report, including DB5 per-platform persistence capability evidence.

**Gate:** Same framework app, action semantics and Agent API work on each claimed supported target. Missing capabilities are explicit and evidence-backed.

## 3A. Development Runtime workstream

This workstream implements the self-owned inspection, debugging and test-control capabilities described in [DEV_RUNTIME_DESIGN.md](./DEV_RUNTIME_DESIGN.md). It extends the Rust Agent Runtime; it does not create a second GUI engine or replace P0–P9.

### D0 — Validate pinned Hermes scope-debugging feasibility

**Problem:** Module-root inspection cannot expose arbitrary active local variables. The project must prove that the exact pinned VM build and matching HBC contain usable active-frame and lexical-scope information.

**Source/API result (2026-12-03):**
- Pinned Hermes source: `d412d3bd851278712c20cca25d094e32641a0465` via expo/ibex `24cd0ae8cdd20106bed04cd3a4a2378d1dd81995`.
- Native `DebuggerAPI` provides paused frame, lexical scope and variable name/value inspection.
- Hermes CMake links `hermesapi_obj` (including DebuggerAPI sources when enabled) into the lean VM target; verify the actual lean archive symbols.
- Full lexical-scope metadata requires a dedicated `-Og -Xg3` HBC. The benchmark path remains `-O` and is unchanged.
- The GPUI crate currently compiles `hermes_shim.cc` without the debugger header macro and has no scope-capture API. The Rust bridge and C++ runtime handle are the intended integration point.

**Detailed execution plan:** [D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md](./D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md). Pinned source evidence: [D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md](./D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md).

**Work order:**
1. Build the pinned debugger-enabled Hermes bundle and stage engine/compiler into the GPUI resolver's local layout.
2. Verify the receipt, compiler identity, selected lean archive digest and debugger API symbols in that lean archive.
3. Add an opt-in `scope-debug` Cargo feature; define `HERMES_ENABLE_DEBUGGER` for the C++ shim only in that profile.
4. Compile an isolated `-Og -Xg3` probe fixture with the paired `HERMESC_PATH`; do not change `main.rs` benchmark compilation.
5. Use synchronous Hermes `DebuggerAPI::EventObserver` for the first deterministic `debugger;` pause. Capture bounded data in C++, return Continue, and read the copied snapshot from Rust only after `eval_hbc` returns.
6. Assert parameters, locals, nested block values, a captured closure value, explicit undefined, and successful post-pause execution.
7. Add async/missing-metadata cases, overhead measurements and a separate manual Linux CI workflow.

**Deliverable:** The feasibility report and repository-aligned execution plan are complete. Runtime deliverable remains pending: receipted build output, dedicated HBC fixture, C++ snapshot bridge, Rust assertions and reproducible CI artifacts.

**Gate:** Retrieve and assert local and closure variable names/values from the exact debugger-enabled pinned lean VM at a real pause; safely copy the snapshot without Rust re-entry or retained VM pause objects; resume and prove execution continues. D0 stays open until the executable proof and required measurements exist. Source inspection and planning do not pass the implementation gate.

### D1 — Inspection core and Object Inspector

**Work:**
- define a versioned DebugValue model and capability reporting;
- implement module registry, provider registry and generation-scoped object handles;
- add lazy object expansion, pagination, circular-reference handling and redaction;
- enforce depth, payload and traversal limits;
- make getters/functions non-executing by default.

**Deliverable:** Rust Inspection service and JS registration surface.

**Gate:** Register one module root and inspect supported nested objects without registering each field, serializing the whole heap or invoking application code.

### D2 — Framework Inspection Adapters

**Work:**
- implement the Svelte Inspection Adapter against the current Svelte integration;
- implement the Solid Inspection Adapter using the same protocol;
- report coverage and unsupported framework values explicitly;
- keep framework-specific logic outside the Rust Agent Runtime core.

**Deliverable:** Svelte and Solid inspection conformance evidence.

**Gate:** The same protocol can inspect supported component/reactive state in both frameworks without requiring third-party DevTools.

### D3 — Application Providers and Change Tracking

**Work:**
- add JS and Rust module-root Debug Providers;
- add provider snapshots, watch, diff and bounded history;
- distinguish runtime, UI, framework, application, route and execution state;
- apply field-level redaction and provider lifecycle rules.

**Deliverable:** Application Debug Provider contract and Change Tracking service.

**Gate:** A registered business module can be inspected and its supported changes observed. No generic application-state setter is introduced.

### D4 — Test Control

**Work:**
- define Fixture lifecycle and deterministic test data preparation;
- define typed application dependency ports for Stub, Fake, Spy and Fault Injection;
- add registered Lifecycle, Observability and Intervention Hooks;
- add the optional application Route Provider and distinct User Navigation, Deep Link and Test Entry modes;
- persist DB3a Test Control provenance, including activation intent/result and teardown;
- enforce Session Lease, intervention origin and cleanup policy.

**Deliverable:** Shared Test Control API and provider contracts, with DB3a durable intervention provenance.

**Gate:** Configure a dependency failure, trigger behavior through the real GPUI UI path and inspect its result without directly mutating Scene or business state.

### D5 — Causal Trace and Synchronization

**Work:**
- define typed trace events, sequence IDs, operation IDs, parent links and origin;
- correlate GPUI input, framework callback/flush, dependency calls, state changes, Scene revisions and frame completion;
- implement stage-aware barriers, operation receipts, timeouts, cancellation and failure categories;
- implement DB2 persistence for typed Trace, Span/Invocation, Operation/Receipt, Observation and causal-link records; use bounded memory only for transient ingestion/cache and expose loss/commit status;
- keep producer sequence/clock identity separate from transactionally assigned `store_sequence`;
- separate Operation Status, Scenario Outcome and Evidence Status; required evidence commit status is part of Scenario assertion completion, and storage failure must be inconclusive, never PASS.

**Deliverable:** Execution Trace and Synchronization services backed by DB2 of the Persistent Evidence Store.

**Gate:** Follow one real UI operation through all supported stages, query its evidence after app restart, and report missing or unsupported stages honestly. A timed-out non-idempotent action is not blindly retried; required evidence persistence failure cannot produce Scenario PASS.

### D6 — Scenario IR and independent replay

**Work:**
- define declarative Scenario IR with preconditions, Fixture, dependency overrides, Hooks, Route setup, Actions, Barriers, Outcome Groups, Evidence and Lifecycle;
- support authoring from selected Trace events;
- require expected outcomes and invariants to be added explicitly;
- support independent replay, multiple independent assertions and lifecycle-specific cleanup;
- persist DB3b Scenario runs, assertion results, independent Scenario Outcome and required Evidence Status;
- promote only repeatedly verified scenarios.

**Deliverable:** Scenario validator, runner and promotion workflow, with DB3b persisted outcome/evidence results.

**Gate:** A captured exploration can be transformed into a scenario that starts from its declared state, replays independently and reports all independent outcome failures.

### D7 — Cross-entrypoint conformance

**Work:**
- run a shared conformance suite against the CLI, MCP and Test SDK clients;
- verify the same versioned protocol, authorization model, Session Lease and operation receipt semantics;
- compare normalized runtime effects and evidence for equivalent logical requests;
- support interactive test execution and failure pause without changing the execution engine;
- verify structured SDK-to-Scenario conversion and report partial/unsupported conversions.

**Deliverable:** Cross-entrypoint conformance suite and capability-equivalence report.

**Gate:** Identical logical operations produce equivalent validation, permission decisions, runtime effects, evidence and receipts regardless of entry point.

### D8 — Complete Scope Debugger where D0 permits

**Work:**
- implement the project-owned Hermes frame/scope API only for proven VM capabilities;
- cover call stack, lexical scopes, locals, closures and supported async states;
- report optimized-out, out-of-scope and not-captured values distinctly;
- measure pause/resume stability, performance and build-size cost;
- document VM/version constraints.

**Deliverable:** Hermes Scope Debugger and capability matrix, or a documented bounded capability if D0 finds a hard limitation.

**Gate:** Every displayed variable value is backed by a real paused frame and valid scope. Unsupported values are reported honestly; no false claim of complete local-variable visibility.

### Workstream dependency rules

- D0 can run alongside P0–P2 and is an early feasibility gate.
- D1 and D3 can begin with module/provider inspection before local-scope debugging exists.
- D2 starts with Svelte and Solid; Vue and React follow P4.
- D4 and D5 require the real GPUI input/event path for end-to-end UI claims.
- DB0–DB1 are owned by P6; DB2 by D5; DB3a by D4; DB3b by D6; DB4 integrates through P8; DB5 is owned by P9.
- SQLite writer ownership is per Runtime Process Instance; SQLite serializes concurrent write transactions across processes sharing one local Project + Target Environment store.
- D6 and D7 depend on stable operation, provenance, barrier and receipt semantics.
- P8 and D6 must share one Trace format and one Scenario IR; do not create parallel recording systems.
- D8 is strictly gated by D0 evidence.

### 3B. Remote Debugging workstream

The goal is to let an external Agent debug a live GPUI application running on another machine, while reusing the same Rust Development Runtime protocol and Session Lease. This workstream does not introduce a second debugger server or change the P0–P9 Host Renderer architecture.

Detailed design and acceptance gates: [REMOTE_DEBUGGING_DESIGN.md](./REMOTE_DEBUGGING_DESIGN.md).

| Phase | Work | Gate |
|---|---|---|
| RD0 | Complete D0 synchronous Hermes scope proof | Exact pinned debugger-enabled lean VM and matching HBC retrieve real local/closure values and resume safely |
| RD1 | Implement interactive local pause controller with AsyncDebuggerAPI | Local controller can pause, receive a paused event, inspect stack/scopes, step and continue without Rust re-entry or deadlock |
| RD2 | Add typed remote-debug protocol operations, roles, pause IDs, leases and Trace provenance to the existing local endpoint | CLI client can debug a live VM; stale/unauthorized commands are rejected |
| RD3 | Expose the same Development Runtime operations through a target-side MCP Streamable HTTP endpoint with HTTPS/authentication and explicit permission mapping | Agent MCP client controls a target on another host; only the authenticated MCP endpoint is network-reachable while internal Runtime/VM endpoints remain local |
| RD4 | Harden disconnect, reconnect, app-generation and multi-observer behavior | Lost transport cannot leave the VM paused indefinitely; stale commands cannot affect a new generation |
| RD5 | Add source breakpoints, source mapping and bounded paused object expansion | Breakpoints bind to exact bundle identity; unsupported source mapping and object inspection are explicit |

**Dependency rules:** D0 proves synchronous frame/scope capture; RD1 separately proves an interactive paused session. RD1 must be tested locally before any remote transport work. RD2 reuses the existing P6 endpoint and Session Lease rather than creating a debugger-only server. RD3 exposes the same operations through MCP Streamable HTTP as the remote Agent-facing transport. Full UI-interaction debugging still requires P1/P2 real Host Renderer and reverse GPUI event path; Hermes scope debugging can be developed before those gates, but must not claim full UI E2E tracing until they pass.

## 4. First vertical slice

The first vertical slice is not a GPUI-native test button and not a Scene JSON smoke test.

1. Run the existing **Solid** application inside Hermes.
2. Render its complete shared Scene through the new Cavetto GPUI Host Renderer (with Rust `NodeHostState`).
3. Display actual nested content and interactive controls in the GPUI window.
4. Agent Runtime observes the real rendered Scene and bounds.
5. A click reaches the GPUI host element.
6. Host event bridge routes to the original Solid callback in Hermes.
7. Solid updates reactive state and emits mutations.
8. Rust commits the next Scene revision.
9. GPUI renders the updated interface.
10. Runtime returns updated semantics and actual frame evidence.
11. Repeat the same contract with **Svelte** before declaring the Host framework-neutral.

Minimum UI coverage: nested container/text, button/counter, text input (with controlled revision guard), overlay/exit retention, `virtual_list`, scrollable list with insert/move/remove, mount/unmount and listener cleanup.

## 5. Critical path

~~~text
P0 Host Contract
      |
      v
P1 GPUI Host Renderer
      |
      +------------------------+
      |                        |
      v                        v
P2 Hermes Event Bridge    Geometry / Semantics
      |                        |
      +------------+-----------+
                   |
                   v
          P3 Svelte + Solid proof
                   |
                   v
          P4 Vue + React adapters
                   |
                   v
          P5 Agent Runtime
                   |
                   v
          P6 CLI + Session
                   |
                   v
          P7 MCP
                   |
                   v
          P8 Trace / Regression
                   |
                   v
          P9 Other GPUI targets
~~~

Frame capture investigation runs alongside P1/P5 because it depends on the actual GPUI renderer/backend. Do not let screenshot capture assumptions block the semantic/action design without evidence.

## 6. Risks

| Risk | Impact | Required response |
|---|---|---|
| Host element/property scope | Browser-like surface area could explode | Bounded host catalog; explicit unsupported properties |
| GPUI Element composition | Dynamic Scene may not map cleanly to Element APIs | Prototype recursive Host Renderer and measure update behavior |
| Hermes re-entry | Event callback can collide with active HBC evaluation | Owner-thread queue and safe drain point |
| Framework event differences | Callback conventions differ | Normalize at adapter boundary; preserve framework semantics |
| Scene revision vs frame | Stale bounds can target wrong node | Tie geometry to Scene revision and frame generation |
| Text/IME | Text insertion differs from key shortcuts | Dedicated GPUI text input route and explicit IME coverage |
| Capture | Actual pixels may not be exposed uniformly | Prove real capture; report capability honestly |
| Long-lived session | Rebuild may invalidate VM/window handles | Session identity plus app-generation transition |
| Endpoint exposure | GUI control is powerful | Dev-only, loopback, random token, bounded requests |

## 7. Acceptance status

| Gate | Status |
|---|---|
| P0 Host Contract | Not started |
| P1 Cavetto GPUI Host Renderer | Not started |
| P2 Hermes Event Bridge | Not started |
| P3 Svelte + Solid conformance | Not started |
| P4 Vue + React adapters | Not started |
| P5 Agent Runtime | Not started |
| P6 CLI/session/development loop | Not started |
| P7 MCP | Not started |
| P8 Trace/regression | Not started |
| P9 Other GPUI targets | Not started |

Existing benchmark success does not automatically pass any of these gates.

### Development Runtime acceptance status

| Gate | Status |
|---|---|
| D0 Hermes scope-debugging feasibility | Source/API audit and execution plan complete; executable proof pending |
| D1 Inspection core / Object Inspector | Not started |
| D2 Svelte + Solid Inspection Adapters | Not started |
| D3 Application Providers / Change Tracking | Not started |
| D4 Fixture / Mock / Hook / Route Test Control | Not started |
| D5 Causal Trace / Synchronization | Not started |
| D6 Scenario IR / independent replay | Not started |
| D7 Shared CLI / MCP / Test SDK protocol | Not started |
| D8 Hermes Scope Debugger | Not started; gated by D0 |

Design documentation does not pass an implementation gate. Every status changes only after the corresponding acceptance evidence exists.


## 4. Accepted testing/debugging execution-order amendment

The detailed product model, Runtime contract, test layers, assertion evidence, Host input semantics, Test Control, Trace, Scenario and first vertical-slice acceptance are defined in [GUI_TESTING_DEBUGGING_ITERATION_PLAN.md](./GUI_TESTING_DEBUGGING_ITERATION_PLAN.md).

That document is the accepted sequencing amendment to P0-P9. Preserve the existing P-phase IDs and deliverables, and execute via **Debug & CLI Self-Hosting First (spine-first incremental vertical delivery)** in this order:

`Phase 0 Bootstrap: Workspace (root Cargo + Zed v1.30.2) + P0 + D0 (Hermes Scope Debugger proof) -> Phase 1 Minimal Host Spine: P1 + P2 (Solid minimal round-trip with NodeHostState & Dual JSI) -> Phase 2 CLI & Debug Self-Hosting Spine: P5 (Agent Runtime) + P6 (CLI `cavetto-dev`, Session/Lease, DB0/DB1/DB4a) + D1–D5 + D8/RD0–RD1 (Scope Debugger) + P7 (local stdio MCP) -> Phase 3 Dogfooded Expansion (using live CLI + Debugger to iterate): P3 (Solid + Svelte conformance & D2 Svelte Adapter) -> P8 / D6–D7 / RD2–RD5 (Scenario IR, Test SDK, DB2–DB4b, Streamable HTTP) -> UIK U0–U6 (Full 50+ shadcn components for Solid & Svelte) -> CAP0–CAP2 (Capability Registry, Dynamic Permissions, Network Gateway, Linux Native Capabilities) -> P4 (Vue + React) & UIK U7–U8 -> P9 (Win/macOS/Web/iOS + Android gpui_android on v1.30.2)`.

In particular:
- **Debug + CLI Self-Hosting Priority Rule:** Build and verify `cavetto-dev` CLI observation/control, hierarchical session leases (`observer < controller < owner`), causal trace (`D5`), `D1–D4` inspection/Test Control, `D0/D8` Hermes scope debugging, and local SQLite persistence (`DB0/DB1/DB4a`) immediately on top of the minimal `P1 + P2` Solid vertical slice — **before** full `P3` Svelte parity, the 50+ `UIK` components, `CAP0–CAP2`, or `P4` Vue/React. Every subsequent phase uses the live `cavetto-dev` CLI, debugger, and trace commands to inspect bounds, trigger real GPUI actions, debug Hermes scopes, and iterate rapidly.
- **Linux-first full-stack finish line:** On Linux (Xvfb + Mesa software rendering), deliver the complete stack through `UIK U0–U6`, `CAP0–CAP2`, `P4`, and `UIK U7–U8` using a single unified **Settings / Retry / Capability Demo** (`apps/settings-solid` primary, `apps/settings-svelte` second, plus Vue/React parity in `P4`) while keeping `apps/svelte`/`apps/solid` intact for `G1–G5` benchmarks.
- **Intermediate Scene & Node State Architecture (`P1–P3` / `U2`):** `cavetto-gpui-host-renderer` maintains persistent Rust `NodeHostState` keyed by `Scene NodeId` (`FocusHandle`, `ScrollHandle`, cursor/selection + input-epoch anti-bounce guard, active `AnimationTrack`s, closing overlay exit snapshots, and native `Surface` bindings), alongside extended `FRAMEWORK_HOST_CONTRACT.md` primitives (`virtual_list`, semantic `overlay_scope`/`anchor_ref`, typed `StyleRecipe`/tokens + interaction states, `AnimationTrack`, `custom_paint`/`surface`), Target+Bubble event dispatch with pointer capture, and the Dual JSI channel (JSON mutation batches for `G1–G5` parity + TypedArray/binary side-channel for high-frequency events/streams/animations).
- **UI Kit Scope (`UIK U0–U8`):** `U0` pins an immutable `shadcn-ui/ui` commit SHA + per-component metadata/hashes without mirroring the full upstream repo; `U0–U6` covers all 50+ components in `COMPONENT_CATALOG.md` (including Chart, Calendar/Date Picker, Data Table via `virtual_list`, Navigation Menu, and Form) on Solid and Svelte, with `U7–U8` completing Vue/React parity and registry conformance after `P4`.
- **P7 vs RD3 separation:** `P7` covers local MCP (`stdio` / loopback adapter); `RD3` covers remote MCP `Streamable HTTP over HTTPS` (verifiable on single-host Linux via loopback self-signed TLS + test Bearer token + Origin validation).
- **Unified Permission & Lease rules + Generation Isolation:** Development Runtime external control uses one hierarchical lease (`observer < controller < owner`), cleanly separated from SQLite multi-process `fencing_token`. Local dev launches issue a usable `owner`/`controller` token; remote endpoints default to `observer`. Hot reload increments `App Generation` while keeping the logical `Session` and active `controller` lease, and **recreates a fresh Hermes VM per `App Generation`** so stale listeners, timers, overlays, hardware handles, and `pause_id`s are dropped automatically.
- **Cross-platform kernel rule (`P9`):** Keep `cavetto-gpui-host-renderer`, `cavetto-dev-runtime`, and `Capability/Gateway` cores platform-independent behind narrow `Transport`, `EvidenceStore`, `FrameCapture`, and `CapabilityBackend` traits. Never write compatibility shims for legacy Android `gpui-pre 0.3.6`; Android cross-platform coverage ports `crates/cavetto-gpui-android-backend` to Zed `v1.30.2`.

## 5. Runtime Evidence Event Catalog dependency amendment

The normative record model and schemas are defined in [Runtime Evidence Event Catalog](./RUNTIME_EVIDENCE_EVENT_CATALOG.md) and `schemas/evidence/0.1/`. D4, D5, D6, P8, and CAP0–CAP2 MUST consume that shared contract; they must not introduce independent event, Span, Mock-call or Trace formats.

- **D4 Test Control:** emits typed intervention lifecycle Events, Fixture setup/cleanup Spans, Hook invocation Spans, Fault trigger Events and Dependency Call Spans using the common Envelope and Execution Context (`fault_profile` + `route_test_entry` + `debugger_edit`).
- **D5 Trace / Span / Operation receipts:** owns the common Execution Context propagation, Span lifecycle, causal links, Operation Span and stage evidence. The Store's `spans` table is a projection of lifecycle records.
- **D6 Scenario:** consumes the same records and declares required evidence. Scenario Outcome and Evidence Status remain separate; PASS requires all required evidence committed.
- **P8:** adds trace/scenario query, replay/promotion, retention and DB4b diagnostic bundle/export capability. It does not create a second Trace or Scenario evidence store.
- **CAP0–CAP2 (Capability Registry, Dynamic Permissions, Network Gateway, Linux Host Capabilities):**
  - **CAP0:** Build the Rust `Capability Registry`, permission state machine (`not_requested` / `prompt_required` / `granted` / `denied` / `revoked` / `unsupported`), persistent grant store, async non-blocking GPUI authorization prompt / Test Control policy, OS permission-revocation sync, unified `AppLifecyclePhase` handle cleanup, and `capability.permission.evaluated` audit logging.
  - **CAP1:** Implement the [Cavetto Network Gateway](./NETWORK_GATEWAY_DESIGN.md) (`reqwest` native client, default-deny URL scopes locked by host/store, per-redirect re-authorization, loopback/private-network SSRF isolation, bounded streaming/cancellation, and `network.gateway.request` audit events).
  - **CAP2:** Bind Host-First native capabilities from [Platform Capability Inventory](./PLATFORM_CAPABILITY_INVENTORY.md) on Linux (app/file storage, XDG Desktop Portal pickers, secure credentials, clipboard, notifications, OS/env health, plus real OS probes for `V4L2`/`PipeWire`/`cpal`, `BlueZ D-Bus`, `GeoClue2 D-Bus`, `sysfs`/`iio`), while honestly reporting `unsupported` when hardware/services are absent (never fabricating fake hardware readings outside explicit `D4` Test Control injection).

### 5.1 Artifact sequencing amendment

Split DB4 into:

- **DB4a in P6, before D5/D6 depend on Artifact references:** content-addressed write, hash verification, metadata registration and bounded read/reference validation.
- **DB4b in P8:** consistent database snapshot, diagnostic bundle, manifest, bundle validation and retention orchestration.

This is a sequencing clarification, not a claim that either capability is implemented. Existing P-phase IDs and gates remain unchanged; the relevant deliverables gain this prerequisite relationship.

### 5.2 Evidence implementation gates

Schema/document validation does not pass D4/D5/D6, P6/P8, or CAP0–CAP2. Acceptance requires executable conformance tests for Span terminal uniqueness/recovery, async context isolation, Test Control provenance, bounded payload safety, persistence failure handling, Scenario PASS evidence integrity, and default-deny Capability/Gateway enforcement (plus honest `unsupported` probing).

## 6. Post-P9 platform expansion: TV targets (candidate)

The P0–P9 plan remains unchanged. P9 continues to cover the existing desktop, Web, iOS and Android execution-target integration, including the official-shaped Android backend convergence. The following TV work is a separate post-P9 candidate and does not modify current six-platform benchmark acceptance or support claims.

- **Android TV / Google TV:** start with a remote-only feasibility slice, then productize against the official gpui_android backend on Zed v1.30.2. Do not extend the legacy gpui-pre 0.3.6 backend for production TV support.
- **Apple TV / tvOS:** reuse eligible iOS UIKit/Metal foundations, but add a distinct tvOS target/platform dispatch and prove how UIKit Focus Engine interacts with GPUI controls drawn inside a Metal-backed view before implementing the full backend.
- **Shared prerequisite:** define Host-level focus navigation and focused-state semantics on top of persistent NodeHostState/FocusHandle. Keep Android KeyEvent/D-pad and tvOS remote/Focus Engine behavior in their native adapters; do not flatten them into a new public JS/TS universal remote API.

The candidate execution sequence is TV0 feasibility and toolchain audit → TV1 focus/input contract → TV2 Android TV → TV3 tvOS → TV4 target-specific packaging and physical-device acceptance. Detailed scope, risks, source references and gates are in [TV_PLATFORM_SUPPORT_PLAN.md](./TV_PLATFORM_SUPPORT_PLAN.md).

This roadmap entry is planning only. It does not create new P-phase IDs, pass P9, change the current target matrix, or claim Android TV/tvOS support. Promote the work into the product catalog only after the Feature Inbox promotion criteria are met.
