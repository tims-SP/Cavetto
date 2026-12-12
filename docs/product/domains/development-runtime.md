# DOM-DEV — Development Runtime

> **Engine transition:** SpiderMonkey Debugger API and a trusted Debugger Realm are the selected target implementation; see [Runtime design](../../SPIDERMONKEY_RUNTIME_DESIGN.md) and [migration SM5](../../SPIDERMONKEY_RUNTIME_MIGRATION_PLAN.md). Existing DevTools contracts remain authoritative; Hermes-specific descriptions/evidence below apply to the current backend only. Actual target eval, live intervention and development authorization remain intact.

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-DEV`)

## 1. Domain Boundary & Responsibilities

Owns the shared Dev Runtime: Live Sessions, identities and leases, object/framework/application inspection, Hermes debugging, authorized target JavaScript execution and live mutation, typed and dynamic interventions, Artifact updates, Recording/Replay, diagnostics and Coverage. Test Runs attach to the same Runtime. Motion execution belongs to Cavetto Runtime.

## 2. Explicit Non-Goals

- Does not expose development execution to ordinary production or unauthorized clients. Authorized target JavaScript and live state edits are product capabilities; raw native pointers, unrelated OS resources and other applications are not implied.
- Does **not** promise writable Hermes locals or arbitrary live function replacement; those require exact pinned-engine feasibility proof.
- Does not require third-party tools to substitute for in-scope Dev-CLI capabilities. Independent tools and justified optional integrations are allowed.
- Does **not** claim active local-variable visibility for a VM/HBC build or target whose debugger capability has not been verified.

## 3. Capabilities

### Session & Lease Management
- `FTR-DEV-001`: Persistent logical Development Session across Runtime Process Instances, App Generations, and fenced Observer/Controller/Owner leases.

### State & Object Inspection
- `FTR-DEV-002`: Bounded `DebugValue` object inspector with lazy expansion, pagination, cycle handling, and redaction (`D1`).
- `FTR-DEV-003`: Solid 2.0 Inspection Adapter normalizing component/reactive state, component ownership and source-to-Scene mapping (D2/DT4); use actual Host layout/style/presentation projections and explicit unavailable mappings.
- `FTR-DEV-004`: Registered JS/Rust Application Debug Providers with snapshots, watch, diff, and bounded history (`D3`).

### Motion Inspection & Evaluation (candidate capability)
- Motion Inspector exposes the Runtime Motion Graph, per-track snapshots, source mappings, lifecycle events, and Presentation Snapshot references.
- Motion Evaluator compares explicit MotionSpec constraints with independent engine and Host presentation evidence.
- These are DevTools capabilities over the same Runtime engine, not a second motion state store or execution algorithm. See [Cavetto Motion Architecture — Runtime & DevTools](../../MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md).

### Execution Scope Debugging
- `FTR-DEV-005`: Pinned Hermes `DebuggerAPI` / `AsyncDebuggerAPI` scope inspection, pause/step control, and source mapping (`D0`, `D8`, `RD0–RD5`).

### Live Development & Runtime Intervention
- `FTR-DEV-009`: Authorized live target JS execution, state/variable edits, temporary functions/hooks, dynamic dependency interventions, Provider/Store operations and actual receipts; consult the catalog for verified scope.

### Application Update Protocol
- `FTR-DEV-010`: Immutable Artifact identity, reliable Full Reload, framework-specific Refresh/Module HMR transactions, Code/Module Revision tracking and safe recovery.

### Deterministic Recording & Time Travel
- `FTR-DEV-007`: Recording, strict Replay, logical historical cursors and exploratory branch execution with intervention provenance; see catalog evidence.

### First-Party Application State Adapter
- `FTR-DEV-008`: First-party Redux Toolkit Action/State/effect observation and replay checkpoints; Redux is not a Runtime dependency.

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
