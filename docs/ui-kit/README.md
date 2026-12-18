# Cavetto UI Kit

- **Status:** Current [UI Kit](../../packages/ui-kit/tokens.ts#themes) architecture; status in the product catalog.
- **Product Domain:** [`DOM-UIK`](../product/domains/ui-kit.md)
- **Authority:** Feature metadata is owned by [`docs/product/catalog.json`](../product/catalog.json); this document is the UI Kit architecture entry point.
- **Scope:** An in-repository, GPUI-native component system adapted from shadcn/ui for the current Cavetto application runtime.

## 1. Product Decision

Build a project-owned **Cavetto UI Kit** inside this repository. Use shadcn/ui as an upstream reference for component inventory, composition patterns, public API conventions, visual design, accessibility expectations, and source-distribution practices. Do not import its browser runtime as the implementation foundation.

The two codebases have different purposes:

- **Upstream reference:** pinned, read-only evidence used to understand and selectively track [shadcn](../../packages/ui-kit/tokens.ts#themes) changes.
- **[GPUI](../specs/gpui-backend.md) adaptation:** project-owned components, design tokens, component recipes, contracts, tests, and registry data implemented against this repository's Host Runtime.

The GPUI adaptation is not a browser-compatible port of shadcn. It is a native component system that preserves familiar component concepts where they remain useful. Component semantics and the concrete Host implementation remain distinct under the [UI backend architecture](../specs/gpui-backend.md). The UI Kit targets GPUI today; this does not require a second implementation or a lowest-common-denominator component API.

## 2. Current Repository Constraints

The plan must respect the current repository state:

- Framework selection belongs to [DOM-FRM](../product/domains/framework-runtime.md).
- The existing root build and six-platform benchmark pipeline are not the UI Kit build system.
- Real Host rendering and input are governed by the Host/Input contracts; verify the capability and target in the product catalog.
- The current [Scene](../../crates/cavetto-scene-mutation/src/lib.rs::Scene) is a framework-neutral retained host graph, not a browser DOM.
- The UI Kit must not claim successful real GPUI rendering or interaction until those host capabilities are implemented and verified.

The UI Kit is developed in this repository, but its demo/build/test flow must remain isolated from the benchmark workload and benchmark acceptance evidence.

## 3. Architecture

```text
shadcn/ui upstream reference
  ├── component inventory and composition
  ├── API and behavior reference
  ├── visual/theme reference
  └── selected source snapshots + provenance
                 |
                 v
        GPUI adaptation process
                 |
                 +--> Design Tokens and Themes
                 +--> Style Recipes and Variants
                 +--> Component Contracts
                 +--> GPUI Native Primitive requirements
                 +--> Framework-specific components
                 +--> Tests, examples and registry
                              |
                              v
             Supported application framework package
                              |
                              v
                Existing Framework Adapters
                              |
                              v
                 Shared Scene / GPUI Host
```

Ownership boundaries:

- Frameworks own component composition, props, reactive state, lifecycle, and framework-native event callbacks.
- Component packages own component API, composition, recipes, and high-level behavior coordination.
- GPUI Host owns actual hit testing, focus, input, layout, native overlay presentation, animation execution, and painting.
- Shared Scene remains the only retained host node tree.
- Native primitives are added only for capabilities that cannot be represented faithfully by ordinary Scene nodes and typed host properties.

## 4. Explicit Decisions

| Area | Decision |
|---|---|
| Upstream | Track shadcn/ui as a pinned reference, not as a runtime dependency |
| Initial reference flavor | Base UI behavior + base-nova visual source, subject to pinning an exact upstream commit |
| Component model | Preserve Root / Trigger / Content / Item composition where useful |
| Framework model | Follow DOM-FRM; preserve native framework semantics |
| Styling | Typed [Design Tokens](../../packages/ui-kit/tokens.ts#themes) + Style Recipes + component slots/variants |
| Tailwind | No Tailwind runtime and no general Tailwind compatibility commitment |
| CSS | No general CSS parser, selector engine, cascade engine, or browser CSS runtime |
| Native behavior | Use or extend GPUI-native host capabilities |
| Overlay/layering | Component-semantic overlay and native GPUI paint ordering; no component-authored z-index contract |
| Animation | GPUI animation execution behind a typed component animation contract |
| Source distribution | Project-owned component source and a small registry format; CLI is not an initial requirement |
| Benchmark | UI Kit tests and demos must not alter the existing benchmark workload or its acceptance claims |

A small, build-time utility-to-recipe converter may be evaluated later if real component authoring friction justifies it. It is optional and must not grow into a general CSS/Tailwind runtime.

## 5. Upstream and Adapted Source Separation

See [Upstream Baseline](UPSTREAM_BASELINE.md) and [Adaptation Contract](ADAPTATION_CONTRACT.md).

Do not copy the entire shadcn repository. Record an immutable upstream commit, source paths, hashes, license/provenance, and adaptation notes for each referenced component. Only retain source snapshots that are actually needed for comparison and whose license requirements have been checked.

The adapted component is authoritative for this project. Upstream updates are reviewed and selectively reimplemented; they are never merged automatically into GPUI code.

## 6. Component and Primitive Planning

- [Component Catalog](COMPONENT_CATALOG.md) is the initial component inventory and adaptation queue.
- [Native Primitives](NATIVE_PRIMITIVES.md) defines the bounded host capabilities required by the UI Kit.
- [Implementation Plan](IMPLEMENTATION_PLAN.md) defines gates, order, and verification.

The first vertical slice is **Button → Input → Dialog**. These validate visual recipes, native text input, and the difficult overlay/focus/lifecycle path before broad component migration.

## 7. Non-Goals

- Running arbitrary existing shadcn React/Vue/Svelte/Solid source unchanged.
- Recreating the browser DOM, browser CSS engine, Radix/Base UI runtime, or browser event model.
- Supporting arbitrary `className`, arbitrary CSS overrides, or every Tailwind utility.
- Maintaining unnecessary parallel framework implementations.
- Building the component library into the existing benchmark bundle.
- Implementing all planned components before the Host Renderer and real input path exist.

## 8. Definition of Done

The adaptation is successful when a component:

1. Has a recorded upstream source/version and explicit intentional differences.
2. Implements the shared component contract without depending on browser DOM behavior.
3. Uses project-owned tokens/recipes and GPUI native primitives.
4. Works in the first supported framework through the real GPUI Host Renderer.
5. Has contract, lifecycle, visual, and real-input interaction tests appropriate to its behavior.
6. Reports unsupported host capabilities explicitly rather than silently approximating them.
