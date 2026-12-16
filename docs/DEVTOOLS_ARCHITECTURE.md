# Agent-Native GPUI Framework Runtime — Architecture

- **Status:** Accepted top-level architecture; implementation and verification status are tracked in docs/product/catalog.json
- **Version:** 0.6
- **Authority:** Canonical architecture for Cavetto Runtime and Agent-driven GUI development; GPUI is the current UI backend.
- **Scope:** SpiderMonkey-hosted Solid 2.0 UI rendered and interacted with through GPUI（SM7 已把现行实现与 CI 收敛到 SpiderMonkey；本文涉及 Hermes/HBC/JSI 的段落仅作历史实现说明，现行契约见 [SpiderMonkey Runtime Design](SPIDERMONKEY_RUNTIME_DESIGN.md)）
- **Persistent evidence:** [Persistent Evidence Store Design](./PERSISTENT_EVIDENCE_STORE_DESIGN.md)
- **Recording/Replay:** [Deterministic Recording & Time-Travel Debugging](./DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md)
- **Coverage:** [Test Coverage & Generative Testing](./TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md)
- **Platform API boundary:** [Host-First Platform API Design](./PLATFORM_NATIVE_API_DESIGN.md)

## 1. Product goal

Build one Rust-native runtime in which Solid 2.0 applications execute in Hermes, emit a shared framework-neutral Scene, and are rendered as real interactive GPUI interfaces.

An external Agent uses CLI/MCP to work with that live application. It can observe the interface, choose operations dynamically, interact with controls, inspect results and diagnostics, edit source code using its normal coding tools, rebuild/reload and continue. It is not required to predefine a fixed test sequence.

The product is a live development and exploration environment, not a replacement for framework test systems. Repeatable scenarios are created only after useful behavior has been discovered and verified.

## 2. Correct system boundary

There is one authoritative UI execution path for the active Host and one shared Scene (Rust/GPUI today). Do not build duplicate product GUI drivers or Agent APIs. Third-party tools and justified optional integrations are permitted for diagnosis and development; native Dev-CLI acceptance remains independent.

GPUI owns the current toolkit execution path: window lifecycle, layout, hit testing, focus, input dispatch and rendering. Cavetto owns the semantic Scene, Runtime services and the integration into GPUI. Actual platform services follow the Platform Integration and Capability contracts. The [UI Backend Architecture](UI_BACKEND_ARCHITECTURE.md) reserves a future choice of implementation without duplicating ownership; it does not authorize another backend or a new control path.

Framework adapters translate framework renderer operations into the same Scene model. The Cavetto GPUI Host Renderer turns that Scene into actual GPUI elements and maps user input back to the correct framework event callback in Hermes.

~~~text
External Agent / Human
       |
     CLI / MCP
       |
 Rust Agent Runtime
       |
 +-----+-------------------+
 |                         |
Observe                   Act
 |                         |
Scene semantics       GPUI input events
GPUI layout bounds    hit-test actual host UI
actual frame pixels         |
 |                    Scene node target
 |                         |
 |                 Hermes Event Bridge
 |                         |
 |              framework-owned callback
 |                         |
 |              Solid 2.0
 |                         |
 +------ Scene mutations <-+
             |
        Shared Scene
             |
  Cavetto GPUI Host Renderer
             |
    GPUI layout / paint / frame
             |
       Real GPUI window
~~~

The Agent Runtime is not an LLM or planner. It is a deterministic Rust capability surface. The Agent decides what to inspect or do next.

### 2.1 Runtime and evidence identity

Use distinct identities for Project (source project/worktree), Target Environment (platform/device/browser execution context), Runtime Process Instance (one Runtime process lifetime), App Generation (one loaded app build/incarnation) and Development Session (a logical activity that may span app generations and explicitly resumed process lifetimes). Full application reload changes App Generation; a verified module refresh may instead advance Code/Module Revision within the same Generation according to the Application Update contract; a full Runtime process restart creates a new Runtime Process Instance and a new App Generation. Resuming a Session restores history, not old control leases or process-bound handles.

Separate the two locking layers cleanly:
- **Process-level SQLite fencing (`fencing_token`):** serializes competing Runtime Process Instances accessing the same local `Project + Target Environment` Evidence Store.
- **Client-level Session Control Lease (`Observer < Controller < Owner`):** arbitrates external clients (CLI, MCP, Test SDK) attaching to the live Runtime. `Controller` is the single exclusive control role covering UI actions, Test Control, and Hermes Debug control (no competing `Debug Controller` lock). On full application reload (same process, new `App Generation`), the logical Session and active `Controller` lease persist while old `pause_id`s, object handles, and UI element references become stale.

The Persistent Evidence Store is scoped by Project + Target Environment and survives Runtime Process Instance and App Generation changes. Each Runtime Process Instance owns a dedicated writer thread/queue; SQLite serializes write transactions when multiple Runtime Process Instances access the same local database. This does not require a separate Store daemon. Remote clients continue to use the shared Runtime protocol and never open the database file.

### 2.2 Platform API & Capability Authorization boundary

GPUI owns the UI-level platform abstraction required for windows, layout, focus, input and rendering. Application-facing TS/JS calls to OS, device, storage, browser-host, and network services pass through one **Rust Capability Registry & Dynamic Permission Framework** while preserving **Host-First native semantics**:

- Every exposed host capability registers in the Rust `Capability Registry` with explicit target support (`supported` vs `unsupported`), scope schema, and host backend.
- The **Dynamic Permission Engine** enforces default-deny admission, a persistent grant store, dynamic GPUI authorization prompts (or explicit Test Control operator policies), and Evidence Catalog audit logging (`capability.permission.evaluated`).
- Native platform signatures, errors, lifecycle, and OS/browser authorization boundaries (macOS TCC, Android runtime permissions, browser CORS/CSP) remain authentic and are never flattened or bypassed by an internal Capability grant. See [Host-First Platform API & Capability Authorization Design](./PLATFORM_NATIVE_API_DESIGN.md).
- Application HTTP/HTTPS egress passes through the [Cavetto Network Gateway](./NETWORK_GATEWAY_DESIGN.md) registered as a first-class capability in the `Capability Registry` (native `reqwest` vs browser `Fetch`, default-deny URL scopes, redirect re-authorization, loopback/private-network isolation).
- Existing Debug Providers, Framework Inspection Adapters, and Test Control dependency providers remain bounded inspection/testing extension points separate from OS hardware capability providers.


## 3. Solid 2.0 execution model

Solid 2.0 executes in Hermes and retains its native reactive and lifecycle semantics. The shared Scene contract does not require additional framework implementations.

Each framework adapter implements the same host contract:
- create and destroy host nodes;
- insert, move and remove nodes;
- update text and attributes/properties;
- register and unregister event listeners;
- preserve framework lifecycle and commit behavior;
- emit mutations into the shared Scene.

Solid 2.0 is the sole supported application UI framework. Deprecated Svelte, Vue and React Feature records are historical decisions, not implementation requirements. Keep the common Scene and Host contract independent of unnecessary framework internals without restoring deprecated adapters or compatibility aliases.

The shared Scene is not a DOM. Do not import browser DOM behavior wholesale. Define bounded typed Host semantics and expose only what the selected implementation actually supports (GPUI today), with explicit capability diagnostics.

## 4. Cavetto GPUI Host Renderer

The current native benchmark view reads selected Scene fields and constructs a separate GPUI summary. It does not render the framework Scene as the actual UI. This is the first major implementation gap.

The Framework Host Renderer is a Rust component that consumes a committed Scene revision and constructs the corresponding GPUI element tree.

Responsibilities:
1. Map supported Scene node kinds to GPUI host elements.
2. Map text nodes to GPUI text content.
3. Map supported attributes/properties to GPUI styling, layout and control properties.
4. Preserve Scene parent/child ordering.
5. Attach stable Scene node identity to each rendered host element.
6. Register GPUI event handlers that report the corresponding Scene node and normalized input event.
7. Publish final layout bounds from the real GPUI layout/prepaint lifecycle.
8. Invalidate/rebuild when a new Scene revision is committed.
9. Report unsupported elements/properties explicitly rather than pretending browser compatibility.

### 4.1 Bounded host element contract

Do not recreate the entire HTML/CSS platform. Define a bounded GPUI host catalog and documented property model.

Initial catalog:
- container / stack / row / column;
- text;
- button;
- text input / multiline input;
- checkbox / switch;
- image;
- scroll container;
- list / repeated children;
- spacer / divider.

Initial layout and visual properties should cover size constraints, padding, gap, alignment, direction, flex behavior, clipping, background, border, radius, typography, color and visibility.

Exact names and accepted value types belong in a versioned Host Contract. Unknown properties must produce a diagnostic or be explicitly retained as inert metadata; they must not silently appear to work.

### 4.2 Node identity and layout mapping

Every Scene node has an internal numeric ID for mutation bookkeeping. Agent-facing selectors use stable public IDs or semantic queries, not ephemeral numeric IDs.

During real GPUI layout/prepaint, the Host Renderer records:
- Scene revision;
- Scene node ID and stable public ID;
- window ID;
- final bounds in window-logical coordinates;
- visibility, clipping and offscreen status;
- frame ID when available.

Geometry must correspond to the exact Scene revision being observed. If a node is virtualized, clipped, removed or has no layout result, report that state; do not fabricate bounds.

### 4.3 Semantic projection

The Agent Runtime exposes a normalized semantic projection derived from the shared Scene plus actual GPUI host state.

Fields may include public ID, role, name/label, text/value, enabled/visible/focused/selected/checked/expanded states, parent/child relationships, actual layout bounds and supported actions.

This is not an independent widget tree. It is a read model over Scene nodes and GPUI committed host/layout state. Use GPUI accessibility metadata where available and explicit host semantics for nodes not represented by platform accessibility APIs.

## 5. Bidirectional Hermes Event Bridge

The current bridge is primarily one-way: Hermes emits mutation batches through cavettoEmit, Rust applies them to Scene, and listener functions remain inside Hermes. Agent interaction requires a deliberate reverse path.

### 5.1 Event path

~~~text
Agent requests click / pointer / key / text action
  -> Agent Runtime resolves current Scene node and bounds
  -> GPUI host receives normal GPUI input event
  -> GPUI hit testing / focus / propagation identifies host element
  -> Host Renderer maps host element to Scene node ID
  -> Event Bridge queues a typed event for Hermes
  -> Hermes invokes the registered framework listener
  -> framework reactive/rendering work runs
  -> framework adapter emits Scene mutations
  -> Rust commits the new Scene revision
  -> GPUI invalidates and renders the new frame
  -> Agent observes resulting state and evidence
~~~

The framework listener is called because the real GPUI host element received the input, not because an Agent tool directly called a JS listener by ID.

### 5.2 Listener registry

JS keeps listener closures and framework-specific callback behavior. Rust stores only information needed to identify a Scene node and event route.

The bridge must support listener add/remove and node removal without stale callbacks. The current setListener registry is a starting point, not the final event contract.

Initial event coverage: pointer click/down/up/move/enter/leave, keyboard focus/key events, text input, scroll and basic form changes. Framework-specific event normalization belongs in the adapter; GPUI input remains the source of interaction.

### 5.3 Hermes re-entry and scheduling

Do not re-enter a mutably borrowed Hermes runtime while eval_hbc or another JSI call is on the stack.

Use a thread-affine command queue:
1. GPUI event handler enqueues a typed Hermes event command.
2. The GPUI callback returns without mutably borrowing Hermes.
3. A safe runtime scheduling point drains queued commands on the Hermes owner thread.
4. Hermes invokes the framework callback and emits Scene mutations.
5. Rust commits mutations and schedules a GPUI refresh.
6. The runtime publishes completion/revision events.

If GPUI and Hermes owner threads differ on a target, the queue crosses that boundary without changing the event contract. Thread ownership must be explicit and tested.

### 5.4 Framework flush and completion

An input operation is not complete merely because the GPUI event was dispatched or the JS callback returned. Completion requires a defined framework commit boundary, Scene revision update and (for visual assertions) a corresponding GPUI frame.

Each operation receipt distinguishes:
- accepted by Agent Runtime;
- dispatched to GPUI;
- delivered to framework listener;
- framework flush completed;
- Scene revision committed;
- GPUI frame rendered/captured.

A missing stage is reported as pending, unsupported or failed, never inferred.

## 6. Agent Runtime

A Rust library integrated into the same process as the GPUI app. It owns the stable control model over the live Framework Host Renderer.

Core services:
- Session, application generation and controller lease;
- Observe, semantic query, locator and geometry lookup;
- Input/action orchestration through the real GPUI host;
- Development inspection of framework, application and execution state;
- Stage-aware synchronization, operation receipts and diagnostics;
- Typed Test Control for fixtures, dependency overrides, hooks and route providers;
- Change tracking, causal trace and artifact recording;
- Persistent Evidence Store for typed records, operation history, assertions and artifact metadata;
- Scenario authoring, validation, replay and promotion.

The Development Runtime services are part of this same Rust control boundary, not a second runtime. Their detailed data model, safety rules and acceptance gates are defined in [DEV_RUNTIME_DESIGN.md](./DEV_RUNTIME_DESIGN.md).

The authorized Development Session exposes target-application JavaScript evaluation and live diagnostic mutation as specified in [DEV_RUNTIME_DESIGN.md](DEV_RUNTIME_DESIGN.md) and [LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md](LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md). Raw native pointers, arbitrary Rust closures and OS shell access are not part of this permission.

## 7. Dynamic Agent interaction

The Agent may interleave observation and action in any order:

~~~text
observe -> inspect -> click -> observe -> inspect logs
   -> edit code -> build/reload -> observe new generation
   -> try another path -> compare -> preserve evidence
~~~

The runtime provides bounded atomic operations. It does not dictate a workflow, require a test script before interaction or assume all behavior is expressible as a fixed sequence.

Initial operation families:
- session list / attach / status;
- UI observe / query / inspect;
- UI act / wait;
- runtime logs / events;
- trace export;
- artifact retrieval.

MCP is a thin adapter over the same Rust operations. CLI remains independently usable.

## 8. CLI, MCP, Test SDK and process boundary

GUI control implementation is in Rust and shared. CLI, MCP and Test SDK are entry points over the same versioned operation protocol, not separate GUI or testing engines.

Native first slice:
- Agent Runtime is registered inside the target GPUI process within a unified Cargo workspace pinned to Zed `v1.30.2`.
- A loopback-only authenticated endpoint exposes bounded typed requests; on local development launch, the host prints/issues a session-scoped `Owner`/`Controller` token for CLI/Test SDK ergonomic development, while remote network access enforces default-`Observer` authorization.
- CLI connects to that endpoint for interactive operation and scripting.
- MCP supports local `stdio` subprocess transport and remote `Streamable HTTP over HTTPS` (`RD3`) mapping tools to the same protocol operations.
- Test SDK is an external client of the same protocol (Rust core client + thin TS/Node client); it is not an in-Hermes widget/component testing framework.
- All entry points share validation, permissions, Session Lease, execution semantics, and operation receipts.

### Remote Agent access

Remote debugging and remote UI control use the same versioned Rust Runtime protocol; they do not introduce a second debugger server. The first remote topology is a target-side MCP adapter exposed through MCP Streamable HTTP over HTTPS. It maps remote tool calls to the same Rust Runtime operations, while the internal app Runtime endpoint remains loopback-only when a process boundary is used. The MCP adapter applies authentication, target/app-generation authorization, `Observer < Controller < Owner` permissions, and the existing Session Lease. Do not expose a raw Hermes debugger port or duplicate GUI/debugger logic in MCP. See [REMOTE_DEBUGGING_DESIGN.md](./REMOTE_DEBUGGING_DESIGN.md).

Cross-platform expansion (`P9`) keeps the `cavetto-gpui-host-renderer`, `cavetto-dev-runtime`, and `Capability/Gateway` cores platform-independent on Zed `v1.30.2` behind narrow `Transport`, `EvidenceStore`, `FrameCapture`, and platform `CapabilityBackend` interfaces. Web/WASM adapts transport and OPFS persistence without forking UI semantics; Android transitions to an official-shaped `crates/cavetto-gpui-android-backend` aligned with `v1.30.2` rather than maintaining dual `gpui-pre 0.3.6` compatibility shims.

## 9. Observation, evidence and revisions

An observation correlates session ID, app generation, window ID, Scene revision, GPUI frame ID/render generation, semantic tree or targeted query, layout geometry, actual rendered image artifact where supported, focus, recent events, diagnostics and capabilities.

Semantic tree, geometry and screenshot are distinct data. A Scene reconstruction is not an actual frame capture.

All actions and observations use monotonic event sequence numbers. Stale locator/geometry references are rejected or refreshed after Scene revision changes.

## 10. Exploration trace and regression promotion

Keep three artifacts separate:

1. Live session: the current mutable application and Agent exploration context.
2. Exploration trace: append-oriented evidence of operations, revisions, app generations, events, logs and image artifacts. While retained, historical payloads and provenance are immutable. Retention is a separate authorized and audited process; removed evidence must not remain referenced as though it were available. It records what happened, not an authoritative test script. The Runtime persists structured evidence in its local SQLite store; memory buffers are not the historical source of truth.
3. Regression scenario: a deliberately reduced, independently replayed behavior with setup, typed actions, observable postconditions and deadlines.

~~~text
dynamic exploration
  -> trace/evidence
  -> Agent identifies meaningful behavior
  -> candidate minimal scenario
  -> replay in reset/fresh state
  -> repeated stable verification
  -> qualified regression scenario
~~~

A one-off successful Agent operation is not a stable regression. Exploration order remains unconstrained.

## 11. Security

- Development runtime is opt-in and disabled in production builds by default.
- Local endpoint binds only to loopback and requires a random per-session token.
- Operations have deadlines, cancellation and bounded payloads.
- Authorized Controllers may evaluate JavaScript and edit the selected live target in explicitly enabled development sessions; no raw native invocation, OS shell/filesystem access or production exposure is implied.
- Traces redact configured secrets and avoid capturing unrelated desktop content.

## 12. Non-goals

- Replacing Solid's own unit/component testing tools or restoring deprecated framework adapters.
- A Flutter-style widget/component test framework.
- Mandatory external-tool reliance that merely hides missing in-scope native capabilities.
- Duplicating every specialist debugger/profiler or reporting external tool success as native acceptance.
- Per-platform GUI Driver hierarchy.
- A new CSS/browser engine.
- An LLM or autonomous planner embedded in Rust.
- Fixed-order exploratory scripts.
- Treating direct JS listener invocation as GUI E2E.
- Claiming physical OS/hardware input when the operation was injected into GPUI.
- Claiming screenshot success without actual pixel evidence.

## 13. Repository reality

The actual Host Renderer, bidirectional event bridge, Development Runtime, CLI/MCP/Test SDK, Inspector, Test Control and Evidence foundations are maintained in the repository. Read [Product Catalog](./product/catalog.json) for current scope, implementation and verification, not this architecture as a historical status list.

The benchmark view is not a general renderer. Direct JS dispatch is a legitimate diagnostic path, not proof of real Host input. A source audit or a successful external diagnostic is not native capability acceptance. Current work is sequenced solely by [DEVTOOLS_IMPLEMENTATION_PLAN.md](./DEVTOOLS_IMPLEMENTATION_PLAN.md) R0–R7; verify actual paths before implementing additional capability.

## 14. References and implementation constraints

Use the exact GPUI revision pinned by this repository when implementing Window, Element, LayoutId, Hitbox, focus, event and frame capture integration. Do not copy API assumptions from latest docs without source verification.

Flutter WidgetTester is a reference for a compact unified interaction/observation/wait API only. Testing Library is a reference for user-facing semantic queries, not a DOM dependency. Hermes JSI host functions and runtime ownership govern the reverse event bridge.

## 15. Development Runtime

### 15.1 Application build and Motion integration

Agent-driven development is an application lifecycle, not a collection of independent feature workbenches. Application components, pages, state, interactions, assets, and Motion declarations remain in the same project source tree. The existing project Build Toolchain validates and compiles Motion as one build pass, then packages its Motion Program and resources with the application bundle in one immutable Build Artifact.

Cavetto Runtime loads the application and its Motion Program into one App Generation. Motion does not have a separate project, package activation lifecycle, preview Runtime, or build service. Cavetto Dev Runtime controls and observes the actual application Runtime through the existing Session/Control Lease, Scenario, Trace, and Evidence infrastructure; it does not edit source or become the project compiler.

The application Motion model is expressed on four orthogonal axes: Control (Timeline Controller, Motion State Machine Controller, Signal Drivers), Evaluation (keyframe/tween/physics/procedural evaluators and geometry/constraint solvers), Target Binding (logical nodes, transition participants, resources, and typed properties), and Composition (temporal composition and property mixing). The three control mechanisms do not exhaust animation phenomena; specialized solvers and asset/render adapters use the same Motion Graph and Host path. See section 6.3 of the [Motion architecture](./MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md).

See [Cavetto Motion Architecture — Runtime & DevTools](./MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md) for Motion semantics and execution, and [DevTools Control Plane Architecture](./DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md) for artifact activation and the unified Agent workflow. Application artifact update operations are a target protocol contract, not a claim that `app.update` is already implemented.


The Agent Runtime also owns a self-built Development Runtime for live inspection, execution diagnosis, controlled testing and regression authoring. It reuses the existing GPUI, Hermes, Framework Adapter and Scene execution path.

Its scope includes:

- module-root and provider-based object inspection with lazy expansion and bounded reads;
- framework-specific inspection adapters that expose supported reactive/component state without replacing framework semantics;
- a separately gated Hermes scope debugger for active frames and local variables;
- watch, diff, bounded history and operation-correlated change tracking;
- typed Fixture, Mock/Fake/Spy/Fault Injection, Hook and Route providers;
- stage-aware barriers and operation receipts;
- a shared Scenario IR for exploration capture, authoring, replay and promotion;
- a Persistent Evidence Store scoped by Project + Target Environment, with per-process writer lanes and SQLite transaction serialization across Runtime Process Instances;
- independent Operation Status, Scenario Outcome and Evidence Status, so completed operations cannot be mistaken for passed tests;
- equivalent capabilities through CLI, MCP and Test SDK adapters over one versioned protocol.

Inspection is read-only by default. Fixture preparation, dependency replacement, exploratory JavaScript execution, live state edits and real UI actions remain separate operations with explicit provenance.

Local-variable debugging is a feasibility-gated Hermes extension. Debug metadata alone is not proof that active local values can be read. The D0 feasibility evidence and current FTR-DEV-005 tests establish their tested scope; R1/R2 verify actual pinned-engine capabilities and extend only the missing behavior.

Independent external tools and optional integrations may be used when justified; core Cavetto inspection remains project-owned.

The Persistent Evidence Store contract, including GCP 0.1 event-field mapping, per-process SQLite writer concurrency, persistence acknowledgements and DB0–DB5 phase ownership, is specified in [PERSISTENT_EVIDENCE_STORE_DESIGN.md](./PERSISTENT_EVIDENCE_STORE_DESIGN.md). The project implements these capabilities itself. See [DEV_RUNTIME_DESIGN.md](./DEV_RUNTIME_DESIGN.md) for the authoritative design and [DEVTOOLS_IMPLEMENTATION_PLAN.md](./DEVTOOLS_IMPLEMENTATION_PLAN.md) for sequencing.

This is a target design, not an implementation claim. The repository baseline and unimplemented capabilities are recorded in the design document.


## 10. Recording, Replay and Coverage

Cavetto DevTools includes two planned extensions over the existing Runtime and Evidence foundation:

- Deterministic Recording & Time-Travel Replay captures supported non-deterministic inputs, re-executes the exact recorded application artifact in a fresh Replay Target, and exposes logical historical cursors for inspection. It does not claim CPU instruction-level reverse execution or restorable VM snapshots until proven.
- Coverage Ledger derives behavior coverage from declared Feature/Behavior requirements, independent Scenario assertions, Recording/Replay outcomes and committed Evidence. Property/model-based tests and Mutation/Combinatorial Testing run in language-native test/CI layers.

The detailed contracts are:
- [Deterministic Recording & Time-Travel Debugging](./DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md)
- [Test Coverage & Generative Testing](./TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md)

Trace, Recording, Replay Run, Scenario and Coverage Ledger are separate concepts with one shared Runtime operation model and Evidence Store. No second recorder, Scenario runner, DevTools server, or test database is introduced.

The first-party application convention is Redux Toolkit for business/application state. A project-owned adapter publishes bounded Action/State observations through Debug Providers and the Evidence Collector. This does not replace the native reactivity of Solid 2.0, and it is not a dependency of the Cavetto Runtime.

## 11. Live Development, Intervention and Durable Test Code

The Agent-facing runtime is a **Live Development** environment first. A developer or Agent may attach to a normally running application and inspect UI, Framework, application Provider, Hermes execution, Trace and Evidence without starting an automated test. Runtime Intervention provides typed Provider/Store edits and scoped Fixture/Mock/Fake/Fault operations with provenance. Application source remains edited and built by normal coding tools; the Runtime applies immutable Artifacts through Full Reload or verified framework module-update boundaries.

Tests are durable source-controlled code in native language test suites. The Test SDK is a client of the same Development Runtime and represents execution as Test Run/Step records. A failure must preserve its failing step and evidence before retry. These capabilities are normative in [Debug-First Testing Standard](./DEBUG_FIRST_TESTING_STANDARD.md) and specified in [Live Development & Runtime Intervention Design](./LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md).

Authorized development JavaScript evaluation, temporary function changes and variable writes are permitted; engine-specific operations must report actual support. Module HMR remains adapter-specific and verified Artifact activation is distinct from temporary experiments.

Test Control also owns workload and compound-failure exploration under [Test Coverage & Generative Testing Design](./TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md). Use task-configurable execution, concurrency, duration, memory, source and output budgets; defaults are not fixed product ceilings. Reuse Operation/Test Run/Scenario/Task for long jobs with progress, reconnect, cancellation where supported and actual outcome recovery. Transport timeout is not execution cancellation. Distinguish virtual-time exploration from real-clock performance.

## UI observability and visual verification convergence

The accepted DT0–DT7 direction in [DevTools Implementation Plan](./DEVTOOLS_IMPLEMENTATION_PLAN.md) refines the existing architecture and control plane, without introducing another GUI driver, runtime, renderer, database or autonomous planner. Real GPUI Host input is injected through the actual Window dispatcher on its owner thread; ID resolution computes a point only. Direct framework invocation is an explicitly labeled diagnostic route, not E2E. Use framework.invoke and host.input as distinct typed operations; legacy ui.act is to be replaced across all clients, not preserved as another dispatch path. Actual OS/hardware input is a separate evidence category.

Publish coherent, revision-identified observations of the real rendered frame; preserve distinctions among logical Scene, rendered Scene, semantic projection, layout, component ownership and effective presentation. Provide bounded query, delta, source and geometry inspection. Capture actual pixels with target/frame/provenance rather than using desktop capture as a silent substitute. Golden and structural assertions are independent evidence over those observations, governed by [Visual Regression Testing](./product/features/FTR-TST-009-visual-regression-testing.md). Preserve the existing Debug-First, authorized live development, independent external tools and stress testing rules.
