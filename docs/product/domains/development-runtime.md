# DOM-DEV — Development Runtime

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-DEV`)

## 1. Domain Boundary & Responsibilities

Owns the Cavetto Dev Runtime service used by Cavetto DevTools: Live Development Sessions, App Generation/Code Revision identity, Observer/Controller/Owner lease governance, bounded inspection, framework/application Debug Providers, Hermes scope debugging where supported, typed Runtime Interventions, application Artifact updates, deterministic Recording/Replay and Coverage queries. First-party Redux state observation/edit dispatch is an adapter into these services. Test Runs attach to a Development Session rather than owning another Runtime. The Motion Engine itself belongs to Cavetto Runtime, not Dev Runtime.

## 2. Explicit Non-Goals

- Does **not** expose arbitrary JS/Rust code evaluation, arbitrary heap serialization, arbitrary heap mutation, or generic state setters.
- Does **not** promise writable Hermes locals or arbitrary live function replacement; those require exact pinned-engine feasibility proof.
- Does **not** integrate third-party DevTools (Svelte/Solid/Vue/React DevTools, CDP, browser inspector servers).
- Does **not** claim active local-variable visibility for a VM/HBC build or target whose debugger capability has not been verified.

## 3. Capabilities

### Session & Lease Management
- `FTR-DEV-001`: Persistent logical Development Session across Runtime Process Instances, App Generations, and fenced Observer/Controller/Owner leases.

### State & Object Inspection
- `FTR-DEV-002`: Bounded `DebugValue` object inspector with lazy expansion, pagination, cycle handling, and redaction (`D1`).
- `FTR-DEV-003`: Svelte, Solid, and future Vue/React Inspection Adapters normalizing component/reactive state (`D2`).
- `FTR-DEV-004`: Registered JS/Rust Application Debug Providers with snapshots, watch, diff, and bounded history (`D3`).

### Motion Inspection & Evaluation (candidate capability)
- Motion Inspector exposes the Runtime Motion Graph, per-track snapshots, source mappings, lifecycle events, and Presentation Snapshot references.
- Motion Evaluator compares explicit MotionSpec constraints with independent engine and Host presentation evidence.
- These are DevTools capabilities over the same Runtime engine, not a second motion state store or execution algorithm. See [Cavetto Motion Architecture — Runtime & DevTools](../../MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md).

### Execution Scope Debugging
- `FTR-DEV-005`: Pinned Hermes `DebuggerAPI` / `AsyncDebuggerAPI` scope inspection, pause/step control, and source mapping (`D0`, `D8`, `RD0–RD5`).

### Live Development & Runtime Intervention
- `FTR-DEV-009`: Live Session debugging and typed Runtime Intervention, including Provider-declared edits, Store Action dispatch, live Session-scoped Fixture/Dependency overrides, and L4 paused-frame local-variable inspection/mutation under pause, generation, and code-revision locks (verified on `scope-debug` Native and Hermes WASM Worker builds).

### Application Update Protocol
- `FTR-DEV-010`: Immutable Artifact identity, reliable Full Reload, framework-specific Refresh/Module HMR transactions, Code/Module Revision tracking and safe recovery.

### Deterministic Recording & Time Travel
- `FTR-DEV-007`: Deterministic Recording, Replay Target orchestration, logical historical cursors, first-divergence reporting and Branch Replay (planned; see the Recording/Replay design).

### First-Party Application State Adapter
- `FTR-DEV-008`: First-party Redux Toolkit state-observation adapter for bounded Action/State/effect evidence and replay checkpoints (planned; no Runtime dependency on Redux).

## 4. Authoritative Contracts & References

- [`DEV_RUNTIME_DESIGN.md`](../../DEV_RUNTIME_DESIGN.md)
- [`LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md`](../../LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md)
- [`DEBUG_FIRST_TESTING_STANDARD.md`](../../DEBUG_FIRST_TESTING_STANDARD.md)
- [`DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md`](../../DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md)
- [`TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md`](../../TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md)
- [`DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md`](../../DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md)
- [Cavetto Motion Architecture — Runtime & DevTools](../../MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md)
- [`REMOTE_DEBUGGING_DESIGN.md`](../../REMOTE_DEBUGGING_DESIGN.md)
- [`D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md`](../../D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md)
- [`D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md`](../../D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md)
- [`DEVTOOLS_IMPLEMENTATION_PLAN.md`](../../DEVTOOLS_IMPLEMENTATION_PLAN.md) (`D0–D3`, `D8`, `RD0–RD5`)
