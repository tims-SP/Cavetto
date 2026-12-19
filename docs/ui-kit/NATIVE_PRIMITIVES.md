# Cavetto UI Kit — Native Primitive Requirements

- **Status:** Draft requirements; implementation remains owned by the relevant Host/Scene/Input features.
- **Owner:** [`DOM-UIK`](../product/domains/ui-kit.md)
- **Authority:** This document states what the [UI Kit](README.md) needs. It does not create a second runtime or override the Host Contract.

## 1. Design Rule

A Native Primitive is a bounded Host capability required by more than one component, implemented against [GPUI](../specs/gpui-backend.md) today. It is not a second component framework, a duplicate [Scene](../../crates/cavetto-scene-mutation/src/lib.rs::Scene), or an application-facing universal platform API.

Express requirements in terms of component semantics rather than GPUI internal types; the [UI backend reservation](../specs/gpui-backend.md) does not require the UI Kit to run on another backend now. Reuse existing GPUI [v1.30.2](../specs/gpui-backend.md) capabilities where they satisfy the requirement. Add the smallest host extension where they do not. Verify exact APIs against the repository's pinned GPUI source before implementation.

## 2. Ownership Boundary

| Responsibility | Owner |
|---|---|
| Component props, open/value/selection state, reactive updates | Framework component |
| Component composition and recipes | UI Kit |
| Node identity and committed parent/child structure | Shared Scene |
| Hit testing and physical pointer/keyboard input | GPUI Host |
| Focus execution and pointer capture | GPUI Host |
| Overlay presentation, positioning and dismissal machinery | GPUI Host |
| Animation evaluation and lifecycle | Cavetto [Motion](../specs/motion.md) Runtime |
| Frame scheduling and actual presentation of Motion values | GPUI Host |
| Actual layout, text layout and painting | GPUI |
| Accessible component meaning | Component contract + semantic projection |
| Framework callback execution | [SpiderMonkey](../specs/runtime-and-core.md) framework listener bridge |

Do not store framework state twice in Rust. Host transient state is allowed only for physical interaction and presentation mechanics.

## 3. Primitive Inventory

### 3.1 Layout and Composition

- Container / Flex / Stack.
- Grid only where required by a concrete component and supported by pinned GPUI.
- Positioned child relative to an explicit containing host.
- Clipping and scroll viewport.
- Intrinsic measurement and bounds observation.
- Sibling order remains the normal layout/document order.

### 3.2 Layering and Overlay

Prefer GPUI-native rendering and composition. Do not expose browser `z-index` as the component library's layer API.

Required concepts:

- **Normal composition:** Stack-like children and explicit paint order.
- **Anchored presentation:** content positioned relative to a trigger or anchor.
- **Deferred presentation:** native GPUI deferred/anchored mechanisms where supported.
- **Overlay scope:** ownership, opening order, nested overlays and dismissal boundaries.
- **Modal scope:** backdrop, input modality, focus scope and restoration.
- **Topmost semantic presentation:** a host-managed layer for UI that must escape ordinary clipping/layout constraints.

The host owns relative ordering of semantic overlay scopes. Component authors declare intent (tooltip, menu, popover, modal, sheet), not arbitrary global integers.

Do not recreate a browser-wide stacking-context engine solely for the UI Kit. A compatibility layer for generic CSS stacking is a separate product decision and is not part of this Native Component Kit.

### 3.3 Focus and Input

Required contracts:

- request/release focus;
- focus scope enter/exit and restoration;
- tab sequence and roving focus;
- keyboard event routing and key repeat;
- pointer capture;
- outside-pointer interaction;
- Escape and dismissal routing;
- text input, composition/IME and selection;
- scroll input and nested scroll coordination.

Keyboard behavior must be component-specific and testable. Do not synthesize browser DOM events.

### 3.4 Animation and Lifecycle

Use the existing [Cavetto Motion Runtime](../specs/motion.md) for authoritative animation evaluation and GPUI's frame scheduling/presentation facilities. Describe component requirements through the shared typed motion contract, not a parallel animation engine:

- target node/primitive;
- property or typed presentation track;
- from/to values;
- duration/delay/easing or spring parameters;
- start/pause/resume/cancel/finish;
- reduced-motion policy;
- completion/cancellation result.

The Scene/node lifecycle must distinguish logical removal from visual exit completion. A removed component may retain a render-only presentation snapshot until its exit animation completes, after which its resources are disposed. This snapshot is not a second interactive Scene node and must not dispatch stale framework events.

The initial component kit need not implement the full CSS Animation or Web Animations API. It must, however, avoid hard-coding animation as a Button/Dialog-specific feature.

### 3.5 Collection and Data Interaction

For Select, Combobox, Command, Menu and similar components, provide shared primitives for:

- item identity and registration;
- enabled/disabled state;
- selected/active item;
- current focus;
- typeahead;
- keyboard movement;
- group/section metadata;
- scroll-to-active item.

Business filtering, sorting, pagination, validation and data fetching remain in the framework/application layer unless a measured host requirement demonstrates otherwise.

### 3.6 Visual Resources

Reuse GPUI native drawing/resource support for:

- text and typography;
- image resources;
- SVG/icon paths;
- borders, backgrounds and shadows;
- transforms and opacity;
- custom paint only for components such as Chart that genuinely require it.

Do not build a general CSS effects engine as a prerequisite for the component kit.

Advanced compositor, GPU effect, subtree-transform and mask requirements are tracked by the [Cavetto Rendering Capability & Visual Effects Roadmap](../specs/scene-and-host.md). Those rendering primitives are owned by [`DOM-SCN`](../product/domains/scene-rendering.md); the UI Kit consumes them through the Host Contract and must not implement a parallel rendering pipeline.

## 4. Cross-Cutting Invariants

1. Shared Scene remains the only retained logical node tree.
2. Layout order, paint order and hit-test order are separate concepts.
3. Overlay presentation must preserve source-node identity and framework ownership.
4. Animation updates presentation values without sending a Scene [Mutation](../../crates/cavetto-scene-mutation/src/lib.rs::Mutation::Create) every frame.
5. A component can use several primitives, but primitive implementation must not be duplicated inside components.
6. Each primitive has an explicit capability/fallback diagnostic for unsupported target backends.
7. Native primitive APIs remain internal to the Host Runtime unless a concrete application-facing API is justified.

## 5. Verification Requirements

Before adopting a primitive, test it through the pinned GPUI version:

- compile/API proof;
- actual window rendering;
- actual pointer/keyboard input;
- focus and lifecycle behavior;
- multiple framework integration where applicable;
- release-mode performance;
- platform capability status.

Do not infer support from a different GPUI fork or an unpinned upstream branch.
