# Cavetto Dev Runtime — Design

- **Status:** Accepted Runtime design boundary; current implementation and verification status are tracked in docs/product/catalog.json
- **Version:** 0.7
- **D0 execution plan:** [Hermes Scope Debugger Execution Plan](./D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md)
- **D0 evidence:** [Hermes Scope Debugger Feasibility Report](./D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md)
- **Iteration workflow:** [Iterative Testing and Debugging Guide](./ITERATIVE_TESTING_AND_DEBUGGING.md)
- **Persistent evidence:** [Persistent Evidence Store Design](./PERSISTENT_EVIDENCE_STORE_DESIGN.md)
- **Recording/Replay:** [Deterministic Recording & Time-Travel Debugging](./DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md)
- **Coverage:** [Test Coverage & Generative Testing](./TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md)
- **Live Development & Intervention:** [Live Development & Runtime Intervention](./LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md)
- **Debug-first Tests:** [Debug-First Testing Standard](./DEBUG_FIRST_TESTING_STANDARD.md)
- **Authority:** Subordinate to [DEVTOOLS_ARCHITECTURE.md](./DEVTOOLS_ARCHITECTURE.md); implementation sequencing is defined in [DEVTOOLS_IMPLEMENTATION_PLAN.md](./DEVTOOLS_IMPLEMENTATION_PLAN.md).
- **Scope:** Self-owned development inspection, debugging, test control, exploration trace and regression scenario capabilities for Hermes-hosted frameworks rendered by GPUI.

## 1. Purpose

Build one development runtime for inspecting and controlling a live GPUI application. It supports three related workflows without creating separate execution engines:

1. **Development and debugging:** inspect framework state, application objects, execution state, diagnostics and state changes.
2. **Exploration and testing:** interact with the actual GPUI host, prepare fixtures, replace dependencies, inject controlled failures and verify multiple outcomes.
3. **Learning and regression:** capture exploration traces, promote selected behavior into independent Scenarios, replay them and promote stable Scenarios into repository tests.
4. **Deterministic reproduction:** capture supported non-deterministic inputs, replay the exact application artifact in a fresh target, inspect a historical cursor and branch with explicit input overrides.
5. **Coverage feedback:** derive behavior coverage from declared expectations and committed evidence, then expose concrete gaps to the external developer/Agent.

The runtime is deterministic infrastructure, not an LLM, planner or autonomous Agent. An external person or Agent chooses the next action.

## 2. Non-negotiable design constraints

1. There is one Rust-owned runtime core and one operation model.
2. CLI, MCP and Test SDK are adapters over that core and its versioned protocol. They do not implement separate GUI, state or test engines.
3. Frameworks retain their own rendering, reactivity, lifecycle and event semantics. The runtime normalizes inspection results; it does not replace framework internals with one synthetic reactive system.
4. The GPUI Host Renderer remains the only path for real UI rendering and input. Inspection or test control must not bypass it to manufacture UI outcomes.
5. State inspection is read-only by default. Fixture preparation, dependency replacement and UI actions are distinct operations with distinct provenance.
6. All interventions are scoped, permission-checked and traceable. Typed interventions are preferred for repeatability; authorized development JavaScript execution may carry arbitrary source or expressions.
7. Debug and test features are opt-in development capabilities. Release builds do not expose their control surface.
8. Unsupported or unavailable information is represented explicitly. The runtime must not invent values, infer missing execution stages or silently downgrade assertions.
9. An explicitly enabled, authenticated Development Session grants its authorized Controller/Owner full target-application JavaScript execution (including host eval_source and paused-frame evaluation), variable/state mutation, temporary function/code changes, and diagnostic experiments supported by the actual engine. Do not require every experiment to be pre-registered or typed at the application level. Keep the transport, target/session authorization, owner-thread execution, resource accounting, provenance and honest results explicit. This is a trusted development-only capability, not a production application API, not an Observer capability, and not authorization for another app or unrelated OS resources. Ordinary application execution remains HBC-first; the isolated EvalWorker remains isolated. Raw native pointer access, arbitrary Rust closure invocation and unrelated OS shell/filesystem control are outside this authorization.
10. Deterministic Replay is capability- and evidence-gated. Missing inputs, capture loss, incompatible artifact identity or unsupported native boundaries must prevent a complete-replay claim.

### Tooling and architectural scope

Cavetto owns its shared inspection, diagnostics, debugging and test-control runtime. External developer tools are allowed under AGENTS.md; independently verify native in-scope capabilities.

Do not build a parallel engine or adopt dependencies merely to bypass missing native capabilities; justified specialist integrations are permitted.

## 3. System architecture

The Development Runtime is a set of services inside the existing Cavetto Dev Runtime boundary. It is not a second GUI runtime, a second Scene tree or a separate application process.

~~~text
Human / External Agent
       |
  +----+--------------------+
  |           |             |
 CLI         MCP        Test SDK
  |           |             |
  +-----------+-------------+
              |
    Versioned Development
       Runtime Protocol
              |
    Rust Development Runtime
    (inside GPUI application)
              |
  +-----------+------------------------------+
  |           |            |                 |
Session   Inspection   Test Control      Scenario
 & Lease   & Tracking   & Providers       Engine
  |           |            |                 |
  +-----------+------------+-----------------+
              |
        Runtime Adapters
   +----------+-------------+
   |          |             |
 Hermes   Framework      Application
 Debug    Inspection     Debug Providers
 ABI      Adapters       (JS / Rust)
   |          |             |
   +----------+-------------+
              |
     Existing Runtime Path
 Hermes <-> Framework Adapter <-> Shared Scene
                                     |
                           GPUI Host Renderer
                                     |
                           Real GPUI Window/Input
~~~

### 3.1 Reuse existing runtime responsibilities

- GPUI continues to own window lifecycle, layout, hit testing, focus, input dispatch and rendering.
- The Cavetto GPUI Host Renderer continues to map committed Scene revisions to actual GPUI elements.
- Hermes remains the JavaScript VM and owns JavaScript execution and framework callbacks.
- Framework Renderer Adapters continue translating framework mutations into the shared Scene.
- The Development Runtime observes and controls these existing boundaries through typed interfaces. It must not create a parallel UI tree or directly synthesize application results.

### 3.2 Core services

| Service | Responsibility |
|---|---|
| Live Development Session | Shared live application context for interactive debugging, exploration, interventions and attached Test Runs |
| Session and Lease | Session identity, app generation, controller ownership and permissions |
| Runtime Intervention | Typed Provider/Store edits, scoped Fixture/Mock/Fake/Spy/Fault interventions, provenance and safe rollback |
| Application Update | Immutable Artifact activation, Full Reload, framework module-update transactions, Code/Module Revision and recovery |
| Test Run / Step | Test source/run/attempt/step identity, barriers, receipts, pause/inspect/resume and failure preservation |
| Inspection | Registry, object handles, typed values, expansion and snapshots |
| Scope Debugging | Paused execution frames, scopes and local-variable access when supported |
| Change Tracking | Watch, diff, bounded history and change provenance |
| Execution Trace | Correlate input, callbacks, business work, dependencies, Scene commits and frames |
| Persistent Evidence Store | Persist typed development/test evidence in one local SQLite store per Project + Target Environment; each Runtime Process Instance owns a writer lane; expose bounded queries through the shared protocol |
| Test Control | Fixture, Mock, Hook, Route and controlled fault injection |
| Synchronization | Stage-aware barriers, deadlines, cancellation and operation receipts |
| Scenario Engine | Scenario IR validation, setup, execution, assertions, replay and promotion |
| Protocol Adapters | CLI, MCP and Test SDK access to the same core capabilities |
| Recording & Replay | Recording lifecycle, Replay Target orchestration, cursor, divergence, branch and integrity | Existing Runtime adapters and Evidence Store |
| Coverage Projection | Derive/query behavior coverage from Features, Scenarios, external reports and committed evidence | Evidence Store and Test SDK |
| Application State Adapters | Publish selected app-owned State/Action evidence (first-party Redux Toolkit adapter) | Registered Debug Providers and Evidence Collector |

These are logical service boundaries. They do not require one crate per row. Crate and module boundaries should follow the existing workspace after code-level inspection.

## 4. State and inspection model

The runtime distinguishes state by ownership and acquisition method. A single undifferentiated JSON dump is not sufficient.

| State domain | Examples | Authoritative source |
|---|---|---|
| Runtime State | Hermes VM status, thread ownership, queues, app generation | Rust Runtime |
| UI State | Scene nodes, committed revision, host layout, focus | Scene and GPUI Host Renderer |
| Framework State | Components, reactive values, framework scheduling state | Framework Inspection Adapter |
| Application State | Controllers, services, domain objects and app-defined diagnostics | Application Debug Provider |
| Intervention State | Provider/Store edits, Fixtures, dependency overrides and fault profiles | Runtime Intervention + Test Control |
| Code State | Artifact, Code Revision, Module Revision and source-map identity | Build Artifact / Application Update Protocol |
| Test State | Test Run, Test Step, attempt, pause and failure cursor | Test SDK + Dev Runtime |
| Execution State | Operation, callback delivery, queue stages, frame completion | Execution Trace / Runtime |
| Route State | Current route, parameters, stack and navigation history | Application Route Provider |
| Mock State | Active overrides, call history and fault profiles | Test Control |
| Hook State | Registered hooks, enablement and invocation history | Test Control |
| Environment State | Window dimensions, scale factor, target capabilities | GPUI Platform / Runtime |

A provider may report only the state it can safely and accurately expose. Optional application state must not be confused with universally available runtime state.

### 4.1 Module-root registration

Application code registers meaningful module roots, not every individual variable.

~~~typescript
gpui.debug.registerModule("player", player);
gpui.debug.registerModule("router", router);
gpui.debug.registerModule("auth", authService);
~~~

The Inspector expands supported object fields on demand. A module registration identifies a root and its access policy; it does not promise that every nested value is introspectable.

Rust modules use an explicit diagnostic provider rather than assuming general runtime reflection.

~~~rust
trait DebugStateProvider {
    fn debug_snapshot(&self) -> DebugValue;
}
~~~

The exact API and ownership model must be settled during implementation. Snapshots must not expose borrowed references beyond their valid lifetime.

### 4.2 Typed DebugValue model

Inspection results use a versioned typed value model instead of arbitrary serialized JavaScript objects.

| Kind | Meaning |
|---|---|
| Null / Boolean / Number / String | Primitive value |
| Object | Expandable object handle |
| Array | Expandable, pageable collection |
| Function | Function metadata only; never invoked by inspection |
| Reference | Previously visited object or circular reference |
| Native | Native object with an explicitly registered inspector |
| Accessor | Getter/setter metadata; accessor is not evaluated by default |
| Redacted | Value intentionally hidden by policy |
| Unavailable | Provider cannot safely retrieve the value |
| OutOfScope | Variable is no longer in the active lexical scope |
| OptimizedOut | Compiler/runtime no longer retains the value |
| NotCaptured | Required debug metadata or capture was not enabled |

Object handles are scoped to a session, app generation and provider lifetime. They are not durable object identities and must be invalidated when their owning generation ends.

### 4.3 Object inspection operations

The common operation family is:

- inspect.catalog — enumerate registered modules and providers.
- inspect.read — read a module or object summary.
- inspect.expand — read selected fields or array pages.
- inspect.watch — subscribe to supported changes.
- inspect.diff — compare two supported snapshots.
- inspect.history — read retained change records.

Required behavior:

- Expand lazily; do not serialize the whole heap.
- Use object handles to avoid repeatedly sending the same object graph.
- Support pagination for arrays and large collections.
- Detect circular references.
- Never invoke functions as part of inspection.
- Do not evaluate getters by default. Proxy reflection may execute user-defined traps; providers must declare when expansion is unsafe or unavailable.
- Apply field-level redaction before values leave the provider boundary.
- Report unsupported native objects and proxies explicitly.
- Bound depth, item count, payload size and traversal time.

### 4.4 Framework Inspection Adapters

Renderer and Inspection are separate adapter responsibilities:

~~~text
Framework Adapter
  +-- Renderer Adapter
  |     Framework mutations -> Shared Scene
  |
  +-- Inspection Adapter
        Framework-owned state -> Debug Registry
~~~

The first supported adapters are Svelte and Solid because those are the current integrated frameworks. Vue and React follow the same inspection protocol when their renderer adapters are implemented.

Inspection coverage must be capability-reported. Do not promise that every internal framework value, closure or scheduler structure can be read. Framework-specific support is implemented in the adapter, not as framework branches in the Rust Agent Runtime.

### 4.5 Change tracking

Watch, diff and history use provider-supported notifications or bounded snapshots:

- Framework adapters subscribe to state changes where the framework exposes a safe project-owned integration point.
- Application providers can publish domain changes explicitly.
- Plain objects are sampled only when requested and within declared limits.
- Local variables are not polled continuously; they are inspected at pause points or declared checkpoints.
- Historical data uses a bounded ring buffer or explicit snapshots.

A dependency edge means one value may depend on another. It does not prove that a particular change caused a later outcome. Causal claims require operation/trace evidence.

## 5. Hermes execution-scope debugging

Local-variable inspection is a separate capability from module-root inspection. Registering an application object does not make arbitrary stack locals visible.

### 5.1 Desired capabilities

The project-owned Hermes debugging boundary should investigate:

- pause and resume at a safe VM boundary;
- call stack and active frame identity;
- current function and bytecode location;
- lexical scope chain;
- local variables and closure bindings;
- value inspection through the same DebugValue model;
- explicit unavailable/out-of-scope/optimized-out results.

The debugger must never re-enter or mutate Hermes while a conflicting HBC evaluation or JSI borrow is active. Pause, inspection and resume must respect the VM owner thread and an explicit safe-point protocol.

### 5.2 Feasibility gate and pinned-source result

The pinned Hermes source has now been inspected. It already exposes native C++ `DebuggerAPI` and `AsyncDebuggerAPI` interfaces for paused call frames, lexical scope enumeration and variable name/value access. The VM implementation resolves variable values from the active frame's Environment chain. A new debugger engine or global AST instrumentation is therefore not the preferred route.

Two independent build conditions remain mandatory:

1. The selected VM archive must be built with `HERMES_ENABLE_DEBUGGER=true`. The expo/ibex Linux builder has a debugger-enabled build path for the exact pinned source; vanilla release builds may disable it. Verify the actual selected archive and its receipt rather than inferring this from the source pin.
2. HBC must contain full lexical-scope metadata. For the pinned compiler, use a dedicated `-Og -Xg3` debug HBC. The deprecated `-g3` behaves like `-g2`, and `-Xg3` is incompatible with full `-O` optimization. Keep the benchmark/release HBC build unchanged.

The original D0 plan defined a minimal executable experiment against the exact linked VM/compiler pair. Its verification requirements were:

1. the receipt authenticates the debugger-enabled lean archive and matching compiler;
2. the debug HBC contains the required lexical-scope information;
3. the VM pauses at a deterministic location and exposes active frames/scopes;
4. local and captured closure variable names and values can be read correctly;
5. snapshots can be copied out without retaining `ProgramState` beyond the pause or re-entering Rust while HBC evaluation is active;
6. resume continues normal execution, and async/optimized/missing-metadata cases have honest capability results;
7. runtime and build-size overhead are measured.

The repository now includes the feature-gated native observer and Rust bridge, scope capture tests, and interactive debugger controls. The current implementation/verification status is authoritative in `FTR-DEV-005` in docs/product/catalog.json and its referenced source/tests. The dated D0 feasibility and execution-plan documents preserve the original pinned-source/build rationale; they are not current implementation status reports.

### 5.3 Instrumentation policy

Hermes VM frame inspection is the preferred route. Global AST instrumentation is not the default architecture because it can change lexical lifetime, closure capture, loop behavior, async semantics and optimization.

A narrowly scoped compile-time instrumentation fallback may be considered only for a demonstrated unsupported case. It must be separately versioned, measurable and explicitly identify which values are instrumented. It must not claim complete local-variable visibility.

### 5.4 Remote debugging for external Agents

Remote debugging is a transport/access capability over this same Development Runtime, not a second VM debugger or a separate server. A remote Agent must be able to attach to a selected application generation, request an asynchronous pause, receive a real paused event, inspect copied call-stack/scope/local snapshots, step and continue, and correlate the stop with the shared Trace. D0's synchronous observer is only the engine-feasibility proof; it does not provide a remotely controllable paused session.

The first remote topology uses a target-side MCP adapter exposed through MCP Streamable HTTP over HTTPS. A remote Agent connects to that MCP endpoint; the adapter maps tool calls to the same Rust Development Runtime operations used locally. If the internal app Runtime endpoint is process-separated, it remains loopback-only. MCP authentication is mapped to the Runtime's target/app-generation authorization, Session Lease and distinct `observer`, `controller`, and `owner` permissions (`controller` unifies UI, Test Control, and Hermes pause/step control). Only one `controller` may own execution control at a time. No raw Hermes/CDP port is exposed.

Pause, step, breakpoint and resume requests must be dispatched on the Hermes owner thread. Only explicitly thread-safe AsyncDebuggerAPI methods may be called from a foreign thread. A pause lease and target-owned watchdog prevent a lost network connection from leaving the VM paused indefinitely. Pause-scoped frame/scope selectors are opaque IDs and are invalidated on resume, detach, target exit or app-generation change. The Agent receives bounded copies of values, never `ProgramState`, frame pointers or JSI handles. Authorized development Controllers may evaluate JavaScript and modify supported locals in a valid paused frame. Raw shell/filesystem access and unrestricted heap serialization are not implied.

The exact command model, MCP Streamable HTTP topology, authentication/role mapping, disconnect policy and RD0–RD5 gates are defined in [REMOTE_DEBUGGING_DESIGN.md](./REMOTE_DEBUGGING_DESIGN.md). Current implementation/verification status is tracked in `FTR-IFC-003` and `FTR-DEV-005` in docs/product/catalog.json; the historical phase names in that design document are not independent status sources.

## 6. Change provenance and execution trace

Every control operation and relevant runtime event carries a clear origin. The origin distinguishes application behavior from test intervention.

Initial origins:

- user
- cli
- mcp
- test_sdk
- fixture
- mock
- hook
- application

A trace event uses a versioned typed schema. The following is a conceptual shape, not a final wire serialization:

~~~typescript
interface RuntimeEvent {
  sequence: number;
  sessionId: string;
  appGeneration: number;
  operationId?: string;
  parentEventId?: string;
  origin: RuntimeOrigin;
  category: RuntimeEventCategory;
  target?: string;
  payload: unknown;
}
~~~

The actual Rust representation must use typed enums and validated payloads instead of accepting arbitrary categories and unbounded JSON.

Trace categories include:

- input accepted and GPUI dispatch;
- framework listener delivery and framework flush;
- business operation entry/exit where instrumented;
- dependency/mock invocation and result;
- state change and provider snapshot;
- route transition;
- hook invocation;
- Scene commit and revision;
- GPUI layout/frame completion;
- diagnostics, timeout and cancellation.

### 6.1 Correlation model

Each action receives an operation_id. Events emitted during that operation carry the ID or an explicit parent relationship.

A useful trace should be able to follow:

~~~text
GPUI input
  -> host target
  -> Hermes framework callback
  -> application operation
  -> dependency call
  -> state change
  -> Scene revision
  -> GPUI frame
~~~

A correlation link must be backed by an event or provider record. Do not infer a business call merely because it happened close in time to an input.

### 6.2 Operation receipts and synchronization barriers

A GUI operation can cause multiple state changes and asynchronous work. A single click acknowledgement or fixed sleep is not a completion signal.

The common operation receipt records stage outcomes:

1. InputAccepted
2. HostDispatchComplete
3. FrameworkFlushComplete
4. SceneCommitComplete
5. LayoutComplete
6. FrameComplete
7. DomainComplete — optional, when the application exposes an explicit provider contract

Each stage is pending, complete, unsupported, failed or timed_out, with timestamps and relevant revision IDs where available.

Wait operations target explicit barriers or predicates. A generic idle signal may be offered only if its precise meaning is documented; it must not replace stage-aware synchronization.

Timeout does not imply that an action did not execute. Do not automatically retry a timed-out non-idempotent UI action. Inspect the operation receipt and current state first.

### 6.3 Failure classification

Failures are categorized so the Agent can distinguish product bugs from infrastructure and assertion errors:

- Application
- Framework Adapter
- GPUI Host
- Hermes Runtime
- Test Infrastructure
- Assertion / Oracle
- Timeout
- Cancellation
- Capability Unsupported
- Permission / Lease

The runtime returns collected independent outcome failures together. It may fail fast on invalid preconditions, unsafe actions, target resolution failures or lost session ownership.

## 7. Test Control

Test Control prepares a controlled environment while preserving the normal application event path.

### 7.1 Fixture

Fixture creates test preconditions and initial data. It does not replace the UI action being tested.

Examples: test user, playlist, saved project, seeded database rows or a deterministic clock value.

Fixture operations are recorded with origin fixture, have declared scope and cleanup behavior, and run only at allowed lifecycle points.

### 7.2 Mock and dependency replacement

Mocking occurs at application dependency boundaries, not in the GPUI Host Renderer and not by directly mutating Scene state.

Supported patterns:

| Pattern | Purpose |
|---|---|
| Stub | Return a configured result |
| Fake | Substitute a simplified implementation |
| Spy | Record calls, arguments, order and results |
| Fault Injection | Introduce bounded delay, timeout, disconnect or error |

Typed ports and registered providers are reusable test boundaries, not prerequisites for authorized development JavaScript. Dynamic dependency handlers, stateful Fake/Mock, temporary function replacements and compound faults are allowed; record actual effects and preserve Host Capability authorization.

Every mock records target, profile, scope, call count, arguments subject to redaction, result and origin. Mock configuration is isolated by session/scenario and reset according to lifecycle policy.

### 7.3 Hook

Registered typed hooks are the repeatable path, not a prerequisite for temporary development hooks.

| Hook family | Purpose |
|---|---|
| Lifecycle | Session and scenario setup/teardown boundaries |
| Observability | State, commit, operation and dependency observations |
| Intervention | Approved dependency or execution-point intervention |

The Agent may inspect registered hooks and enable/disable/configure their declared parameters. Authorized development JavaScript can also establish temporary diagnostic hooks; preserve intervention provenance and actual engine support. Arbitrary Rust execution is not implied.

Hook invocations and effects are included in Trace with origin hook.

### 7.4 Route

The application may register an optional Route Provider. The Runtime reads route tree, current route, parameters, navigation stack, history and supported transitions without owning the application's router.

Three entry modes must remain distinct:

| Mode | Purpose | What it verifies |
|---|---|---|
| User Navigation | Navigate through real UI actions | Full user navigation path |
| Deep Link | Enter through the application's real deep-link entry | Deep-link parsing and initialization |
| Test Entry | Enter a route through an explicit test provider | Target page behavior, not prior navigation |

Test Entry must never be reported as a User Navigation E2E test.

### 7.5 Development state mutation and behavior evidence

Authorized development execution may inspect and directly mutate application state and objects. Prefer Provider/Store/Fixture operations for repeatable tests where useful, not as a mandatory prerequisite.

Use independent preconditions and the actual path for ordinary behavior assertions. Direct mutation is an intervention, not ordinary behavior. Reuse existing execution and intervention boundaries; no particular setter RPC is mandated.

## 8. Shared Test Control API and access adapters

The Rust core defines capability semantics, validation, permissions, receipts and state transitions. CLI, MCP and Test SDK call the same operations through a versioned protocol.

| Capability | CLI | MCP | Test SDK |
|---|---:|---:|---:|
| Session / Lease | Shared | Shared | Shared |
| UI observe / query / action | Shared | Shared | Shared |
| Inspect / expand / watch / diff | Shared | Shared | Shared |
| Scope inspection where supported | Shared | Shared | Shared |
| Trace / event history | Shared | Shared | Shared |
| Mock / Fake / Spy / Fault Injection | Shared | Shared | Shared |
| Hook | Shared | Shared | Shared |
| Route | Shared | Shared | Shared |
| Fixture | Shared | Shared | Shared |
| Wait / Barrier | Shared | Shared | Shared |
| Outcome Groups / Assertions | Shared | Shared | Shared |
| Scenario create / validate / run | Shared | Shared | Shared |
| Trace capture / replay / promotion | Shared | Shared | Shared |

No entry point may implement a different interpretation of an operation. Interface-specific presentation and ergonomics may differ, but request validation, authorization, execution and receipt semantics must match.

### 8.1 Session lease

A live application Session can have multiple observers but only one active controller by default.

- **Observer:** read-only UI/state inspection, logs, trace, and evidence access.
- **Controller:** single exclusive control role covering UI actions, approved Test Control changes, and Hermes pause/step/breakpoint debugging (no separate competing `Debug Controller` lock).
- **Owner:** session lifecycle, app generation, and lease grant/transfer/revocation.

Keep client-level Session Leases strictly distinct from SQLite multi-process `fencing_token` serialization. On hot reload (same Runtime Process Instance, new App Generation), the logical Session and active `Controller` lease persist while old `pause_id`s, object handles, and UI element references become stale. Lease acquisition and transfer are explicit; silent last-writer-wins behavior is not allowed.

### 8.2 Test SDK

The Test SDK is a client API over the same protocol (Rust core client library plus thin TypeScript/Node binding over the shared endpoint), not a new widget-testing framework inside Hermes. Its structured operations should map directly to the common command model.

Tests may use ordinary programming-language control flow. Structured SDK calls are convertible to Scenario IR; arbitrary loops, calculations and custom logic may remain as named code extensions. Conversion must report complete, partial or unsupported coverage rather than silently dropping logic.

## 9. Scenario IR and promotion

An exploration trace records what happened. It does not know what should have happened and is therefore not automatically a test.

The declarative Scenario IR contains:

~~~text
Scenario
  Metadata
  Preconditions
  Fixtures
  DependencyOverrides
    Mocks
    FaultProfiles
  Hooks
  RouteSetup
  Actions
  Synchronization
  OutcomeGroups
    Assertions
  Evidence
  Lifecycle
    Cleanup
~~~

Scenario requirements:

- Every scenario declares its initial conditions and lifecycle policy.
- Actions use the same real GPUI input route as exploration.
- Synchronization names a barrier or explicit predicate and timeout.
- Independent assertions are grouped so multiple failures can be collected.
- Preconditions and target resolution may fail fast.
- Evidence records input, relevant trace, state before/after, Scene revisions and actual frame references when available.
- Test interventions are visibly marked and never confused with application-originated changes.
- Replay starts from the declared setup, not from whatever state the previous scenario left behind.

### 9.1 Exploration-to-regression workflow

~~~text
Live Exploration (CLI / MCP)
  -> append-oriented Trace (immutable while retained; authorized retention is separately audited)
  -> select a meaningful behavior
  -> Scenario Authoring
  -> add preconditions, fixtures, expected outcomes and lifecycle
  -> independent Scenario Replay
  -> repeated stable verification
  -> Promotion into repository and CI
~~~

Promotion requires repeatable independent runs and explicit assertions. A trace alone is not promotable.

## 10. Application and scenario lifecycle

Application process lifetime and test isolation are separate concerns. Do not restart the application after every test by default.

A Session may preserve a running application while executing multiple independent scenarios. Each scenario must declare how it establishes its own state.

Supported lifecycle policies should include:

- reuse_session — keep the process and explicitly prepare scenario state;
- reset_fixture — reset only declared fixture-controlled state;
- restart_app — restart the app and increment app generation;
- clear_persisted_state — clear declared persisted application state;
- fresh_install — install/reset the target application when the platform supports it.

The default policy is chosen by the scenario type, not a global assumption. Interactive exploration usually preserves the live application; CI scenarios should be isolated; cold-start, persistence, installation and recovery scenarios explicitly request lifecycle transitions.

If an app restart invalidates VM/window/object handles, the Runtime must report the new app generation and invalidate stale handles. A logical development session may survive the process restart without pretending the old process remained alive.

Cleanup behavior is declared and recorded. A failed scenario may pause and preserve the application for diagnosis; an automated CI policy may clean it up. Neither behavior is silently assumed.

### 10.1 Project, target and process identity

Use these distinct identities throughout the Development Runtime:

| Identity | Definition | Lifecycle |
|---|---|---|
| Project | Source project and selected working tree | Stable across app runs; a separate worktree may have a distinct identity |
| Target Environment | Selected execution destination such as macOS, Android device, iOS Simulator or browser profile | Identifies the platform/device/browser context; not a Runtime process |
| Runtime Process Instance | One Development Runtime process lifetime | New ID on every process start; never reused |
| App Generation | One loaded application build/incarnation | Changes on rebuild/reload/app restart; process-bound and UI handles from older generations become stale |
| Development Session | Logical development/debug/test activity | May span App Generations and Runtime Process Instances when explicitly resumed |

The Persistent Evidence Store scope is Project + Target Environment, not a Runtime Process Instance. This allows history to survive application and Runtime process restarts without mixing unrelated execution targets. A resumed Session restores its history only: leases, controllers, debugger pauses and process-bound handles must be reacquired or invalidated. Hot reload changes App Generation but does not by itself create a new Runtime Process Instance.

## 11. Security and performance

### 11.1 Security

- Development Runtime is disabled in Release by default.
- Native control endpoint is loopback-only and authenticated with a per-session secret.
- Read, action, pause/resume, fixture, mock, hook and lifecycle permissions are distinct.
- Use task-configurable execution, concurrency, duration, memory, source and output budgets; defaults are not fixed product ceilings. Reuse Operation/Test Run/Scenario/Task for long jobs with progress, reconnect, cancellation where supported and actual outcome recovery. Transport timeout is not execution cancellation. Distinguish virtual-time exploration from real-clock performance.
- Sensitive values are redacted before leaving providers.
- Debug handles are generation-scoped.
- Authorized development JavaScript evaluation and live mutation are available only under the explicit development control authorization; no arbitrary Rust execution or OS shell/filesystem access is implied.
- Mock, fixture and hook provenance is retained in Trace.
- A test intervention is never presented as an ordinary user event.

### 11.2 Performance

- Object graphs are expanded lazily with limits.
- Watch subscriptions are opt-in and scoped.
- Typed Logs, Trace, Invocation/Span, Audit, Operation/Receipt, Test Control, Scenario and assertion evidence are persisted in the Runtime-owned SQLite store. Bounded memory buffers are transient ingestion/cache layers only; they are not the durable history.
- Large arrays and histories are paginated.
- Scope inspection is performed at pause points or explicit checkpoints, not continuous polling.
- Debug metadata, instrumentation and runtime overhead are measured separately for Dev, Debug and Test builds.
- Release builds do not pay the cost of development-only instrumentation unless a measured requirement explicitly justifies it.

## 12. Build profiles

| Profile | Inspection | Scope debugging | Test Control | Intended use |
|---|---|---|---|---|
| Release | Disabled | Disabled | Disabled | Distribution |
| Dev | Module/provider inspection as available | Not guaranteed | Enabled for approved dev providers | Daily development |
| Debug | Expanded inspection and trace | Enabled only for proven VM capabilities | Enabled | Deep diagnosis |
| Test | Deterministic providers and evidence | Selectively enabled | Enabled | Automation and regression |

Build flags and bytecode compiler options must be verified against the exact pinned Hermes fork. This table defines product behavior, not unverified compiler switches.

In addition, `tools/build.mjs` MUST separate `release` builds (`minify: true`, `svelte dev: false`) from `dev`/`debug` builds (`minify: false`, source maps enabled, `svelte dev: true` where supported) so `D2` inspection adapters and `D0/D8` `-Og -Xg3` scope debugging preserve real variable and component names.

Test builds should preserve production-like optimization unless a scenario explicitly requires debug metadata. Every observation reports its build profile and capability set.

## 13. Proposed implementation milestones

These milestones extend the P0–P9 GPUI Host Runtime plan. They are a parallel development-runtime workstream, not a replacement for the real GPUI Host Renderer and event bridge.

| Milestone | Scope | Acceptance gate |
|---|---|---|
| D0 — Hermes feasibility | Inspect exact pinned Hermes/ibex source; prototype pause, frame, scope and variable access | Demonstrate actual local-variable name/value retrieval, or document the precise unsupported boundary and viable alternative |
| D1 — Inspection core | Versioned DebugValue, registry, object handles, lazy expansion, pagination and redaction | Register one module root and safely inspect nested supported objects without per-field registration |
| D2 — Framework inspection | Svelte adapter, then Solid adapter; component/reactive inspection capabilities | Same query protocol works across both, with explicit capability gaps |
| D3 — Application providers and change tracking | JS/Rust module providers, watch, diff and bounded history | Inspect domain state and observe supported changes without generic state mutation |
| D4 — Test Control | Fixture, dependency providers, Mock/Fake/Spy/Fault Injection, typed Hook and Route provider, Session Lease | Execute controlled scenarios without bypassing real GPUI actions or writing application state directly |
| D5 — Causal Trace | Operation IDs, origin, event correlation, state/Scene/frame linkage and stage receipts | Follow one real action through framework callback, state change, Scene commit and GPUI frame |
| D6 — Scenario Engine | Scenario IR, Outcome Groups, lifecycle, replay and promotion | Convert selected exploration into an independently replayable scenario with explicit expected outcomes |
| D7 — Unified protocol adapters | Shared core protocol exposed through CLI, MCP and Test SDK | Equivalent requests produce equivalent authorization, execution, evidence and receipts |
| D8 — Scope debugger completion | Harden Hermes frame/scope inspection, closure/async/optimized cases and performance | Clearly report available, out-of-scope, optimized-out and not-captured values; no false visibility claims |

D0 starts early because it is the largest technical uncertainty. D1 and D3 can begin with module/provider inspection without waiting for a complete local-variable debugger. D2 is built for the currently integrated frameworks first. D4–D7 integrate with the real Host Renderer and bidirectional event path; end-to-end acceptance is impossible until the relevant P1/P2 path exists. D8 is gated by D0 evidence.

### 13.1 Dependencies with the Host Runtime plan

- P0–P2 establish the Host Contract, real GPUI rendering and reverse event path.
- P3 supplies real Svelte/Solid applications for the first inspection adapters and integrated scenarios.
- D0 can proceed alongside P0–P2 against the exact Hermes build.
- D1/D3 can be prototyped independently using registered JS/Rust providers.
- D2 needs real framework applications and their supported inspection integration points.
- D4/D5 must use real GPUI actions and the framework event path for UI behavior tests.
- D6/D7 build on the shared control model and operation receipt semantics.
- P4 adds Vue/React conformance to the same inspection and control contracts.
- P6/P7 expose the same Rust core through CLI/MCP; the Test SDK uses the same versioned protocol.
- P8 and D6 share the same Trace and Scenario IR rather than creating parallel recording formats.

## 14. End-to-end acceptance scenario

Use the unified **Settings / Retry / Capability Demo** (`apps/settings-svelte` and `apps/settings-solid`, separate from `apps/svelte`/`apps/solid` G1–G5 benchmarks) to validate the whole system after the required Host Runtime gates exist:

1. Start a development Session and acquire the `Controller` lease.
2. Prepare initial settings/user state through Fixture, and configure Capability/Network Gateway permissions.
3. Configure a typed Storage/Network dependency override (`D4`) to fail once and succeed on retry.
4. Use the real GPUI UI action to edit an input, toggle a setting, and click Save/Sync.
5. Verify the original framework callback is delivered through Hermes.
6. Inspect the relevant component, registered module provider and supported execution scope.
7. Watch state changes and collect all independent outcome assertions.
8. Verify dependency call history, Capability/Gateway audit events, and any registered error Hook.
9. Verify the error UI through Scene semantics and actual GPUI frame evidence.
10. Trigger Retry through the real UI.
11. Verify recovered domain state, Scene revision, frame and dependency call count.
12. Capture the exploration Trace and author a Scenario with explicit preconditions, setup, barriers and expected outcomes.
13. Replay it in a fresh or explicitly reset lifecycle context.
14. Run the same Scenario through CLI, MCP and Test SDK and compare normalized receipts and evidence.

This acceptance scenario is not a substitute for the individual service gates. It is the final integration proof.

## 15. Current repository baseline and status authority

The Development Runtime design is not an implementation status registry. The current source paths, tests, feature decisions and 3D status (decision/development/verification) are maintained only in [docs/product/catalog.json](./product/catalog.json) and its generated read-only [Feature Catalog](./product/feature-catalog.md).

The repository already contains implementation records for the Runtime core, CLI/MCP/Test SDK, Inspector, Debug Providers, Test Control, Scenario, Trace and Persistent Evidence Store. The existence and verification state of each capability must be read from the Feature Catalog and its referenced source/tests. This document does not restate those statuses.

The following are new accepted design capabilities and remain not started until the relevant Feature Catalog status changes on executable evidence:

- Deterministic Recording and Time-Travel Replay (FTR-DEV-007).
- First-party Redux Toolkit state-observation adapter (FTR-DEV-008).
- Coverage Ledger and generative testing integration (FTR-TST-007).

The current CLI command implementation is in crates/cavetto-dev-cli/src/main.rs. New record/replay/coverage command groups are proposed surfaces only; do not describe them as runnable before the corresponding Runtime operations and CLI handlers exist.

## 16. Compatibility with existing repository contracts

The Development Runtime extends the existing Agent GUI architecture. It must reuse and respect the repository's existing UI semantic and operation-result contracts rather than defining competing versions of them.

### 16.1 GCP remains the UI semantic contract

[GUI_CONTRACT_SPEC.md](./GUI_CONTRACT_SPEC.md) and the schemas under `schemas/gcp/0.1/` remain the supporting contract for the framework-neutral UI semantic projection:

- `element.schema.json` defines semantic UI elements, identity, role, states, actions, bounds and children.
- `snapshot.schema.json` defines a revisioned semantic UI snapshot and its event-stream reference.
- `event.schema.json` defines the GCP observation event envelope, including stream/producer/clock identity, sequence, source, application instance, revision and correlation fields. (Legacy `probe`/`driver` `source` values in `gcp/0.1/event.schema.json` are retained only for 0.1 schema compatibility; active runtime events use `schemas/evidence/0.1/`.)

These schemas describe the UI-facing semantic projection and its observation stream. They are not a general application object-inspection schema, a Hermes execution trace schema, a Mock/Hook protocol or a Scenario format.

The Development Runtime should reference GCP elements and snapshots when presenting UI state. It must not fork or redefine UI element identity, roles, states, actions, bounds or snapshot structure.

### 16.2 Operation result remains the outer result envelope

`schemas/dev-runtime/0.2/operation-result.schema.json` is the sole authoritative Dev Runtime operation-result envelope (`ok` and `status` represent Operation-only lifecycle). It may carry an independent `operationEvidence` status and a separate `scenario` result. The Scenario Result contains its own `evidence` status, because the evidence required to pass the Scenario is not necessarily identical to all evidence associated with the outer Operation. An Operation can be `completed` with `ok: true` while its Scenario Outcome is `failed` or `inconclusive`; this means the operation executed successfully, not that the tested behavior passed. A Scenario may report `passed` only when every required assertion is satisfied and its required evidence plus result have committed.

Detailed stage receipts, barriers, assertion groups and trace references remain versioned Cavetto Dev Runtime payloads. Obsolete 0.1 operation-result compatibility wrappers are removed per repository Clean-Break policy.

### 16.3 Separate UI identity from inspection object handles

GCP's stable semantic `id` and ephemeral UI `instanceId` identify UI elements. Development Runtime object handles identify inspectable JavaScript/Rust values and are scoped to provider, session and app generation.

These are different identity domains. Never use a heap object handle as a semantic UI element ID, and never expose an internal Scene node number as a durable selector.

GCP `correlationId` and sequence fields may be used to connect UI observation events to the wider operation trace, but the mapping must be explicit and preserve clock/producer identity. Do not assume timestamps alone establish causality.

### 16.4 Development Runtime schema namespace

Versioned Development Runtime payload schemas live under `schemas/dev-runtime/0.1/`. The Scenario Result and Evidence Status contracts are published now. Add the remaining payload schemas only after their wire models are validated. The schema set is expected to cover:

- DebugValue and object-inspection results;
- provider/module catalog and capability reports;
- state-change and trace events;
- stage-aware barrier and operation-receipt details;
- Fixture, Mock, Hook and Route configuration/results;
- Scenario IR and assertion/evidence results.

The initial result schemas are `schemas/dev-runtime/0.1/scenario-result.schema.json` and `schemas/dev-runtime/0.1/evidence-status.schema.json`. They keep Scenario Outcome and Evidence Status independent from the Agent Operation Result envelope.

The Scenario Result and Evidence Status schemas listed above now exist as the initial Development Runtime result contracts. The remaining DebugValue, provider catalog, trace-event, receipt, Test Control and Scenario IR schemas are still planned and must be added only when their payloads are frozen. The GCP 0.1 schemas and Agent operation-result 0.1 schema remain authoritative for their current domains; the Agent operation-result 0.2 schema is the versioned envelope for the separated result dimensions.


## 17. Persistent evidence store

The Development Runtime uses one local SQLite store per Project + Target Environment as the durable structured evidence source across Development Sessions, Runtime Process Instances and App Generations. It is separate from application business storage and is owned by the Rust Runtime core. Each Runtime Process Instance owns a dedicated writer thread and bounded Collector/Writer queue; when multiple Runtime Process Instances open the same local database, SQLite serializes their write transactions. GPUI and Hermes execution threads never perform database I/O. `store_sequence` is allocated inside the SQLite transaction and is distinct from producer sequence/clock fields.

The store persists Logs, Trace events, selected function Invocation spans, Operation stage receipts, Audit and Test Control provenance, Observations, Scenario runs, assertion results and Artifact metadata. Execution Graph is a query projection over the shared Operation/Span/Trace records. Behavior Contracts remain explicit Scenario assertions. Neither becomes a second engine or a parallel data store.

CLI, MCP and Test SDK access the same bounded Runtime query protocol. Remote clients never open or mount the SQLite file. Large binary artifacts use content-addressed files indexed by SQLite. Critical evidence must be committed before a Scenario can report PASS; required persistence failure makes the result inconclusive and sets an explicit storage-degraded state.

The complete identity model, SQLite multi-process concurrency profile, logical schema, GCP event mapping, record-loss semantics, result-state separation, platform strategy, retention rules and DB0–DB5 ownership mapping are defined in [Persistent Evidence Store Design](./PERSISTENT_EVIDENCE_STORE_DESIGN.md). That document is the detailed authority for storage implementation. Its design status does not imply that the store is implemented.


## 18. Runtime Evidence Event Catalog contract

The normative Runtime record contract is [Runtime Evidence Event Catalog](./RUNTIME_EVIDENCE_EVENT_CATALOG.md), with JSON Schemas under `schemas/evidence/0.1/`. It supersedes the conceptual `RuntimeEvent` shape in Section 6 wherever that example permits `payload: unknown` or combines actor/channel/intervention in a single `origin` field.

The following rules apply to all Development Runtime services:

- Producer, Origin and Intervention are separate dimensions. Producer identifies the emitting component; Origin identifies actor and entry channel; Intervention identifies an associated Test Control/debug action.
- Span is an execution record semantic. Span lifecycle facts are persisted in `event_records`; `spans` is a rebuildable query projection.
- Operation execution is represented by an Operation Span plus stage events/receipts. Operation Status remains separate from Scenario Outcome and Evidence Status.
- Rust Runtime owns canonical Execution Context. Context is explicitly carried across Future/Task, Hermes command queue, framework callback, dependency and Hook boundaries. Thread-local enter guards MUST NOT be held across `.await`.
- One dependency invocation produces one `dependency_call` Span. Provider kind, override identity, Spy wrappers and actual Fault trigger are attributes/linked events, not duplicate invocation records.
- Capture Policy and Persistence Class are independent. A record can be captured at any supported level and then be assigned the appropriate persistence guarantee.
- Unbounded object serialization, Getter/Proxy execution and implicit `toJSON()` calls are prohibited.

The Event Catalog does not promise automatic tracing of all arbitrary Hermes/JavaScript execution. First-version coverage is limited to explicit Runtime-managed and registered instrumentation boundaries. Unsupported or uncaptured paths must be reported honestly.


## 19. Deterministic Recording and Replay boundary

The detailed recording/replay contract is [Deterministic Recording & Time-Travel Debugging](./DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md). The Dev Runtime owns orchestration, authorization, Recording identity, Replay Target lifecycle, cursor queries, divergence reporting and evidence references. Runtime adapters capture inputs only at registered boundaries.

The Runtime must not claim deterministic replay for arbitrary JavaScript behavior or unregistered native/OS capabilities. Each capability declares a Replay Policy. A Recording with missing inputs, sequence gaps, invalid segments or required redaction is explicitly incomplete/partial.

Trace remains causal observability. Recording is an ordered replay-input journal. Scenario remains an independently initialized test with explicit expected outcomes. Replay re-executes the original app and must not replay a stored Redux Action list to force state.

Historical navigation initially re-executes from the Recording origin (or a proven checkpoint) to a logical event cursor. It is not CPU reverse execution. Existing Hermes DebuggerAPI/AsyncDebuggerAPI inspects the real state at a supported pause; a Heap Snapshot is not a restorable VM Checkpoint.

## 20. Application State and Coverage adapters

The detailed coverage contract is [Test Coverage & Generative Testing Design](./TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md).

Cavetto first-party applications adopt Redux Toolkit as the default business/application state-management standard. This is an application convention and adapter integration, not a Dev Runtime dependency. Third-party apps may register another state provider. Each logical Application Instance owns its own Store.

The first-party Redux adapter publishes bounded Action metadata, selected before/after State diffs, stable checkpoint hashes and async dependency spans through the existing Debug Provider and Evidence boundaries. It does not serialize the full Store on every dispatch, track animation frames as Redux state, or replace the native reactivity of the selected UI framework.

Coverage is derived from declared Feature/Behavior keys, Scenario assertions and committed evidence. Source coverage, behavior coverage, mutation coverage and Replay completeness are separate dimensions. Only independently asserted behavior with committed required evidence is marked evidenced.

## 21. Live Session, Runtime Intervention and Application Update

The Development Runtime is the live debugging core independently of whether a Test Run exists. A developer or Agent can attach to a running Development Session, inspect UI/framework/application/VM state, pause Hermes, query Trace, apply an approved Runtime Intervention, update the application Artifact and continue the same logical development activity. A Test Run is an attached workload with its own run/step/attempt identities.

### 21.1 Runtime Intervention

Runtime Intervention is an auditable write boundary. It reuses typed Fixture/dependency-port Test Control, registered Debug Providers and normal Store Action dispatch; authorized development JavaScript execution and debugger edits are additional exploratory capabilities, not substitutes for real UI acceptance.

A field edit must validate provider schema, authorization, generation/revision and expected prior value; persist the intervention request before a critical apply; write through the owning Provider; read the value back; and return an Intervention Receipt containing requested versus actual result. A revision conflict is rejected, not silently overwritten. Revoke/rollback is conditional on the current value still matching the value written by the intervention.

Hermes local/closure variable writes are an experimental capability. Existing scope snapshots and pause/step code do not prove write support. The pinned Hermes DebuggerAPI, frame mutability, closure bindings, optimized-out values, type conversion and owner-thread behavior require a focused executable feasibility proof before a public RPC or CLI command is added.

Fixture, Stub, Fake, Mock, Spy and Fault Injection are available both to an interactive Development Session and to a Test Run. Every activation and use records actor, origin, target port, scope, configuration digest, expiry and result. These interventions never count as ordinary user actions or real external service responses.

Use the workload and compound-failure contract in [Test Coverage & Generative Testing Design](./TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md). Use task-configurable execution, concurrency, duration, memory, source and output budgets; defaults are not fixed product ceilings. Reuse Operation/Test Run/Scenario/Task for long jobs with progress, reconnect, cancellation where supported and actual outcome recovery. Transport timeout is not execution cancellation. Distinguish virtual-time exploration from real-clock performance.

### 21.2 Application Update

A Build Artifact is immutable and identified by its source/build/HBC/Hermes/compiler/module/source-map digests. Verified activation uses the Artifact reference. Separately, authorized development source evaluation and temporary edits may execute in the selected target VM without claiming verified Artifact activation.

A Full Reload creates a new App Generation. A verified Module HMR update advances Code Revision and affected Module Revisions without changing App Generation only when the framework adapter demonstrates safe module boundaries, dispose/accept behavior, state preservation/reset semantics and recovery. A debugger pause or active stale frame blocks code update until safely resumed. Any update invalidates affected pause/scope and inspection handles. Live Function Edit remains experimental and is not part of the general Agent protocol.

Update outcomes distinguish prepared, applying, committed, rejected, escalated-to-reload and failed. Do not claim rollback of irreversible side effects; do not report a partially applied module graph as committed.

### 21.3 Debug-First Test Run

Repository-owned tests are maintained in their native source-controlled test suites. Their live execution binds to the same Development Session and produces Test Run / Test Step records. Long-running GUI tests expose named steps, source location, preconditions, actions, barriers, assertions, receipts, intervention provenance and failure cursor.

On first failure, preserve the failing attempt and current application state where safe before any retry. Every retry is a separate attempt. After a source rebuild or full reload invalidates process-bound handles, create a new branch/attempt rather than claiming the old paused frame survived.

The normative coding and execution policy is [Debug-First Testing Standard](./DEBUG_FIRST_TESTING_STANDARD.md). The full live update/intervention contract is [Live Development & Runtime Intervention Design](./LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md).

## 22. UI observation, input and synchronization refinement

See [DT0–DT7](./DEVTOOLS_IMPLEMENTATION_PLAN.md) for ordering and [Visual Regression Testing](./product/features/FTR-TST-009-visual-regression-testing.md) for capture/Golden rules.

### 22.1 Protocol and adapters

Keep JSON control payloads in the existing RuntimeRequest transport and JSON-RPC 2.0 MCP adapter; validate typed requests, errors, capability inventory and responses consistently. Define one authoritative Rust/schema/TS type contract with round-trip and parity tests, including method-specific MCP schemas. JSONL is an export representation, not a second execution protocol. Large data uses paged reads, immutable Artifact references and supported binary transfer; avoid mandatory inline full PNG/base64. Scenario IR is JSON and native test code is Rust/TypeScript. These transport choices do not restrict authorized development JavaScript or diagnostic intervention.

### 22.2 Observation and projection

A rendered ObservationSnapshot is published from the real Host using target, app instance/generation, code revision, Window ID, actual rendered Scene revision, layout/frame identity, time domain and sequence. It carries immutable/shared references to Scene, bounds, semantic state, presentation and focus for that publication; the latest logical Scene may be newer. A lock around independently updated structures is insufficient. Where a backend or independent provider cannot produce same-frame data, keep its own sample revision/time/provenance or report unavailable. Capture references name that frame; do not pretend a later screenshot matches an earlier observation.

Offer Component (Solid ownership), Scene (logical/committed), Layout, Semantic and Presentation views over authoritative data, not five maintained mirror trees. Component/source mappings include build/code identity, handle zero/many Scene nodes and explicitly report missing mapping. Provide both node→owner/source and source/component→all live instances→all generated nodes/rendered regions, scoped to the selected generation/code revision. Inspect actual ancestor constraints, box model, declared/effective styles and property provenance, Hover/Pressed/Focus/Disabled, logical versus visual Overlay/Portal/Surface parents, unsupported properties and actual clip/transform. Expose read-only GPUI point hit-test information without injecting events; report unavailable if the backend cannot inspect it. Annotated Flex/Grid/Transform/Clip Path overlays use observed real data and remain separate from raw frame artifacts. Bounded root/depth/field selection, filters, paging and indexed locator queries avoid full-tree rebuilding. Deltas declare base/target identity and add/remove/move/change; invalid or evicted base requests a new snapshot. Public IDs/semantic selectors differ from scoped node/instance handles. Observe can expose logical and rendered revisions independently; input uses rendered geometry. Exact/approximate/unavailable geometry, visibility, clipping, virtualized/not laid out, hit routing and actual actionability are distinct.

### 22.3 Unified execution and wait

The shared Runtime owns request validation, target/generation and lease fencing, enqueueing, cancellation and operation context; GPUI owner thread owns actual Window event dispatch and current geometry resolution. Framework invocation is explicit and separate from actual Host input. Both ID-to-coordinate and explicit-point input use the same dispatcher. Typed action and sequence variants reject unknown/unsupported semantics, preserve gesture ordering, and distinguish pointer, key, text/IME and focus. Preserve requested target/point and actual routing result; absence of a Scene hit is a valid blank-space result. No inferred routing from reversed bounds maps. Disabled, clipped or covered targets with a valid point are valid real-input experiments; semantic state does not itself veto dispatch. Assert no incorrect business action independently of input execution. Explicit scroll-into-view is separate from input; validate click-count and double-click listener behavior, capture lifecycle and supported propagation. Scenario coordinates must survive Rust/TS/CLI/MCP boundaries; replace old direct dispatch_ui_action branches rather than silently discarding point.

Per-operation receipts are confirmed by owning execution boundaries (accepted/queued/Host dispatch/hit or actual routing/listener delivery/framework flush/Scene commit/layout/frame). Use real causal identities and monotonic times; pending/failed/timed_out/unsupported/unavailable/not_required remain distinct. No-op input need not create a Scene or frame; unrelated animations and fixed timeouts never prove completion. Physical display presentation remains independent. Wait on operation stages, target semantics, state/provider predicate, event, revision, frame, Motion or dependency completion; register against a known cursor and check initial state to avoid missed wakeups. Respect deadlines, cancellation and reconnect; transport timeout is not cancellation. Runtime owns waits; adapters do not maintain independent polling loops.

### 22.4 Diagnostic and workload efficiency

Reuse existing Evidence Collector, Inspector, Motion, Debug Providers, Test Run and Recording for scoped diagnostics, performance/resource counters, per-step batch results and failure bundles. Support configurable capture/retention, summary/detail/full, incremental observations and references. Environment overrides are scoped interventions through the existing Host/environment providers; record actual vs simulated, restore explicitly and never count simulation as physical platform verification. Do not block GPUI or Hermes owners waiting on SQLite/artifact transfer. Deep observation and profiling remain on-demand; measure overhead using realistic large trees, frequent inputs, Fixture/Mock/Fake load and compound faults. Profiling supports one-shot snapshot, bounded frame/time record, report and baseline diff under comparable target/profile/clock/instrumentation; include sample count, loss, timing distributions and resource delta, avoiding double-counted overlapping intervals.
