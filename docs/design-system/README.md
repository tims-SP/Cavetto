# Cavetto Design System

- **Status:** P0 baseline established; P1 (`VISUAL_LANGUAGE.md` / `TOKENS.md` with clean-break replacement of temporary [`packages/ui-kit/tokens.js`](../../packages/ui-kit/tokens.js) & [`renderer.rs`](../../crates/cavetto-gpui-host-renderer/src/renderer.rs) defaults) and P2 (`INTERACTION_MODEL.md` minimal `FocusScope`/`Focusable` + `Tab`/`Esc` contract, reserving extensible directional-focus attribute slots) prioritized next; P3–P6 downstream specifications pending
- **Scope:** The visual, interaction, motion, and component design language for Cavetto-owned product experiences.
- **Design authority:** [Design Philosophy](PHILOSOPHY.md)
- **Relationship to existing systems:** Extends the existing Cavetto brand identity and governs the design direction consumed by the Cavetto UI Kit.

## 1. Purpose

The Cavetto Design System defines one coherent product identity across desktop, tablet, mobile, and future device categories.

It separates product design decisions from their platform-specific implementations:

- **Design philosophy** defines product values, decision precedence, and scope.
- **Visual language** defines geometry, color semantics, typography, iconography, spacing, and surfaces.
- **Interaction model** defines semantic actions and how input capabilities map to them.
- **Platform adaptation** defines layout and interaction changes for different environments.
- **Motion system** defines transitions, feedback, gesture motion, and accessibility behavior.
- **Component guidelines** define reusable component anatomy, variants, states, and adaptive presentation.
- **Validation** proves the design on representative devices and real interactions.

## 2. Authority and Boundaries

| Area | Authoritative source | Responsibility |
|---|---|---|
| Brand mark, wordmark, brand assets, retained brand palette | [Brand documentation](../brand/README.md) | Protect the Cavetto identity assets |
| Product design philosophy and cross-platform principles | [PHILOSOPHY.md](PHILOSOPHY.md) | Define design decisions and product scope |
| Detailed visual, interaction, motion, and component rules | Documents in this directory | Specify the design system |
| Component implementation, registry, framework adapters, and Host integration | [Cavetto UI Kit](../ui-kit/README.md) | Implement the approved design specifications on the GPUI backend |
| Operating-system services and system-owned behavior | Platform capability and host specifications | Preserve native OS behavior and capability boundaries |
| Feature status and dependency metadata | [Product catalog](../product/catalog.json) | Single source of truth for tracked feature status |

The Design System does not replace the brand identity or create a second UI runtime. The UI Kit implements the Design System; it does not independently define a competing visual identity.

## 3. Design Principles

The accepted P0 direction is recorded in [Design Philosophy](PHILOSOPHY.md).

- Adopt human-centered principles from Apple HIG as design references, not as a visual template.
- Establish Cavetto's own Architectural Geometric visual direction.
- Keep semantic meaning consistent while adapting interaction and presentation to actual input capabilities.
- Respect system-owned behavior, accessibility, privacy, and user control.
- Use Spatial Continuity as the shared motion direction.
- Keep third-party applications independent.

## 4. Specification Map

| Phase | Document | Responsibility | Status |
|---|---|---|---|
| P0 | [PHILOSOPHY.md](PHILOSOPHY.md) | Design philosophy, precedence, product scope, platform boundaries | Accepted direction; recorded |
| P1 | `VISUAL_LANGUAGE.md` | Geometry, color semantics, typography, icons, spacing, surfaces | Planned |
| P1 | `TOKENS.md` | Semantic token taxonomy, themes, scales, and implementation mapping | Planned |
| P2 | `INTERACTION_MODEL.md` | Input capabilities, semantic actions, interaction states, gesture conflicts | Planned |
| P2 | `PLATFORM_ADAPTATION.md` | Desktop, tablet, mobile, TV, and system behavior adaptations | Planned |
| P3 | `MOTION.md` | Motion principles, duration/easing/spring tokens, transitions, gesture motion | Planned |
| P4 | `COMPONENT_GUIDELINES.md` | Component anatomy, variants, states, accessibility, adaptive presentation | Planned |
| P5 | `VALIDATION_PLAN.md` | Reference samples, device matrix, visual and interaction acceptance | Planned |

A listed planned document is a roadmap entry, not a claim that the file or specification already exists.

### P3 technical architecture reference

The Runtime and developer-tooling architecture is specified separately in [Cavetto Motion Architecture — Runtime & DevTools](../MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md). That document defines execution, observation, deterministic testing, and evidence contracts; it does not replace the P3 design specification or define product motion token values.

## 5. Relationship to Cavetto Brand

The Design System consumes the existing brand identity:

- E. Platform Frame symbol and custom CAVETTO wordmark.
- Existing six-color brand palette.
- Existing logo and app-icon artwork.

The Design System may define additional interface-semantic colors and accessible variants. These additions must not silently change the approved brand mark or redefine the brand palette.

See [Brand Color System](../brand/color-system.md), [Logo Standards](../brand/logo.md), and [Brand Usage](../brand/brand-usage.md).

## 6. Relationship to the Cavetto UI Kit

The current Cavetto UI Kit is the implementation layer for Cavetto-owned components.

The intended dependency is:

```text
Cavetto Design Philosophy
          |
          v
Visual / Interaction / Motion Specifications
          |
          v
Component Guidelines and Contracts
          |
          v
Cavetto UI Kit
          |
          v
Cavetto Desktop / Mobile / Tablet Experiences
```

The Design System owns normative design decisions. The UI Kit owns framework and Host implementation details. The same design contract may have different platform renderers or presentation strategies.

Do not create duplicate token sources, animation runtimes, component registries, or retained UI trees.

## 7. Product Scope

- Cavetto application and platform-owned surfaces: use the Design System.
- First-party built-in foundation applications: reuse the foundations by default and extend presentation for their task-specific needs.
- Third-party independent applications: retain their own brand and interface; Cavetto design resources are optional.

## 8. Change Control

- P0 principles and precedence changes require an explicit design decision.
- Detailed values belong in the relevant P1–P4 specification, not in component-local undocumented constants.
- Platform exceptions must include the affected platform, reason, user impact, and fallback or alternative input.
- A visual or interaction exception must not silently create a second design language.
- Implementation status and verification evidence remain in the product catalog when represented as tracked features.

## 9. Current State

P0 has been recorded. P1–P6 have not been completed by this document.

Do not claim that the design system is implemented or device-validated until reference samples have been run on representative real targets and have passed the relevant visual, interaction, accessibility, and performance checks.
