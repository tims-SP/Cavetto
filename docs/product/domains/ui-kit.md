# DOM-UIK — Cavetto UI Kit & Components

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-UIK`)

## 1. Domain Boundary & Responsibilities

Owns the in-repository GPUI-native component system adapted from shadcn/ui: upstream reference provenance, [Design Tokens](../../ui-kit/README.md), Themes, Style Recipes, component contracts, framework component implementations, component tests, and registry/distribution metadata.

The domain consumes Host capabilities implemented by [GPUI](../../specs/gpui-backend.md) today. It does not own a second rendering runtime or require another backend implementation. See [UI Backend Architecture](../../specs/gpui-backend.md).

## 2. Explicit Non-Goals

- Does not implement a browser DOM, general CSS selector/cascade engine, or Tailwind runtime.
- Does not run upstream Radix/Base UI DOM primitives unchanged.
- Does not create a second retained [Scene](../../../crates/cavetto-scene-mutation/src/lib.rs::Scene) tree or a second authoritative copy of framework component state.
- Does not change the existing benchmark app/build path or claim BenchView as real component rendering.
- Conforms to the supported application framework selected by [DOM-FRM](framework-runtime.md); no parallel framework implementations are required.
- Does not promise arbitrary `className`, arbitrary CSS, or full Web component compatibility.

## 3. Capabilities

### Upstream Reference & Adaptation
- [`FTR-UIK-001`](../feature-catalog.md#ftr-uik-001): Pin and document upstream [shadcn](../../ui-kit/README.md) sources and the original-to-GPUI adaptation contract.

### Design System & Component Contracts
- [`FTR-UIK-002`](../feature-catalog.md#ftr-uik-002): Typed tokens, themes, typography and Style Recipes.
- [`FTR-UIK-003`](../features/FTR-UIK-003-native-primitives.md): Bounded GPUI Native Primitive requirements and ownership contract.

### Components
- [`FTR-UIK-004`](../feature-catalog.md#ftr-uik-004): Base visual and form components.
- [`FTR-UIK-005`](../features/FTR-UIK-005-overlay-components.md): Overlay and composite interaction components.
- [`FTR-UIK-006`](../features/FTR-UIK-006-data-content-components.md): Data, date, visualization and content components.

### Distribution & Framework Conformance
- [`FTR-UIK-007`](../feature-catalog.md#ftr-uik-007): Component dependency and registry metadata.
- [`FTR-UIK-008`](../features/FTR-UIK-008-framework-conformance.md): Component contract conformance across supported frameworks.

## 4. Authoritative References

- [UI Kit architecture](../../ui-kit/README.md)
- [Upstream baseline](../../ui-kit/UPSTREAM_BASELINE.md)
- [Adaptation contract](../../ui-kit/ADAPTATION_CONTRACT.md)
- [Native primitive requirements](../../ui-kit/NATIVE_PRIMITIVES.md)
- [Component catalog](../../ui-kit/COMPONENT_CATALOG.md)
- [Implementation plan](../../ui-kit/IMPLEMENTATION_PLAN.md)
- [Framework Host Contract](../../specs/scene-and-host.md)
- [Architecture Decision Record](../../archive/ARCHITECTURE_DECISION.md)
