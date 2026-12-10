# Cavetto DevTools Control Plane Architecture

- **Status:** Accepted integration architecture; implementation and verification status are tracked by docs/product/catalog.json
- **Version:** 0.3
- **Scope:** Unified Agent/developer control plane over Cavetto Runtime, including live development, UI, inspection, debugging, Runtime Intervention, application update, Test Run/Step, Motion, Test Control, Scenario, Recording/Replay, Trace, Coverage and Evidence
- **Authority:** Subordinate to [DEVTOOLS_ARCHITECTURE.md](./DEVTOOLS_ARCHITECTURE.md) and [DEV_RUNTIME_DESIGN.md](./DEV_RUNTIME_DESIGN.md); Motion semantics remain governed by [MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md](./MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md)
- **Product boundary:** [Cavetto Project Naming](./PROJECT_NAMING_AND_REBRANDING_PLAN.md)

## 1. Purpose

Cavetto DevTools needs one coherent control plane through which a developer or external Agent can work with a running Cavetto application:

1. Select and identify a concrete Preview Target.
2. Observe the current application, Scene, framework state, execution state, and available capabilities.
3. Operate the actual Cavetto Host input path and wait for verified effects.
4. Inspect application/framework objects and, where supported, paused Hermes execution.
5. Discover, inspect, control, replay, and evaluate Motion.
6. Prepare controlled test conditions and replay declarative Scenarios.
7. Correlate all of the above through one causal Trace and persistent Evidence Store.
8. Apply a new built application Artifact to the same logical development Session and verify the new App Generation.
9. Record supported application executions and reproduce them in an isolated Replay Target.
10. Inspect historical execution cursors and branch from immutable Recordings.
11. Query behavior coverage gaps and use the external Agent plus shared Test SDK/Runtime to verify them.

This is an integration architecture for existing Cavetto DevTools capabilities. It does not introduce another application runtime, Agent runtime, session manager, GUI automation engine, debugger daemon, motion engine, Scenario Runner, Trace bus, or evidence database.

The Development Runtime is deterministic infrastructure. The external Agent decides what to inspect or do next; Cavetto supplies bounded operations, authorization, synchronization, and evidence.

## 2. Authority and relationship to existing documents

This document integrates existing contracts; it does not replace their detailed specifications.

| Concern | Authoritative document | Rule |
|---|---|---|
| Overall framework/Host architecture | [DEVTOOLS_ARCHITECTURE.md](./DEVTOOLS_ARCHITECTURE.md) | One real GPUI Host path and one shared Scene |
| Dev Runtime services and protocol principles | [DEV_RUNTIME_DESIGN.md](./DEV_RUNTIME_DESIGN.md) | One Rust-owned core, typed operations, bounded inspection |
| Motion engine and Motion DevTools | [MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md](./MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md) | M0–M7, Motion Graph, snapshots, clock, replay, evaluator |
| GUI testing and iteration | [GUI_TESTING_DEBUGGING_ITERATION_PLAN.md](./GUI_TESTING_DEBUGGING_ITERATION_PLAN.md) | Actual Host interaction and independent Scenario replay |
| Remote Agent connectivity and Hermes pause lifecycle | [REMOTE_DEBUGGING_DESIGN.md](./REMOTE_DEBUGGING_DESIGN.md) | MCP Streamable HTTP, target binding, pause leases, reconnect |
| Event, Span, Trace, Observation contract | [RUNTIME_EVIDENCE_EVENT_CATALOG.md](./RUNTIME_EVIDENCE_EVENT_CATALOG.md) | One event catalog and causal model |
| Durable records and artifacts | [PERSISTENT_EVIDENCE_STORE_DESIGN.md](./PERSISTENT_EVIDENCE_STORE_DESIGN.md) | One Runtime-owned SQLite Evidence Store |
| Framework/Scene/Host boundary | [FRAMEWORK_HOST_CONTRACT.md](./FRAMEWORK_HOST_CONTRACT.md) | Bounded host contract, not a browser DOM |
| Product ownership and feature status | [product/catalog.json](./product/catalog.json) | Feature IDs and status remain single-source-of-truth |

When details differ, the more specific subsystem contract governs its domain, while the top-level DevTools architecture governs the shared Host and Runtime boundaries. This document only defines how those capabilities compose into one Agent-facing system.

## 3. Product boundary

### 3.1 Cavetto DevTools

Cavetto DevTools is the developer and Agent-facing toolchain. It consists of:

- Cavetto Dev Runtime: the Rust-owned control and observation service.
- cavetto-dev: the CLI client.
- cavetto-dev-mcp: the local/remote MCP adapter.
- Cavetto Test SDK: a client of the same typed Runtime protocol.
- Human Preview UI: a visual surface for the same running Preview Target, not a second execution environment.

CLI, MCP, Test SDK, and Human Preview UI must not own independent copies of Session state, UI locators, Motion state, debugger state, Scenario execution, or Evidence.

### 3.2 Preview Input is not Agent Dev Control

Preview ingestion and Agent control are separate functional surfaces.

Preview Input accepts content used to create or replace a Preview Target:

- File upload.
- Imported code resources.
- Small self-contained Base64 data supplied through the address-bar fragment.

These are content-ingestion paths. They do not define Agent debugging operations.

The resulting content is built or resolved into a runnable application Artifact and used to create a Preview Target. Agent Dev Control then connects to that target through the Dev Runtime protocol.

The following are explicit boundaries:

- A code-resource address means importing code resources; it does not mean embedding an arbitrary external website.
- The Preview Input surface is not an arbitrary remote-webpage loader.
- Agent Dev Control does not become a file manager, source editor, Git client, workspace manager, or general shell.
- Agents continue to use their normal authorized development tools to edit source code and invoke the project's build tooling.
- Verified Artifact activation accepts an Artifact reference. Authorized development source evaluation and temporary edits are separate operations; arbitrary OS filesystem paths or shell commands are not part of this permission.

No Workspace Manager or temporary/associated Workspace modes are introduced.

### 3.3 Shared Preview Target

The Agent and the human developer must observe the same running Preview Target:

- One Runtime Process Instance.
- One logical Development Session.
- One active App Generation.
- One shared Scene and Host presentation path.
- One Motion Runtime state.
- One Dev Runtime control/observation authority.

Human Preview UI is a view of this target. It must not create a second Scene, a parallel framework runtime, a second Motion engine, or an independent test state.

## 4. Unified architecture

~~~text
Developer / External Agent
        |
        +---------------------+----------------------+--------------------+
        |                     |                      |
   cavetto-dev           cavetto-dev-mcp        Cavetto Test SDK
        |                     |                      |
        +---------------------+----------------------+
                              |
                   Versioned Dev Runtime Protocol
                              |
                     Cavetto Dev Runtime
                              |
       +----------------------+------------------------------+
       |             |              |            |            |
   Target /       Observe &      Inspection /   Motion     Test Control /
   Session /      UI Control     Scope Debug    DevTools   Scenario
   Lease              |              |            |            |
       +--------------+--------------+------------+------------+
                              |
                    Shared Runtime Operations
                              |
   +--------------------------+----------------------------------+
   |                          |                                  |
 App Lifecycle          Cavetto Runtime                     Evidence
 Artifact Activation   Framework Adapters                 Collector
 Generation            Shared Scene                         Trace / Spans
                       Motion Runtime                       Observations
                            |                               SQLite Store
                            v
                   Cavetto GPUI Host Renderer
                     Layout / Input / Paint
                            |
                       Actual Frame
                            |
             Presentation Snapshot / Frame Evidence

 Human Preview UI -----------------> observes the same Preview Target
~~~

### 4.1 Control plane versus execution plane

The control plane is the Cavetto Dev Runtime. It validates requests, applies authorization, coordinates operations, waits for declared boundaries, and returns receipts.

The execution plane is the existing Cavetto Runtime and Host:

- Framework adapters retain their framework lifecycle and reactivity.
- Scene remains the shared retained UI model.
- Motion Runtime owns animation execution and effective presentation values.
- GPUI Host Renderer owns actual host layout, input, and rendering.
- Hermes owns JavaScript execution and framework callbacks on targets that use Hermes.
- Platform adapters report capabilities and limitations honestly.

The control plane observes and controls the execution plane through typed interfaces. It must not synthesize successful application outcomes or bypass the Host path.

### 4.2 Logical modules, not a crate-per-row rule

The Dev Runtime has the following logical modules:

| Module | Responsibility |
|---|---|
| Target Binding | Identify the connected Runtime/Preview Target and its declared capabilities |
| Session & Lease | Logical Session identity, generation binding, Observer/Controller/Owner governance |
| Application Lifecycle | Apply a validated build Artifact and manage App Generation transitions |
| UI Observe & Control | Semantic UI queries, actual Host actions, stage-aware waiting |
| Inspection | Framework/application providers, bounded object handles, snapshots and history |
| Scope Debugging | Capability-gated Hermes pause, scopes, variables, stepping and breakpoints |
| Motion DevTools | Motion Graph, Motion Inspector, Motion Controller, Motion Evaluator |
| Test Control | Fixtures, dependency overrides, hooks, clock control and input replay |
| Scenario | Declarative setup, execution, assertions, replay and promotion |
| Trace & Evidence Integration | Common execution context, causal records, observations, artifact references and persistence |
| Recording & Replay | Determinism boundary, ordered Recording journal, Replay Target, cursor, divergence and branch operations | Existing Runtime/Host/Hermes boundaries |
| Coverage Projection | Behavior coverage queries derived from Features, Scenarios, Recordings and committed evidence | Existing Evidence Store and Test SDK |
| Application State Adapter | First-party Redux observations and state checkpoints through Debug Providers | Application-owned Store and registered adapter |
| Protocol Adapters | CLI, MCP, and Test SDK clients over the same operation contract |

These are logical responsibilities inside the existing Cavetto Dev Runtime boundary. They do not require one new daemon or one new crate per row. The Motion execution engine itself remains the separate, platform-independent Cavetto Runtime component proposed as cavetto-motion.

## 5. Identity and lifecycle model

The control plane must distinguish identities whose lifetimes differ.

| Identity | Meaning | Lifetime |
|---|---|---|
| Project | Source project and selected source context | Development project lifetime |
| Target Environment | Execution destination and platform/device/browser context | Target configuration lifetime |
| Runtime Process Instance | One live Cavetto Dev Runtime process | Process lifetime |
| Session | Logical development/debug/test activity | May span App Generations and explicitly resumed Runtime Process Instances |
| App Generation | One loaded application build/incarnation | Until the next application replacement |
| Control Lease | Authorization to operate a Session | Lease TTL and explicit release/revocation |
| Operation | One requested control/observation action | Request execution and evidence lifecycle |
| Scenario Run | One independent test execution | Scenario run lifecycle |
| Motion / Track | One Runtime-owned transition and its tracks | Motion lifecycle within an App Generation |
| Hermes Pause | One actual VM pause identified by opaque pause_id | One pause only |
| MCP Transport Session | Authenticated communication context | Transport lifetime |

Do not conflate an MCP transport session, Development Runtime Session, App Generation, and Hermes Pause.

### 5.1 Session and App Generation

A logical Session survives application reloads:

- Session ID remains stable during an in-process App Generation transition.
- Runtime Process Instance ID remains stable while the Dev Runtime process stays alive.
- App Generation changes when a new application build/incarnation becomes active.
- Generation-scoped UI references, object handles, pause IDs, source mappings, and Motion handles become stale when their generation ends.
- A full Dev Runtime process restart creates a new Runtime Process Instance. A resumed logical Session must reacquire process-bound resources and a valid control lease.

The current SessionState model already contains Runtime Process Instance, Session, Generation, and lease identity. This architecture retains those semantics.

### 5.2 One hierarchical control lease

There is one Session control hierarchy:

| Role | Allowed work |
|---|---|
| Observer | Read status, observe UI, query, inspect permitted state, read Trace and Motion snapshots |
| Controller | Perform UI actions, application updates, Test Control interventions, interactive debugger operations, and Motion control |
| Owner | Manage the Session and controller authority, including explicit transfer/revocation and target lifecycle operations |

Controller is the single exclusive mutating role across UI actions, Test Control, Hermes debugger control, application replacement, and Motion control. Do not create a second Debug Controller or Motion Controller lease.

Motion Controller is a capability/module name, not an independent authorization role.

The control lease is separate from SQLite multi-process fencing_token. Process-level evidence-store fencing and client-level Session control must not be merged.

### 5.3 Target binding

For the normal local development flow, the selected endpoint identifies one running Dev Runtime and its Preview Target. The Runtime returns a Target Descriptor through Session status. Do not add a second Target Manager for the current one-Runtime/one-Host relationship.

The local launcher should publish a Runtime Ready Descriptor containing, at minimum:

- Runtime endpoint and transport scheme.
- Preview URL when applicable.
- Runtime Process Instance ID.
- Session ID.
- Target Environment identity.
- App ID and active App Generation.
- Authentication/token reference handled through the local secure configuration path.
- Runtime and Host capability descriptor.

This removes assumptions such as a CLI fixed default port when the Web Bridge binds an ephemeral port. The endpoint and credentials must come from the actual launch result, not be guessed by the client.

When one client can reach multiple targets, target selection must be explicit. Do not silently attach an Agent to the first reachable application.

## 6. Shared operation protocol

### 6.1 One protocol, multiple adapters

The versioned Development Runtime protocol is the only control contract.

- CLI maps command-line syntax to typed Runtime operations.
- MCP maps tool calls to the same typed Runtime operations.
- Test SDK maps typed client methods to the same Runtime operations.
- Human Preview UI reads the same target and may use the same safe observation/control capabilities when explicitly enabled.

No adapter may create its own locator engine, UI event implementation, Motion scheduler, inspection model, debugger, Scenario Runner, Trace, or result semantics.

The current RuntimeRequest shape (request_id, principal_id, lease_epoch, method, params) is the implementation starting point. Protocol and payload schemas remain versioned independently from Evidence envelope, event payload, and SQLite schema versions.

### 6.2 Operation result contract

All external operations return the shared Operation Result 0.2 envelope and use a single operation identity and evidence context.

The result keeps separate dimensions:

| Dimension | Meaning | Values |
|---|---|---|
| Operation Status | Whether the requested operation executed | accepted, running, completed, failed, cancelled |
| Scenario Outcome | Whether a test satisfied expected behavior | passed, failed, inconclusive, unsupported, timed_out, infrastructure_failed |
| Evidence Status | Whether required records/artifacts were durably committed | pending, committed, incomplete, failed |

An Operation can complete while a Scenario fails. A Scenario can be inconclusive when required evidence did not commit. Do not collapse these states into one ok/pass boolean.

### 6.3 Stage-aware synchronization

Operations wait on explicit execution boundaries, not arbitrary sleeps or assumptions.

For a UI operation, the relevant boundaries can include:

1. Request accepted.
2. Host input dispatched.
3. Hit test resolved.
4. Event delivered to the framework.
5. Framework flush completed.
6. Scene committed.
7. Host layout completed.
8. Associated frame completed.
9. Optional domain-specific condition completed.

Each boundary is confirmed by the component that owns it. A nearby log, Scene revision, queued callback, or returned command is not proof that a later stage completed.

Motion and application-update operations use the same Operation Span, causal context, timeout/cancellation semantics, and result envelope. They may add typed domain lifecycle events, but must not create a parallel receipt system.

### 6.4 Concurrency and idempotency

- Mutating operations require the active Controller lease and its current lease_epoch.
- Operations that replace an application require an expected current Generation to prevent stale updates.
- Requests carry stable request/operation IDs.
- Read-only queries may be repeated.
- Non-idempotent UI actions, debugger step/resume operations, and gesture replay must not be automatically retried after an ambiguous timeout or transport loss.
- A client reconnects by querying Session/operation state and latest evidence cursor before issuing another mutating request.
- Cancellation is explicit and reports whether the operation was cancelled before execution, during execution, or could not be stopped.

## 7. Application Artifact activation and App Generation

### 7.1 Responsibility boundary

The project build toolchain creates a runnable application Artifact. Dev Runtime does not become a compiler, source editor, IDE, package manager, or unrestricted build executor.

The Agent edits source using its normal authorized tools and invokes the project's existing build path. A successful build produces an immutable Artifact reference and manifest. Dev Runtime validates and activates that Artifact on the selected Preview Target.

Build Artifact and Evidence Artifact are different concepts:

- **Build Artifact:** executable application input to Runtime activation.
- **Evidence Artifact:** diagnostic output such as captured frames, reports, and bundles.

Do not assume the Evidence Store's diagnostic artifact interface is automatically an executable bundle registry. A content-addressed storage primitive may be shared only after the trust, retention, and access boundaries are explicitly defined.

### 7.2 Build manifest

The exact manifest schema is a follow-up contract, but an Artifact must identify enough information for safe validation:

- Artifact ID and immutable content digest.
- App ID and framework identity.
- Target Environment / target platform.
- Build profile.
- Runtime engine/build identity and bytecode format/version where applicable.
- Entry bundle and required resource references.
- Source-map identity when available.
- Build receipt and provenance.
- Declared runtime capabilities required by the application.

An Artifact ID or digest is an identity, not permission to execute arbitrary code. Activation still requires an authenticated Controller and target-scoped validation.

### 7.2.1 Application source and build ownership

The application project remains the single editable source of truth. Component/page code, application state, navigation, interaction logic, Motion declarations, and references to visual assets live together in the application source tree. An Agent edits those ordinary project files with the project's normal coding tools; there is no separate Motion project, Motion workspace, or Motion-specific application lifecycle.

The existing project build toolchain remains authoritative. The current TypeScript/JavaScript build path includes Svelte compilation, the Solid transform, and esbuild bundling in `tools/build.mjs`, followed by the project's Hermes/HBC and target packaging stages. Motion compilation is a **build pass inside this existing pipeline**, not a Dev Runtime service or a separate build product.

The Motion Build Pass is responsible for:

1. Collecting application-authored Motion definitions and stable binding declarations.
2. Validating the typed Motion graph: property/channel types, units and coordinate spaces, interpolation/model compatibility, dependencies, property ownership, state-machine transitions, and resource references.
3. Validating static target requirements and declared fallbacks against the build target's known capability profile. Runtime-only capabilities still require activation-time validation.
4. Lowering the source declarations into a versioned, serializable Motion IR and a Runtime-consumable Motion Program.
5. Emitting source mappings from Motion IDs, track IDs, and compiled program locations back to the original application source.

Compile-time and Runtime-time information must remain separate.

- **Compile-time:** semantic IDs, graph structure, typed channels, keyframe/timeline definitions, state-machine topology, static resource references, source locations, and declared capability requirements.
- **Runtime-time:** mounted node handles, actual source/target geometry, coordinate transforms, Window and display metrics, live application state bindings, pointer/touch/scroll trajectories, gesture velocity, and the actual Host/renderer capability descriptor.

Do not bake live geometry or gesture-dependent progress into the compiled program. A Hero transition must resolve its participants and actual layout snapshots at Runtime; an interactive back gesture must consume the real input progress while it occurs.

### 7.2.2 One application Build Artifact

The Motion Program is part of the same immutable application Build Artifact as the framework application. It may be stored as a separately addressed file within the artifact, but it shares the application's digest, manifest, target binding, activation, App Generation, and rollback/failure semantics.

The artifact manifest must identify, as applicable:

- Application JS/HBC entry bundles and framework identity.
- Motion IR/program format version and Motion Program digest.
- Required and optional Motion resources (including Rive/Lottie or other asset references where used).
- Runtime/Host capability requirements and declared fallback policies.
- Build target/profile, toolchain and Runtime identities.
- Application source revision and build provenance.
- Source-map/debug-symbol reference and digest, including Motion source mappings.

Development builds may carry directly accessible source maps. Optimized/release builds should be able to retain private sidecar debug symbols keyed by the immutable Build Artifact digest, so diagnostics can identify the original Motion declaration without requiring application source or source maps to be shipped to end users.

The Build Artifact and Evidence Artifact remain different types. Motion programs and application resources are executable inputs; frame captures, traces, reports, and diagnostic bundles are evidence outputs. The Evidence Store's content-addressed file storage does not automatically become an executable package registry.

### 7.3 Application lifecycle operations

The target operation model should distinguish application lifecycle from Session identity.

| Operation | Meaning |
|---|---|
| app.update | Validate and activate a newly built immutable Artifact on the current Preview Target |
| app.reload | Re-run the currently active Artifact without changing its content identity |
| app.status | Read active/candidate Artifact and App Generation state |

These are target protocol semantics to be added to the existing shared protocol. They are not claims that the methods are already implemented.

The existing implementation currently exposes session.hot_reload. When the Artifact activation contract is adopted, application replacement belongs to the app operation family rather than Session identity management. The internal method and all CLI/MCP/SDK consumers should be changed together; do not retain parallel aliases for the same operation.

### 7.4 Generation transition

The update flow is:

~~~text
Source edit (external development tools)
        |
Project build toolchain
        |
Immutable Build Artifact + manifest
        |
app.update(expectedGeneration, artifact)
        |
Controller authorization + generation precondition
        |
Artifact validation
        |
Runtime application preparation
        |
New application incarnation initialized
        |
Framework / Scene initialization
        |
Host layout and associated frame barrier
        |
App Generation becomes active
        |
Old generation handles invalidated
        |
Update result + Trace + Evidence
~~~

Rules:

1. The Runtime, not the CLI or Web Bridge, is authoritative for App Generation identity.
2. The update request carries expectedGeneration; a stale precondition is rejected instead of overwriting a newer app.
3. A new generation receives fresh application/runtime-owned state according to the generation isolation contract.
4. Successful activation preserves the logical Session and its still-valid Controller lease.
5. Old-generation object handles, UI references, pause IDs, debugger snapshots, and Motion handles are invalidated.
6. The new generation is not reported as committed merely because the bundle was fetched or evaluated. The configured application-ready, Scene, Host layout, and frame requirements must be satisfied.
7. Update failure reports the last verified phase and whether the target remains on the prior generation, is unavailable, or requires a subsequent reload. Do not claim rollback unless the Host actually retained and restored the previous application.
8. Update events and receipts use the common Operation/Trace context.

The operation may emit typed lifecycle events such as app.update.accepted, app.update.artifact_validated, app.update.runtime_prepared, app.update.application_ready, app.update.generation_committed, and app.update.failed. These are proposed domain events under the common Evidence envelope, not a second update event bus.

## 8. UI, inspection, and scope debugging

These are shared Dev Runtime capabilities, not separate Agent products.

### 8.1 UI observation and action

Retain the existing semantic boundary:

- ui.observe returns a coherent rendered observation with actual Window/frame/revision, semantic/layout/presentation evidence, and separately identified latest logical Scene; bounded views and deltas are exposed through the shared Runtime.
- ui.query resolves elements by stable public identity or semantic criteria.
- framework.invoke is a separate direct semantic/callback diagnostic operation, not real Host input.
- host.input dispatches typed actual in-process GPUI Host events using ID/semantic-to-current-coordinate or explicit window-logical point. Existing ui.act is the implementation to replace, not an additional contract; update all consumers together in DT0/DT2.
- ui.capture_frame captures the explicitly requested or explicitly allowed capture class and reports actual provenance, Window/Generation/Frame identities where proven. A screen/window artifact cannot silently replace a render-target Golden.

Actions cover actual Host pointer, keyboard, text, scroll, drag and gesture semantics. External automation is permitted; native Host acceptance is independent.

A Scene node ID is not a durable external selector. Prefer stable public IDs and semantic queries; stale or ambiguous matches must be explicit.

### 8.2 Inspection

Inspection remains read-only by default:

- Framework Inspection Adapters expose supported framework/component/reactive state.
- Application Debug Providers expose explicitly registered module roots and diagnostic state.
- DebugValue handles are bounded, lazy, paged, cycle-aware, generation-scoped, and redacted.
- Functions are metadata only; inspection does not invoke them.
- Getters and Proxy traps are not executed by default.
- Unsupported, unavailable, redacted, out-of-scope, optimized-out, and not-captured values remain distinct.

Authorized development JavaScript evaluation and live diagnostic edits are allowed; raw JSI pointers, arbitrary native object setters and unrestricted heap dumps are not implied.

### 8.3 Scope debugging

Hermes execution debugging is capability-gated and uses the existing project-owned DebuggerAPI/AsyncDebuggerAPI adapter.

- Pause requests are asynchronous and distinguish accepted_pending from a real paused state.
- pause_id is opaque and valid only for one actual pause.
- Stack, frame, scopes, and variable snapshots are copied, bounded data.
- VM-thread-affine operations execute through the verified owner-thread pause dispatcher.
- A pause lease/watchdog prevents a disconnected Agent from indefinitely freezing the application.
- App Generation changes invalidate old pause IDs and their frame/scope selectors.
- Unsupported VM/build metadata is reported as an explicit capability, not silently emulated.

MCP transport lifetime, Session control lease, and Hermes pause lifetime remain independent.

## 9. Motion as a first-class DevTools capability

Motion is not an optional visual overlay or an independent debugging tool. It is a first-class Runtime capability with a Dev Runtime inspection/control surface.

### 9.1 Ownership

| Concern | Owner | Rule |
|---|---|---|
| Motion principles, semantic tokens, reduced-motion policy | Cavetto Design System | Defines desired product motion language and values |
| Motion authoring declarations | Application source and framework adapters | Keep Motion definitions beside the component, page, state, and interaction code that owns them |
| Motion validation and compilation | Existing project Build Toolchain | Add a Motion Build Pass; do not create a standalone Motion builder or put compilation in Dev Runtime |
| Motion IR and Program packaging | Application Build Artifact | Ship Motion programs and app code under one artifact identity and App Generation |
| Motion execution | Cavetto Runtime / cavetto-motion | Owns clocks, drivers, models, sampling, lifecycle and property mixing |
| Effective presentation | Cavetto GPUI Host Renderer | Applies effective values to actual layout/presentation and associates them with frames |
| Motion observation/control/evaluation | Cavetto Dev Runtime | Reads and controls the same Motion Runtime; does not mirror its state |
| Deterministic clock and input replay | Existing Test Control / Scenario | Reuses Runtime clock, Host input and Scenario lifecycle |
| Motion events and evidence | Existing Evidence Collector / Store | No Motion-only event bus or database |
| CLI/MCP/SDK surface | Existing protocol adapters | Same typed operations, leases, receipts and evidence references |

The proposed cavetto-motion crate is platform-independent. It must not depend on GPUI, Hermes, a specific framework, Dev Runtime, CLI, or MCP.

### 9.2 Canonical Motion data model

Keep expected behavior, actual declarations, engine state, Host presentation, and evaluation separate.

| Object | Meaning | Authority |
|---|---|---|
| MotionAuthoringSource | Agent-editable declarations in the application source tree | Application project |
| MotionDescriptor | Semantic transition, owner, trigger, sources and targets | Application/framework declaration |
| MotionTrackDescriptor | Typed property channel, driver, model, dependencies and interruption policy | Motion declaration |
| MotionIR | Versioned, typed, serializable semantic graph retaining bindings, dependencies, capability requirements, and source-map identity | Existing project Build Toolchain |
| MotionProgram | Validated/optimized Runtime execution representation included in the application Build Artifact | Application Build Artifact |
| MotionSpec | Expected constraints, tolerances and sampling plan; never generated from the actual result being judged | Test/DevTools input |
| MotionGraph | Derived view of loaded definitions, active transitions, tracks, dependencies, targets and property ownership | Motion Runtime state projected by Dev Runtime |
| MotionSnapshot | Actual value, progress, velocity, lifecycle and clock position | Motion Runtime |
| MotionTrace | Ordered lifecycle, input, retarget and interruption events plus selected samples | Evidence Collector |
| PresentationSnapshot | Effective Host values, geometry and renderer stage tied to a real frame | GPUI Host Renderer |
| MotionEvaluation | Comparison of MotionSpec against independent engine and Host evidence | Motion Evaluator |

MotionSnapshot and PresentationSnapshot must remain separate. A correct sampled value does not prove the Host applied it, and a captured screenshot does not explain the engine trajectory.

### 9.3 Motion Graph and source mapping

The Agent must be able to inspect:

- Active, scheduled, paused, completed, interrupted, and cancelled motions.
- Track membership, parent/child relationships, sequence/parallel/stagger dependencies.
- Target identity and property channel ownership.
- Driver, model, effective parameters, and interruption policy.
- Owner, semantic trigger, and source location where mapping exists.
- Replacing, retargeting, reversing, and interrupting transitions.
- Scene revision, App Generation, clock, sample sequence, and associated Frame identity where available.

Use motion_id, track_id, parent_motion_id, stable target_public_id, generation-scoped scene_node_id, app_generation, and source_location as applicable. Raw Scene node IDs must not be treated as stable identities across generations.

The source mapping must bridge the entire build/runtime chain: application source location → MotionDescriptor/MotionTrackDescriptor → MotionIR node → MotionProgram instruction or track → Runtime motion/track instance. Each mapping is bound to the Build Artifact digest and App Generation. Missing, stripped, ambiguous, or unavailable mappings must be reported explicitly; a raw runtime ID is not enough for Agent source repair.

### 9.4 Motion observation and control

The CLI command family is defined by the Motion architecture:

~~~bash
cavetto-dev motion list
cavetto-dev motion inspect --id album-expand
cavetto-dev motion graph --id album-expand
cavetto-dev motion watch --id album-expand
cavetto-dev motion trace --id album-expand
cavetto-dev motion snapshot --id album-expand

cavetto-dev motion replay --scenario hero-transition
cavetto-dev motion evaluate --spec motion-spec.json
cavetto-dev motion compare --before run-a --after run-b
cavetto-dev motion report --run run-a
~~~

The matching Runtime operations are in the motion.* family. Exact request/response schemas are owned by the Motion M0/M3/M4/M5 design work and must be added to the shared protocol before CLI/MCP/SDK clients expose them.

The `cavetto-dev motion` group is a **Runtime inspection/control client**, not the application compiler or source editor. An Agent invokes the existing project build command to compile the application artifact, then uses the shared Dev Runtime protocol to activate, inspect, test, and diagnose that artifact. MCP and the Test SDK expose the same typed operations and receipts; no client implements its own Motion state or evaluator.

Live Debug uses real monotonic time and actual Host scheduling. Deterministic Test uses the existing Runtime clock abstraction and controlled scheduling where supported. Performance Profiling uses real clocks and actual frame scheduling. Virtual-time results must never be presented as real device/display performance.

Do not issue one RPC or Hermes callback per animation frame. Use lifecycle events, bounded Runtime-owned sample buffers, explicit sample requests, Scenario sampling schedules, subscriptions/cursors, and explicit loss/overflow reporting.

### 9.5 Motion architecture stress cases

The core model is not frozen after a simple opacity tween. M0 must establish a valid model/path or an explicit architectural blocker for each of these:

1. **Shared-element / Hero:** stable identity across component/page ownership, source and destination geometry in declared coordinate spaces, a transition-owned flight/presentation layer that can outlive either source subtree, typed interpolation, z-order, hit-test ownership, and handoff evidence.
2. **Interactive edge-back:** pointer/touch capture, normalized gesture trajectory, displacement and velocity-driven progress, commit/cancel outcomes, reversal from current presentation state, and explicit operating-system gesture ownership boundaries.
3. **Spring interruption/retargeting:** preserve current value and velocity, define target/property handoff, and emit traceable interruption/retarget events without restarting from the original source.
4. **Layout/FLIP and navigation:** before/after geometry, layout invalidation, overlapping enter/exit lifetimes, and frame-correlated presentation.
5. **Composition and advanced channels:** sequential, parallel, staggered, nested tracks, scroll-linked motion, transform, clipping, color, opacity, and explicit property ownership/composition rules.

A node-local animation track alone is insufficient for a complete Hero lifecycle. A deterministic injected gesture does not replace physical-device acceptance for OS-reserved gestures.

### 9.6 Application development lifecycle integration

The required Agent workflow is one application workflow, with Motion participating in the same build, activation, test, and evidence lifecycle:

~~~text
Agent edits application source
  components / pages / state / interactions / Motion declarations / asset references
        |
        v
Existing project build toolchain
  framework transforms + Motion Build Pass + JS/HBC + target packaging
        |
        v
One immutable application Build Artifact
  app bundles + Motion Program + resources + manifest + source/debug mappings
        |
        v
Proposed app.update operation in the existing Dev Runtime protocol
  artifact validation + expectedGeneration + target capability check
        |
        v
One Cavetto Runtime App Generation
  framework + Logical UI Scene + Motion Runtime + Window Motion Domain
        |
        v
GPUI Host Renderer
  layout + effective presentation + hit testing + actual frame
        |
        v
Existing Scenario / Test Control / Trace / Evidence
  controlled clock + real Host input + assertions + frame capture
        |
        v
Agent diagnosis
  Motion Graph + snapshots + causal trace + source mapping + evidence
        |
        +----> source edit / rebuild / app.update / replay
~~~

The Dev Runtime remains the control plane. It does not execute the build, edit source, or run a second UI/motion engine. The application Runtime owns the production Motion execution path; Dev Runtime observes and controls that same instance under the existing Session/Controller lease. The test path uses the same Runtime and Host path as the product, with only declared clock/input/dependency controls.

A Motion-only preview target, separate animation daemon, independent Motion package activation, or second Scenario runner would split the state and evidence needed to close the loop and is not part of this architecture.

## 10. Test Control, Clock, Scenario, and replay

Motion testing extends the existing Test Control and Scenario facilities. It does not create a Motion Test Runner.

The shared Test Control/Scenario boundary owns:

- Fixture preparation and teardown.
- Typed Stub/Fake/Spy/Fault-Injection dependency overrides.
- Registered lifecycle, observability, and intervention Hooks.
- Route setup and explicit navigation entry mode.
- Runtime virtual-clock control where supported.
- Frame-step synchronization barriers.
- Timestamped pointer/touch/scroll trajectory replay.
- MotionSpec assertion execution.
- Independent Scenario replay and promotion.

Time-control semantics required by Motion include:

- Reset clock and motion state to a declared Scenario baseline.
- Advance logical time by a declared duration.
- Step one controlled animation/frame sample.
- Read logical time and active Motion state.
- Seek only for time-addressable/stateless motion, or replay from a valid checkpoint/input history for history-dependent motion.

Input replay must traverse the actual Host input, hit-testing, event bridge, framework callback, Scene commit, Motion Runtime, and Host rendering path. Direct callback invocation can test an adapter but cannot pass an interactive Host end-to-end gate.

Scenario assertions may cover lifecycle, value-at-time/range, target/settled, position/velocity continuity, presentation bounds, property ownership, frame observation, frame-time, and missed frames. Each assertion records expected constraint, actual observation, units/tolerance, status, and evidence references.

For Motion, keep the following test claims distinct:

- **Compiler/IR tests:** typed graph validation, deterministic lowering, stable IDs, resource/capability declarations, and source-map integrity.
- **Motion engine tests:** interpolation, state transitions, scheduling, interruption, retargeting, and velocity continuity independent of GPUI.
- **Host integration tests:** effective presentation, layout/FLIP, hit testing, clipping, proxy lifetime, and frame-correlated values through the actual GPUI Host.
- **Scenario/E2E tests:** real Host input, application/framework state, Motion execution, and the resulting frame/evidence on the selected target.
- **Visual/performance acceptance:** actual captured output and real-clock frame/performance measurements. Virtual-time tests do not prove device performance.

A callback-level or mathematical test may be useful, but it cannot substitute for a Host integration or Scenario assertion when the claim concerns actual user-visible behavior.

Scenario Outcome and Evidence Status remain separate. PASS requires all required assertions to pass and all declared required Evidence to be committed.

## 11. Trace and Evidence integration

All DevTools modules use the existing Runtime Evidence Collector and SQLite Evidence Store.

Execution context is propagated across Host input, Framework callbacks, Runtime-managed tasks, dependency calls, Hooks, Motion events, debugger operations, Scene commits, and Host frame completion. It carries applicable Runtime Process Instance, Session, App Generation, Operation, Scenario Run, Trace, and Span identities.

Motion events belong to the same Evidence envelope and causal model. The Motion architecture defines lifecycle semantics such as:

- motion.created
- motion.scheduled
- motion.started
- motion.paused
- motion.resumed
- motion.interrupted
- motion.retargeted
- motion.reversed
- motion.completed
- motion.cancelled
- motion.failed

Motion evidence may include selected Motion Snapshots, Presentation Snapshots, bounded sample metadata, Frame references, Motion Evaluation results, and source mapping. Do not persist every frame/sample by default.

The same rules apply to all modules:

- Events, Spans, Logs, Observations, and Artifacts use the existing typed catalog and store.
- Parent/child and causal links represent actual execution causality, not inferred timestamp proximity.
- High-frequency detail uses bounded buffers and capture policies; dropped/sampled-out data is reported.
- Large frame/diagnostic payloads are content-addressed Evidence Artifacts.
- Build Artifacts are executable inputs and remain distinct from Evidence Artifacts.
- Required evidence write failure cannot produce Scenario PASS.
- Evidence collection failure does not falsify a business/application operation result.

## 12. Authorization, safety, and transport

### 12.1 Default-deny control

Every mutating or state-changing operation is authorized against the authenticated principal, target, active App Generation, role, lease_epoch, and operation family.

The protocol must not expose:

- Production/unauthenticated JavaScript eval or paused-VM evaluation. Authorized development Controllers may execute both.
- Arbitrary JSI/Rust function invocation.
- Implicit unbounded heap serialization by ordinary inspection. Authorized deep heap inspection/export and live state mutation are diagnostic capabilities.
- Arbitrary filesystem access, shell execution, or process spawning.
- Raw Hermes pointers, VM frame pointers, or debugger pause objects.
- Direct framework callback invocation as a substitute for Host input.
- An alternate Motion scheduler. Authorized temporary Motion/Presentation overrides use the actual Runtime/Host and carry intervention provenance.

Inspection remains read-only by default. Interventions are scoped, authorized and provenance-recorded; registered typed operations are preferred for repeatability, while dynamic JavaScript, hooks and dependency handlers are allowed.

### 12.2 Local and remote transports

Local CLI and spawned local MCP use the supported local transport. Remote Agent access uses authenticated MCP Streamable HTTP over HTTPS according to REMOTE_DEBUGGING_DESIGN.md.

MCP is a transport and schema adapter. It does not own a second Session Lease, debugger, target state, or execution engine. A remote client defaults to Observer; Controller authority requires an explicit grant from the target Owner.

The authenticated MCP endpoint is the Agent-facing network boundary. Do not expose the internal Runtime endpoint, raw Hermes debugger interface, or browser/Host command polling endpoint directly to remote clients.

### 12.3 Capability negotiation

A Target Descriptor advertises actual runtime and Host capabilities. The shared protocol remains independent of the target's specific execution backend.

A control-plane design or feature is not blocked on making all platforms use an identical language-engine implementation. A capability that is unavailable on a target is reported as unsupported/not available with a reason; the control plane must not emulate success or silently downgrade the operation. This document does not define or sequence a platform-specific Web engine migration.

## 13. Failure, reconnect, and stale-handle semantics

| Condition | Required behavior |
|---|---|
| Agent transport disconnects | Target remains alive; reconnect queries current Session, Generation, operation state, and evidence cursor |
| Controller lease expires or is revoked | Reject further mutating operations; enforce the debugger pause watchdog if the VM is paused |
| Target process exits | Report target exit; invalidate process-bound handles and require a new Runtime Process Instance |
| App Generation changes | Preserve logical Session and valid Controller lease; invalidate prior-generation UI, object, pause, debugger, and Motion handles |
| Runtime Process Instance changes | Rebind or resume the logical Session according to Session policy; reacquire process-bound resources and control lease |
| Stale Scene/UI reference | Reject as stale and require a fresh semantic query |
| Stale pause_id | Reject; never apply step/resume to a later pause |
| Motion sampling overflows | Report sample loss and capture window; do not represent the remaining samples as a complete trace |
| Frame barrier times out | Return timed_out/inconclusive as appropriate; do not infer a rendered/presented frame |
| Evidence write fails | Preserve operation outcome separately; mark Evidence incomplete/failed; required Scenario evidence prevents PASS |
| App update fails | Report last verified update phase and actual target state; claim rollback only when it occurred |
| Non-idempotent operation times out | Query outcome before any new action; never automatically replay a click, gesture, step, or resume |

A timeout is not proof that the operation did not execute. For non-idempotent operations, the Runtime and client must distinguish known failure from unknown completion.

## 14. Current implementation baseline and planned deltas

This section distinguishes verified existing project boundaries from proposed integration work. It is not a duplicate Feature Catalog or feature-status table.

### 14.1 Existing implementation foundations

The repository already contains:

- DevRuntimeCore as the shared Rust operation core.
- RuntimeRequest and the versioned Operation Result contract.
- SessionState with Runtime Process Instance, Session, App Generation, and hierarchical Observer/Controller/Owner lease fields.
- CLI, MCP, and Test SDK adapters intended to share the same operation semantics.
- UI observe/query/act and frame-capture operation families.
- Bounded Inspection, Framework Inspection, application Debug Providers, and Hermes scope debugger foundations.
- Test Control providers, Scenario IR, Trace query, and SQLite Evidence Store.
- HostDriver as the boundary for real target observation and control.

The corresponding verified feature metadata remains in [product/catalog.json](./product/catalog.json). This document does not change those statuses.

### 14.2 Missing integration contracts

The following items are architecture/protocol work, not claims about current implementation:

1. A Runtime Ready Descriptor so the CLI and Agent can discover the actual local endpoint, Session, target, and Preview URL rather than rely on mismatched defaults.
2. A typed immutable Build Artifact manifest and app.update/app.reload lifecycle. The current code's session.hot_reload is an implementation baseline, not the intended application-lifecycle namespace.
3. Common update lifecycle events and a generation commit boundary tied to the actual application-ready/Scene/Host barriers.
4. Consistent stage confirmation. An operation must not mark framework flush, Scene commit, layout, or frame complete merely because a Host method returned.
5. Motion Runtime and Motion DevTools integration according to M0–M7, including the actual sample-to-presentation path and hard-case feasibility.
6. Shared typed Motion operations in the Runtime protocol before the CLI/MCP/SDK surfaces expose them.
7. Complete clock and timestamped Host input replay through existing Test Control and Scenario.
8. Cross-entrypoint conformance proving equivalent permission, operation, result, and evidence semantics.

### 14.3 Existing verified work must be reused

Do not redo accepted capabilities merely to fit this integration document. In particular, Session/Lease, bounded Inspector, Scope Debugger, the versioned protocol, CLI/MCP/SDK, Scenario, Host Renderer, semantic projection, and persistent Evidence Store already have Feature Catalog entries and verification references.

Any discovered discrepancy between a documented capability and the current implementation is handled as a concrete defect with a focused test. It is not grounds for introducing a replacement subsystem.

## 15. Implementation sequence and acceptance

This document does not create a competing P-phase, D-phase, or Motion phase system. Existing implementation plans remain authoritative.

Recommended integration order:

1. **Protocol/identity integration:** freeze Target Descriptor/Ready Descriptor, Session and lease behavior, Operation Result usage, target binding, and cross-entrypoint conformance. Reuse the existing verified FTR-DEV/FTR-IFC contracts.
2. **Application Artifact lifecycle:** define the Build Artifact manifest, app.update/app.reload semantics, generation precondition/commit, and update lifecycle evidence. Keep the project build toolchain outside Dev Runtime.
3. **Operation integrity:** ensure UI, update, debugger, and Motion operations report only independently confirmed stages and distinguish operation, Scenario, and Evidence results.
4. **Motion M0:** audit declaration-to-frame execution, scheduler, Host property application, frame identity, and the repeated-render track-reset risk. Produce the hard-case feasibility matrix before freezing the Motion core.
5. **Motion M1–M2:** implement the platform-independent Motion Runtime and actual Host presentation integration.
6. **Motion M3–M5:** implement Motion Graph/snapshots/events, clock and input replay, MotionSpec, and evaluator through the existing Dev Runtime/Test Control/Evidence boundaries.
7. **Motion M6–M7:** add CLI/MCP/Test SDK surfaces and validate cross-platform support/performance based on evidence.
8. **Human Preview UI integration:** render and inspect the same Preview Target and expose operation/Motion status without introducing a second runtime or state store.

### 15.1 Control-plane acceptance gates

The integrated control plane is acceptable when:

- A local Agent obtains the actual Runtime endpoint and explicitly identifies the intended Preview Target.
- CLI, MCP, and Test SDK execute equivalent logical operations through the same Rust core.
- One Controller lease fences competing mutating clients across UI, update, Test Control, debugger, and Motion operations.
- An Artifact update applies to the intended target, checks expectedGeneration, and advances App Generation only at the declared activation boundary.
- Generation changes preserve the logical Session and valid Controller lease while invalidating old-generation handles.
- UI actions traverse the actual Host input path and return only confirmed stage receipts.
- Inspection and debugger data are bounded, generation-scoped, and capability-gated.
- Motion can be discovered and inspected through a semantic Motion Graph, with engine snapshots distinct from Host presentation evidence.
- Hero, interactive edge-back, spring retargeting, and layout/FLIP have a proven model/path or a documented blocker before the Motion model is frozen.
- Deterministic replay uses the same Runtime clock and actual Host input/presentation path where the assertion claims Host behavior.
- Motion evaluation compares expected MotionSpec against independently collected Runtime/Host evidence.
- All modules correlate through one Trace and Evidence Store; missing or uncommitted required evidence cannot become PASS.
- Target-specific unsupported capabilities remain explicit and do not invalidate unrelated supported capabilities.

### 15.2 Explicit non-goals

- A second Runtime, Dev Runtime, Session/Lease system, Target Manager for a one-target host, or Motion engine.
- A standalone Motion Lab or Motion-only Scenario Runner.
- A project/workspace/file manager or source-code editor.
- An arbitrary external webpage embedder.
- A replacement for the project's build toolchain.
- Arbitrary native JSI/Rust invocation, Shell, or unrestricted OS filesystem control; authorized development JavaScript is explicitly permitted.
- Mandatory third-party control dependencies that hide native capability gaps; independent tools and justified optional integrations are allowed.
- A Motion-only trace bus or database.
- Per-frame RPC/Hermes callbacks.
- Claiming physical GPU/display presentation metrics without independent measurement.
- Making Web-specific engine alignment a prerequisite for the shared Agent control-plane architecture.

## 16. Canonical terminology

Use these terms consistently:

| Term | Meaning |
|---|---|
| Cavetto DevTools | Developer and Agent-facing toolchain |
| Cavetto Dev Runtime | Rust-owned control/observation service |
| Preview Input | Content-ingestion surface used to create a Preview Target |
| Preview Content | Imported source code/resources supplied to preview construction |
| Preview Target | The running application/runtime target being inspected and controlled |
| Runtime Ready Descriptor | Local launch result containing actual endpoint and target identity |
| Build Artifact | Immutable executable application input to Runtime activation |
| Evidence Artifact | Captured frame, diagnostic bundle, or other persisted evidence output |
| Runtime Process Instance | One Dev Runtime process lifetime |
| Session | Logical development/debug/test activity |
| App Generation | One loaded application incarnation |
| Control Lease | Observer/Controller/Owner authorization for a Session |
| Motion Graph | Semantic projection of Runtime-owned Motion declarations and live state |
| MotionSnapshot | Actual Motion Engine state at a sample point |
| PresentationSnapshot | Effective Host presentation state associated with a frame |
| Scenario | Declarative, independently initialized test/replay definition |

Do not use Workspace/Temporary Workspace terminology for this product boundary. Do not use Agent Runtime to name the Cavetto toolchain; Agent is the external actor.

## 17. Related references

- [Cavetto DevTools architecture](./DEVTOOLS_ARCHITECTURE.md)
- [Cavetto Dev Runtime design](./DEV_RUNTIME_DESIGN.md)
- [Motion Runtime & DevTools design](./MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md)
- [GUI testing, debugging, and iteration plan](./GUI_TESTING_DEBUGGING_ITERATION_PLAN.md)
- [Remote debugging design](./REMOTE_DEBUGGING_DESIGN.md)
- [Runtime Evidence Event Catalog](./RUNTIME_EVIDENCE_EVENT_CATALOG.md)
- [Persistent Evidence Store design](./PERSISTENT_EVIDENCE_STORE_DESIGN.md)
- [Feature Catalog](./product/feature-catalog.md)
- [Feature Inbox](./product/feature-inbox.md)


## 18. Deterministic Recording and Runtime Replay

Recording and Replay extend this Control Plane; they are not a second debugger server, Trace bus, Scenario Runner, or application Runtime.

The detailed contract is [Deterministic Recording & Time-Travel Debugging](./DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md). The essential distinctions are:

| Artifact | Purpose | Authority |
|---|---|---|
| Trace | Causal evidence of what happened | Runtime Evidence Collector |
| Recording | Immutable ordered external inputs and selected observations needed to reproduce an execution | Recording Collector and segment journal |
| Replay Run | Fresh execution of the exact recorded Build Artifact with captured inputs | Dev Runtime Replay Coordinator |
| Replay Cursor | Logical sequence position in a Recording/Replay Run | Replay Coordinator |
| Scenario | Independently initialized test with explicit expected outcomes | Existing Scenario Engine |
| Branch | New execution from an immutable parent Recording with explicit input overrides | Replay Coordinator |

Strict Replay creates a fresh isolated execution target, loads the exact recorded HBC and matching Hermes Runtime, activates declared Replay Policies before application initialization, and supplies captured inputs at their original boundaries. It must suppress real external side effects. Replaying saved Redux Actions or directly invoking framework callbacks is not a valid substitute for replaying the original Host/application path.

Replay's first version uses logical event cursors and re-execution from the origin or a proven checkpoint. It does not claim CPU instruction-level reverse execution or arbitrary VM restore. Heap Snapshot, Logical Checkpoint and restorable VM Checkpoint are separate concepts.

Recording completeness and Replay Outcome are independent from Operation Status and Scenario Outcome. Missing inputs, sequence gaps, redaction of required values, unsupported native capabilities, artifact mismatch and failed segment integrity must prevent an identical/complete claim.

The Replay Coordinator, Recorder adapters, Timeline queries and Branch Replay remain logical services within the existing Dev Runtime. They use the existing Session/Controller lease, shared Operation/Trace context, Persistent Evidence Store and CLI/MCP/Test SDK protocol.

## 19. Coverage Ledger and Generative Testing

The detailed contract is [Test Coverage & Generative Testing Design](./TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md).

The Coverage Ledger is a query projection over Product Feature/Behavior declarations, Scenario assertions, Trace/Evidence, Recording/Replay results and external test-tool reports. It is not a separate test engine or authoritative manual status list.

Coverage dimensions remain separate: source, behavior, state transition, interaction, fault, concurrency, lifecycle, environment, accessibility, mutation and replay. An execution-only result is not verified coverage. Only passing independent assertions with committed required evidence count as evidenced for their declared target profile.

Property/model-based testing, Mutation Testing, pairwise/N-wise combinations and differential testing run in the appropriate language-native test/CI layer. They consume the Test SDK and Runtime where a live application target is necessary. The Dev Runtime does not embed fast-check, StrykerJS or PICT.

External Agents can query concrete uncovered behaviors, execute authorized diagnostic JavaScript and choose tests, including stress and compound-fault workloads. They do not delegate uncontrolled planning to an embedded autonomous Agent.

## 20. CLI Command Families

The current implemented CLI command surface is defined by [crates/cavetto-dev-cli/src/main.rs](../crates/cavetto-dev-cli/src/main.rs). It includes session status/lease, reload, observe/query/act/wait, frame capture, inspect, debug, trace, capability operations, Scenario execution, MCP stdio and doctor.

The following are planned command families, not currently implemented CLI commands:

| Command family | Purpose | Shared Runtime responsibility |
|---|---|---|
| cavetto-dev record | Start/stop/list/show/export deterministic Recordings | Recording lifecycle, policy, journal and integrity |
| cavetto-dev replay | Open/seek/inspect/diff/fork/close Replay Runs | Replay Target, cursor, divergence and branch |
| cavetto-dev coverage | Report/gaps/explain behavior coverage | Coverage projection and evidence links |

CLI, MCP and Test SDK must map these commands to the same typed Runtime operations and receipts. No client may implement its own Recording format, Replay execution, Coverage aggregation or permission model. Exact RPC methods and schemas are introduced only after their contracts are frozen and the corresponding backend capability has passed its acceptance gate.

- [Deterministic Recording & Time-Travel Debugging](./DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md)
- [Test Coverage & Generative Testing](./TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md)

## 21. Live Development and Runtime Intervention

Live Development Session is the common context for an application whether a developer is exploring manually, an Agent is debugging interactively, or a Test SDK is running a repository test. Test Run is attached to a Development Session; it does not own another application runtime.

Runtime Intervention reuses Inspector, Providers, Test Control, state adapters, Capability Registry, Gateway, Trace and Evidence. Authorized target JS execution, live mutation, temporary functions/hooks, dynamic dependencies and typed edits are permitted. Report actual support and outcomes.

See [Live Development & Runtime Intervention Design](./LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md) for identity, intervention lifecycle, field-edit semantics, rollback, permission and evidence contracts.

## 22. Application Update and Debug-First Test Execution

Verified application updates operate on immutable Build Artifacts and advance generation/revision only on actual activation. Authorized temporary source execution and live function experiments are separate interventions, not proof of Artifact activation.

Repository tests are durable source-controlled code. Their execution is represented by Test Run/Step records with source location, preconditions, actions, synchronization barriers, assertions, receipts and failure evidence. Test SDK, CLI and MCP invoke the same Runtime protocol. Test Run may pause for Agent inspection and intervention, but injected state/dependencies are never misclassified as normal user behavior.

Normative references:
- [Debug-First Testing Standard](./DEBUG_FIRST_TESTING_STANDARD.md)
- [Live Development & Runtime Intervention Design](./LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md)
- [GUI Testing, Debugging and Iteration](./GUI_TESTING_DEBUGGING_ITERATION_PLAN.md)

These are accepted designs. Their implementation status remains exclusively in the Product Feature Catalog.

## 23. Coherent UI control, observation and visual verification (DT0–DT7)

This accepted extension refines sections 6 and 8; see the [DT implementation plan](./DEVTOOLS_IMPLEMENTATION_PLAN.md#17-dt0dt7-native-devtools-observation-input-and-visual-verification-convergence). The existing RuntimeRequest JSON envelope and MCP JSON-RPC 2.0 remain; Rust typed payloads, checked JSON Schema/TS bindings and method-specific MCP schemas share the same semantics. Use JSON Scenario IR, JSONL event export, native Rust/TS test code, PNG/binary artifacts referenced by JSON and the existing SQLite index. No parallel YAML protocol or premature binary control protocol. Separate logical control, streaming/paged observation and large artifacts without requiring separate services.

The authoritative operation families distinguish **framework.invoke** (direct semantic/callback diagnostic) from **host.input** (actual Host input). CLI `invoke <id> --action click` exercises the former; `act <id> --action click` resolves current layout into a point and injects actual GPUI events; `act --point x,y --action click` uses explicit window-local logical coordinates. Both Host modes enter the same native dispatcher. Public command spelling is frozen in DT0 and migrated together; no historical shortcut that silently bypasses input. See the public command roadmap in the implementation plan for the full tree/query/inspect/input/wait/capture/Golden/environment/perf/diagnostics/batch/test surface. Real input can test a disabled or occluded element at valid geometry; do not reject based solely on semantic enabled/visibility flags. Query point is read-only and never dispatches a click. Use actual rendered observation identity for location, explicit ambiguity/staleness, actual hit/routing result, and no unknown-action fallback.

Observation, tree/query/inspect, wait, capture, Golden, diagnostics, performance, environment and batches remain projections/operations of the same Runtime, not new engines. A rendered observation ties Scene/geometry/presentation/focus to its actual window/frame; a newer logical Scene and unrelated provider samples have separate versions. Return bounded summary by default, detail/full/paged data and artifact references on demand. Support ordered per-step receipts, configurable budgets, progress and reconnect using existing execution records. See [Runtime observation and synchronization contract](./DEV_RUNTIME_DESIGN.md) and [Visual Regression Testing](./product/features/FTR-TST-009-visual-regression-testing.md). Development eval/intervention, external tools, stress and production authorization retain their existing accepted boundaries.
