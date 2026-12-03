# DOM-FRM — Framework Runtime

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-FRM`)

## 1. Domain Boundary & Responsibilities

Owns JavaScript VM lifecycle, bytecode compilation (`HBC v99`), framework-specific custom renderers (Svelte, Solid, and planned Vue/React), and the forward JSI/WASM mutation emission sink into Rust `Scene`.

## 2. Explicit Non-Goals

- Does **not** interpret GPUI layout/paint primitives or render UI elements (`DOM-SCN`).
- Does **not** own GPUI host input hit-testing or reverse host-to-Hermes event routing (`DOM-INP`).
- Does **not** normalize framework reactive internals into one synthetic state engine; frameworks keep their native reactivity (`AGENT_GUI_RUNTIME_ARCHITECTURE.md`).

## 3. Capabilities

### VM & Bytecode Execution
- `FTR-FRM-001`: Thread-affine Hermes Lean VM (`hermes-lean-sys`) and Emscripten WASM runtime lifecycle.
- `FTR-FRM-002`: Deterministic HBC `v99` bundle compilation from `HEAD` via `hermesc` and Node/esbuild build pipeline.

### Framework Adapters
- `FTR-FRM-003`: Svelte 5.59 experimental custom renderer (`apps/svelte`, `renderers/svelte.js`).
- `FTR-FRM-004`: SolidJS 1.9.15 universal renderer (`apps/solid`, `renderers/solid.js`) — selected primary production frontend per ADR.
- `FTR-FRM-005`: Planned Vue custom renderer adapter conforming to the shared Host Contract.
- `FTR-FRM-006`: Planned React reconciler host-config adapter with pinned, isolated reconciler API version.

### JS-to-Rust Bridge
- `FTR-FRM-007`: In-process JSI `gpuiEmit` host function and Web WASM bridge delivering serialized mutation batches to Rust.

## 4. Authoritative Contracts & References

- [`ARCHITECTURE_DECISION.md`](../../ARCHITECTURE_DECISION.md)
- [`FRAMEWORK_HOST_CONTRACT.md`](../../FRAMEWORK_HOST_CONTRACT.md)
- [`AGENT_GUI_RUNTIME_ARCHITECTURE.md`](../../AGENT_GUI_RUNTIME_ARCHITECTURE.md)
- [`AGENT_GUI_RUNTIME_PLAN.md`](../../AGENT_GUI_RUNTIME_PLAN.md) (`P0`, `P4`)
