# DOM-FRM — Framework Runtime

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-FRM`)

## 1. Domain Boundary & Responsibilities

Owns JavaScript VM lifecycle, bytecode compilation (`HBC v99`), framework-specific custom renderers (Svelte, Solid, and planned Vue/React), and the forward JSI/WASM mutation emission sink into Rust `Scene`.

## 2. Explicit Non-Goals

- Does **not** interpret GPUI layout/paint primitives or render UI elements (`DOM-SCN`).
- Does **not** own GPUI host input hit-testing or reverse host-to-Hermes event routing (`DOM-INP`).
- Does **not** normalize framework reactive internals into one synthetic state engine; frameworks keep their native reactivity (`DEVTOOLS_ARCHITECTURE.md`).

## 3. Capabilities

### VM & Bytecode Execution
- `FTR-FRM-001`: Thread-affine Full Hermes VM (`hermes-lean-sys` full archive) and Emscripten Full WASM runtime lifecycle (`eval_hbc` + isolated `eval_source`).
- `FTR-FRM-002`: Deterministic HBC `v99` bundle compilation from `HEAD` via `hermesc` and Node/esbuild build pipeline.

### Framework Adapters
- `FTR-FRM-003`: Svelte 5.59 experimental custom renderer (`apps/svelte`, `renderers/svelte.js`).
- `FTR-FRM-004`: SolidJS 1.9.15 universal renderer (`apps/solid`, `renderers/solid.js`) — selected primary production frontend per ADR.
- `FTR-FRM-005`: Planned Vue custom renderer adapter conforming to the shared Host Contract.
- `FTR-FRM-006`: Planned React reconciler host-config adapter with pinned, isolated reconciler API version.

### JS-to-Rust Bridge
- `FTR-FRM-007`: In-process JSI `cavettoEmit` host function and Web WASM bridge delivering serialized mutation batches to Rust.

## 4. Authoritative Contracts & References

- [`ARCHITECTURE_DECISION.md`](../../ARCHITECTURE_DECISION.md)
- [`CAVETTO_RUNTIME_EVAL_DESIGN.md`](../../CAVETTO_RUNTIME_EVAL_DESIGN.md)
- [`FRAMEWORK_HOST_CONTRACT.md`](../../FRAMEWORK_HOST_CONTRACT.md)
- [`DEVTOOLS_ARCHITECTURE.md`](../../DEVTOOLS_ARCHITECTURE.md)
- [`DEVTOOLS_IMPLEMENTATION_PLAN.md`](../../DEVTOOLS_IMPLEMENTATION_PLAN.md) (`P0`, `P4`)
