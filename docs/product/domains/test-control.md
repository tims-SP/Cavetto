# DOM-TST — Test Control & Scenario

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-TST`)

## 1. Domain Boundary & Responsibilities

Owns deterministic preparation, exploratory dynamic JavaScript, fixtures, typed and dynamic dependencies/hooks, route control, Scenario IR, independent Replay, Debug-First Test Runs, Coverage and generative testing. The same controls support load, stress, spike, soak, capacity, compound faults and recovery analysis; use the shared Runtime and Evidence. See [Test Coverage & Generative Testing Design](../../TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md).

## 2. Explicit Non-Goals

- Does **not** build an in-Hermes JS/TS widget testing framework (`docs/archive/JS_TS_UI_TESTING_SPEC.md` is rejected).
- Does **not** bypass the GPUI Host Renderer to manufacture UI outcomes.
- Does **not** treat exploration traces as tests without explicit expected outcomes and repeated independent passes.

## 3. Capabilities

### Fixtures & Dependency Overrides
- `FTR-TST-001`: Scoped Fixture lifecycle, scalable data generation and injection with provenance.
- `FTR-TST-002`: Typed and dynamic Stub/Fake/Mock/Spy implementations, stateful behavior and compound fault rules under development authorization.

### Hooks & Navigation Control
- `FTR-TST-003`: Registered and dynamically supplied Lifecycle, Observability and Intervention Hooks.
- `FTR-TST-004`: Optional Application Route Provider distinguishing User Navigation, Deep Link, and Test Entry modes.

### Motion Test Control
- `FTR-TST-006`: MotionDomain virtual-time and algorithm trajectory simulation; extend with actual timestamped Host input sequences for interactive replay (DT6). Motion-only simulation, direct framework invocation and actual Host input are distinct evidence categories.
- Interactive motion acceptance uses actual Host input and rendering; algorithm-only trajectories prove only the motion model.
- Reuse the shared Scenario IR and evidence rules. See [Cavetto Motion Architecture — Runtime & DevTools](../../MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md).

### Scenario Authoring & Replay
- `FTR-TST-005`: Declarative Scenario IR, trace-to-scenario authoring, independent multi-outcome assertions, and regression promotion (`D6`, `P8`).

### Debug-First Test Run & Durable Test Suites
- `FTR-TST-008`: Source-controlled, inspectable test execution using Test Run/Step identities, explicit barriers, failure evidence preservation, Agent pause/inspect/resume and regression promotion. Test SDK remains a client of the shared Rust Runtime; it is not a second test engine.
- `FTR-TST-007`: Coverage, property/model-based generation, mutation and combinatorial tests, Agent-guided stress/soak/capacity exploration and first-failure diagnosis. Catalog records actual implementation status.

### Visual Regression Testing
- `FTR-TST-009`: Actual frame capture profile, source-controlled Golden PNG and manifest, Expected/Actual/Diff comparison, structural and animation assertions, failure artifacts and explicit baseline updates. See [Visual Regression Testing](../features/FTR-TST-009-visual-regression-testing.md) (DT3/DT4/DT6).

## 4. Authoritative Contracts & References

- [`DEV_RUNTIME_DESIGN.md`](../../DEV_RUNTIME_DESIGN.md)
- [`DEBUG_FIRST_TESTING_STANDARD.md`](../../DEBUG_FIRST_TESTING_STANDARD.md)
- [`LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md`](../../LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md)
- [`TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md`](../../TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md)
- [`DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md`](../../DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md)
- [Cavetto Motion Architecture — Runtime & DevTools](../../MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md)
- [`GUI_TESTING_DEBUGGING_ITERATION_PLAN.md`](../../GUI_TESTING_DEBUGGING_ITERATION_PLAN.md)
- [`ITERATIVE_TESTING_AND_DEBUGGING.md`](../../ITERATIVE_TESTING_AND_DEBUGGING.md)
- [`schemas/dev-runtime/0.1/scenario-result.schema.json`](../../../schemas/dev-runtime/0.1/scenario-result.schema.json)
- [`DEVTOOLS_IMPLEMENTATION_PLAN.md`](../../DEVTOOLS_IMPLEMENTATION_PLAN.md) (`D4`, `D6`, `P8`)
