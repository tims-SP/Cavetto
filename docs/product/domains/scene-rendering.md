# DOM-SCN — Scene & Rendering

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-SCN`)

## 1. Domain Boundary & Responsibilities

The [Scene](../../../crates/cavetto-scene-mutation/src/lib.rs::Scene) owns the logical order, stable identity, properties and listener registrations of the application tree. A validated [Mutation](../../../crates/cavetto-scene-mutation/src/lib.rs::Mutation) batch creates a committed snapshot. The [Rune adapter](../../specs/rune-backend.md) constructs elements, keeps interaction state and records actual drawing. [Motion](../../specs/motion.md) owns effective animated values. [Input](input-events.md) and [inspection](development-runtime.md) must agree on frame identity.

## 2. Explicit Non-Goals

- Does **not** embed framework-specific reactive branches inside Rust `Scene` or `Host Renderer`.
- Application behavior needs real rendering and input evidence. Summary benchmarks cover only explicitly measured workload phases.
- Does **not** parse arbitrary HTML/CSS or expose unrestricted DOM semantics.

## 3. Capabilities

### Retained Scene & Mutations
- [`FTR-SCN-001`](../features/FTR-SCN-001-scene-mutation-engine.md): Strongly-typed `Mutation` enum (`Create`, `Insert`, `Remove`, `Text`, `Attribute`, `Event`) and atomic transactional `Scene` commit/rollback (`crates/cavetto-scene-mutation`).

### Rune Host Rendering
- [FTR-SCN-002](../features/FTR-SCN-002-cavetto-rune-host-renderer.md) maps committed revisions through [RuneView](../../../crates/cavetto-rune-host-renderer/src/lib.rs::RuneView). Window creation and the [browser entry point](../../../crates/cavetto-rune-web-host/src/page.rs::cavetto_web_start) must use the same Scene semantics.

### Geometry & Semantics
- [FTR-SCN-003](../feature-catalog.md#ftr-scn-003) ties bounds in logical coordinates to the generation, Scene revision and frame. Use [actual draw observations](../../../crates/cavetto-rune-host-renderer/src/lib.rs::frame_drawn) and report unknown visibility or clipping where appropriate.
- [`FTR-SCN-004`](../feature-catalog.md#ftr-scn-004): Framework-neutral semantic projection (GCP) supporting role, name, label, testId, actual supported control states, scoped identity and bounded query (DT1).

### Motion Engine & Effective Presentation
- [`FTR-SCN-005`](../feature-catalog.md#ftr-scn-005): [Cavetto Motion Architecture — Runtime & DevTools](../../specs/motion.md), shared `cavetto-motion` engine, typed values/tracks, property mixing, and effective presentation state.
- The Host applies Motion samples, requests layout when required and correlates effective values to the drawn frame. A [Core Presentation](../../../crates/cavetto-core/src/presentation.rs::Presentation) identifies application surfaces separately from frame timing.
- Motion must not write a new Scene mutation for every sample. Base Scene values and effective animated presentation values remain separate.
- Implementation and verification status are tracked by the existing feature in the catalog.

### Rendering Capabilities & Visual Effects
- [FTR-SCN-006](../features/FTR-SCN-006-rune-compositor-transform-blur.md) specifies group opacity, blending, transforms, inverse hit testing and blur. The [UI Kit](../../ui-kit/README.md) can rely on a capability once actual pixel and input tests pass for the selected target.

## 4. Authoritative Contracts & References

- [Rune integration](../../specs/rune-backend.md)
- [`FRAMEWORK_HOST_CONTRACT.md`](../../specs/scene-and-host.md)
- [Cavetto Motion Architecture — Runtime & DevTools](../../specs/motion.md)
- [`GUI_CONTRACT_SPEC.md`](../../specs/scene-and-host.md)
- [`schemas/gcp/0.1/element.schema.json`](../../../schemas/gcp/0.1/element.schema.json)
- [`schemas/gcp/0.1/snapshot.schema.json`](../../../schemas/gcp/0.1/snapshot.schema.json)
- [`DEVTOOLS_IMPLEMENTATION_PLAN.md`](../../specs/dev-runtime-control-plane.md) (`P0`, `P1`)
