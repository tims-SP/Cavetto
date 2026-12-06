# DOM-TST — Test Control & Scenario

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-TST`)

## 1. Domain Boundary & Responsibilities

Owns deterministic test preparation and controlled interventions (Fixtures, typed Stub/Fake/Spy/Fault-Injection dependency ports, registered Lifecycle/Observability/Intervention Hooks, Route Provider) and declarative Scenario IR authoring, independent replay, and regression promotion. The planned Motion extension reuses this boundary for virtual-clock control, timestamped Host input replay, frame-step barriers, and motion assertions; it is not a separate runner.

## 2. Explicit Non-Goals

- Does **not** build an in-Hermes JS/TS widget testing framework (`docs/archive/JS_TS_UI_TESTING_SPEC.md` is rejected).
- Does **not** bypass the GPUI Host Renderer to manufacture UI outcomes.
- Does **not** treat exploration traces as tests without explicit expected outcomes and repeated independent passes.

## 3. Capabilities

### Fixtures & Dependency Overrides
- `FTR-TST-001`: Scoped Fixture setup/teardown lifecycle with durable provenance.
- `FTR-TST-002`: Typed application dependency ports supporting Stub, Fake, Spy, and Fault Injection under Session Lease governance.

### Hooks & Navigation Control
- `FTR-TST-003`: Pre-registered typed Lifecycle, Observability, and Intervention Hooks (`D4`).
- `FTR-TST-004`: Optional Application Route Provider distinguishing User Navigation, Deep Link, and Test Entry modes.

### Motion Test Control (candidate capability)
- Extend existing Scenario/Test Control with logical-time advances, frame-step synchronization, timestamped pointer/touch/scroll replay, and typed motion assertions.
- Replay must pass through the real Host input and rendering path. Direct framework callback invocation is insufficient evidence for interactive motion.
- Reuse the shared Scenario IR and evidence rules. See [Cavetto Motion Architecture — Runtime & DevTools](../../MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md).

### Scenario Authoring & Replay
- `FTR-TST-005`: Declarative Scenario IR, trace-to-scenario authoring, independent multi-outcome assertions, and regression promotion (`D6`, `P8`).

## 4. Authoritative Contracts & References

- [`DEVELOPMENT_RUNTIME_DESIGN.md`](../../DEVELOPMENT_RUNTIME_DESIGN.md)
- [Cavetto Motion Architecture — Runtime & DevTools](../../MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md)
- [`GUI_TESTING_DEBUGGING_ITERATION_PLAN.md`](../../GUI_TESTING_DEBUGGING_ITERATION_PLAN.md)
- [`ITERATIVE_TESTING_AND_DEBUGGING.md`](../../ITERATIVE_TESTING_AND_DEBUGGING.md)
- [`schemas/dev-runtime/0.1/scenario-result.schema.json`](../../../schemas/dev-runtime/0.1/scenario-result.schema.json)
- [`AGENT_GUI_RUNTIME_PLAN.md`](../../AGENT_GUI_RUNTIME_PLAN.md) (`D4`, `D6`, `P8`)
