# Debug-First Testing Standard & Durable Test Suites

- **Status:** Accepted repository-wide development standard; implementation status for runtime features is tracked in `docs/product/catalog.json`
- **Version:** 0.1
- **Normative scope:** All new and modified tests in this repository, including unit, protocol, integration, GUI/E2E, platform, regression, generative and performance tests
- **Runtime architecture:** [Cavetto Dev Runtime](./DEV_RUNTIME_DESIGN.md)
- **Live debugging/intervention:** [Live Development & Runtime Intervention](./LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md)
- **Execution workflow:** [GUI Testing, Debugging and Iteration](./GUI_TESTING_DEBUGGING_ITERATION_PLAN.md)
- **Coverage:** [Test Coverage & Generative Testing](./TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md)
- **Product tracking:** FTR-TST-008 in `docs/product/catalog.json`

## 1. Normative rule

**Every repository-owned test must be designed to be debugged before it is designed to be merely replayed.**

A test is not just a sequence of actions that returns PASS/FAIL. It is a durable, inspectable execution artifact. When it fails, a developer or external Agent must be able to determine where it stopped, what completed, what was observed, which state changed, which interventions were active, and what evidence is available—without rerunning the entire flow merely to discover the failure context.

**Test code is a permanent source-controlled project asset.** Meaningful tests and discovered regressions must be stored in the appropriate repository test suite, reviewed with the product code, runnable in CI, and maintained as part of the project. A chat transcript, temporary script, local-only fixture or generated test output is not a durable regression test.

This rule applies whether the test is authored by a developer, generated or edited by an Agent, promoted from an exploratory Session, or created to reproduce a user-reported defect.

## 2. Test code is not a second Runtime

- Keep test code in the language-native test ecosystem appropriate to the source being tested.
- Use the Cavetto Test SDK as a client of the shared Rust Development Runtime for live application control and evidence.
- Do not build a second GUI driver, test engine, locator implementation, debugger, mock engine or evidence database in TypeScript.
- Do not move ordinary application tests into Hermes or embed test cases in the Cavetto Runtime binary.
- Preserve native Rust unit/integration tests, Node/TypeScript tests, framework-native component tests and platform test harnesses where they prove the correct layer.
- Use the Cavetto Runtime for claims that depend on the real Hermes/Framework/Scene/GPUI Host integration. Use the cheapest lower-level test that proves a framework-local or pure-logic claim.

Tests are repository code; Test Run and Test Step are runtime execution records. Do not confuse the durable test definition with one particular run.

## 3. Test Run and Test Step contract

A long-running test must expose its execution as a sequence of meaningful, inspectable steps.

A Test Run identifies at least:

- stable test ID and test source path;
- source revision/dirty-state digest and test file digest;
- target environment, platform, framework and build profile;
- Build Artifact, App Generation, Code Revision, Hermes/HBC and relevant adapter identities;
- Development Session, Runtime Process Instance and controller identity;
- deterministic seed, fixture/override manifests and external dependency profile;
- start/end times, attempt identity, status and evidence completeness.

A Test Step identifies at least:

- stable step ID and human-readable intent;
- source file/line/column when available;
- start/end sequence and duration;
- preconditions and their observed result;
- action/operation ID and stage-aware operation receipt;
- synchronization barrier or state predicate;
- postconditions/assertion outcomes;
- before/after observation references, Trace and relevant artifacts;
- active interventions and their provenance;
- failure classification and recovery eligibility.

A step should be small enough that a developer or Agent can understand its intent without replaying an opaque block of dozens of UI actions. Group related steps into named scopes, but do not turn the entire user journey into one uninspectable step.

The Test SDK's future `step`, `waitFor`, `checkpoint`, `expect`, pause/resume and failure hooks must map to typed Runtime operations and the same evidence model. These names are a design direction, not a claim that all of these APIs already exist.

## 4. Authoring rules

### 4.1 Make tests deterministic and self-describing

Every test must state its preconditions, target profile, meaningful assertions and cleanup policy. Use explicit fixture data, deterministic seeds and declared dependency overrides where required. Record build and environment identity so a failure can be reproduced against the same artifact and target profile.

Do not depend on undocumented machine state, a developer's personal account, mutable third-party data, arbitrary wall-clock timing or a previous test's leftovers.

### 4.2 Use explicit synchronization, not guessed delay

Prefer operation receipts, named events, Scene revisions, frame completion and provider/state predicates. Do not use fixed sleeps as the normal way to wait for UI or network completion. A timing test may deliberately measure a duration, but that delay is the object of the test rather than an unexamined synchronization mechanism.

An application-wide "idle" condition is not a valid substitute for waiting on the relevant operation: long-lived sockets, polling and animations may never become idle.

### 4.3 Separate real user behavior from test setup

- Use fixtures to establish initial data and application preconditions.
- Use Stub/Fake/Mock/Fault Injection at declared dependency ports.
- Use real GPUI Host input for GUI behavior claims.
- Use Store Action dispatch or Provider edits only when the test explicitly claims a state intervention or lower-level state transition.
- Do not directly call a framework listener, invoke a component callback or assign a business-state field and then claim a user-facing GUI flow passed.
- Do not bypass Capability Registry, Dynamic Permission Engine or Network Gateway boundaries.

The test report must identify every intervention that could affect the outcome.

### 4.4 Keep tests maintainable and reusable

- Prefer focused tests for individual behaviors and transitions over one monolithic end-to-end test.
- Share typed helpers and fixtures at the owning test package; do not duplicate ad hoc helper engines.
- Use stable semantic IDs or public selectors. Coordinates are a last resort and must be justified by the target behavior.
- Keep assertions independent from the production implementation. A test must not compute its expected result by calling the same production function being tested.
- Avoid overfitting to incidental layout, internal object ordering or timing that is not part of the product contract.
- Every test has bounded timeouts, explicit cleanup and a stable name/ID.

### 4.5 Stress and compound-failure tests

**Test Control is also a load/stress/soak and fault-combination facility.** Reuse Fixture, Stub, Mock, Fake, Spy, Fault Injection, Clock/Scheduler Control, real Host input, Scenario and Test SDK to generate high-volume data and operations, concurrent requests, bursts, sustained load, resource pressure and complex interleaved failures/recovery. Drive the actual system under test; keep dependency substitutions explicit and separately measure workload-generator overhead. Increase load until a declared capacity/latency/resource/error/recovery limit is observed, not merely until a fixed script passes. Preserve seeds, workload profile, actual offered and completed throughput, concurrency, latency distributions, frame/jank metrics, memory/resource trends, queue/backpressure, dropped evidence and first-failure Trace/Recording/artifacts. Correlate the first failure with the real operation/task/state/frame and retain a minimized durable regression when possible. Report synthetic-dependency and real-service measurements separately; never claim a fake dependency measures real service or physical display performance. Use configurable budgets, cancellation and isolated test data; no uncontrolled load on external services.

The load driver may use authorized development JavaScript or the existing Test SDK/Scenario/Host input operations. External tools may assist or independently validate outcomes under AGENTS.md; their success cannot establish native Dev-CLI acceptance. Identify which layer is exercised: direct business/Scene operations do not prove real GUI input. For performance measurements distinguish baseline, instrumentation and load-generation costs; preserve actual samples and missing data. Use focused lower-layer load tests and representative real-Host workloads rather than forcing every high-volume operation through OS automation.

## 5. Debug-first execution rules

1. Attach every live GUI test to a Development Session and create an identifiable Test Run.
2. Emit step start/completion/failure boundaries and operation receipts. A single final Scenario result is not sufficient for a long workflow.
3. Capture low-cost Flight Recorder data during execution. Deep snapshots, Hermes scopes and full frames may be captured on checkpoints, breakpoints or failure according to policy.
4. On first failure, preserve the current application/VM state where safe, the failing step cursor, preceding successful step receipts, Trace, diagnostics, active interventions, source identity and available state/frame evidence.
5. Do not automatically rerun a failed long workflow before its failure evidence is secured.
6. Do not silently retry a timed-out or non-idempotent action. Inspect the operation receipt and application state first.
7. Each deliberate retry is a separate attempt with its own ID, source/build/target identity and evidence. Report flaky outcomes rather than hiding them behind a passing retry.
8. Permit an authorized attached developer or Agent to pause, inspect, execute target JS, change state/functions/hooks or dependency behavior, abort or continue the Test Run without mandatory pre-registration or a second execution engine. A persisted paused status is not proof the runner stopped: acknowledge the actual safe execution boundary, preserve completed steps and first-failure evidence, prevent new submissions while paused, and resume the same live attempt where possible. Abort stops new work and reports actual in-flight effects; if a restart invalidates the live continuation, explicitly branch or start a new attempt. Debugger/clock/workload/provider pause scopes are separate.
9. A source rebuild/reload that invalidates the old App Generation or pause handles creates a new execution branch/attempt. Never pretend that stale VM-local handles or stack frames survived.
10. Failure evidence is committed before the system reports a diagnosable failure as fully captured. If evidence is incomplete, report the missing portions explicitly.

## 6. Failure classification and recovery

At minimum, distinguish:

- **Application failure:** the application violates an assertion or throws an application error.
- **Test-code failure:** the test contains an invalid assumption, selector, setup or assertion.
- **Synchronization failure:** the expected operation/event/state did not reach the declared barrier before its deadline.
- **Infrastructure failure:** Runtime, Host, VM, transport or evidence subsystem failed before a meaningful application verdict.
- **Unsupported:** the target did not declare a required capability.
- **Inconclusive:** the run lacks evidence needed to make a correct claim.

A timeout does not prove an operation did not happen. A transport disconnection does not prove the application action was not delivered. Before retrying a non-idempotent action, inspect its receipt and current application state. Where supported, resume the same live Test Run after a safe pause; otherwise create a new attempt with a declared reset or a Recording-based replay.

A passing retry must not overwrite the failing attempt. Flake rate, first failure, all attempt traces and the final verdict remain queryable.

## 7. Promote exploration into durable regression tests

Interactive development and Agent-guided exploration may begin without a prewritten test. The promotion process is:

```text
Attach to live Development Session
  -> explore and inspect
  -> capture Trace / Recording / Intervention provenance
  -> identify a concrete behavior or defect
  -> reduce to the smallest meaningful reproduction
  -> add independent expected outcomes
  -> write the test into the owning repository test suite
  -> run it from declared initial conditions
  -> debug and stabilize it
  -> commit the test and any sanitized fixtures
  -> add it to the relevant CI gate
```

A discovered regression should become a committed test unless there is a documented reason why it cannot be made deterministic or safely represented. Preserve the original failure evidence even after the permanent regression test passes.

Agent-generated test candidates are not automatically committed. The Agent must reduce redundant sequences, retain a reproducible seed/counterexample, use independent assertions, check for duplication, and leave the resulting code reviewable.

## 8. Coverage and test-strength policy

Report different evidence dimensions separately:

- source line/branch/function coverage;
- behavior and state-transition coverage;
- failure, cancellation, retry and recovery coverage;
- concurrency and async ordering coverage;
- platform/framework/environment coverage;
- assertion strength, including mutation-testing evidence;
- replayability and diagnostic completeness.

Executed code is not verified behavior. A passing assertion without required committed evidence is not evidenced coverage. Tests that rely on an intervention must report that intervention and cannot be used as evidence for the uninjected user path.

Use fast-check or other language-native generative tools where their models and shrinking semantics are independent and reproducible. Use mutation testing to test whether assertions detect plausible defects. Do not add generated cases solely to inflate line coverage.

## 9. Definition of Done for a repository test

A new or modified test is complete only when:

- its source code is committed in the appropriate repository test suite;
- its stable name/ID, setup, target profile and expected behavior are explicit;
- async completion is synchronized with a declared barrier/predicate;
- failure produces a useful step-level receipt and diagnostic bundle;
- retries are explicit and independently recorded;
- fixtures, overrides and interventions have deterministic scope/cleanup and visible provenance;
- GUI claims exercise the real GPUI Host path;
- the test can run independently from a clean declared initial state;
- the relevant local test and/or CI gate passes;
- the catalog/feature status is updated only if the feature's implementation/verification evidence actually changed.

A design document, sample snippet, one successful manual run or a generated test candidate is not by itself evidence that the Test SDK or Test Run capability is implemented.

## 10. Repository status

This document is a normative development standard and accepted design contract. The Test Run/Step protocol, full step-level Runtime integration and any Test SDK convenience APIs remain implementation work tracked by FTR-TST-008. Existing test suites are not automatically retrofitted merely by adding this document; adopt the standard when each test area is next created or modified, then migrate critical long-running GUI workflows according to the implementation plan.

## Visual and structural test evidence

Visual tests use the actual supported frame-capture path and a coherent observation, not reconstructed Scene screenshots or unqualified desktop captures. Follow [Visual Regression Testing](./product/features/FTR-TST-009-visual-regression-testing.md). Golden baseline PNG/profile/intent are reviewed source assets; Actual/Diff and manifests are run artifacts. Compare independent expected pixels or explicit structural/geometry assertions; a visual pass does not prove interaction or persistence. Never auto-update a failed baseline; use explicit reviewed update. For animation samples specify virtual time and the matching rendered frame. Preserve first failing actual/diff, environment, observation identity, step, trace, active interventions and result before retry. Collect full screenshots at relevant checkpoints/failure or explicit policy, not by default after every operation. Use focused in-process Host input tests during feature development, and separate physical OS/device acceptance where needed.
