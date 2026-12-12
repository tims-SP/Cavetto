# FTR-FRM-009 — Hermes Six-Platform Runtime Convergence & Conformance (P2–P5)

> **Runtime transition:** [SpiderMonkey target architecture](../../../SPIDERMONKEY_RUNTIME_DESIGN.md) is the accepted next-generation engine decision (FTR-FRM-010); [migration and gates](../../../SPIDERMONKEY_RUNTIME_MIGRATION_PLAN.md) govern implementation order. The Hermes/HBC/JSI specifics below describe the existing implementation and evidence, not the target engine. Preserve applicable behavior and security boundaries; replace engine-specific mechanisms and re-verify them at cutover.

- **Catalog Record (SSOT):** [`catalog.json`](../catalog.json) (`FTR-FRM-009`)
- **Domain:** [`Framework & Hermes Runtime`](../domains/framework-runtime.md)

> Do not duplicate status, dependency lists, component paths, or CI evidence tables in this file; [`catalog.json`](../catalog.json) is the sole source of truth for metadata.

## 1. Purpose

Keep Native C++ Hermes FFI (`cavetto-hermes-sys` + `cavetto-hermes-bridge`) and Dedicated Worker Emscripten `hermes.wasm` (`-DHERMES_ENABLE_DEBUGGER=true`, HBC v99) behaviorally convergent across all six target platforms (`Linux`, `macOS`, `iOS`, `Windows`, `Android`, `Web`).

## 2. Behavior & Contracts

1. **Unified Engine Identity**: Both native and WASM builds match pinned commit, VM mode (`full`), and bytecode version (`99`) declared in [`tools/matrix_spec.json`](../../../tools/matrix_spec.json).
2. **Conforming Execution Semantics**:
   - `SceneRuntime` vs isolated `EvalRuntime` separation, `withEnableEval` default-off enforcement, HBC v99 header validation, JS exception recovery without VM corruption, bounded OOM isolation, and deterministic Promise/microtask/`setTimeout` ordering (`crates/cavetto-hermes-bridge/tests/conformance.rs`).
   - Web Worker Hermes execution + Scope Debugger parity verified live inside Google Chrome (`tools/e2e/run-web-chrome-e2e.py`).
3. **Host Adapters & Live Runtime E2E**: Host adapter contracts and live UIKit / Solid / Redux E2E suites run identically over Native HBC and Chrome WebGL2 WASM Worker across all six automated platforms.
