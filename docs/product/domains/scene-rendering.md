# DOM-SCN — Scene & Rendering

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-SCN`)

## 1. Domain Boundary & Responsibilities

Owns the project-owned retained `Scene` graph, transactional `Mutation` decoding/rollback, UI Host rendering, layout geometry bounds capture, Motion and semantic UI projection (`GCP 0.1`). The Cavetto GPUI Host Renderer remains the sole supported implementation mapping Scene revisions to actual UI. [UI Backend Architecture](../../UI_BACKEND_ARCHITECTURE.md) owns the long-term extension reservation: reusable semantics, backend-local execution, explicit capabilities and real observations. No alternate backend feature or migration is scheduled.

## 2. Explicit Non-Goals

- Does **not** embed framework-specific reactive branches inside Rust `Scene` or `Host Renderer`.
- Does **not** allow `platforms/native/bench_view.rs` summary rendering to satisfy `FTR-SCN-002`.
- Does **not** parse arbitrary HTML/CSS or expose unrestricted DOM semantics.

## 3. Capabilities

### Retained Scene & Mutations
- `FTR-SCN-001`: Strongly-typed `Mutation` enum (`Create`, `Insert`, `Remove`, `Text`, `Attribute`, `Event`) and atomic transactional `Scene` commit/rollback (`crates/cavetto-scene-mutation`).

### GPUI Host Rendering
- `FTR-SCN-002`: `Cavetto GPUI Host Renderer` (`P1`) consuming committed `Scene` revisions to render complete interactive framework UIs.

### Geometry & Semantics
- `FTR-SCN-003`: Revision-pinned GPUI prepaint/layout bounds in window-logical coordinates, rendered-frame identity, visibility/clipping and effective layout/geometry inspection (DT1/DT4).
- `FTR-SCN-004`: Framework-neutral semantic projection (GCP) supporting role, name, label, testId, actual supported control states, scoped identity and bounded query (DT1).

### Motion Engine & Effective Presentation
- `FTR-SCN-005`: [Cavetto Motion Architecture — Runtime & DevTools](../../MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md), shared `cavetto-motion` engine, typed values/tracks, property mixing, and effective presentation state.
- The Cavetto GPUI Host Renderer owns GPUI-specific application of effective motion values, including layout invalidation where required and frame-correlated Presentation Snapshots.
- Motion must not write a new Scene mutation for every sample. Base Scene values and effective animated presentation values remain separate.
- Implementation and verification status are tracked by the existing feature in the catalog.

### Rendering Capabilities & Visual Effects
- `FTR-SCN-006`: GPUI compositor, transforms and blur under the GPUI upstream plan. Remaining candidate effects are tracked in the [Rendering Capability & Visual Effects Roadmap](../../RENDERING_CAPABILITY_ROADMAP.md); the catalog owns status. `DOM-SCN` owns rendering and `DOM-UIK` consumes the capabilities.

## 4. Authoritative Contracts & References

- [`UI_BACKEND_ARCHITECTURE.md`](../../UI_BACKEND_ARCHITECTURE.md) (accepted design reservation; no new feature)
- [`FRAMEWORK_HOST_CONTRACT.md`](../../FRAMEWORK_HOST_CONTRACT.md)
- [Cavetto Motion Architecture — Runtime & DevTools](../../MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md)
- [`GUI_CONTRACT_SPEC.md`](../../GUI_CONTRACT_SPEC.md)
- [`schemas/gcp/0.1/element.schema.json`](../../../schemas/gcp/0.1/element.schema.json)
- [`schemas/gcp/0.1/snapshot.schema.json`](../../../schemas/gcp/0.1/snapshot.schema.json)
- [`DEVTOOLS_IMPLEMENTATION_PLAN.md`](../../DEVTOOLS_IMPLEMENTATION_PLAN.md) (`P0`, `P1`)
