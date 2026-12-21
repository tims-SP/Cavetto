# Cavetto UI Kit — Implementation Plan

- **Status:** Historical U0–U8 delivery sequence and reusable acceptance gates. Current status: FTR-UIK-* in the catalog; framework selection: DOM-FRM.
- **Owner:** [`DOM-UIK`](../product/domains/ui-kit.md)
- **Precondition:** Real Host Renderer and Host Input are required for runtime acceptance.

## 1. Execution Principles

- First establish upstream provenance and component contracts; do not mass-copy components.
- Build inside this repository, but keep [UI Kit](README.md) demo/build/tests isolated from benchmark workloads.
- Implement and verify the supported application framework identified by DOM-FRM.
- Build shared native primitives only when multiple components require them or a component's core behavior cannot be represented faithfully by existing [Rune](../specs/rune-backend.md) APIs.
- Do not create a general CSS/Tailwind runtime.
- Every stage has a real observable acceptance gate. Documentation alone is not implementation evidence.

## 2. Phases and Gates

### U0 — Upstream Baseline and Adaptation Rules

Deliver:
- exact shadcn/ui commit and version;
- Base UI + base-nova reference selection confirmation;
- selected component source paths and hashes;
- license/provenance review;
- original-versus-adapted behavior/API matrix;
- component adaptation template.

Gate:
- Button, Input and Dialog have verified upstream source identities and complete adaptation records.
- No full upstream repository mirror is introduced.

### U1 — Design System and Component Contracts

Deliver:
- typed semantic tokens and theme schema;
- typography, spacing, shape, border, shadow and color scales;
- style recipes and variant contract;
- component slots/composition contract;
- component test contract.

Gate:
- Button, Input and Dialog can be specified without arbitrary Tailwind class strings or DOM dependencies.
- Theme changes have deterministic token updates.

### U2 — Native Primitive Contract

Deliver:
- primitive ownership and host capability map;
- layout/stack/positioning requirements;
- overlay, focus, pointer, keyboard, collection, scroll and animation contracts;
- lifecycle and presentation-state boundaries;
- backend capability diagnostics.

Gate:
- each primitive names the public Rune capability it uses, the Cavetto adapter behavior required or the reason the target is unsupported.
- no duplicate [Scene](../../crates/cavetto-scene-mutation/src/lib.rs::Scene) tree or duplicate component state is introduced.

### U3 — Host Runtime Vertical Slice

Depends on existing planned Host features:
- [FTR-SCN-002](../product/features/FTR-SCN-002-cavetto-rune-host-renderer.md): real Rune Host Renderer;
- [FTR-INP-001](../product/feature-catalog.md#ftr-inp-001): real Rune-to-[SpiderMonkey](../specs/runtime-and-core.md) event bridge;
- [FTR-SCN-003](../product/feature-catalog.md#ftr-scn-003) where actual bounds/anchor geometry is required.

Deliver:
- isolated UI Kit Solid demo;
- actual Rune rendering of Button and Input;
- actual pointer, keyboard, focus, text input and IME path;
- Dialog overlay/focus/dismissal/lifecycle path.

Gate:
- tests use real Rune input and actual rendering, not JS-only dispatch or benchmark summary rendering.
- existing benchmark results and workloads remain unchanged.

### U4 — First Components

Implement in this order:
1. Button;
2. Input, Textarea and Label;
3. Dialog, then Alert Dialog;
4. Card, Badge, Separator and basic form controls.

Gate:
- each component passes API/contract, visual, input, lifecycle and semantic tests as applicable.
- Verify the supported framework against the shared contract.

### U5 — Shared Interaction Families

Implement shared primitives and component groups:
- Overlay: Popover, Tooltip, Dropdown Menu, Context Menu, Sheet and Drawer.
- Collection: Select, Combobox, Command, Tabs, Radio Group and menu families.
- Disclosure/animation: Accordion and Collapsible.
- Scroll/navigation: Scroll Area, Sidebar and Carousel.

Gate:
- nested overlays, focus restoration, keyboard navigation, typeahead, pointer anchoring and dismissal behavior pass.

### U6 — Data and Content Families

Implement:
- Calendar and Date Picker;
- Table and Data Table;
- Chart;
- Resizable;
- Attachment, Message and Message Scroller.

Gate:
- data/business state remains framework-owned;
- host-specific virtualization, custom paint, file and scroll features have independent tests and capability reporting.

### U7 — Framework Conformance

Verify the supported framework through the shared Host; no parallel adapter work is implied.

Gate:
- same component contract and behavior test vectors across implemented frameworks;
- each framework retains its own composition and reactivity conventions;
- no framework-specific behavior branches are added to the Rust Scene/Host Renderer.

### U8 — Registry and Distribution

Deliver:
- component dependency metadata;
- framework implementation mapping;
- required primitive and theme dependencies;
- copy/install/update metadata;
- examples and generated documentation.

Gate:
- a project can install or copy a component with its required local dependencies and receive a clear unsupported/missing-prerequisite diagnostic.
- CLI is optional and is not a prerequisite for the first component release.

## 3. Blockers and Sequencing

The UI Kit can complete U0 and much of U1 as design/documentation work. Runtime implementation and acceptance are blocked on actual Host capabilities. Do not work around missing Host Renderer/Input by treating the existing BenchView or JS Scene callback tests as real UI verification.

## 4. Performance Verification

For representative components, compare:
- direct Native Cavetto components;
- framework Scene rendered with no UI Kit wrapper;
- framework Scene rendered with the adapted UI Kit.

Measure construction/update cost, input-to-commit, layout, paint, allocations and memory in Release builds. Component abstraction overhead must be measured separately from the cost of the underlying Host Renderer.

## 5. Explicit Out of Scope

- Arbitrary browser CSS/Tailwind compatibility.
- Running upstream Radix/Base UI DOM components unchanged.
- Importing the full [shadcn](README.md) web app or its build toolchain.
- Changing six-platform benchmark workloads to make UI Kit appear implemented.
- Adding unsupported framework packages as speculative compatibility.
