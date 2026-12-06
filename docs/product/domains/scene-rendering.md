# DOM-SCN — Scene & Rendering

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-SCN`)

## 1. Domain Boundary & Responsibilities

Owns the project-owned retained `Scene` graph, transactional `Mutation` decoding/rollback, Cavetto GPUI Host Renderer mapping `Scene` revisions to real GPUI elements, layout geometry bounds capture, and semantic UI projection (`GCP 0.1`).

## 2. Explicit Non-Goals

- Does **not** embed framework-specific reactive branches inside Rust `Scene` or `Host Renderer`.
- Does **not** allow `platforms/native/bench_view.rs` summary rendering to satisfy `FTR-SCN-002`.
- Does **not** parse arbitrary HTML/CSS or expose unrestricted DOM semantics.

## 3. Capabilities

### Retained Scene & Mutations
- `FTR-SCN-001`: Strongly-typed `Mutation` enum (`Create`, `Insert`, `Remove`, `Text`, `Attribute`, `Event`) and atomic transactional `Scene` commit/rollback (`crates/cavetto-scene-mutation`).

### GPUI Host Rendering
- `FTR-SCN-002`: Planned `Cavetto GPUI Host Renderer` (`P1`) consuming committed `Scene` revisions to render complete interactive framework UIs.

### Geometry & Semantics
- `FTR-SCN-003`: Revision-pinned GPUI prepaint/layout bounds index in window-logical coordinates.
- `FTR-SCN-004`: Framework-neutral semantic projection (`GCP 0.1`) supporting role, name, label, testId, and control states.

### Rendering Capabilities & Visual Effects (candidate backlog)
- [Cavetto Rendering Capability & Visual Effects Roadmap](../../RENDERING_CAPABILITY_ROADMAP.md): P0 pinned-GPUI audit and Host mappings; P1 compositor/effect/geometry foundations; P2 common effects; P3 advanced refinements. This work is owned by `DOM-SCN`; `DOM-UIK` consumes the capabilities. Permanent `FTR-*` entries are created only after independent acceptance criteria and dependencies are established.

## 4. Authoritative Contracts & References

- [`FRAMEWORK_HOST_CONTRACT.md`](../../FRAMEWORK_HOST_CONTRACT.md)
- [`GUI_CONTRACT_SPEC.md`](../../GUI_CONTRACT_SPEC.md)
- [`schemas/gcp/0.1/element.schema.json`](../../../schemas/gcp/0.1/element.schema.json)
- [`schemas/gcp/0.1/snapshot.schema.json`](../../../schemas/gcp/0.1/snapshot.schema.json)
- [`DEVTOOLS_IMPLEMENTATION_PLAN.md`](../../DEVTOOLS_IMPLEMENTATION_PLAN.md) (`P0`, `P1`)
