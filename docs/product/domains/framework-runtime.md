# DOM-FRM — Framework Runtime

[Catalog](../catalog.json) · [Runtime and Core](../../specs/runtime-and-core.md) · [Scene and Host](../../specs/scene-and-host.md)

## Current path

- [FTR-FRM-004](../feature-catalog.md#ftr-frm-004) owns the [Solid 2 renderer](../../../renderers/solid.ts::render). Reactive code produces typed Scene mutations. It does not depend on a browser DOM, a specific native widget or a drawing API.
- [FTR-FRM-010](../feature-catalog.md#ftr-frm-010) owns SpiderMonkey execution, generation-scoped application state, native and WASI builds, local [Stencil](../../../crates/cavetto-spidermonkey/src/stencil.rs) caching and the bridge to Rust. Application bundles carry JavaScript. A cache miss or invalidated local compilation must be recoverable from that source.
- The native execution owner and [Web Worker](../../../crates/cavetto-spidermonkey/src/lib.rs::run_worker) serialize calls into the VM. Development operations use authorized runtime controls. [Debugger availability](development-runtime.md) varies by execution environment. Always confirm capabilities on the running target.

## Adjacent responsibilities

[DOM-SCN](scene-rendering.md) validates complete mutation batches, publishes [Scene](../../../crates/cavetto-scene-mutation/src/lib.rs::Scene) snapshots and maps them to the [Rune Host](../../specs/rune-backend.md). [DOM-INP](input-events.md) routes normalized events to live listeners. [DOM-CAP](platform-capabilities.md) enforces application authority. Creating a JS realm or running a Worker grants no filesystem, network or cross-application access by itself.

Exercise a bundle through real input, callback, framework flush, commit and drawing on each target. Test failed evaluation, replacement, stale callbacks, storage and cache failures, worker shutdown and generation changes separately. A successful native run does not establish browser or mobile acceptance.

## Historical scope

The [former VM lifecycle](../features/FTR-FRM-001-lean-hermes-vm-lifecycle.md), [former engine conformance plan](../features/FTR-FRM-009-hermes-six-platform-conformance.md), earlier bridges and alternative framework experiments describe historical work. Their original IDs and evidence remain available for tracing. Current deployment and verification use the contracts above.
