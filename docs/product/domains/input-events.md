# DOM-INP — Input & Event

[Rune integration](../../specs/rune-backend.md) · [Scene and Host](../../specs/scene-and-host.md) · [Runtime and Core](../../specs/runtime-and-core.md)

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-INP`)

## 1. Domain Boundary & Responsibilities

Normalize pointer, touch, keyboard, text composition, focus and scroll events. Keep [window input](../../../crates/cavetto-rune-host-renderer/src/input.rs) and programmatic framework invocation separate in both the API and evidence. Resolve a hit against the current drawn tree and apply clipping, transforms, visibility and focus before delivering events.

Build the [dispatch chain](../../../crates/cavetto-scene-mutation/src/ui_backend.rs::build_dispatch_chain) for the current generation. Send it through the [Host event sink](../../../crates/cavetto-scene-mutation/src/ui_backend.rs::UiEventSink) to the SpiderMonkey owner or browser Worker. Reject stale deliveries after replacement, surface removal or permission loss. A permission prompt can consume Host input. A headless decision requires no simulated click.

## 2. Explicit Non-Goals

- Direct JS dispatch tests listener behavior only. Verify actual input and hit testing on each target.
- Does **not** allow Rust to re-enter the JS runtime while a JS evaluation frame is actively executing on the foreground thread.
- Does **not** allow mutating [Scene](../../../crates/cavetto-scene-mutation/src/lib.rs::Scene) control values directly as a substitute for framework state updates.

## 3. Capabilities

### Host-to-Framework Event Bridge
- [FTR-INP-001](../feature-catalog.md#ftr-inp-001) covers normalized native and browser input. Distinguish physical events, injected Host gestures and framework callbacks.
- [FTR-FRM-010](../feature-catalog.md#ftr-frm-010) owns execution and prevents re-entry. The former [FTR-INP-002](../feature-catalog.md#ftr-inp-002) queue remains a historical reference.

### Listener & Commit Synchronization
- [`FTR-INP-003`](../feature-catalog.md#ftr-inp-003): Versioned event listener registration, replacement, and subtree disposal lifecycle.
- [`FTR-INP-004`](../feature-catalog.md#ftr-inp-004): Deterministic framework flush and Scene commit completion signaling for stage-aware barriers.

## 4. Authoritative Contracts & References

- [`FRAMEWORK_HOST_CONTRACT.md`](../../specs/scene-and-host.md) (Sections 5–6)
- [`GUI_TESTING_DEBUGGING_ITERATION_PLAN.md`](../../specs/devtools-and-ci-runbook.md)
- [`schemas/gcp/0.1/event.schema.json`](../../../schemas/gcp/0.1/event.schema.json)
- [`DEVTOOLS_IMPLEMENTATION_PLAN.md`](../../specs/dev-runtime-control-plane.md) (`P2`, `P3`)
