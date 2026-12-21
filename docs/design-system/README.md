# Cavetto Design System

- **Status:** P0 through P3 define visual language, tokens, interaction and motion. The shared interaction model covers [#169](https://github.com/tims-SP/Cavetto/issues/169). Verification on all six target platforms is pending, as are the standalone platform adaptation guide and P4–P5.
- **Scope:** The visual, interaction, motion, and component design language for Cavetto-owned product experiences.
- **Design authority:** [Design Philosophy](PHILOSOPHY.md)
- **Relationship to existing systems:** Extends the existing Cavetto brand identity and governs the design direction consumed by the Cavetto [UI Kit](../ui-kit/README.md).

## 1. Purpose

The Cavetto Design System defines one coherent product identity across desktop, tablet, mobile, and future device categories.

It separates product design decisions from their platform-specific implementations:

- **Design philosophy** defines product values, decision precedence, and scope.
- **Visual language** defines geometry, color semantics, typography, iconography, spacing, and surfaces.
- **Interaction model** defines semantic actions and how input capabilities map to them.
- **Platform adaptation** defines layout and interaction changes for different environments.
- **[Motion](../specs/motion.md) system** defines transitions, feedback, gesture motion, and accessibility behavior.
- **Component guidelines** define reusable component anatomy, variants, states, and adaptive presentation.
- **Validation** proves the design on representative devices and real interactions.

## 2. Authority and Boundaries

| Area | Authoritative source | Responsibility |
|---|---|---|
| Brand mark, wordmark, brand assets, retained brand palette | [Brand documentation](../brand/README.md) | Protect the Cavetto identity assets |
| Product design philosophy and cross-platform principles | [PHILOSOPHY.md](PHILOSOPHY.md) | Define design decisions and product scope |
| Detailed visual, interaction, motion, and component rules | Documents in this directory | Specify the design system |
| Component implementation, registry, framework adapters, and Host integration | [Cavetto UI Kit](../ui-kit/README.md) | Apply the design specifications through the [Scene contract](../specs/scene-and-host.md) and [Rune](../specs/rune-backend.md). |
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
| P1 | [VISUAL_LANGUAGE.md](VISUAL_LANGUAGE.md) | Geometry, color semantics, typography, icons, spacing, surfaces | Accepted baseline |
| P1 | [TOKENS.md](TOKENS.md) | Semantic token taxonomy, themes, scales, and implementation mapping | Accepted baseline |
| P2 | [INTERACTION_MODEL.md](INTERACTION_MODEL.md) | Shared pointer, touch, keyboard, focus, IME and feedback rules with a platform capability matrix | Specification available. Per-platform runtime checks pending. |
| P2 | `PLATFORM_ADAPTATION.md` | Desktop, tablet, mobile, TV, and system behavior adaptations | Planned |
| P3 | [MOTION.md](MOTION.md) | Apple-grounded fluid spring dynamics, `(duration, bounce)` tokens, spatial continuity, reduced-motion contract | Accepted baseline |
| P4 | `COMPONENT_GUIDELINES.md` | Component anatomy, variants, states, accessibility, adaptive presentation | Planned |
| P5 | `VALIDATION_PLAN.md` | Reference samples, device matrix, visual and interaction acceptance | Planned |

A listed planned document is a roadmap entry, not a claim that the file or specification already exists.

### P3 technical architecture reference

The Runtime and developer-tooling architecture is specified separately in [Cavetto Motion Architecture — Runtime & DevTools](../specs/motion.md). That document defines execution, observation, deterministic testing, and evidence contracts; it does not replace the P3 design specification or define product motion token values.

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
