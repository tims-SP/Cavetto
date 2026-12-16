# Deterministic Recording & Time-Travel Debugging

> Implementation ordering is consolidated in [DEVTOOLS_IMPLEMENTATION_PLAN.md](DEVTOOLS_IMPLEMENTATION_PLAN.md). Local phase tables describe subsystem prerequisites and acceptance, not an independent active schedule. Current status belongs to the product catalog.
>
> **Engine note (2026-12-16):** active runtime recording/replay follows [SpiderMonkey](SPIDERMONKEY_RUNTIME_DESIGN.md); Hermes/HBC mentions below are historical records of the retired implementation.

- **Status:** Accepted design; actual implementation and verification are tracked in the product catalog.
- **Version:** 0.1
- **Authority:** Detailed contract for deterministic application recording, replay, and historical inspection
- **Parent architecture:** [Cavetto DevTools Control Plane](./DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md)
- **Runtime services:** [Cavetto Dev Runtime](./DEV_RUNTIME_DESIGN.md)
- **Persistence:** [Persistent Evidence Store](./PERSISTENT_EVIDENCE_STORE_DESIGN.md)
- **Evidence semantics:** [Runtime Evidence Event Catalog](./RUNTIME_EVIDENCE_EVENT_CATALOG.md)
- **Test semantics:** [GUI Testing, Debugging and Iteration](./GUI_TESTING_DEBUGGING_ITERATION_PLAN.md)
- **Live Development & Intervention:** [Live Development & Runtime Intervention](./LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md)
- **Debug-first test source:** [Debug-First Testing Standard](./DEBUG_FIRST_TESTING_STANDARD.md)
- **Product tracking:** FTR-DEV-007 in docs/product/catalog.json

## 1. Goal

Cavetto must be able to preserve a meaningful application execution and reproduce it later without depending on the original user repeating the same actions or the original external services returning the same results.

The target capability is **Deterministic Runtime Recording & Time Travel**:

1. Record the exact application artifact and execution environment identity.
2. Capture every supported non-deterministic input at the boundary where it enters the application.
3. Re-run the same application artifact in a fresh, isolated execution target.
4. Supply captured inputs in the original logical order.
5. Detect the first point where the new execution differs from the original.
6. Stop at a historical execution cursor and inspect supported runtime, framework, application, Redux, and UI state.
7. Create an immutable branch with explicitly replaced inputs and compare the new execution with the original.

This is an application/runtime replay system, not a screen recorder, a log viewer, a Redux action playback tool, or a CPU instruction-level debugger.

The first version targets reproducible application behavior across Cavetto's controlled Runtime boundaries. It does not promise that every OS, GPU, native process, or arbitrary JavaScript scheduling detail can be captured automatically.

## 2. Canonical terminology

| Term | Meaning | Important distinction |
|---|---|---|
| Trace | Causal evidence of operations, spans, events, state changes, and frames | Useful for diagnosis; not sufficient to reproduce execution |
| Recording | Immutable ordered record of a run's non-deterministic inputs, environment identity, and selected verification observations | Describes what must be supplied to reproduce the run |
| Replay Run | A new execution of the pinned application artifact using a Recording | May be identical, divergent, partial, unsupported, or failed |
| Replay Cursor | A logical position in the Recording/Replay event sequence | Not a CPU instruction pointer |
| Scenario | Independently initialized test setup, actions, synchronization, assertions, and cleanup | Verifies expected behavior; not the same as a Recording |
| Branch Replay | A new execution derived from an immutable Recording with explicit input overrides | Never mutates the parent Recording |
| Logical Checkpoint | A bounded application/provider/Scene snapshot used for comparison or test setup | Does not restore a live Hermes VM |
| VM Checkpoint | A fully restorable VM and host execution state | Deferred until proven for the pinned engine and platform |

The three concepts must remain separate:

- A Recording can reproduce an incorrect execution but does not know it is incorrect.
- A Replay Run establishes whether the recorded execution can be reproduced.
- A Scenario defines expected behavior and can fail even when replay is perfectly deterministic.

Scenario replay continues to use the existing Scenario Engine and lifecycle rules. Deterministic Runtime Replay is a lower-level execution capability that Scenario may consume when its declared environment requires it.

## 3. Architectural ownership

Recording and Replay are logical services inside the existing Cavetto Dev Runtime. They do not create a second control plane, another Evidence Store, a separate Hermes daemon, or a new application runtime.

| Responsibility | Owner |
|---|---|
| Start/stop recording, target binding, authorization, replay orchestration, cursor queries | Cavetto Dev Runtime |
| Actual user interaction, hit testing, focus, event routing, rendering | Existing GPUI Host Renderer |
| JavaScript execution, callbacks, jobs and scope inspection | Existing Hermes Runtime / Hermes Bridge |
| Framework-specific lifecycle and reactivity | Existing framework adapters |
| OS/device access and application HTTP egress | Rust Capability Registry, Dynamic Permission Engine and Network Gateway |
| Fixtures, dependency overrides, fault injection and controlled test time | Existing Test Control |
| Action/state observations for first-party apps | Registered application Debug Providers; first-party Redux adapter where used |
| Durable metadata and large artifact storage | Existing Persistent Evidence Store |
| CLI/MCP/Test SDK access | Existing shared Development Runtime protocol |

A Replay Target is an execution target managed by the same Dev Runtime and protocol. It may use a fresh Hermes VM and an isolated Host/Scene instance, but it does not own a separate Session/Lease system, inspector, trace store, or test engine.

The external Agent remains the planner. The Runtime exposes deterministic operations and may execute authorized Agent-provided JavaScript in an explicit Development Session. Record such execution as an intervention with its actual replay policy; do not claim deterministic replay for arbitrary code. The Runtime never autonomously edits application source.

## 4. Recording architecture

~~~text
Actual GPUI Host / Hermes / Framework / Capability Gateway
                         |
                Determinism Boundary
       +-----------------+-------------------+
       |                 |                   |
   Host Input       Hermes Inputs        External Ports
       |           Clock / Random       Network / Storage
       |           Timer / Scheduler    Native Capabilities
       +-----------------+-------------------+
                         |
                  Recording Collector
                         |
          Ordered Recording Journal / Segments
                         |
             Persistent Evidence Store
             +----------------------+
             | Recording Manifest   |
             | Sequence Index       |
             | Segment Artifacts    |
             | Integrity Metadata   |
             +----------------------+
~~~

The Determinism Boundary is the authoritative place where an input becomes visible to the application. Instrumenting a UI callback after it has already run, or recording a result after the next dependent task has started, is too late to guarantee replay order.

### 4.1 Recording Manifest

Every Recording is bound to an immutable manifest. At minimum it contains:

- recording ID and format version;
- Project identity, source revision, worktree/dirty-state digest and build provenance;
- application ID and Build Artifact digest;
- entry HBC digest and all required HBC/resource digests;
- Hermes Runtime binary/build identity and compiler identity;
- HBC bytecode version and compiler flags;
- framework and renderer adapter identities/versions;
- Cavetto Runtime, Host Renderer and Dev Runtime build identities;
- target platform, architecture, device/browser profile, locale, timezone and relevant environment capabilities;
- App Generation and Runtime Process Instance identity;
- capability manifest and each capability's Replay Policy;
- active Test Control manifest, fixture IDs and dependency override profile digests;
- capture policy, redaction policy, selected state-observation policy and recording sequence range;
- completeness state and any known unsupported/non-replayable boundaries.

A replay must load the exact recorded HBC and the matching compatible Hermes binary. It must not silently rebuild the current source and describe the result as reproduction of the historical execution.

A build Artifact and an Evidence Artifact remain different types. A Build Artifact is executable input; a Recording and its segments are diagnostic evidence.

### 4.2 Captured input families

| Input family | Required recording facts |
|---|---|
| GPUI Host input | Normalized pointer, keyboard, text, touch, scroll, drag and focus event; target identity; Scene revision; input order |
| Logical clock | Runtime-managed clock reads/advances and the clock domain |
| Randomness | Results or state for Runtime-managed random sources, including source identity |
| Timers | Schedule, cancel, due position and trigger order for Runtime-managed timers |
| Async task completion | Captured external completion result, rejection/cancellation, and delivery order |
| Network Gateway | Request identity/metadata, response or error, redirects, cancellation and delivery order |
| Storage and persistence | Read result, write result, commit/failure outcome and ordering |
| Native capabilities | Permission result, capability return/error, and replay policy |
| Test Control | Fixture/override activation, fault trigger, hook result and teardown |
| Runtime/framework boundary | Callback delivery, framework flush, selected State hashes/diffs, Scene revisions and frame associations |

Recording does not require a payload for every internal deterministic function call. Pure deterministic work is reproduced by executing the application again.

For async operations, the captured result and the point/order at which it is delivered are both necessary. Recording only a final result while allowing the replay scheduler to choose a different delivery order is insufficient.

### 4.3 Replay Policy

Every exposed capability and external dependency declares one policy:

| Policy | Contract | Replay behavior |
|---|---|---|
| Deterministic | Same declared input produces the same result without external state | Re-execute normally |
| CaptureResult | Result depends on external state | Capture result and return it at the recorded boundary |
| Virtualized | Runtime provides a controllable implementation | Replay using the same logical clock/storage/scheduler abstraction |
| ReplayStub | App has a registered deterministic substitute | Activate the declared replay provider and record its identity |
| NonReplayable | No safe or complete capture/replay contract exists | Mark the Recording/replay capability partial or unsupported |

Policy registration remains the strict-replay boundary. Authorized dynamic hooks and function replacements may explore hidden behavior in a development branch; record origin and do not claim complete replay without evidence.

A missing policy, uncaptured result, unsupported callback source, or redacted value required by application logic must make replay completeness partial or incomplete. The Runtime must never silently invent an input.

### 4.4 Ordered journal and loss semantics

A Recording has its own monotonically increasing 64-bit recording sequence. It is distinct from:

- producer-local sequence;
- monotonic timestamp and clock ID;
- Evidence Store transaction sequence;
- Operation ID or Trace event order.

The Recording sequence is the authoritative total order for replayable inputs. Explicit causal links remain separate and must not be inferred from timestamp proximity.

Use bounded, immutable segments with sequence ranges, event count, payload digest, format version and content-addressed artifact references. The SQLite store indexes the manifest, segment metadata, replay runs and causal relationships. High-frequency input records and large captured payloads belong in the segment journal/artifact path, not as one SQLite row per CPU instruction or one generic JSON event per variable.

A replay-critical input must be accepted by the Recording Collector before the application consumes it. Producers may use a bounded recorder-owned journal and dedicated writer lane; they must not perform SQLite transactions on the GPUI or Hermes owner thread.

If the journal is full, an append fails, a sequence gap appears, a segment checksum fails, or the process exits before a segment is finalized, the Recording becomes incomplete. The policy is explicit backpressure or stop-and-mark-incomplete, never silent loss while still claiming a complete recording. Durability/flush points and their performance cost must be measured before implementation acceptance.

## 5. Replay execution

### 5.1 Replay Target

A strict Replay Run:

1. Validates manifest and segment digests.
2. Resolves the exact Build Artifact, HBC, Hermes binary and adapter identities.
3. Creates a fresh, isolated Replay Target with a new VM and generation-scoped handles.
4. Installs declared Replay Policy implementations before application initialization.
5. Initializes the same application entry bundle.
6. Replays captured GPUI input through the Host event path, not by directly invoking framework callbacks.
7. Replays captured network/storage/native results at the declared capability/dependency boundary and suppresses real external side effects.
8. Reproduces timer and supported async completion ordering through Runtime-owned scheduler hooks.
9. Compares selected action, state, provider, Scene and frame observations.
10. Stops on the first deterministic divergence or reaches the requested cursor/end.

The Runtime must not repeat live network requests, write to real application storage, send notifications, alter permissions, or repeat other external side effects during a strict Replay Run. Those calls are intercepted only at registered capability/dependency boundaries and receive recorded results or declared replay substitutes.

### 5.2 Replay outcomes

Use explicit outcomes:

- identical: all required inputs were present and selected verification checkpoints matched;
- diverged: execution reached a comparable point but a required order/value/state digest differed;
- partial: some declared boundaries were not capturable or replayable;
- unsupported: the target lacks a required Replay capability;
- failed: Runtime/VM/Host infrastructure failed before a meaningful comparison.

The result also carries Recording completeness, the last matched sequence, first divergence sequence, missing capability/input references, and evidence status. Operation Status, Replay Outcome and Evidence Status remain independent.

A successful process launch is not a successful Replay Run. A matching final screen alone is not proof of deterministic execution.

### 5.3 Determinism levels

The implementation should prove capabilities incrementally:

| Level | Capability | Acceptance scope |
|---|---|---|
| R0 — Boundary inventory | All relevant capability inputs have a declared Replay Policy | No hidden boundary is treated as deterministic by assumption |
| R1 — Dependency replay | Network, storage and registered dependency results replay in recorded order | A new VM receives the same external results without repeating live side effects |
| R2 — Logical time | Runtime-managed clock, random sources and timers replay | The same HBC observes matching logical-time/random/timer inputs |
| R3 — Async scheduling | Registered task completions and delivery order replay | A known async race reproduces the same Action and State sequence |
| R4 — Application replay | The same HBC and Host input path reach matching selected State/Scene observations | The end-to-end application bug is reproduced and divergence is detected |

The levels describe demonstrated capability, not general claims about all platform APIs. Per-target support is reported separately.

## 6. Time-Travel Inspector

### 6.1 Logical cursor, not reverse CPU execution

The first version provides logical time travel over Recording sequence positions and validated pause points.

Backward navigation means creating or reusing a Replay Target and replaying from the origin (or a proven checkpoint) to an earlier cursor. It does not mean the Hermes VM can reverse arbitrary instructions or restore any prior stack frame.

At a cursor where the Replay Target is safely paused, the existing Inspector and Hermes Debugger can expose:

- selected registered application and framework provider values;
- Redux Store state and the State version/hash;
- Scene revision and selected semantic node state;
- active call stack, lexical scopes, locals and closure bindings when the pinned VM/HBC exposes them;
- relevant Action/Span/Dependency/Host events and causal links;
- actual frame/observation references when supported.

A value is shown only if it is actually available at that pause. Preserve distinctions such as unavailable, redacted, optimized-out, out-of-scope and not-captured.

No continuous full-heap serialization or continuous polling of all local variables is introduced.

### 6.2 Timeline

The timeline is a query projection over Recording sequence records, Trace/Span evidence, state observations and frame references. It may present lanes for Host Input, Hermes execution boundaries, Redux/Application State, External I/O, Scene/Frame and selected object watches.

Timeline display order uses the Recording sequence when the item belongs to a Recording. Cross-stream Trace relationships use explicit causal links and preserve producer/clock identity.

The timeline must display gaps, redaction, unsupported boundaries, segment integrity failures and capture loss. It must not interpolate missing events.

### 6.3 Watch and first divergence

Watch supports three scopes:

- Redux Store paths through the Redux adapter;
- registered Debug Provider fields with declared watch/history support;
- active runtime locals through pause-scoped debugger inspection (SpiderMonkey `Debugger` API in the current implementation; Hermes `DebuggerAPI` is the historical equivalent).

The Runtime may calculate a first-divergence report by comparing the original Recording's checkpoint hashes with a Replay Run's matching checkpoints. It reports the earliest comparable mismatch and its supporting evidence. It does not infer the cause from nearby timestamps; the Agent uses Trace and causal links to investigate the divergent boundary.

## 7. Branch Replay

A parent Recording is immutable.

A Branch Replay records:

- parent Recording ID and digest;
- fork cursor/sequence;
- exact artifact/runtime identity;
- overridden Replay Policy inputs and their provenance;
- new branch input sequence and resulting evidence;
- branch outcome and divergence points.

Exploratory branches may replace inputs, execute authorized JS, modify state/paused variables, install dynamic dependencies/hooks or perturb scheduling. Strict replay requires independently reconstructible interventions and verified effects.

A branch is a new execution with explicit test/debug intervention provenance. It is never presented as what happened in the original recording and never modifies original event segments.

## 8. Snapshot and checkpoint policy

Keep these concepts separate:

| Snapshot | Contents | Initial role |
|---|---|---|
| Heap Snapshot | JS heap object graph and references | Memory/retention diagnostics only |
| Logical Checkpoint | Selected Redux/provider/Scene/Host/environment state and hashes | Comparison, scenario setup and replay acceleration experiments |
| VM Checkpoint | Restorable VM heap, stack, job queues, timers, host references and native resource state | Deferred research; not required for R0–R4 |

A Heap Snapshot is not a resumable Hermes VM image. A Logical Checkpoint is not a VM Checkpoint.

Do not begin by modifying Hermes GC or attempting a full heap dump/restore. R0–R4 must first work from a fresh VM and deterministic input replay. Only then investigate VM checkpointing and its native resource restore contract.

Native instruction-level time travel is a separate capability. Linux rr and Windows TTD may be used as platform-specific investigation/debugging backends for Rust/C++ host failures, but they are not dependencies of the cross-platform Cavetto Replay protocol and do not imply iOS/Android/Web support.

## 9. First-party Redux Toolkit integration

Cavetto first-party application templates use Redux Toolkit as the default business/application state-management standard. This is not a Runtime dependency and does not force third-party applications to adopt Redux.

The first-party adapter is owned by the separate [Test Coverage and Generative Testing Design](./TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md) and integrates through registered Debug Providers and the common Evidence Collector.

Recording rules:

- Record Action type, request/task identity, origin, selected redacted payload summary and Action order.
- Capture bounded before/after State diffs and selected stable checkpoint hashes.
- Correlate Listener Middleware tasks and registered dependency calls with spans and explicit causal links.
- Treat Redux observations as verification evidence, not as a substitute for capturing external inputs.
- During Replay, execute the original application and supply recorded external inputs. Do not replay by blindly dispatching the saved Redux Action list; that bypasses the user/Host/framework/business path being reproduced.
- RTK Query networking must use the Cavetto Network Gateway boundary. Replay substitutes responses at that registered boundary.
- Each Application Instance owns its own Store. Do not share a process-global Store between logical applications.

Do not dispatch Redux actions for every animation frame, pointer move, scroll sample or transient input. High-frequency interaction and motion belong to the Host/Motion runtime path and are captured only when a Scenario/Recording declares them relevant.

## 10. Privacy, security and performance

Recordings can contain source identities, UI text, network data, storage values, user input and capability results.

- Recording is opt-in and development/test-profile only in the first implementation.
- Use field-level classification and redaction before data leaves the provider/capability boundary.
- Never store authentication tokens, passwords, private keys or session credentials in plaintext Recording artifacts.
- If a redacted value is required to reproduce logic, strict replay is partial unless an approved encrypted capture or explicit synthetic replay fixture supplies it.
- Encrypt sensitive Recording artifacts at rest where the selected environment supports a user-controlled key; do not bundle keys into the Recording.
- Enforce size limits, retention, pin/unpin, export authorization and access auditing.
- Bind every Replay Run and branch to the original artifact digest and input digest.
- No raw debugger socket. Authorized exploratory branches use shared Runtime development execution; strict replay cannot silently inherit dynamic interventions.
- A strict replay provider must reject unregistered side effects rather than passing them through to the real OS/service.

Measure recorder overhead, journal append latency, queue depth, flush/segment finalization latency, memory pressure, storage growth, GPUI frame impact and Hermes callback impact. No universal numeric budget is assumed before measuring representative workloads.

## 11. First feasibility experiment and acceptance

Use one known asynchronous race as the first vertical slice:

~~~text
Search A -> request A
Search B -> request B
Response B arrives first
Response A arrives second
Old response incorrectly overwrites new state
~~~

The experiment must demonstrate:

1. Real GPUI input is captured before it is consumed by the Host event route.
2. Network request/response identity, payload and delivery order are captured at the Cavetto Gateway.
3. Clock/timer/scheduler inputs used by the test are controlled or explicitly reported as missing.
4. A fresh Hermes Runtime loads the exact original HBC and matching engine.
5. Replay does not issue the original network/storage side effects.
6. Redux Action sequence, selected State hashes and Scene revisions match the original run.
7. If replay differs, the first mismatch sequence and supporting evidence are reported.
8. The Replay Target can pause at a supported event cursor and expose real available values through Inspector/Debugger.
9. A branch can replace the response/order while retaining the immutable parent Recording.
10. Recorder failure, loss, redaction or unsupported boundaries prevent an identical/complete claim.

R0–R4 remain unimplemented until executable acceptance evidence exists. Documentation or a deterministic Scenario alone does not pass the Recording/Replay feature.

## 12. Implementation sequence

| Stage | Work | Exit evidence |
|---|---|---|
| R0 — Boundary feasibility | Audit pinned Hermes, HBC, timers/jobs, Gateway, storage and Host boundaries; define Replay Policy registry | Capability matrix with known gaps; one controlled async race instrumented |
| R1 — Recording journal | Manifest, ordered sequence, segment writer, integrity and loss semantics | Complete/incomplete recordings survive the declared crash/flush tests |
| R2 — Dependency and logical-input replay | Fresh VM, pinned artifact, captured Gateway/storage/native outcomes, virtual clock/random/timer | Deterministic replay of the async race with side effects suppressed |
| R3 — Application replay | Real Host input route, Runtime scheduler and state/Scene verification | Same HBC replays selected operation and detects first divergence |
| R4 — Time-Travel Inspector | Replay cursor, pause/inspect, watch, timeline, first-difference query | Agent can investigate original failure and inspect supported variables at a historical cursor |
| R5 — Branch and checkpoint research | Immutable branch overrides; investigate restorable VM checkpoints | Branch evidence is isolated; checkpoint claims have executable restore proof |
| R6 — Native investigation | Optional per-platform native recording adapters | Separate target capability and native-debug evidence; no cross-platform claim by inheritance |

## 13. Explicit non-goals

- Full CPU instruction recording or instruction-level reverse execution in the cross-platform first version.
- Continuous full Hermes heap dumps.
- Treating Heap Snapshot or Redux State Snapshot as a resumable VM Checkpoint.
- Claiming arbitrary heap or paused-frame edits are automatically reproducible deterministic inputs.
- Replaying real network, storage, permission, notification, file-picker or device side effects.
- Claiming strict replay for unregistered native/OS/external-process behavior.
- Making rr/TTD available as a common dependency on every platform.
- Replacing Scenario IR, Test Control, Trace, or the Persistent Evidence Store.

## Runtime Intervention Provenance

A Recording/Replay input stream must preserve the origin of each controlled intervention. Provider field edits, Store Action dispatches, Fixture activation, Stub/Fake/Mock responses, Spy observations and Fault Injection are not ordinary user actions or real external service responses.

Record intervention identity, scope, boundary, source/configuration digest, actor, activation/expiry and actual result/order. Strict Replay applies manifest-declared reproducible inputs or reports partial/unsupported; exploratory branches may use dynamic JS and mutation, with separate outcomes and immutable parent Recording.

A debugger variable write or an experimental live function edit is not automatically replayable. If the relevant state mutation cannot be reconstructed at a declared boundary, the Recording is partial/unsupported for that replay claim.

## Host input, rendered observation and visual replay refinement

Extend the existing determinism boundary rather than adding a replay engine. Record normalized actual Host input (requested locator/point, resolved point, input device/sequence, timing, target/window/generation, real routing and receipt correlation) and environment/fixture/dependency/clock provenance. Direct framework.invoke, state interventions, MotionDomain algorithm simulation and physical OS input have distinct origin/evidence. The existing Motion-only trajectory path must not claim actual GPUI input replay. Replay actual Host input through the same validated Window dispatcher when supported, detect target/frame/state divergence, and report unsupported input or lossy recording honestly. Record capture/profile and rendered observation references for visual checkpoints; animation Golden samples use the specified virtual time and matching actual rendered frame. Live Resume, declared fixture/state rebuild, fresh-VM recording replay and explicit restart are different recovery levels; no arbitrary Hermes closure, GPU memory or native connection restore guarantee. See [DT6](./DEVTOOLS_IMPLEMENTATION_PLAN.md) and [Visual Regression Testing](./product/features/FTR-TST-009-visual-regression-testing.md).
