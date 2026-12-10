# Iterative Testing and Debugging Guide

- **Status:** Accepted operating guide; implementation status is tracked by docs/product/catalog.json
- **Version:** 0.3
- **Branch baseline:** `design/agent-gui-development-v0.1`
- **Authority:** Explains how to apply the accepted architecture; it does not replace the runtime or protocol specifications.
- **Architecture:** [Agent-Native GPUI Runtime](./DEVTOOLS_ARCHITECTURE.md)
- **Runtime design:** [Development Runtime Design](./DEV_RUNTIME_DESIGN.md)
- **Persistent evidence:** [Persistent Evidence Store Design](./PERSISTENT_EVIDENCE_STORE_DESIGN.md)
- **Implementation sequence:** [Agent GUI Runtime Plan](./DEVTOOLS_IMPLEMENTATION_PLAN.md)
- **Accepted execution and acceptance plan:** [GUI Testing / Debugging Iteration Plan](./GUI_TESTING_DEBUGGING_ITERATION_PLAN.md)
- **D0 scope-debugger experiment:** [Feasibility](./D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md) · [Execution Plan](./D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md)
- **Live debugging/intervention:** [Live Development & Runtime Intervention](./LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md)
- **Repository test standard:** [Debug-First Testing Standard](./DEBUG_FIRST_TESTING_STANDARD.md)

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
| Unit and protocol tests | Mutation, Scene, parsers, adapters and data contracts behave correctly | Rust `cavetto-scene-mutation` tests, JS protocol tests, Python collector/verifier tests | Run for every relevant code change |
| Framework/host conformance | A framework adapter emits the shared contract correctly | Svelte, Solid, Vue, React protocol and UIKit conformance coverage | Shared cases for each framework adapter |
| Live runtime integration | Real Hermes executes HBC and its mutations reach the Rust Scene/GPUI render path | Six-platform × four-framework standard runtime and baseline workflows | Verify the VM/bridge/renderer integration |
| Interactive GPUI E2E | A real GPUI host input reaches the rendered target, invokes the framework callback, commits state and produces the expected frame | `cavetto-gpui-host-renderer` + real host input path | Primary end-to-end behavior test |
| Scenario regression | A declared behavior can be reset, replayed and independently asserted repeatedly | Trace/Scenario engine | Preserve discovered regressions |
| Platform/performance acceptance | A pinned Release build/package runs and meets declared target-specific evidence gates | Release package acceptance & performance baseline workflows | Expensive release/platform gate |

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
  -> Dev Runtime resolves current semantic target / geometry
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
- Calling a helper such as `__cavettoInteractiveClick` from HBC without producing a GPUI host input event.
- Calling a test-only state setter or mutating Scene data to manufacture the expected result.
- Entering a route through a Test Entry provider when the assertion claims that the user navigated there.
- Capturing a screenshot of a summary/benchmark view and treating it as proof that the full framework Scene is rendered.

Historical R01–R11 distinction (retired harness): `click.js` invoked the framework-registered `globalThis.__gpuiInteractiveClick` (renamed `__cavettoInteractiveClick` in `shared/workload.js`) in Hermes without exercising GPUI hit testing, and `platforms/native/bench_view.rs` rendered only a benchmark summary view before `cavetto-gpui-host-renderer` superseded it.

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

Overrides have explicit scope, origin, profile and call evidence. Repeatable ports remain preferred; authorized development JS may create dynamic stateful handlers, hooks and function replacements for diagnosis and workload exploration.

### 5.3 Hooks

Registered typed hooks remain the repeatable Test Control path. Initial families are Lifecycle, Observability and Intervention. Authorized development JavaScript may additionally create temporary diagnostic hooks; record their provenance and results.

### 5.4 State mutation boundary

Authorized development JS may directly mutate application state/variables. The following reusable techniques are not mandatory prerequisites for every experiment.

- Use Fixture to establish initial state.
- Use dependency overrides to control external dependencies.
- Use real GPUI input to trigger the behavior.
- Use Inspect, Watch, Trace and Assertions to observe results.

Debugger variable edits and live mutation are development interventions useful for hypothesis tests and pressure exploration, not proof of ordinary user behavior.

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

The repository now contains the feature-gated Hermes DebuggerAPI adapter, Rust snapshot/control boundary, scope-debug tests and CLI/E2E debugger checks. The current development/verification status is `FTR-DEV-005` in docs/product/catalog.json. The original D0 feasibility report and execution plan remain useful for pinned-engine/build provenance and must not override the current Feature Catalog status.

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

The current `cavetto-dev` command surface is implemented and lives in `crates/cavetto-dev-cli/src/main.rs`; its feature status is tracked by `FTR-IFC-002` in docs/product/catalog.json. Future command groups must be explicitly marked planned until the corresponding Runtime protocol and CLI handlers exist.

### 9.1 Remote debugging from an Agent

Remote debugging uses MCP Streamable HTTP as the Agent-facing remote transport. A target-side MCP adapter exposes a protected HTTPS MCP endpoint and maps tool calls to the same typed Development Runtime operations used locally. If the internal app Runtime endpoint is process-separated, it remains loopback-only; no raw Hermes debugger port is exposed.

A real remote debug session needs an interactive paused state, not just a copied D0 snapshot. The required sequence is: attach to an explicit target/app generation, request asynchronous pause, wait for a confirmed paused event and `pause_id`, inspect stack/scopes/locals, step or continue, and correlate each stop with Trace. D0's synchronous `debugger;` observer does not satisfy this remote-control requirement.

The Agent has an Observer role by default. Pause/step/breakpoint control requires an explicit Debug Controller lease; Session Owner can grant/revoke it. One controller owns execution control at a time. Pause-scoped handles expire on resume or app-generation change. A target-owned pause lease/watchdog resumes safely after the permitted disconnect grace period, so network loss cannot freeze the app indefinitely. Remote requests never call runtime-thread-only Hermes APIs directly; the C++ adapter and Hermes owner thread process typed commands.

The remote debugging contract permits authorized development expression evaluation and supported variable writes. It excludes raw native access, OS shell/filesystem control, unrestricted heap dumps and public relay infrastructure. Its current implementation/verification status is tracked by `FTR-IFC-003` in docs/product/catalog.json; consult that record and its source/tests rather than inferring status from this operating guide.

## 10. Current repository capabilities and honest limits

### Available now

| Area | Existing implementation | What it proves |
|---|---|---|
| JS build/smoke | `npm run build`, `tools/verify-node.mjs` | Bundles build and framework workload runs under Node; not Hermes/GPUI E2E |
| JS protocol | `tools/test-protocol.mjs` | Shared Scene protocol behavior and framework scene parity in the Node VM harness |
| Rust mutation | `cargo test --manifest-path crates/cavetto-scene-mutation/Cargo.toml` | Mutation validation, scene behavior and transactional rollback |
| Python tooling | `python3 -m unittest discover -s tools/tests -p 'test_*.py' -v` | Artifact parsing, collection and package-verification logic |
| Native/Web/mobile matrix | `.github/workflows/cavetto-cross-platform-runtime.yml` & `cavetto-performance-suite.yml` | Six-platform × four-framework standard runtime E2E and Release performance baseline |
| Screenshot checks | Platform image verifiers | Nonblank/expected-content checks, not full visual-regression diffs |

The current `npm run ci` script runs build, protocol and Node smoke checks only. It does **not** invoke the Python test suite or the Rust `cavetto-scene-mutation` tests; the GitHub Actions build job invokes those separately. Do not treat `npm run ci` as the complete repository test suite.

The Web workflow uses Playwright as a CI harness. External tools may assist independent cross-checks and diagnosis; native Dev-CLI capabilities must still pass their own tests. Avoid an unnecessary parallel product driver.

### Not yet implemented

- Pending architectural items are tracked dynamically in [`docs/product/catalog.json`](product/catalog.json) and [`docs/EXECUTION_STATUS.md`](EXECUTION_STATUS.md).

The historical R01–R11 benchmark status is not evidence that later DevTools capabilities have passed. See [DEVTOOLS_IMPLEMENTATION_PLAN.md](./DEVTOOLS_IMPLEMENTATION_PLAN.md) for gate status.

### Existing workflows for heavier checks

Use the narrowest workflow that covers the changed boundary:

| Workflow | Trigger / selection | Appropriate use | Important limit |
|---|---|---|---|
| `.github/workflows/cavetto-cross-platform-runtime.yml` | Push / PR / manual dispatch | Unified 6-platform × 4-framework standard runtime E2E & SDK replay verification | Virtualized CI runners; `T4` stays `null` |
| `.github/workflows/cavetto-performance-suite.yml` | Push to `main` / manual dispatch | 24 standalone Release package build, runtime & performance baseline gate | Virtualized CI runners; `T4` stays `null` |
| `.github/workflows/hermes-rust-apply.yml` | Manual dispatch | Standalone Hermes-exported mutation batch apply benchmark | Excludes GPU rendering & presentation |
| Historical R01–R11 workflows (retired) | `six-platform-matrix.yml`, `gpui-native-linux.yml`, `gpui-macos-real.yml`, `gpui-windows-real.yml`, `gpui-web-canvas.yml`, `gpui-platform-probes.yml` | Replaced by `cavetto-cross-platform-runtime.yml` & `cavetto-performance-suite.yml` | Retired in clean-break Cavetto migration |

The D0 workflow `.github/workflows/hermes-scope-debugger.yml` is specified in the D0 execution plan but **does not exist yet** on this branch. Do not select a similarly named legacy Hermes workflow as a substitute for the planned receipt-verified debugger-enabled lean-VM test.

## 11. Local checks and CI interpretation

For the current codebase, the relevant fast checks can be run separately:

```bash
npm ci
npm run build
npm run test:protocol
npm run test:node

python3 -m unittest discover -s tools/tests -p 'test_*.py' -v

cargo test --manifest-path crates/cavetto-scene-mutation/Cargo.toml
```

The existing full Hermes/GPUI platform matrix is a separate, more expensive acceptance workflow. Use the targeted platform workflows when investigating a platform-specific issue; use the complete matrix when the change affects shared runtime, packaging or cross-platform acceptance.

The D0 command below is **planned, not currently runnable**. It becomes valid only after the `scope-debug` feature, fixture and test target have been implemented:

```bash
cargo test --locked \
  --manifest-path crates/cavetto-hermes-bridge/Cargo.toml \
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

## 13. Current CLI baseline and extended workflows

The implemented `cavetto-dev` command surface is defined in [crates/cavetto-dev-cli/src/main.rs](../crates/cavetto-dev-cli/src/main.rs) and tracked by `FTR-IFC-002` in the Product Catalog. Current command families include session status/lease, reload, UI observe/query/act/wait, frame capture, inspect, debug, trace, capability operations, Scenario execution, MCP stdio and doctor.

Do not use this guide as a substitute for the CLI source or Runtime operation schema. CLI, MCP and Test SDK are clients of the same versioned Rust Development Runtime protocol.

The following extension command groups are planned and are not yet executable:

- `cavetto-dev record`: Recording lifecycle and metadata.
- `cavetto-dev replay`: Replay Target, logical cursor, inspect, divergence, branch and close.
- `cavetto-dev coverage`: evidence-derived behavior coverage report, gaps and explanation.

Their operations, payload schemas, permission checks and receipts must be implemented in the shared Runtime before the CLI/MCP/Test SDK expose them.

## 14. Reproduction workflow

When a user reports a defect, preserve the original run before attempting repairs:

1. Attach to the exact target and record source/build/HBC/Hermes/platform identities.
2. Start an opt-in Recording with a declared capture and redaction policy.
3. Reproduce the issue through normal application interactions and registered Runtime boundaries.
4. Stop the Recording and verify segment integrity and completeness.
5. Open a fresh Replay Target using the exact recorded artifact and runtime.
6. Replay captured external results and async delivery order without repeating real side effects.
7. Seek to the earliest known faulty state or first divergence and inspect the real supported call stack, locals, application providers, Redux state and Scene.
8. Create a Branch Replay only for explicitly declared input overrides; never modify the parent Recording.
9. Turn the defect into a Scenario with independent expected outcomes and a declared initial lifecycle.
10. Replay that Scenario independently and link its committed evidence to the relevant Coverage Ledger behavior.

An incomplete Recording may still provide diagnostic value, but it must never be described as a complete reproduction.

## 15. Coverage-guided testing workflow

1. Query `coverage gaps` (planned command surface) or inspect the corresponding coverage projection through the shared Runtime API when implemented.
2. Choose one high-risk behavior and the specific missing dimension/target profile.
3. Select the cheapest method that can prove it: unit/property/model test, environment combination, fault injection, live Host Scenario, or cross-framework differential Scenario.
4. Use an independent oracle or business invariant; do not copy production reducer logic as the expected model.
5. Execute through existing framework-native tests or the shared Test SDK/Runtime.
6. Preserve the seed, minimized counterexample, Recording/Trace and assertion evidence.
7. Promote a discovered defect to a Scenario from an independent initial state.
8. Mark coverage evidenced only after required assertions pass and evidence commits.

The external Agent chooses the next behavior to test. CLI and Runtime provide deterministic operations and authorized development JavaScript execution; no autonomous Agent is embedded in the Dev Runtime.

## 11. Debug-First Tests and Live Development

Live debugging does not require a Scenario or Test Run. Attach to the current Development Session, inspect the actual running application, use Hermes Debugger/Inspector/Trace, and apply typed interventions or authorized development JavaScript with provenance. Fixture/Mock/Fake/Fault operations are available for interactive debugging, stress/soak and Test Runs; their results must remain distinguishable from real user input and external service behavior.

When an exploratory session discovers a regression, preserve its Trace/Recording and reduce it into a source-controlled test under the owning native test suite. A long GUI test must be split into named, inspectable steps with explicit preconditions, barriers, independent assertions and cleanup. The first failure is captured before a retry; each retry is a distinct attempt. Use the [Debug-First Testing Standard](./DEBUG_FIRST_TESTING_STANDARD.md) as the normative checklist.

For code updates, distinguish Full Reload (new App Generation) from Framework Refresh/Module HMR (new Code/Module Revision only when adapter semantics are proven). Authorized source evaluation and temporary changes are allowed for diagnosis, not proof of verified Artifact activation or state preservation. See [Live Development & Runtime Intervention Design](./LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md).
