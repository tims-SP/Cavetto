# DOM-DEV — Development Runtime

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-DEV`)

## 1. Domain Boundary & Responsibilities

Each host owns one [CavettoRuntime](../../specs/dev-runtime-control-plane.md) for the lifetime of the application. It manages session identity, lease checks, inspection, input, [SpiderMonkey](../../specs/runtime-and-core.md#1-spidermonkey-js-运行时单一现行引擎) debugging, updates, tests, recording and replay. The CLI, MCP and Test SDK connect to this runtime. Disconnecting them leaves the application running.

## 2. Explicit Non-Goals

- Does not expose target execution to unauthorized clients. Authorized target JavaScript and live state edits are product capabilities; raw native pointers, unrelated OS resources and other applications are not implied.
- Check variable write support and live replacement operations against the exact runtime build and current authorization.
- Does not require third-party tools to substitute for in-scope Dev-CLI capabilities. Independent tools and justified optional integrations are allowed.
- Report unavailable locals when the target cannot expose the selected frame or scope.

## 3. Capabilities

### Session & Lease Management
- [`FTR-DEV-001`](../feature-catalog.md#ftr-dev-001): Persistent logical Development Session across Runtime Process Instances, App Generations, and fenced Observer/Controller/Owner leases.

### State & Object Inspection
- [`FTR-DEV-002`](../feature-catalog.md#ftr-dev-002): Bounded `DebugValue` object inspector with lazy expansion, pagination, cycle handling, and redaction (`D1`).
- [FTR-DEV-003](../feature-catalog.md#ftr-dev-003) projects [Solid 2](../../specs/scene-and-host.md) components, reactive ownership and source mappings. Keep unavailable layout and presentation information explicit.
- [`FTR-DEV-004`](../feature-catalog.md#ftr-dev-004): Registered JS/Rust Application Debug Providers with snapshots, watch, diff, and bounded history (`D3`).

### Motion Inspection & Evaluation (candidate capability)
- Motion Inspector exposes the Runtime Motion Graph, per-track snapshots, source mappings, lifecycle events, and [Presentation](../../../crates/cavetto-core/src/presentation.rs::Presentation) Snapshot references.
- Motion Evaluator compares explicit [MotionSpec](../../specs/motion.md) constraints with independent engine and Host presentation evidence.
- These are DevTools capabilities over the same Runtime engine, not a second motion state store or execution algorithm. See [Cavetto Motion Architecture — Runtime & DevTools](../../specs/motion.md).

### Execution Scope Debugging
- [FTR-DEV-005](../feature-catalog.md#ftr-dev-005) covers native SpiderMonkey scope inspection, pause and stepping on supported builds. Check capabilities before attaching. A Web Preview Worker can reject paused-frame operations even when logging and inspection remain available.

### Live Development & Runtime Intervention
- [`FTR-DEV-009`](../feature-catalog.md#ftr-dev-009): Authorized live target JS execution, state/variable edits, temporary functions/hooks, dynamic dependency interventions, Provider/Store operations and actual receipts; consult the catalog for verified scope.

### Application Update Protocol
- [`FTR-DEV-010`](../feature-catalog.md#ftr-dev-010): Immutable Artifact identity, reliable Full Reload, framework-specific Refresh/Module HMR transactions, Code/Module Revision tracking and safe recovery.

### Deterministic Recording & Time Travel
- [`FTR-DEV-007`](../feature-catalog.md#ftr-dev-007): Recording, strict Replay, logical historical cursors and exploratory branch execution with intervention provenance; see catalog evidence.

### First-Party Application State Adapter
- [`FTR-DEV-008`](../feature-catalog.md#ftr-dev-008): First-party [Redux](../../specs/evidence-replay-and-testing.md) Toolkit Action/State/effect observation and replay checkpoints; Redux is not a Runtime dependency.

## 4. Authoritative Contracts & References

- [`DEV_RUNTIME_DESIGN.md`](../../specs/dev-runtime-control-plane.md)
- [`LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md`](../../specs/dev-runtime-control-plane.md)
- [`DEBUG_FIRST_TESTING_STANDARD.md`](../../specs/evidence-replay-and-testing.md)
- [`DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md`](../../specs/evidence-replay-and-testing.md)
- [`TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md`](../../specs/evidence-replay-and-testing.md)
- [`DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md`](../../specs/dev-runtime-control-plane.md)
- [Cavetto Motion Architecture — Runtime & DevTools](../../specs/motion.md)
- [`REMOTE_DEBUGGING_DESIGN.md`](../../specs/dev-runtime-control-plane.md)
- [`D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md`](../../archive/D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md)
- [`D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md`](../../archive/D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md)
- [`DEVTOOLS_IMPLEMENTATION_PLAN.md`](../../specs/dev-runtime-control-plane.md) (`D0–D3`, `D8`, `RD0–RD5`)
