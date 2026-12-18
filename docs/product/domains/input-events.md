# DOM-INP — Input & Event

> **Runtime transition:** [SpiderMonkey target architecture](../../specs/runtime-and-core.md) is the accepted next-generation engine decision ([FTR-FRM-010](../feature-catalog.md#ftr-frm-010)); [migration and gates](../../specs/runtime-and-core.md) govern implementation order. The Hermes/HBC/JSI specifics below describe the existing implementation and evidence, not the target engine. Preserve applicable behavior and security boundaries; replace engine-specific mechanisms and re-verify them at cutover.

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-INP`)

## 1. Domain Boundary & Responsibilities

Owns real Host input normalization (pointer, keyboard, text/IME, focus, scroll), reverse Host-to-runtime event routing, owner-thread or Worker command queuing, listener registration/disposal lifecycle, and framework flush/commit completion signals. [GPUI](../../specs/gpui-backend.md) is the current implementation. The [UI backend reservation](../../specs/gpui-backend.md) preserves actual hit/routing authority and event semantics without adding an alternate input path.

FTR-INP-001/002 retain the Hermes implementation and its verification scope. [SpiderMonkey](../../specs/runtime-and-core.md#1-spidermonkey-js-运行时单一现行引擎) delivery uses the same listener and revision checks with its own owner thread or Web Worker. Verify it under FTR-FRM-010 before migration. A permission prompt can consume Host input, but headless permission decisions have no input dependency.

## 2. Explicit Non-Goals

- Does **not** treat direct JS `dispatchEvent` calls (`shared/scene.js`, `click.js`) as proof of GPUI host input or hit testing.
- Does **not** allow Rust to re-enter the JS runtime while a JS evaluation frame is actively executing on the foreground thread.
- Does **not** allow mutating [Scene](../../../crates/cavetto-scene-mutation/src/lib.rs::Scene) control values directly as a substitute for framework state updates.

## 3. Capabilities

### Host-to-Framework Event Bridge
- [`FTR-INP-001`](../feature-catalog.md#ftr-inp-001): Reverse GPUI host event normalization, actual in-process Host input (ID-to-point and explicit point), separate framework invocation, typed pointer/keyboard/text/gesture routing and delivery to the JS runtime (`P2`, `DT2`, `DT6`).
- [`FTR-INP-002`](../feature-catalog.md#ftr-inp-002): Thread-affine Hermes owner-thread command queue preventing runtime re-entry.

### Listener & Commit Synchronization
- [`FTR-INP-003`](../feature-catalog.md#ftr-inp-003): Versioned event listener registration, replacement, and subtree disposal lifecycle.
- [`FTR-INP-004`](../feature-catalog.md#ftr-inp-004): Deterministic framework flush and Scene commit completion signaling for stage-aware barriers.

## 4. Authoritative Contracts & References

- [`FRAMEWORK_HOST_CONTRACT.md`](../../specs/scene-and-host.md) (Sections 5–6)
- [`GUI_TESTING_DEBUGGING_ITERATION_PLAN.md`](../../specs/devtools-and-ci-runbook.md)
- [`schemas/gcp/0.1/event.schema.json`](../../../schemas/gcp/0.1/event.schema.json)
- [`DEVTOOLS_IMPLEMENTATION_PLAN.md`](../../specs/dev-runtime-control-plane.md) (`P2`, `P3`)
