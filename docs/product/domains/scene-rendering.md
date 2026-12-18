# DOM-SCN — Scene & Rendering

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-SCN`)

## 1. Domain Boundary & Responsibilities

Owns the project-owned retained [`Scene`](../../../crates/cavetto-scene-mutation/src/lib.rs::Scene) graph, transactional [`Mutation`](../../../crates/cavetto-scene-mutation/src/lib.rs::Mutation::Create) decoding/rollback, UI Host rendering, layout geometry bounds capture, [Motion](../../specs/motion.md) and semantic UI projection (`[GCP](../../specs/scene-and-host.md) 0.1`). The Cavetto [GPUI](../../specs/gpui-backend.md) Host Renderer remains the sole supported implementation mapping Scene revisions to actual UI. [UI Backend Architecture](../../specs/gpui-backend.md) owns the long-term extension reservation: reusable semantics, backend-local execution, explicit capabilities and real observations. No alternate backend feature or migration is scheduled.

## 2. Explicit Non-Goals

- Does **not** embed framework-specific reactive branches inside Rust `Scene` or `Host Renderer`.
- Does **not** allow `platforms/native/bench_view.rs` summary rendering to satisfy [`FTR-SCN-002`](../features/FTR-SCN-002-cavetto-gpui-host-renderer.md).
- Does **not** parse arbitrary HTML/CSS or expose unrestricted DOM semantics.

## 3. Capabilities

### Retained Scene & Mutations
- [`FTR-SCN-001`](../features/FTR-SCN-001-scene-mutation-engine.md): Strongly-typed `Mutation` enum (`Create`, `Insert`, `Remove`, `Text`, `Attribute`, `Event`) and atomic transactional `Scene` commit/rollback (`crates/cavetto-scene-mutation`).

### GPUI Host Rendering
- `FTR-SCN-002`: `Cavetto GPUI Host Renderer` (`P1`) consuming committed `Scene` revisions to render complete interactive framework UIs.

### Geometry & Semantics
- [`FTR-SCN-003`](../feature-catalog.md#ftr-scn-003): Revision-pinned GPUI prepaint/layout bounds in window-logical coordinates, rendered-frame identity, visibility/clipping and effective layout/geometry inspection (DT1/DT4).
- [`FTR-SCN-004`](../feature-catalog.md#ftr-scn-004): Framework-neutral semantic projection (GCP) supporting role, name, label, testId, actual supported control states, scoped identity and bounded query (DT1).

### Motion Engine & Effective Presentation
- [`FTR-SCN-005`](../feature-catalog.md#ftr-scn-005): [Cavetto Motion Architecture — Runtime & DevTools](../../specs/motion.md), shared `cavetto-motion` engine, typed values/tracks, property mixing, and effective presentation state.
- The Cavetto GPUI Host Renderer owns GPUI-specific application of effective motion values, including layout invalidation where required and frame-correlated [Presentation](../../../crates/cavetto-core/src/presentation.rs::Presentation) Snapshots.
- Motion must not write a new Scene mutation for every sample. Base Scene values and effective animated presentation values remain separate.
- Implementation and verification status are tracked by the existing feature in the catalog.

### Rendering Capabilities & Visual Effects
- [`FTR-SCN-006`](../features/FTR-SCN-006-gpui-compositor-transform-blur.md): GPUI compositor, transforms and blur under the GPUI upstream plan. Remaining candidate effects are tracked in the [Rendering Capability & Visual Effects Roadmap](../../specs/scene-and-host.md); the catalog owns status. `DOM-SCN` owns rendering and [`DOM-UIK`](ui-kit.md) consumes the capabilities.

## 4. Authoritative Contracts & References

- [`UI_BACKEND_ARCHITECTURE.md`](../../specs/gpui-backend.md) (accepted design reservation; no new feature)
- [`FRAMEWORK_HOST_CONTRACT.md`](../../specs/scene-and-host.md)
- [Cavetto Motion Architecture — Runtime & DevTools](../../specs/motion.md)
- [`GUI_CONTRACT_SPEC.md`](../../specs/scene-and-host.md)
- [`schemas/gcp/0.1/element.schema.json`](../../../schemas/gcp/0.1/element.schema.json)
- [`schemas/gcp/0.1/snapshot.schema.json`](../../../schemas/gcp/0.1/snapshot.schema.json)
- [`DEVTOOLS_IMPLEMENTATION_PLAN.md`](../../specs/dev-runtime-control-plane.md) (`P0`, `P1`)
