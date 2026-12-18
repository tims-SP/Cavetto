# DOM-FRM — Framework Runtime

> **Accepted target:** [SpiderMonkey Runtime Design](../../specs/runtime-and-core.md) and [migration plan](../../specs/runtime-and-core.md), FTR-FRM-010. The descriptions of Hermes, HBC and JSI below describe the currently implemented baseline. Do not extend Hermes as the long-term engine or claim [SpiderMonkey](../../specs/runtime-and-core.md#1-spidermonkey-js-运行时单一现行引擎) has inherited its verification.

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-FRM`)

## 1. Domain Boundary & Responsibilities

Owns JavaScript VM lifecycle ([SpiderMonkey](../../specs/runtime-and-core.md#1-spidermonkey-js-运行时单一现行引擎) Native & WASI Worker + Stencil cache), the [SolidJS](../../specs/scene-and-host.md) 2.0 custom universal renderer, and the forward JS-to-Rust mutation emission sink into Rust [`Scene`](../../../crates/cavetto-scene-mutation/src/lib.rs::Scene).

## 2. Explicit Non-Goals

- Does **not** interpret [GPUI](../../specs/gpui-backend.md) layout/paint primitives or render UI elements ([`DOM-SCN`](scene-rendering.md)).
- Does **not** own GPUI host input hit-testing or reverse host-to-SpiderMonkey event routing ([`DOM-INP`](input-events.md)).
- Does **not** normalize framework reactive internals into one synthetic state engine; [Solid 2](../../specs/scene-and-host.md) keeps native reactivity ([DevTools control plane](../../specs/dev-runtime-control-plane.md)).

## 3. Capabilities

### Selected runtime migration
- [`FTR-FRM-010`](../feature-catalog.md#ftr-frm-010): SpiderMonkey six-platform target, device-local [Stencil](../../specs/runtime-and-core.md#1-spidermonkey-js-运行时单一现行引擎) compilation/cache, isolated application Runtime/Realm, Rust Capability bridge, engine-level debugging and replacement of the existing Hermes execution chain. See the target design and migration plan above.

### VM & Bytecode Execution
- [`FTR-FRM-001`](../features/FTR-FRM-001-lean-hermes-vm-lifecycle.md): Thread-affine Full Hermes VM (`cavetto-hermes-sys` full archive) and Emscripten Full WASM runtime lifecycle (`eval_hbc` + isolated `eval_source`).
- [`FTR-FRM-002`](../feature-catalog.md#ftr-frm-002): Deterministic HBC `v99` bundle compilation from `HEAD` via `hermesc` and Node/esbuild build pipeline.

### Framework Adapters
- [`FTR-FRM-004`](../feature-catalog.md#ftr-frm-004): SolidJS 2.0.5 universal renderer (`apps/solid`, `renderers/solid.js`) — sole authoritative UI framework; the migration plan is historical (superseding deprecated [`FTR-FRM-003`](../feature-catalog.md#ftr-frm-003), [`FTR-FRM-005`](../feature-catalog.md#ftr-frm-005), [`FTR-FRM-006`](../feature-catalog.md#ftr-frm-006)).

### JS-to-Rust Bridge
- [`FTR-FRM-007`](../feature-catalog.md#ftr-frm-007): In-process JSI `cavettoEmit` host function and Web WASM bridge delivering serialized mutation batches to Rust.

## 4. Authoritative Contracts & References

- [`ARCHITECTURE_DECISION.md`](../../archive/ARCHITECTURE_DECISION.md)
- [`CAVETTO_RUNTIME_EVAL_DESIGN.md`](../../archive/CAVETTO_RUNTIME_EVAL_DESIGN.md)
- [`FRAMEWORK_HOST_CONTRACT.md`](../../specs/scene-and-host.md)
- [`DEVTOOLS_ARCHITECTURE.md`](../../specs/dev-runtime-control-plane.md)
- [`DEVTOOLS_IMPLEMENTATION_PLAN.md`](../../specs/dev-runtime-control-plane.md) (`P0`, `P4`)
