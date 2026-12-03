# DOM-DEV — Development Runtime

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-DEV`)

## 1. Domain Boundary & Responsibilities

Owns live development session lifecycle, App Generation and Observer/Controller/Owner lease governance, bounded read-only Object Inspection, framework-specific inspection adapters, registered Application Debug Providers with watch/diff, and Hermes active-scope debugging (strictly gated by `D0` feasibility proof).

## 2. Explicit Non-Goals

- Does **not** expose arbitrary JS/Rust code evaluation, arbitrary heap serialization, or generic state setters.
- Does **not** integrate third-party DevTools (Svelte/Solid/Vue/React DevTools, CDP, browser inspector servers).
- Does **not** claim active local-variable visibility where `D0` evidence has not proved VM/HBC support.

## 3. Capabilities

### Session & Lease Management
- `FTR-DEV-001`: Persistent logical Development Session across Runtime Process Instances, App Generations, and fenced Observer/Controller/Owner leases.

### State & Object Inspection
- `FTR-DEV-002`: Bounded `DebugValue` object inspector with lazy expansion, pagination, cycle handling, and redaction (`D1`).
- `FTR-DEV-003`: Svelte, Solid, and future Vue/React Inspection Adapters normalizing component/reactive state (`D2`).
- `FTR-DEV-004`: Registered JS/Rust Application Debug Providers with snapshots, watch, diff, and bounded history (`D3`).

### Execution Scope Debugging
- `FTR-DEV-005`: Pinned Hermes `DebuggerAPI` / `AsyncDebuggerAPI` scope inspection, pause/step control, and source mapping (`D0`, `D8`, `RD0–RD5`).

## 4. Authoritative Contracts & References

- [`DEVELOPMENT_RUNTIME_DESIGN.md`](../../DEVELOPMENT_RUNTIME_DESIGN.md)
- [`REMOTE_DEBUGGING_DESIGN.md`](../../REMOTE_DEBUGGING_DESIGN.md)
- [`D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md`](../../D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md)
- [`D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md`](../../D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md)
- [`AGENT_GUI_RUNTIME_PLAN.md`](../../AGENT_GUI_RUNTIME_PLAN.md) (`D0–D3`, `D8`, `RD0–RD5`)
