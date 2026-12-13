# Live Development & Runtime Intervention Design

> Implementation ordering is consolidated in [DEVTOOLS_IMPLEMENTATION_PLAN.md](DEVTOOLS_IMPLEMENTATION_PLAN.md). Local phase tables describe subsystem prerequisites and acceptance, not an independent active schedule. Current status belongs to the product catalog.

- **Status:** Accepted architecture; implementation and verification are tracked in `docs/product/catalog.json`
- **Version:** 0.1
- **Product scope:** Live application debugging, bounded runtime intervention, and application artifact updates
- **Runtime authority:** [Cavetto Dev Runtime](./DEV_RUNTIME_DESIGN.md)
- **Control plane:** [DevTools Control Plane](./DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md)
- **Test discipline:** [Debug-First Testing Standard](./DEBUG_FIRST_TESTING_STANDARD.md)
- **Recording:** [Deterministic Recording & Time Travel](./DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md)
- **Product tracking:** FTR-DEV-009 and FTR-DEV-010 in `docs/product/catalog.json`

## 1. Purpose

Cavetto DevTools is a live application development and debugging system. It must work when an application is started normally and no test is running. A developer or external Agent can attach to the live application, inspect it, pause execution, investigate a defect, apply a bounded diagnostic intervention, update application code, and continue observing the same development activity.

Testing is one consumer of these capabilities, not the owner of the debugging system.

The design has three connected capabilities:

1. **Live Development Session:** one shared identity for a running application and its observations, debug state, operations, interventions, code revisions, Recordings and attached Test Runs.
2. **Runtime Intervention:** authorized, scoped and auditable changes used to explore a state or dependency condition without pretending that the change came from normal user behavior.
3. **Application Update Protocol:** a controlled path for applying a newly built application artifact, first through safe reload and then through framework-supported module updates.

All three extend the existing Rust Development Runtime. They do not create a second debugger, Agent runtime, test engine, JavaScript runtime, Scene tree or evidence database.

## 2. Non-negotiable boundaries

1. CLI, MCP, human development UI and Test SDK use the same versioned Rust Runtime operations, permissions, receipts and Evidence Store.
2. The actual application continues to execute in the existing Hermes/framework/Scene/GPUI Host path.
3. UI behavior claims use actual GPUI Host input. Direct framework callback invocation or Scene mutation is not proof of a real UI action.
4. Inspection is read-only by default. Typed, registered interventions remain preferred for repeatable tests; explicitly authorized development execution also permits exploratory arbitrary JavaScript and live variable/state edits.
5. An intervention is never represented as ordinary user input or normal production dependency behavior.
6. Durable application source editing and building remain the responsibility of the developer's authorized coding/build tools. Normal Artifact activation uses verified build identity; temporary development source execution is an explicitly authorized diagnostic path, not an Artifact commit.
7. Module updates are accepted only at safe, verified framework/runtime boundaries. A successful build does not imply that a module can be safely hot-replaced.
8. An explicitly enabled, authenticated Development Session grants its authorized Controller/Owner full target-application JavaScript execution (including host eval_source and paused-frame evaluation), variable/state mutation, temporary function/code changes, and diagnostic experiments supported by the actual engine. Do not require every experiment to be pre-registered or typed at the application level. Keep the transport, target/session authorization, owner-thread execution, resource accounting, provenance and honest results explicit. This is a trusted development-only capability, not a production application API, not an Observer capability, and not authorization for another app or unrelated OS resources. Ordinary application execution remains HBC-first; the isolated EvalWorker remains isolated. Arbitrary native pointer access, Rust closure invocation and OS shell/filesystem control are not implied by this JavaScript permission.
9. Debug instrumentation and intervention controls are disabled in Release by default. The runtime reports unsupported capabilities honestly.
10. Every intervention and code update has provenance, an operation receipt and correlated evidence.

## 3. Canonical identities and lifetimes

Keep these identities distinct:

| Identity | Meaning | Lifetime |
|---|---|---|
| Project / Worktree | Source tree, revision and dirty-state identity | Source/build activity |
| Target Environment | Platform, device/profile, runtime capabilities and environment configuration | Target |
| Runtime Process Instance | One Dev Runtime process lifetime | Process |
| Development Session | Logical developer/Agent activity that can span App Generations | Persistent session |
| App Generation | One application VM/host incarnation; full reload/restart creates a new generation | VM/application incarnation |
| Artifact Revision | Immutable complete build artifact identity | Build artifact |
| Code Revision | Active source/build revision within the current App Generation | Successful update |
| Module Revision | Per-module code identity within a Code Revision | Module update |
| Debug Pause | One actual VM stop, with pause-scoped frame/scope handles | Until resume, update or generation change |
| Runtime Intervention | One declared diagnostic/test change with scope and expiry | Operation, Session or Test Run |
| Test Run | One execution of a repository-owned test against a Development Session | Run |
| Test Step | One inspectable unit of work inside a Test Run | Step |

A **full App Reload** creates a new App Generation. A successful **module hot update** creates a new Code Revision and changed Module Revisions inside the existing App Generation only when the framework adapter proves that this can occur without replacing the VM/host incarnation. A module update must not silently masquerade as a full reload, and a reload must not masquerade as an in-place HMR update.

Object handles and semantic references must carry the relevant generation/revision identity. Handles affected by a module update are invalidated or refreshed. A Hermes pause and its frame/scope selectors must never be carried across a code update; an active pause blocks a module update until it is safely continued or explicitly cancelled.

## 4. Unified Live Development Session

The Development Session is the common context for interactive debugging, Agent exploration and automated testing.

It owns or references:

- selected target, Runtime Process Instance and current App Generation;
- current Artifact/Code/Module Revision identities;
- Controller/Owner leases and operation authorization;
- UI observations, Scene revisions, frames and semantic target references;
- Inspector handles, Provider snapshots, Hermes pauses and breakpoints;
- operation receipts, structured diagnostics, Trace and Evidence;
- active Runtime Interventions and their provenance/expiry;
- attached Test Runs and their step cursors;
- Recordings and Replay Runs associated with the Session.

A developer may use the CLI without creating a Test Run. An Agent may explore a bug interactively, install a temporary Mock, inspect the application, and reload code. Later, a Test SDK client may attach a Test Run to the same Session. These are not separate application states or separate debugging backends.

The Session is an identity and coordination boundary; it is not a promise that every old VM handle survives a reload, process restart or module update.

## 5. Runtime Intervention model

Runtime Intervention is the common category for bounded changes introduced by a developer, Agent or Test SDK to diagnose a running application.

### 5.1 Intervention families

| Family | Intended use | Authoritative application boundary |
|---|---|---|
| Provider Field Edit | Change a field explicitly declared editable by an application Debug Provider | Provider-owned validate/read/write API |
| Store Action Dispatch | Dispatch a normal application state action to explore a business-state transition | Registered state-library adapter, such as the first-party Redux Toolkit adapter |
| Debugger Variable Write | Change a local/closure variable in a genuinely paused frame | Hermes Debugger API, only after exact engine/API feasibility is proven |
| Fixture | Establish controlled initial or diagnostic data | Registered Fixture Provider |
| Stub | Return a configured result from a declared dependency port | Dependency port |
| Fake | Replace a dependency with a deterministic behaviorally useful implementation | Dependency port |
| Mock / Spy | Record or validate dependency interactions | Dependency port |
| Fault Injection | Inject bounded delay, timeout, rejection, disconnect or declared error | Dependency port / Test Control |
| Clock / Random / Scheduler Control | Control supported logical-time or task-delivery inputs | Registered Runtime/Test Control boundary |

These mechanisms have different semantics and must retain their separate provenance. Add unrestricted target-VM JavaScript evaluation as a development intervention; do not force exploratory code to masquerade as a Provider edit.

### 5.2 Editing application state

The preferred edit order is:

1. **Dispatch a normal application Store Action** when the desired state transition has an existing action/API. This preserves the application's reducer/update path and can be observed through Action/State evidence.
2. **Use a registered Debug Provider field editor** for a deliberately exposed diagnostic field. The Provider declares a field schema, read/write permission, validation, revision check and post-write readback.
3. **Use a framework-specific supported editing API** only where the corresponding adapter explicitly advertises it and provides the same typed receipt.
4. **Treat Hermes local/closure variable writes as experimental.** The current bridge proves scope reading and pause/step plumbing, not that all locals can be safely written. Variable write support requires a pinned-Hermes proof for mutability, frame lifetime, optimized-out values, closure bindings, type conversion and safe owner-thread execution.

Typed Provider/Store edits preserve their own invariants. Authorized development JavaScript may deliberately bypass normal business transitions for diagnosis; such execution is an intervention, not normal behavior, and cannot bypass Host Capability authorization.

A Provider field edit uses optimistic concurrency: include the value/revision observed before editing, reject if the Provider revision changed, validate the new typed value, write through the owner, then read back the effective value. The receipt reports requested value and actual readback separately; Providers may normalize, reject or overwrite a proposed value.

A debugger variable write is permitted only for an active pause and a variable the engine explicitly reports writable. The operation is bound to the exact App Generation, Code Revision, pause ID, frame and scope. A successful write invalidates the affected snapshot and requires a fresh read. The feature remains unsupported on targets or HBC profiles that cannot prove these semantics.

### 5.3 Fixtures and dependency overrides in live development

Existing Test Control Fixture and dependency-port mechanisms should be reusable from a normal Development Session as well as from a Test Run.

Scopes are explicit:

- **operation scope:** one bounded operation or request;
- **Session scope:** interactive exploration until removed, expired or Session teardown;
- **Test Run scope:** automatically installed for a Test Run and removed during its teardown;
- **target scope:** only when a deliberately configured local development target requires it; never implied by default.

A manual CLI Mock and a Test SDK Mock call the same Runtime provider operations. The CLI does not implement its own interception engine.

Repeatable overrides occur at declared dependency ports. Authorized development JavaScript may additionally install temporary application-level hooks or function replacements for exploration; record their effects and scope. Do not bypass the Rust Capability Registry, Dynamic Permission Engine or Network Gateway. A fake HTTP dependency is not permission to make an otherwise unauthorized real network request. An OS permission prompt/result must not be falsified as a production permission grant.

Fixture data should be schema-validated and bounded. Large fixture assets are content-addressed artifacts; do not send arbitrary unbounded payloads in control-plane requests.

### 5.3.1 Stress and performance exploration

Test Control also drives load, stress, soak and compound-failure exploration under [Test Coverage & Generative Testing Design](./TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md). Dynamic JS handlers, stateful Fake/Mock, large fixtures, multiple fault rules and concurrent workloads share the Development Session. Use task-configurable execution, concurrency, duration, memory, source and output budgets; defaults are not fixed product ceilings. Reuse existing Development Operation/Test Run/Scenario boundaries for development long jobs with progress, reconnect, cancellation where supported and actual outcome recovery. Application Tasks remain provider-owned; follow [Application Task & Event Design](./APPLICATION_TASK_EVENT_DESIGN.md) for production task ownership. Transport timeout is not execution cancellation. Distinguish virtual-time exploration from real-clock performance.

### 5.4 Intervention lifecycle and provenance

Each intervention has at least:

- intervention ID, type and schema version;
- Project, Session, App Generation, Code Revision and optional Test Run/Step;
- target Provider/field/dependency port;
- actor and channel (developer, Agent, Test SDK; CLI, MCP, SDK);
- reason and declared expected effect;
- scope, activation time, expiry and teardown policy;
- before revision/value where safe, requested value/configuration digest, and actual after/readback;
- authorization decision, operation receipt, Trace and Evidence references;
- rollback/revoke status and reason.

Lifecycle:

`proposed -> validated -> activation_requested -> active -> applied/observed -> expired | revoked | rolled_back | failed`

Record the intervention request before applying a critical change. If required evidence cannot be durably recorded, reject the intervention rather than applying an untraceable change. For rollback, compare the current value/revision with the value/revision written by the intervention; do not blindly overwrite intervening user/application changes.

Every state edit, Fixture, Mock, Fake, Fault Injection, Store dispatch, debugger variable write and development JavaScript execution is marked as an intervention in Trace. Normal-user-behavior assertions must either run without interventions or explicitly identify which interventions are legitimate test preconditions. Record intent before execution and actual outcomes afterward, including unknown/partial effects.

### 5.5 What intervention does not mean

- A Store Action dispatch is not a real UI interaction.
- A Fixture is not proof that a user created the data.
- A Stub response is not a real service result.
- A direct state edit is not proof of the normal state transition.
- A debugger variable write is not a production code path.
- A test-only route entry is not proof of user navigation.

Those distinctions are required for correct Replay, Scenario and Coverage semantics.

## 6. Application Update Protocol

Application Update manages verified Artifact transitions. Authorized temporary source execution and edits are separate interventions. Application update is distinct from native Host/backend deployment: it does not load or hot-swap GUI engines. An Artifact must be compatible with the active target and Host; native backend changes normally require a new Host build/deployment. [UI Backend Architecture](UI_BACKEND_ARCHITECTURE.md) reserves this boundary without changing current GPUI HMR or the Update Protocol.

### 6.1 Source edit, build and activation boundary

1. The developer/Agent edits repository source using its normal authorized coding tools.
2. The project build system compiles an immutable Artifact with source revision/dirty digest, build profile, module manifest, dependency/build provenance, source-map identity, framework/Hermes/compiler identity and content digests.
3. The build system publishes or passes the Artifact reference to the Dev Runtime.
4. The Runtime validates target compatibility, artifact integrity and available update mode.
5. The Runtime coordinates reload or module update through the existing application/framework adapters.
6. The Runtime verifies the result and returns an update receipt linked to the previous and new Artifact/Code/Module Revisions.

Normal Artifact activation requires verified build identity. Authorized development source evaluation and temporary module edits are permitted separately and must not be represented as a verified Artifact activation without the corresponding validation. This does not add a shell or filesystem browser.

### 6.2 Update modes

| Mode | Behavior | State preservation claim |
|---|---|---|
| Full Reload | Replace the current application incarnation using a complete Artifact | New App Generation; state is reset or restored only by an explicit declared mechanism |
| Framework Refresh | Ask the active framework adapter to refresh supported components/modules | Adapter-specific; must report preserved/reset/recreated state |
| Module HMR | Replace an accepted module and propagate updates through the dependency graph | Preserve only state covered by verified framework/module update boundaries |
| Live Function Edit | Experimental debugger edit of one paused function body | Not a default product capability; no general state-preservation promise |

The first implementation target is reliable **Full Reload** with exact artifact identity and a verifiable update receipt. Module HMR follows after the build system emits a trustworthy module graph/source-map manifest and the framework adapters implement an update contract.

Do not require a generic native bytecode patcher. Authorized developer source evaluation and temporary function replacement are allowed for experiments; verified Module HMR still requires actual module boundaries and truthful state-preservation results. Framework update behavior belongs to the active Solid adapter and must be reported as an adapter capability.

### 6.3 Module update transaction

A Module HMR request follows:

`requested -> artifact_validated -> update_planned -> quiescing -> applying -> verifying -> committed`

Terminal alternatives are `rejected`, `escalated_to_full_reload` or `failed`.

Before applying:

- verify old/new Artifact and module digests;
- verify source-map/module identity and target adapter capability;
- identify changed and affected dependents;
- check accepted HMR boundaries and declared dispose/accept callbacks;
- reject or defer when the Hermes VM is in an active pause or an unsafe execution state;
- determine whether affected component state must be preserved, migrated, reset or recreated;
- ensure external side effects are not silently repeated by module initialization.

During and after apply:

- execute adapter update work on the correct framework/VM owner thread;
- do not expose a partially applied module graph as committed;
- verify framework flush, Scene revision and frame where supported;
- check registered health invariants and report preserved/reset/recreated state;
- persist the update receipt before reporting committed;
- if the adapter cannot safely recover, start a full reload from the previous or new complete Artifact according to the declared policy. Do not claim an atomic rollback if irreversible side effects already occurred.

A module update does not automatically create a new App Generation. It advances Code Revision and the affected Module Revisions. A Full Reload creates a new App Generation. This distinction prevents code identity and VM/process identity from being conflated.

### 6.4 Source map and debugger identity

Every active Code Revision is bound to the source/build/HBC/Hermes/compiler and source-map identity used to produce it. Breakpoints and frames are valid only against their matching revision. An update invalidates source locations, pause contexts and object/inspection handles whose underlying modules or providers changed. The Runtime must never display the new source next to an old frame as though they matched.

## 7. CLI, MCP and Test SDK surface

All entry points call the same typed Runtime protocol. The following are **planned command families**, not claims about the current CLI:

| Command family | Purpose |
|---|---|
| `cavetto-dev state` | Read state, list editable Provider fields, edit declared fields, dispatch Store Actions and inspect readback |
| `cavetto-dev fixture` | List/apply/remove scoped Fixtures in a live Session |
| `cavetto-dev mock` | List/install/inspect/remove dependency Stub/Fake/Mock/Spy/Fault profiles |
| `cavetto-dev debug` | Existing pause/stack/scope/step operations plus capability-gated variable write experiments |
| `cavetto-dev app update` | Validate Artifact, request full reload, request supported module update and inspect update receipt |
| `cavetto-dev intervention` | Inspect intervention history, revoke or safely roll back an intervention |
| `cavetto-dev record/replay` | Use the existing accepted Recording/Replay design |
| `cavetto-dev test` | List/inspect/pause/resume/abort Test Runs and inspect step evidence |

The current CLI command baseline remains the actual source in `crates/cavetto-dev-cli/src/main.rs`. Do not add command handlers before the corresponding typed Runtime operation, schema, authorization, receipt, evidence and tests exist. MCP and Test SDK expose the same Runtime behavior; no entry point owns its own implementation.

## 8. Security and performance

- Development control is disabled in Release by default.
- State editing and intervention use Controller authorization; lease transfer/revocation invalidates pending mutations.
- Provider field schemas declare editable values, validation, redaction and maximum payload size.
- Sensitive values are redacted before remote inspection or Evidence persistence.
- No raw pointer, JSI object, Hermes ProgramState, stack frame reference or VM object crosses the Runtime protocol.
- Debug Pause is short-lived and watchdog-controlled; code update must not occur against an active stale pause.
- Session/Test Run interventions have explicit configurable lifetime and teardown; report partial or irreversible effects honestly.
- Critical intervention/update receipts use write-before-apply semantics.
- Recorder and Evidence write queues never perform SQLite transactions on the Hermes or GPUI owner thread.
- Dev/Debug/Test instrumentation overhead is measured. Release builds do not inherit development-only capture cost.
- Update artifacts and source maps are content-addressed and verified before activation.

## 9. Implementation and acceptance sequence

| Phase | Work | Acceptance evidence |
|---|---|---|
| L0 — Live Session capability inventory | Reconcile actual CLI/RPC/Runtime capabilities; report supported/unsupported by target | One capability report reflects real Runtime source and platform build |
| L1 — Unified intervention contract | Define intervention envelope, scope, authority, lifecycle and write-before-apply rules | Schema validation, lease denial, expiry, evidence failure and rollback-conflict tests |
| L2 — Provider/Store editing | Add provider-declared field edit and normal Store Action dispatch; verify readback | CAS conflict, invalid value, provider normalization and redaction tests |
| L3 — Live Test Control | Expose existing Fixture/Stub/Fake/Spy/Fault mechanisms to interactive Session scope | CLI and Test SDK install identical providers; scope teardown is verified |
| L4 — Debugger variable-write feasibility | Audit the pinned Hermes DebuggerAPI and implement a focused proof only if safe | Exact engine/HBC test covers locals, closure bindings, immutable/optimized-out values and stale pause |
| U0 — Artifact identity | Build manifest, module graph, sourcemap digest and source/build/HBC identity | Artifact mismatch rejected before activation |
| U1 — Reliable Full Reload | Bind the current `session.hot_reload`/reload operation to exact Artifact identity and new App Generation receipt | Reload receipt reports artifact, generation change, frame and stale-handle invalidation |
| U2 — Framework update contract | Define per-framework accept/dispose/state outcome and failure rules | Conformance contract for the supported application framework; unsupported paths explicit |
| U3 — Module HMR | Implement accepted module boundaries and revision tracking | Changed module updates without restarting VM only where adapter proof passes; failure escalates safely |
| U4 — Live Function Edit research | Test pinned Hermes limits without exposing a general RPC | Capability report and benchmark; not a release blocker |
| U5 — Update recovery | Verify failed partial updates and full-artifact recovery | No partial state reported as committed; irreversible effects explicitly identified |

The first useful interactive slice is a running Settings/Retry application: attach without a Test Run, inspect the Save operation and provider state, install a Session-scoped storage Fake/Fault, observe error/loading/retry behavior, update source, reload, then remove the intervention and verify clean state.

## 10. Explicit non-goals

- No separate Agent runtime, GUI driver, inspector, debugger, test runner or Evidence Store.
- No raw heap patching API is required; authorized JS execution and debugger writes may change application objects for diagnosis.
- No production or unauthenticated evaluation endpoint; authorized development JavaScript execution is an explicit product capability.
- No promise that every local variable is writable.
- No requirement to build a generic native bytecode patcher; temporary development function replacement is permitted where supported.
- No promise of cross-framework identical HMR state-preservation behavior.
- No false claim that an intervention is a real user action or production dependency result.
- No mandatory external-tool dependency merely to bypass a missing native capability. Independent tools and justified optional integrations follow AGENTS.md.
- No automatic promotion of exploratory intervention traces into passing tests.

## 11. Repository status

This document is an accepted design contract, not an implementation report. Live Debugging, existing Debugger/Inspector/Test Control behavior and planned Intervention/Update extensions retain their individual catalog status. New Runtime Intervention, Application Update and CLI operations remain unimplemented until source paths, callers, tests and evidence exist.
