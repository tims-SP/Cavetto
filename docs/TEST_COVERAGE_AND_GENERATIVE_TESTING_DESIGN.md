# Test Coverage & Generative Testing Design

> Implementation ordering is consolidated in [DEVTOOLS_IMPLEMENTATION_PLAN.md](DEVTOOLS_IMPLEMENTATION_PLAN.md). Local phase tables describe subsystem prerequisites and acceptance, not an independent active schedule. Current status belongs to the product catalog.

- **Status:** Accepted design; actual implementation and verification are tracked in the product catalog.
- **Version:** 0.1
- **Authority:** Coverage evidence model, generative test integration and first-party application state-observation standard
- **Parent architecture:** [Cavetto DevTools Control Plane](./DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md)
- **Runtime:** [Cavetto Dev Runtime](./DEV_RUNTIME_DESIGN.md)
- **Testing:** [GUI Testing, Debugging and Iteration](./GUI_TESTING_DEBUGGING_ITERATION_PLAN.md)
- **Deterministic replay:** [Deterministic Recording & Time Travel](./DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md)
- **Product tracking:** FTR-DEV-008 and FTR-TST-007 in docs/product/catalog.json

## 1. Goal

Raise the amount of application behavior Cavetto can meaningfully verify, not merely the percentage of source lines executed.

Coverage must answer:

- Which declared user-visible and business behaviors have actually been exercised?
- Which state transitions and invariants have independent assertions?
- Which failure, cancellation, lifecycle and concurrency paths have been tested?
- Which platform/framework/environment combinations have evidence?
- Which discovered defects have immutable reproduction evidence and independent regression Scenarios?
- Which tests are strong enough to detect a plausible implementation error?

The Coverage Ledger is a queryable projection over Feature Catalog declarations, Scenarios, assertion results, Recordings/Replay Runs, test-tool artifacts and persistent Evidence. It is not a second Test Runner, event bus or status database.

## 2. Core rules

1. **Execution is not verification.** A path that executed is not covered as correct until an explicit oracle asserted the expected behavior.
2. **Assertion is not evidence.** Required evidence must be committed and traceable to the run.
3. **Code coverage is not behavior coverage.** Line/branch/function coverage remains useful but is reported separately.
4. **A single global percentage is misleading.** Do not combine unrelated coverage dimensions into one score.
5. **The expected model must be independent.** A model test must not copy the production reducer/implementation as its oracle.
6. **Real UI claims use real Host input.** A direct framework callback or reducer dispatch can prove a lower-level contract, not GPUI Host E2E.
7. **Test interventions are provenance.** Fixtures, mocks, fault injection, virtual time and branch overrides must never be confused with user-originated behavior.
8. **The external Agent chooses exploration goals.** Runtime and CLI remain deterministic tools, not autonomous planners.
9. **Unsupported is not covered.** Missing platform/framework capabilities remain explicit.
10. **Coverage status is generated from evidence.** Developers do not manually mark behavior as covered.

## 3. Coverage Ledger model

### 3.1 Coverage key

A coverage item is a declared behavior or invariant with stable identity. It can be linked to:

- Product Feature ID from docs/product/catalog.json;
- application-owned behavior ID and owning module/provider;
- state-machine transition or named business invariant;
- UI semantic target/action;
- external dependency/capability boundary;
- platform/framework/environment dimensions.

The initial key should be small and typed: project, app, feature_id (when applicable), behavior_id, coverage_dimension, and target profile. Do not use source-line numbers as the identity of a business behavior.

### 3.2 Coverage states

| State | Meaning | Eligible for verified coverage |
|---|---|---|
| uncovered | No qualifying execution evidence | No |
| executed | Behavior ran, but no independent expected outcome was asserted | No |
| asserted | Explicit assertions ran against declared sources | Not yet |
| evidenced | Required assertions passed and required evidence committed | Yes, for the declared profile/dimension |
| failed | One or more required assertions failed | No |
| inconclusive | Required evidence or outcome is missing | No |
| unsupported | The target lacks the required capability | No |
| blocked | Preconditions/infrastructure prevented a valid run | No |

A behavior can be evidenced on Linux/Solid and uncovered on iOS/Solid. Coverage is scoped to its target profile and environment dimensions. A passing test from one configuration must not silently mark all configurations covered.

The Ledger retains the latest status and historical run references. A failed later run must not be hidden by an earlier passing run; reporting should expose both the latest result and the historical pass evidence.

### 3.3 Dimensions

Report these dimensions independently where they apply:

| Dimension | What it measures |
|---|---|
| Source | Line, branch and function execution from language/compiler tooling |
| Behavior | Declared user/business behaviors exercised and independently asserted |
| State Transition | Valid and invalid transitions, invariants and state combinations |
| Interaction | Pointer, keyboard, text, focus, touch, scroll and gesture paths through Host |
| Fault | Timeout, error, cancellation, disconnect, retry, partial result and recovery |
| Concurrency | Request ordering, task completion, overlapping operations and cancellation races |
| Lifecycle | Foreground/background, reload, process restart, generation change and cleanup |
| Environment | Platform, framework, locale, scale factor, permission, storage and network profile |
| Accessibility | Semantic role/name/state, keyboard navigation and focus restoration |
| Mutation | Whether tests detect controlled source mutations |
| Replay | Recording completeness, replay determinism and first-divergence observability |
| Persistence | Application data durability, recovery and independent Evidence Store durability |

Do not require every behavior to have every dimension. Each behavior declares the dimensions relevant to its risk and product contract.

## 4. Independent evidence and verdicts

Every Coverage Ledger entry references the source evidence that supports it:

- Scenario run and assertion IDs;
- Recording/Replay Run and cursor/first-divergence references;
- Operation, Trace, Span and explicit causal-link references;
- Debug Provider/Redux State observation references;
- actual Host input/Scene/frame evidence when the claim is interactive;
- language coverage report or mutation-test report when the claim is source/mutation coverage;
- target, framework, artifact and environment manifest.

A UI success message is not proof of persistence. A reducer unit test is not proof of Host input. A successful Recording Replay is not proof that the behavior was correct. A Scenario PASS requires its own expected outcomes and evidence commit rules.

The Coverage Ledger is computed from these records. It cannot turn a failed, inconclusive, unsupported or uncommitted result into a pass.

## 5. First-party Redux Toolkit standard

Redux Toolkit is the default business/application state-management standard for Cavetto first-party applications and templates.

This choice does not force third-party applications to use Redux, and it does not replace the application framework’s native reactivity. Cavetto Runtime remains state-library agnostic.

### 5.1 Store ownership

- Each logical Application Instance owns an independent Redux Store.
- Do not create one process-global Store shared by multiple applications.
- Framework UI state and high-frequency transient state may remain in native framework signals/stores.
- Business state, cross-component application state, explicit domain transitions and testable application workflows are the intended default Redux scope.

### 5.2 First-party adapter

The first-party package is provisionally named @cavetto/devtools-redux. Its responsibilities are:

- subscribe to Store dispatches through project-owned middleware;
- capture Action type, request/task identity, origin and selected redacted payload summary;
- capture bounded before/after diffs and selected State version/hash checkpoints;
- correlate Listener Middleware async tasks and registered dependency calls with Trace spans;
- publish selected state through the existing Debug Provider/Inspection boundary;
- provide Recording/Replay comparison checkpoints;
- report capture loss, redaction and unsupported values honestly.

It must not copy the entire Store after every dispatch or create a separate Redux DevTools timeline/database.

### 5.3 RTK Query and external I/O

First-party RTK Query requests must use a custom baseQuery that calls the Cavetto Network Gateway. Raw unrestricted Fetch is not a replay boundary.

During live recording, the Gateway captures permitted request/response/error facts under the Recording policy. During strict replay, the Replay provider supplies the captured result and suppresses the real external request.

### 5.4 Replay semantics

The Redux adapter is observational. It records Actions and State transitions to verify execution, but replay executes the original app and supplies recorded external inputs. It must not re-dispatch a saved Action sequence to force Store state into the old values, because that bypasses the real input, callback, middleware, async and business-code path.

No Redux Action should be dispatched per animation frame, scroll sample, pointer move or transient text-input event. Those belong to Host/Motion behavior and are recorded only when the declared Scenario/Recording requires them.

## 6. Generative and model-based testing

Generative testing belongs in the language-native test/tooling layer and consumes Cavetto Test SDK / Runtime operations where an actual app target is needed. It must not become another in-Hermes test runner.

### 6.1 Property-based testing

Use a library such as fast-check to generate inputs and operation values against declared invariants.

Examples:

- collection IDs remain unique after any valid insert/remove/reorder sequence;
- normalization is idempotent;
- serialization round-trips supported values;
- reducer output preserves declared invariants for every generated valid action;
- undo/redo restores the expected model state;
- invalid input never commits a partial mutation.

Every generated failure records its seed, parameters, shrunk counterexample and tool/runtime version. The minimized case can become a normal repository test or Scenario.

### 6.2 Model-based testing

Define a small independent reference model for the feature under test. The test generator emits operation sequences and compares model outcomes with the actual implementation.

For app-level behavior, commands map to declared Test SDK and real Host operations. For pure business logic, lower-level model/reducer tests are valid and cheaper.

Model-based testing is especially useful for:

- file/list editing;
- navigation and overlays;
- task and download lifecycle;
- player queue transitions;
- persistence retry and undo/redo;
- multi-request races;
- authentication and permission lifecycle.

The reference model must express expected behavior independently. Reusing the production reducer or copying its branch logic into the model creates correlated errors and weak assertions.

### 6.3 Async scheduling and race exploration

Use controlled scheduling only at declared Runtime-managed task/Timer/Dependency boundaries. Generate completion order, delay, cancellation and timeout combinations. Record the seed and scheduler decision sequence.

A generated ordering is a test intervention, not a claim about normal wall-clock scheduling. Promote a discovered defect to a Scenario that declares the scheduler profile and expected result.

## 7. Complementary test techniques

| Technique | Role | Integration boundary |
|---|---|---|
| fast-check | Property and model-based generation, shrinking and deterministic seeds | Node/TypeScript tests and Test SDK |
| StrykerJS | Mutation testing to verify assertion strength | CI/test tooling; not embedded in Runtime |
| Microsoft PICT | Pairwise/N-wise platform and environment combinations | CI matrix generation |
| Fault Injection | Network/storage/dependency delay, failure, disconnect and ordering | Existing Test Control provider boundary |
| Differential Testing | Compare the same behavior across frameworks/platforms against common semantic/business expectations | Test SDK and Scenario evidence |
| Agent-guided exploration | Select high-risk uncovered behaviors and propose candidate tests | External Coding Agent using Coverage queries and deterministic CLI operations |

Tool versions, mutator sets, test seeds and PICT model inputs must be pinned in the repository when adopted. No tool dependency is added to the Cavetto Runtime itself.

### 7.1 Differential testing boundaries

Compare equivalent externally visible behavior, not framework internals:

- business outputs and persisted values;
- declared State invariants and transitions;
- semantic UI roles/states/actions;
- normalized Host input/commit receipts;
- dependency-call contracts and error handling.

Do not require identical framework scheduling internals or pixel-perfect images across different platform renderers. Visual comparison remains a separate target-specific assertion with a pinned baseline/profile.

### 7.2 Stress, soak, capacity and compound failure testing

**Test Control is also a load/stress/soak and fault-combination facility.** Reuse Fixture, Stub, Mock, Fake, Spy, Fault Injection, Clock/Scheduler Control, real Host input, Scenario and Test SDK to generate high-volume data and operations, concurrent requests, bursts, sustained load, resource pressure and complex interleaved failures/recovery. Drive the actual system under test; keep dependency substitutions explicit and separately measure workload-generator overhead. Increase load until a declared capacity/latency/resource/error/recovery limit is observed, not merely until a fixed script passes. Preserve seeds, workload profile, actual offered and completed throughput, concurrency, latency distributions, frame/jank metrics, memory/resource trends, queue/backpressure, dropped evidence and first-failure Trace/Recording/artifacts. Correlate the first failure with the real operation/task/state/frame and retain a minimized durable regression when possible. Report synthetic-dependency and real-service measurements separately; never claim a fake dependency measures real service or physical display performance. Use configurable budgets, cancellation and isolated test data; no uncontrolled load on external services.

Run controlled dependency workloads to isolate Runtime/framework/rendering costs; run representative real dependencies separately where authorized. Use the same Runtime evidence, performance sampling and test-run identities. A useful campaign escalates node/data volume, operation rate, concurrency and duration independently, then combines them with faults, cancellation, reordering, reconnect, lifecycle changes and recovery. Identify the first reproducible violated invariant or saturated resource, retain pre-failure and post-failure evidence, and reduce the defect into a regression. A capacity result must state the target environment, instrumentation mode, load profile and observed limit; no universal capacity claim is implied. Dynamic JS handlers and stateful Fake/Mock may combine matching, delay, reordering, cancellation, failures and partial results. Use task-configurable duration, operation count, concurrency, memory, source and output budgets; defaults are not fixed product ceilings. Reuse existing Development Operation/Test Run/Scenario boundaries for development long jobs: submit, query progress, reconnect, cancel where supported and recover actual outcomes. Application Tasks remain provider-owned; share lifecycle techniques, not business storage or authority. Transport timeout is not execution cancellation. Distinguish logical-time exploration from real-clock performance.

## 8. Agent-guided coverage exploration

The Coverage query surface should return specific gaps, evidence references and suggested next tests. The external Agent may then:

1. inspect a declared gap and its risk/feature context;
2. read relevant application providers and current UI;
3. choose a property/model/fault/environment test or a real Host interaction;
4. configure fixtures and controlled dependencies;
5. execute through the shared Runtime/Test SDK;
6. inspect State, Trace, Recording and assertions;
7. minimize a failure;
8. create a Scenario with explicit expectations;
9. replay independently and link the committed result back to the Ledger.

Authorized Agents may execute arbitrary JavaScript in the selected development target, use temporary diagnostic hooks and ordinary coding/build tools. Record these as interventions; never treat generated execution as ordinary Host input or independent test assertions.

Prioritize gaps using risk and exposure (data loss, security/permission, destructive actions, state divergence, concurrency, lifecycle, high change frequency). Do not optimize a global percentage at the expense of critical behavior.

## 9. Persistence and query model

The Ledger is a projection over the existing SQLite Evidence Store and immutable external reports/artifacts. It must not create a parallel test database.

Persist/link only the information needed to query:

- coverage key and target profile;
- test/Scenario/Recording/Replay run identity;
- outcome, assertion state and evidence status;
- feature/behavior/dimension tags;
- source/tool/seed/mutator/environment identity;
- last verified revision and artifact references.

The initial implementation should derive coverage from existing Scenario assertion results and typed evidence. Add materialized projection tables only after query patterns and consistency requirements are proven. Raw line coverage, mutation reports and generated test matrices remain content-addressed artifacts with validated metadata.

When evidence is deleted under an authorized retention policy, coverage reports must show the evidence as unavailable/expired rather than claiming a verifiable pass whose supporting evidence can no longer be retrieved.

## 10. CLI, MCP and Test SDK surface

These are proposed command groups over the existing versioned Development Runtime protocol; they are not claims that the current CLI already implements them.

~~~bash
cavetto-dev coverage report
cavetto-dev coverage gaps
cavetto-dev coverage explain <feature-or-behavior>

cavetto-dev record start
cavetto-dev record stop
cavetto-dev record list

cavetto-dev replay open <recording-id>
cavetto-dev replay seek <recording-sequence>
cavetto-dev replay inspect
cavetto-dev replay diff
cavetto-dev replay fork
cavetto-dev replay close

cavetto-dev scenario run <scenario-file>
~~~

MCP and Test SDK expose the same typed operations, permission semantics, receipts and evidence references. They do not implement independent coverage logic, recorders or replay engines.

## 11. Execution and acceptance strategy

| Trigger | Suggested scope |
|---|---|
| Local edit | Type/lint checks and focused unit/reducer/property tests |
| Commit/PR | Relevant Scenario tests, bounded generated cases, Host conformance and regression cases |
| Nightly | Larger generated sequences, async scheduling permutations, PICT matrix, selected mutation tests, recording replay, bounded stress/soak and compound-fault campaigns |
| Release candidate | Critical behavior/lifecycle/fault/persistence scenarios on each claimed platform/framework target |

First acceptance targets a known asynchronous request race. The suite must generate and minimize a response-order bug, persist a Recording, replay it in a fresh VM, compare Redux Action/State and Scene observations, and produce a Scenario with an independent expected outcome.

Additional acceptance requirements:

1. Executed-only paths never count as verified coverage.
2. Coverage is scoped to Feature/Behavior, dimension and target profile.
3. Failed/unsupported/inconclusive results never count as evidenced.
4. Random seeds and minimized counterexamples are reproducible.
5. Model oracle is independently specified and tested.
6. Mutation reports distinguish killed, survived, equivalent and timed-out mutants.
7. Pairwise coverage reports the actual generated factor combinations and omissions.
8. Cross-framework comparisons assert common behavior, not internal reactivity parity.
9. Agent-generated candidates require explicit assertions and independent Scenario replay.
10. Ledger reports are reconstructible from source evidence and do not invent coverage.

No fixed global coverage percentage or mutation score threshold is set by this design. Establish baselines on representative first-party applications before enforcing thresholds.

## 12. Explicit non-goals

- Replacing framework-native unit/component testing libraries.
- Requiring third-party apps to adopt Redux Toolkit.
- Replacing framework reactivity with Redux.
- A second Runtime or embedded JavaScript test runner.
- A single weighted percentage combining line, behavior, accessibility, mutation and replay coverage.
- Counting screenshots, successful clicks, Action dispatches or Agent exploration as proof without independent assertions.
- Running StrykerJS, PICT or property-testing engines inside the production Runtime.
- Autonomous test Agents embedded in the CLI or Runtime.

