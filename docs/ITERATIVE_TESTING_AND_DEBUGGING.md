# Iterative Testing and Debugging Guide

- **Status:** Design/operating guide; target Development Runtime is not implemented yet
- **Version:** 0.3
- **Branch baseline:** `design/agent-gui-development-v0.1`
- **Authority:** Explains how to apply the accepted architecture; it does not replace the runtime or protocol specifications.
- **Architecture:** [Agent-Native GPUI Runtime](./AGENT_GUI_RUNTIME_ARCHITECTURE.md)
- **Runtime design:** [Development Runtime Design](./DEVELOPMENT_RUNTIME_DESIGN.md)
- **Persistent evidence:** [Persistent Evidence Store Design](./PERSISTENT_EVIDENCE_STORE_DESIGN.md)
- **Implementation sequence:** [Agent GUI Runtime Plan](./AGENT_GUI_RUNTIME_PLAN.md)
- **Accepted execution and acceptance plan:** [GUI Testing / Debugging Iteration Plan](./GUI_TESTING_DEBUGGING_ITERATION_PLAN.md)
- **D0 scope-debugger experiment:** [Feasibility](./D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md) · [Execution Plan](./D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md)

## 1. Purpose and product boundary

This guide defines the testing and debugging model for iterative development of GPUI-hosted framework applications.

The product is a live development runtime controlled by an external developer or Agent. It reuses the existing Hermes, framework adapter, shared Scene and GPUI execution path. It is not a new JavaScript test runner, a Flutter-style widget/component testing framework, a browser automation framework, or a second application runtime.

Evidence history is stored in one local SQLite database per Project + Target Environment. A Runtime Process Instance is one process lifetime; App Generation changes on reload/restart; a Development Session may span generations and explicitly resumed process lifetimes. Restoring Session history does not restore old process-bound handles or control leases. Each Runtime Process Instance owns a writer queue/thread, while SQLite serializes write transactions across processes using the same local database.

Keep two testing responsibilities separate:

1. **Framework-owned tests.** Svelte, Vue, React and Solid retain their own unit and component-testing ecosystems. This repository does not replace them or require their tests to run inside Hermes.
2. **GPUI integration and live-application tests.** This repository verifies the shared framework-to-GPUI host contract and gives an external client a way to inspect and operate the actual running GPUI application. The future Test SDK is a client of the shared Rust Development Runtime protocol, not an in-Hermes component-test API.

The Rust Development Runtime is the common execution/control core. CLI, MCP and Test SDK are access adapters over the same typed operations, authorization, synchronization, trace and receipts. They must not grow independent test engines.

## 2. Test categories

Use the cheapest category that can prove the claim. A higher-level test does not replace lower-level contract tests.

| Category | What it proves | Current repository evidence | Target use |
|---|---|---|---|
| Build and static checks | Source and artifacts are buildable for a declared configuration | JS bundle build, Rust compilation, HBC/package checks | Fast local feedback |
| Unit and protocol tests | Mutation, Scene, parsers, adapters and data contracts behave correctly | Rust `ui-mutation` tests, JS protocol tests, Python collector/verifier tests | Run for every relevant code change |
| Framework/host conformance | A framework adapter emits the shared contract correctly | Svelte and Solid benchmark/protocol coverage; full Host conformance remains pending | Shared cases for each framework adapter |
| Live runtime integration | Real Hermes executes HBC and its mutations reach the Rust Scene/GPUI render path | Existing six-platform benchmark/acceptance workflows | Verify the VM/bridge/renderer integration |
| Interactive GPUI E2E | A real GPUI host input reaches the rendered target, invokes the framework callback, commits state and produces the expected frame | Not yet implemented as a complete path | Primary end-to-end behavior test |
| Scenario regression | A declared behavior can be reset, replayed and independently asserted repeatedly | Trace/Scenario engine not implemented | Preserve discovered regressions |
| Platform/performance acceptance | A pinned Release build/package runs and meets declared target-specific evidence gates | Existing G1–G5 matrix and platform workflows | Expensive release/platform gate |

Do not add a separate project-owned component/widget test layer between framework tests and the live GPUI runtime. Use the frameworks' own component tests for framework-local behavior; use the shared GPUI runtime for integration behavior that depends on the actual host, Hermes bridge, Scene or platform rendering.

## 3. Iterative development loop

The target loop is exploratory first and repeatable second:

1. **Start or attach to a live app generation.** Record the source revision, build profile, framework, Hermes identity, GPUI target and runtime capabilities.
2. **Observe before acting.** Read the current semantic UI, relevant layout/frame evidence and selected runtime/application state. Do not assume an old node handle or geometry remains valid after a Scene revision.
3. **Inspect the narrowest relevant state.** Expand registered module/provider roots lazily; inspect framework state through its adapter; inspect active Hermes locals only at a supported pause/checkpoint.
4. **Prepare controlled preconditions.** Apply declared fixtures and dependency overrides before the behavior under test. Record their origin and lifecycle.
5. **Perform the real operation.** For a UI behavior claim, use the GPUI host input path. Do not call a JS listener, framework callback or business setter directly as a substitute.
6. **Wait for explicit completion.** Wait on stage-aware barriers or predicates, not arbitrary sleeps or a click acknowledgement.
7. **Inspect and compare outcomes.** Read independent assertions, state changes, operation receipts and diagnostics. Attach actual frame evidence when supported.
8. **Preserve the exploration trace.** Keep the trace as evidence of what occurred, including interventions and provenance.
9. **Promote only meaningful stable behavior.** Reduce selected trace evidence into a Scenario with explicit setup, actions, barriers, expected outcomes, evidence and cleanup. Replay it from an independent initial state before treating it as a regression.

Exploration is allowed to be dynamic: observe, inspect, act, inspect again, change source, rebuild/reload and continue. Do not force exploratory work into a prewritten fixed sequence.

## 4. What qualifies as GPUI E2E

A full interactive UI E2E claim requires the actual application path:

```text
External client action
  -> Agent Runtime resolves current semantic target / geometry
  -> GPUI host receives input
  -> GPUI hit testing, focus and event routing
  -> Host Renderer maps the host element to a Scene node
  -> typed event is queued for the Hermes owner thread
  -> Hermes invokes the framework-owned listener
  -> framework state/reactivity and flush
  -> Mutation batch commits a new Scene revision
  -> GPUI lays out and renders that revision
  -> runtime returns a stage-aware receipt and evidence
```

A test may assert only the stages that are supported and measured. An unsupported or unobserved stage must remain explicitly unsupported or unavailable.

The following are useful tests, but are **not** full interactive GPUI E2E:

- Calling a JS listener or framework callback directly.
- Calling a helper such as `__gpuiInteractiveClick` from HBC without producing a GPUI host input event.
- Calling a test-only state setter or mutating Scene data to manufacture the expected result.
- Entering a route through a Test Entry provider when the assertion claims that the user navigated there.
- Capturing a screenshot of a summary/benchmark view and treating it as proof that the full framework Scene is rendered.

Current repository distinction: `click.js` invokes the framework-registered `globalThis.__gpuiInteractiveClick` in Hermes. It proves a framework callback-to-mutation/Scene path, but bypasses GPUI hit testing and the real host input route. The current native benchmark view also renders a summary rather than the complete framework Scene. The architecture correctly leaves the full Host Renderer and reverse GPUI-to-Hermes event bridge as pending work.

### 4.1 Route-entry semantics

Keep route entry modes distinct:

| Mode | What is exercised | Valid claim |
|---|---|---|
| User Navigation | Real GPUI actions through the app's navigation controls | User navigation behavior |
| Deep Link | The application's real deep-link entry point | Deep-link parsing and initialization |
| Test Entry | An explicit registered Route Provider operation | Target-page behavior after controlled entry |

Never label Test Entry as a full User Navigation E2E.

## 5. Fixtures, Mock, Hook and Route

Test Control prepares a known environment without bypassing the behavior being tested.

### 5.1 Fixture

A Fixture establishes preconditions: test entities, seeded records, a test account, deterministic clock state or an initial route. It has an explicit scope, setup point, cleanup policy and trace origin.

A fixture must not secretly perform the user action whose behavior the scenario is intended to verify.

### 5.2 Dependency overrides

Mocking is performed at declared application dependency ports, not inside the GPUI Host Renderer and not by rewriting Scene state.

| Type | Use |
|---|---|
| Stub | Return a deterministic configured result |
| Fake | Provide a simplified but behaviorally useful dependency implementation |
| Spy | Record calls, arguments, order and results |
| Fault Injection | Apply bounded delay, timeout, disconnect or error |

Every override is session/scenario scoped and records its target, profile, call history, outcome and origin. The runtime does not monkey-patch arbitrary functions or intercept arbitrary JSI calls.

### 5.3 Hooks

Only pre-registered, typed hooks are available. Initial families are Lifecycle, Observability and Intervention. The runtime exposes their declared parameters and invocation history; it does not accept arbitrary JavaScript or Rust code from the client.

### 5.4 State mutation boundary

There is no generic application `state.set` operation.

- Use Fixture to establish initial state.
- Use dependency overrides to control external dependencies.
- Use real GPUI input to trigger the behavior.
- Use Inspect, Watch, Trace and Assertions to observe results.

A debugger-only variable edit, if ever justified, must be a distinct opt-in intervention with explicit provenance. It can never be counted as proof of normal user behavior.

## 6. Debugging and inspection

Debugging is an observation workflow over state owned by different subsystems. Do not flatten everything into an unbounded JSON dump.

| Domain | Examples | Source |
|---|---|---|
| Runtime | VM lifecycle, owner thread, command queues, app generation | Rust Runtime |
| UI | Scene nodes/revision, host layout, focus and frame references | Scene and GPUI Host Renderer |
| Framework | Component/reactive state and framework scheduling details | Framework Inspection Adapter |
| Application | Controllers, services and domain objects | Registered Debug Providers |
| Execution | Operation stages, callbacks, dependency calls and completion | Runtime Trace |
| Route | Route, parameters and navigation history | Registered Route Provider |
| Test Control | Active fixtures, dependency overrides, hook state and call history | Test Control |
| Environment | Window size, scale factor, target and capabilities | GPUI Platform / Runtime |

Inspection is read-only by default. Register meaningful module roots/providers and expand selected fields on demand. Use bounded depth, item count, payload size and time. Do not invoke functions, evaluate getters or traverse arbitrary object graphs by default. Redact secrets before evidence leaves the provider boundary.

### 6.1 Hermes scope debugging and D0

Hermes execution-scope debugging is a separate capability from module/provider inspection. Registering an application object does not make arbitrary stack locals visible.

D0 is deliberately narrower than the future debugger:

- It builds the exact pinned debugger-enabled Hermes VM and verifies the **selected lean archive** plus matching `hermesc` identity.
- It compiles a dedicated test fixture with `-Og -Xg3`; normal benchmark/framework HBC compilation stays on its existing `-O` path.
- It uses a deterministic source `debugger;` pause and synchronous native `DebuggerAPI::EventObserver`.
- It copies bounded frame/scope/variable data into C++-owned memory during the pause, returns Continue, then lets Rust read the immutable snapshot only after `eval_hbc()` returns.
- It validates actual parameter/local/block/closure values, the named `undefined` case and post-pause execution.
- It does not introduce external pause control, stepping, expression evaluation, local-variable writes, a public debug protocol or CLI/MCP commands.

The pause callback must not re-enter Rust, call back into `SceneRuntime`, or retain Hermes pause-state objects such as `ProgramState` after the callback returns. This preserves the existing thread-affine VM and mutable-borrow boundary.

The D0 snapshot is an **internal experiment artifact**, not the public `DebugValue` or Development Runtime wire schema. A later D8 implementation may map proven Hermes values into the shared inspection model, but it must keep capability and source provenance. A named variable with actual value `undefined` is different from unavailable scope metadata. Do not infer `OptimizedOut` from an empty or missing value.

Current D0 status on this branch: source/API feasibility audit and execution plan are documented; debugger-enabled engine build, lean-symbol preflight, fixture execution, C++ capture, Rust assertions and reproducible CI evidence are still pending. The D0 work order and exact commands live in the dedicated [execution plan](./D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md). Do not mark D0 passed from documentation or source inspection alone.

### 6.2 Debug evidence

A useful failure bundle should correlate, where available:

- source/build identity, target and app generation;
- session, operation and event sequence IDs;
- Scene revision and GPUI frame/render generation;
- structured diagnostics and error stack;
- relevant provider/framework snapshots;
- active scope snapshot when a valid D0/D8 capability is available;
- dependency/mock/hook activity;
- actual screenshot/frame artifact and its capture metadata;
- scenario input and replay provenance.

Do not capture unrelated desktop content or secrets. Missing data must be marked unavailable rather than synthesized.

## 7. Synchronization and operation receipts

A click being accepted does not mean the behavior finished. The runtime uses stage-aware receipts:

1. InputAccepted
2. HostDispatchComplete
3. FrameworkFlushComplete
4. SceneCommitComplete
5. LayoutComplete
6. FrameComplete
7. DomainComplete — optional, only when the application exposes an explicit provider contract

Each stage reports pending, complete, unsupported, failed or timed_out, with timestamps and revision/frame references where available.

Wait for an explicit barrier or predicate. Avoid fixed sleeps and vague “idle” assertions. A timeout does not prove that a non-idempotent action did not execute; inspect the receipt and current state before deciding what to do next. Never silently retry a timed-out click or submission.

Keep three result dimensions independent:

| Dimension | Meaning | Values |
|---|---|---|
| Operation Status | Requested action lifecycle | `accepted`, `running`, `completed`, `failed`, `cancelled` |
| Scenario Outcome | Whether expected behavior was verified | `passed`, `failed`, `inconclusive`, `unsupported`, `timed_out`, `infrastructure_failed` |
| Evidence Status | Whether required evidence was durably committed | `pending`, `committed`, `incomplete`, `failed` |

An Operation can complete while its Scenario is inconclusive because required evidence failed to persist. An assertion can fail while evidence is fully committed. Only a Scenario with passing assertions and committed required evidence can report PASS; `queued` does not mean committed. The Agent operation-result 0.1 contract is unchanged; the 0.2 operation result carries the separated fields.

## 8. Trace is evidence; Scenario is a test

Keep three artifacts separate:

1. **Live session:** the current mutable app and exploration state.
2. **Exploration trace:** append-oriented record of actions, revisions, events, state observations, dependencies, interventions, logs and evidence. Historical payloads/provenance are immutable while retained; authorized retention is separately audited and must not leave reports claiming deleted evidence is available. It records what happened; it does not know the expected result.
3. **Regression Scenario:** an explicit, reduced behavior with declared preconditions, fixtures, dependency overrides, hooks, route setup, actions, synchronization, independent outcome groups, evidence and cleanup.

Promotion flow:

```text
Explore live app
  -> capture append-oriented trace
  -> select a meaningful behavior
  -> author expected outcomes and invariants
  -> validate Scenario
  -> reset to declared initial state
  -> replay independently
  -> repeat until stable
  -> promote into repository tests / CI
```

A trace is not automatically a test. Successful exploration without expected outcomes is not regression coverage. A Scenario must not rely on leftovers from a previous run.

## 9. CLI, MCP and Test SDK

All entry points are clients of one versioned Rust Development Runtime protocol.

- **CLI:** interactive local development, inspection, action, waiting, logs, traces and scenario execution.
- **MCP:** exposes the same bounded operations to an external Agent; it does not own a second locator, event, mock or replay engine.
- **Test SDK:** structured client calls for authored tests and scenarios; it is not a component/widget testing runtime inside Hermes.

Equivalent logical requests must share validation, permission decisions, session lease behavior, operation semantics, provenance, receipts and evidence. Interface-specific ergonomics may differ.

The planned `gpui-lab` CLI and shared protocol are not implemented at this branch baseline. Do not document proposed command names as executable commands until the CLI contract and implementation exist.

### 9.1 Remote debugging from an Agent

Remote debugging uses MCP Streamable HTTP as the Agent-facing remote transport. A target-side MCP adapter exposes a protected HTTPS MCP endpoint and maps tool calls to the same typed Development Runtime operations used locally. If the internal app Runtime endpoint is process-separated, it remains loopback-only; no raw Hermes debugger port is exposed.

A real remote debug session needs an interactive paused state, not just a copied D0 snapshot. The required sequence is: attach to an explicit target/app generation, request asynchronous pause, wait for a confirmed paused event and `pause_id`, inspect stack/scopes/locals, step or continue, and correlate each stop with Trace. D0's synchronous `debugger;` observer does not satisfy this remote-control requirement.

The Agent has an Observer role by default. Pause/step/breakpoint control requires an explicit Debug Controller lease; Session Owner can grant/revoke it. One controller owns execution control at a time. Pause-scoped handles expire on resume or app-generation change. A target-owned pause lease/watchdog resumes safely after the permitted disconnect grace period, so network loss cannot freeze the app indefinitely. Remote requests never call runtime-thread-only Hermes APIs directly; the C++ adapter and Hermes owner thread process typed commands.

The initial remote scope excludes arbitrary expression evaluation, local-variable writes, shell access, filesystem access, unrestricted heap dumps and public relay infrastructure. The full topology, MCP authentication and authorization mapping, request/error semantics and acceptance plan are in [REMOTE_DEBUGGING_DESIGN.md](./REMOTE_DEBUGGING_DESIGN.md). The design is not implemented yet.

## 10. Current repository capabilities and honest limits

### Available now

| Area | Existing implementation | What it proves |
|---|---|---|
| JS build/smoke | `npm run build`, `tools/verify-node.mjs` | Bundles build and framework workload runs under Node; not Hermes/GPUI E2E |
| JS protocol | `tools/test-protocol.mjs` | Shared Scene protocol behavior and framework scene parity in the Node VM harness |
| Rust mutation | `cargo test --manifest-path crates/ui-mutation/Cargo.toml` | Mutation validation, scene behavior and transactional rollback |
| Python tooling | `python3 -m unittest discover -s tools/tests -p 'test_*.py' -v` | Artifact parsing, collection and package-verification logic |
| Native/Web/mobile matrix | `.github/workflows/six-platform-matrix.yml` and focused platform workflows | Real Hermes execution and platform-specific GPUI benchmark/render evidence within the defined harness |
| Screenshot checks | Platform image verifiers | Nonblank/expected-content checks, not full visual-regression diffs |

The current `npm run ci` script runs build, protocol and Node smoke checks only. It does **not** invoke the Python test suite or the Rust `ui-mutation` tests; the GitHub Actions build job invokes those separately. Do not treat `npm run ci` as the complete repository test suite.

The existing Web workflow uses Playwright as a CI browser harness to load the Web/WASM page, wait for its result marker and collect DOM, logs and screenshots. This is a current test implementation detail, not a product runtime dependency or the selected cross-platform Agent interaction architecture. Do not expand it into a parallel GUI Driver system.

### Not yet implemented

- Complete GPUI Framework Host Renderer for the shared Scene.
- Real reverse GPUI-input-to-Hermes event bridge and framework flush boundary.
- Revision-consistent semantic observation and actual node-to-layout mapping.
- Agent Runtime session/control endpoint and shared protocol.
- CLI, MCP and Test SDK clients.
- Development Inspection core and framework/application providers.
- Typed Fixture, Mock/Fake/Spy/Fault Injection, Hook and Route Test Control.
- Stage-aware operation receipts and correlated append-oriented Trace; retained history is immutable and retention is authorized/audited.
- Scenario IR, independent replay and regression promotion.
- Executable D0 Hermes scope-debugger proof; D0 runtime code is unchanged.
- Full interactive GPUI E2E through real host input.

The historical G1–G5 benchmark/acceptance status is not evidence that these Development Runtime capabilities have passed. See [AGENT_GUI_RUNTIME_PLAN.md](./AGENT_GUI_RUNTIME_PLAN.md) for their gate status.

### Existing workflows for heavier checks

Use the narrowest workflow that covers the changed boundary:

| Workflow | Trigger / selection | Appropriate use | Important limit |
|---|---|---|---|
| `.github/workflows/six-platform-matrix.yml` | Push to `main` or manual dispatch | Full same-SHA G1–G5 Release build, package, live runtime/benchmark and collection gate | Expensive; not full interactive user E2E |
| `.github/workflows/gpui-native-linux.yml` | Manual dispatch; set `live_hermes=true` for the in-process Hermes path | Focused Linux real-window/benchmark diagnosis; optional Debug package | BenchView remains a benchmark view |
| `.github/workflows/gpui-macos-real.yml` | Manual dispatch; optional Debug package | Focused macOS real-window and runtime diagnosis | Does not prove complete Scene Host Renderer or GPUI user-input round trip |
| `.github/workflows/gpui-windows-real.yml` | Manual dispatch; set `live_hermes=true` for the in-process Hermes path | Focused Windows real-window/benchmark diagnosis; optional Debug package | Same event/renderer boundary as above |
| `.github/workflows/gpui-web-canvas.yml` | Manual dispatch | Web/WASM GPUI Canvas plus Chromium execution and evidence collection | Playwright is a CI harness here, not the selected product interaction runtime |
| `.github/workflows/gpui-platform-probes.yml` | Manual dispatch; choose `live_mobile_hermes` and `live_mobile_target` for mobile execution | Focused iOS Simulator / Android emulator build and runtime probes | Emulator evidence is not physical-device acceptance |

The D0 workflow `.github/workflows/hermes-scope-debugger.yml` is specified in the D0 execution plan but **does not exist yet** on this branch. Do not select a similarly named legacy Hermes workflow as a substitute for the planned receipt-verified debugger-enabled lean-VM test.

## 11. Local checks and CI interpretation

For the current codebase, the relevant fast checks can be run separately:

```bash
npm ci
npm run build
npm run test:protocol
npm run test:node

python3 -m unittest discover -s tools/tests -p 'test_*.py' -v

cargo test --manifest-path crates/ui-mutation/Cargo.toml
```

The existing full Hermes/GPUI platform matrix is a separate, more expensive acceptance workflow. Use the targeted platform workflows when investigating a platform-specific issue; use the complete matrix when the change affects shared runtime, packaging or cross-platform acceptance.

The D0 command below is **planned, not currently runnable**. It becomes valid only after the `scope-debug` feature, fixture and test target have been implemented:

```bash
cargo test --locked \
  --manifest-path crates/hermes-gpui-spike/Cargo.toml \
  --features scope-debug \
  --test scope_debugger -- --nocapture
```

D0 CI remains a separate manually dispatched Linux x86_64 workflow. It must not switch the normal framework benchmark from its existing Release-oriented `-O` HBC compilation path to the debugger profile.

## 12. Acceptance rules

- A passing unit/protocol test proves only its declared contract.
- A live Hermes/GPUI benchmark proves only the exercised VM, mutation, Scene and render stages.
- A full GPUI E2E requires the actual GPUI host input path and a revision-consistent result.
- A screenshot is visual evidence, not a substitute for semantic/state assertions.
- A trace is diagnostic evidence, not an expected-outcome test.
- A record accepted into an in-memory queue is not yet durable evidence; only a committed store record satisfies a persistence assertion.
- A Scenario cannot pass when any evidence required by its assertions failed to persist; report the result as inconclusive or a storage/infrastructure failure.
- A Scenario is regression coverage only after independent replay and repeated stable verification.
- A D0 source audit is not an executable scope-debugger pass.
- An unsupported capability remains unsupported; never fill missing evidence with inferred values.

When a claim is not backed by the corresponding stage or artifact, narrow the claim rather than promoting a lower-level pass into a higher-level acceptance result.
