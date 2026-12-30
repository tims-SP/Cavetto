# DOM-TST — Test Control & Scenario

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-TST`)

## 1. Domain Boundary & Responsibilities

Owns deterministic preparation, exploratory dynamic JavaScript, fixtures, typed and dynamic dependencies/hooks, route control, [Scenario](../../specs/evidence-replay-and-testing.md) IR, independent Replay, Debug-First Test Runs, Coverage and generative testing. The same controls support load, stress, spike, soak, capacity, compound faults and recovery analysis; use the shared Runtime and Evidence. See [Test Coverage & Generative Testing Design](../../specs/evidence-replay-and-testing.md).

## 2. Explicit Non-Goals

- Keeps test orchestration outside the application VM. Scoped test hooks and fixtures must use the runtime control plane.
- Does **not** bypass the [Rune](../../specs/rune-backend.md) Host Renderer to manufacture UI outcomes.
- Does **not** treat exploration traces as tests without explicit expected outcomes and repeated independent passes.

## 3. Capabilities

### Fixtures & Dependency Overrides
- [`FTR-TST-001`](../feature-catalog.md#ftr-tst-001): Scoped Fixture lifecycle, scalable data generation and injection with provenance.
- [`FTR-TST-002`](../feature-catalog.md#ftr-tst-002): Typed and dynamic Stub/Fake/Mock/Spy implementations, stateful behavior and compound fault rules under development authorization.

### Hooks & Navigation Control
- [`FTR-TST-003`](../feature-catalog.md#ftr-tst-003): Registered and dynamically supplied Lifecycle, Observability and Intervention Hooks.
- [`FTR-TST-004`](../feature-catalog.md#ftr-tst-004): Optional Application Route Provider distinguishing User Navigation, Deep Link, and Test Entry modes.

For `test_control.route.navigate` and Scenario `navigate`, supply the public ID of an enabled, inactive application tab. Both paths use Host input and require the requested tab to become selected in a newer committed [Scene](../../specs/scene-and-host.md) before updating route history. The Host must match the request's session, process, and generation. The newly selected Tab must be confirmed in a Scene from the original producer. Test Entry also records the intervention request. Unknown routes, ordinary buttons and unsupported deep links cannot complete navigation.

### Motion Test Control
- [`FTR-TST-006`](../feature-catalog.md#ftr-tst-006): MotionDomain virtual-time and algorithm trajectory simulation; extend with actual timestamped Host input sequences for interactive replay (DT6). Motion-only simulation, direct framework invocation and actual Host input are distinct evidence categories.
- Interactive motion acceptance uses actual Host input and rendering; algorithm-only trajectories prove only the motion model.
- Reuse the shared Scenario IR and evidence rules. See [Cavetto Motion Architecture — Runtime & DevTools](../../specs/motion.md).

### Scenario Authoring & Replay
- [`FTR-TST-005`](../feature-catalog.md#ftr-tst-005): Declarative Scenario IR, trace-to-scenario authoring, independent multi-outcome assertions, and regression promotion (`D6`, `P8`).

The [Settings replay driver](../../../tools/e2e/run-sdk-and-replay.mjs) owns its child processes and keeps one private data directory. For `restart_app`, wait for the old child to exit, start a replacement, match its PID and Runtime identity against its ready descriptor, and acquire a fresh controller lease. Submit `scenario.run` with `scenario` and a sibling `restartFrom` containing the preceding `pid`, `sessionId` and `processInstanceId`. The supervisor binds the PID to the old child. Runtime checks that PID is no longer live and compares the last two stored lease records for the same principal, distinct sessions and distinct Runtime instances. Only the first scenario in the new generation-one session can use that transition. A reload cannot satisfy it. The driver checks both Settings panels on each round trip before saving and retrying.

### Debug-First Test Run & Durable Test Suites
- [`FTR-TST-008`](../feature-catalog.md#ftr-tst-008): Source-controlled, inspectable test execution using Test Run/Step identities, explicit barriers, failure evidence preservation, Agent pause/inspect/resume and regression promotion. Test SDK remains a client of the shared Rust Runtime; it is not a second test engine.
- [`FTR-TST-007`](../feature-catalog.md#ftr-tst-007): Coverage, property/model-based generation, mutation and combinatorial tests, Agent-guided stress/soak/capacity exploration and first-failure diagnosis. Catalog records actual implementation status.

### Visual Regression Testing
- [`FTR-TST-009`](../features/FTR-TST-009-visual-regression-testing.md): Actual frame capture profile, source-controlled Golden PNG and manifest, Expected/Actual/Diff comparison, structural and animation assertions, failure artifacts and explicit baseline updates. See [Visual Regression Testing](../features/FTR-TST-009-visual-regression-testing.md) (DT3/DT4/DT6).

## 4. Authoritative Contracts & References

- [`DEV_RUNTIME_DESIGN.md`](../../specs/dev-runtime-control-plane.md)
- [`DEBUG_FIRST_TESTING_STANDARD.md`](../../specs/evidence-replay-and-testing.md)
- [`LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md`](../../specs/dev-runtime-control-plane.md)
- [`TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md`](../../specs/evidence-replay-and-testing.md)
- [`DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md`](../../specs/evidence-replay-and-testing.md)
- [Cavetto Motion Architecture — Runtime & DevTools](../../specs/motion.md)
- [`GUI_TESTING_DEBUGGING_ITERATION_PLAN.md`](../../specs/devtools-and-ci-runbook.md)
- [`ITERATIVE_TESTING_AND_DEBUGGING.md`](../../specs/devtools-and-ci-runbook.md)
- [`schemas/dev-runtime/0.1/scenario-result.schema.json`](../../../schemas/dev-runtime/0.1/scenario-result.schema.json)
- [`DEVTOOLS_IMPLEMENTATION_PLAN.md`](../../specs/dev-runtime-control-plane.md) (`D4`, `D6`, `P8`)
