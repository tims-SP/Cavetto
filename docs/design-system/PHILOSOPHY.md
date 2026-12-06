# Cavetto Design Philosophy

- **Status:** Accepted design direction; P0 baseline v0.1
- **Scope:** Cavetto platform product interfaces, including the Cavetto application and first-party built-in applications
- **Authority:** Product design principles and scope. Concrete visual values, interaction contracts, motion parameters, and component specifications are defined in the downstream Design System documents.
- **Related references:** [Cavetto Brand](../brand/README.md), [Cavetto UI Kit](../ui-kit/README.md), [Built-in Foundation Applications](../BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md), [Application Ecosystem Architecture](../APPLICATION_ECOSYSTEM_ARCHITECTURE.md)

## 1. Purpose

Cavetto needs one product design identity that can extend across desktop, tablet, mobile, and future device categories without becoming a collection of unrelated platform-specific products.

The Design System defines how Cavetto communicates, behaves, and presents information. It is not merely a visual theme or a component library.

The objective is to establish:

1. A recognizable Cavetto visual identity.
2. Consistent product semantics and interaction behavior.
3. Adaptive presentation for different screen sizes and input capabilities.
4. A coherent motion language.
5. Reusable component specifications that can be implemented by different platform renderers.
6. Quality, accessibility, and user-control expectations that apply across the product.

## 2. Product Design Position

### 2.1 Independent design identity

Cavetto owns its visual identity and product interaction language.

Cavetto does not adopt the complete visual language of Apple Human Interface Guidelines, Material Design, or another platform design system as its product identity.

Platform conventions remain important. Cavetto should respect familiar input behavior, accessibility expectations, and operating-system-owned interactions while retaining its own visual language.

### 2.2 Design direction

The accepted visual direction is **Architectural Geometric**:

- **Geometric:** use deliberate geometry, alignment, and proportion.
- **Flat:** prefer clear surfaces, color, and boundaries over decorative depth effects.
- **Structural:** communicate hierarchy through layout and spatial relationships.
- **Precise:** maintain consistent dimensions, spacing, and alignment.
- **Calm:** keep the interface focused on content and tasks rather than decoration.

This is a direction, not a completed visual specification. Exact geometry, typography, colors, icon construction, and surface treatments remain subject to P1 definition and visual validation.

### 2.3 Product character

Cavetto should feel like a coherent, capable, carefully engineered product. It should not imitate a mobile operating system's home screen, a generic SaaS dashboard, or a web component showcase.

Visual distinction should come from proportion, geometry, composition, typography, and consistent behavior—not from adding the brand mark to every component or introducing decoration without a functional reason.

## 3. Design Philosophy

Apple's Human Interface Guidelines are an important reference for human-centered product design. Cavetto adopts the following eight principles as decision-making references, not as an instruction to reproduce Apple's interface appearance.

Reference: [Apple Human Interface Guidelines — Design Principles](https://developer.apple.com/design/human-interface-guidelines/design-principles).

| Reference principle | Cavetto interpretation | Design obligation |
|---|---|---|
| **Purpose** | Every interface element serves a clear user goal. | Do not add UI or motion without a user-facing reason. |
| **Agency** | Users remain in control of their work and data. | Support cancellation, undo, recovery, and user-directed workflows where appropriate. |
| **Responsibility** | The product handles user data and system capabilities responsibly. | Explain permissions and consequential actions; protect privacy; report outcomes honestly. |
| **Familiarity** | Interaction should build on useful existing mental models. | Prefer recognizable conventions over novelty for its own sake. |
| **Flexibility** | The product accommodates different people, devices, and input methods. | Support adaptive layouts, input alternatives, accessibility, and user preferences. |
| **Simplicity** | Remove unnecessary friction without hiding useful capability. | Reduce steps and cognitive load; keep important actions discoverable. |
| **Craft** | Quality is present in details and in real operating conditions. | Validate typography, alignment, state transitions, performance, error handling, and edge cases. |
| **Delight** | The product should feel coherent and satisfying to use. | Use refinement and feedback to improve the experience, not to decorate it gratuitously. |

These principles are evaluated together. For example, visual simplicity must not reduce discoverability; familiarity must not prevent a justified improvement; delight must not delay or obstruct a task.

## 4. Cavetto-specific Principles

The eight reference principles are supplemented with three Cavetto product principles.

### 4.1 Structural Clarity

The interface must make information hierarchy, spatial relationships, available actions, and system state understandable.

Requirements:

- Prefer explicit structure over decorative containers.
- Use alignment, spacing, typography, and boundaries to express hierarchy.
- Avoid making every content group a card.
- Make state and action availability understandable without relying on color or motion alone.
- Keep visual complexity proportional to task complexity.

### 4.2 Adaptive Consistency

The product's semantics and identity remain consistent while presentation and input behavior adapt to the environment.

Requirements:

- Preserve the same task meaning, data meaning, and component state semantics across platforms.
- Adapt layout and interaction to available space, input capability, and task context.
- Do not force desktop interaction onto touch devices or touch interaction onto pointer-first environments.
- Avoid creating unrelated platform-specific visual systems.
- Do not mistake a lowest-common-denominator interface for cross-platform consistency.

### 4.3 User Sovereignty

Users retain meaningful control over their workflow, data, preferences, and consequential operations.

Requirements:

- Prefer reversible operations where feasible.
- Provide clear confirmation for destructive or consequential actions when appropriate.
- Support cancellation for interruptible operations and communicate when an operation cannot be cancelled.
- Do not hide essential functions solely behind undiscoverable gestures.
- Do not use interface patterns to coerce users into a preferred workflow.
- Respect permission boundaries and user preferences.

## 5. Design Decision Precedence

When design goals conflict, resolve them in this order:

1. **Safety, privacy, accessibility, and operating-system requirements.**
2. **Correctness of the task and preservation of user data.**
3. **User control, discoverability, and interaction clarity.**
4. **Efficiency and consistency across the product.**
5. **Visual identity and expressive refinement.**
6. **Decorative effects and novelty.**

A lower-priority goal must not undermine a higher-priority requirement. For example, a branded gesture cannot override a system navigation gesture; a compact layout cannot hide an essential action; a transition cannot delay a user-initiated operation.

Exceptions require an explicit design decision and rationale rather than an undocumented component-level workaround.

## 6. Unified Identity, Adaptive Presentation

### 6.1 What must remain consistent

Across Cavetto desktop, tablet, and mobile interfaces, preserve:

- Brand identity and core visual language.
- Semantic meaning of actions and data.
- Component roles and state meaning.
- Content hierarchy and information architecture where the task is the same.
- Color and typography token semantics.
- Motion principles and feedback meaning.
- Accessibility intent and alternative ways to complete important tasks.

### 6.2 What may adapt

The following may change according to device, available space, input capability, and task context:

- Layout composition, density, and navigation placement.
- Control dimensions and touch target sizes.
- Menu and overlay presentation.
- Gesture and shortcut mappings.
- Whether an operation is inline, anchored, modal, or full-screen.
- The placement of actions and supporting information.
- Use of an operating-system service where it provides the correct system-owned behavior.

### 6.3 Same intent, different interaction

A semantic action can have multiple input mappings.

Examples:

| Semantic action | Pointer-first environment | Touch-first environment | Keyboard |
|---|---|---|---|
| Activate | Click | Tap | Enter / Space where appropriate |
| Contextual actions | Secondary click | Long press and visible More action | Context Menu key / Shift+F10 where supported |
| Navigate back | Visible Back control or application shortcut | Application Back control and supported system navigation | Escape or application shortcut where appropriate |
| Reorder | Pointer drag | Touch drag with an explicit handle where useful | Keyboard move commands where appropriate |
| Select multiple | Modifier-assisted selection | Explicit selection mode | Modifier-assisted selection |
| Zoom | Wheel / trackpad gesture | Pinch | Keyboard zoom commands where appropriate |

These are mappings, not universal hard-coded bindings. Exact behavior must be specified per component and platform. System-reserved gestures and keys take precedence.

### 6.4 Capability-based input model

Do not infer the available interaction model from an operating-system name alone.

A device may expose several capabilities simultaneously, including:

- Pointer: primary/secondary click, hover, drag, precise positioning.
- Touch: tap, long press, pan, swipe, pinch, multi-touch.
- Keyboard: text entry, shortcuts, focus traversal, directional navigation.
- Pen: pointing, pressure, tilt, barrel/side controls where available.
- Accessibility input: screen reader actions, switch control, voice control, and other assistive mechanisms.
- Remote/focus input: directional navigation and activation for TV-like environments.

The interaction layer should respond to actual available capabilities and the current input context. It must also handle changes in connected input devices during a session.

## 7. Platform and Operating-System Boundaries

Cavetto owns its product experience, but it does not replace operating-system responsibilities.

Respect platform behavior for:

- System navigation and reserved edge gestures.
- Permission prompts and authorization flows.
- System keyboard, text input, and IME behavior.
- File, photo, and document pickers where system-owned selection is required or preferable.
- System sharing and handoff mechanisms.
- Safe areas, status/navigation bars, and window insets.
- Accessibility services and system focus behavior.
- Platform-provided haptics and notifications.

Use native system UI when the operation belongs to the operating system, when required by platform policy, or when it materially improves correctness, trust, accessibility, or user familiarity.

Do not use native controls merely to imitate a platform's complete visual design. When Cavetto owns the component presentation, it should use Cavetto's visual language while respecting platform input and accessibility conventions.

## 8. Apple Design References: Adoption Boundary

Apple is a reference for design philosophy and selected interaction principles, not a mandatory implementation template.

Adopt and evaluate:

- Clear purpose and strong information hierarchy.
- Direct manipulation where it makes the task easier to understand.
- Familiar gestures and platform-consistent input behavior.
- Immediate, meaningful feedback.
- Context continuity during navigation and presentation changes.
- Accessibility and reduced-motion support.
- Careful typography, layout, and interaction details.
- User control, reversibility, and clear permission behavior.

Do not automatically adopt:

- Apple's complete visual styling, component shapes, or system materials.
- Liquid Glass or any other platform-specific visual treatment as a Cavetto-wide default.
- SF Symbols as the only icon system.
- iOS navigation or menu behavior on every platform.
- Platform-specific component APIs as the canonical cross-platform component contract.

A reference is adopted only when it supports Cavetto's own product principles and passes the relevant platform and task validation.

## 9. Motion Philosophy

The shared motion direction is **Spatial Continuity**.

Motion should explain a change in state, hierarchy, or spatial relationship. It should not merely decorate an interface.

The motion system must be:

- **Purposeful:** each motion has a user-facing reason.
- **Contextual:** transitions preserve a comprehensible relationship to the initiating action or previous state.
- **Responsive:** direct manipulation follows the user's pointer or touch input.
- **Interruptible:** non-essential motion does not block the next action.
- **Accessible:** reduced-motion preferences are respected, and meaning is not conveyed by motion alone.

Motion durations, easing curves, springs, gesture thresholds, and per-component recipes are not defined here. They belong to the dedicated [P3 Motion specification](README.md#4-specification-map) and must be validated with real components and devices. The separate [Cavetto Motion Architecture — Runtime & DevTools](../MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md) document defines execution, inspection, testing, and diagnostics; it does not define visual token values.

## 10. Product and Application Scope

### 10.1 Cavetto application and platform surfaces

The Cavetto application, platform-owned navigation, system surfaces, and first-party platform experiences are governed by this Design System.

### 10.2 First-party built-in foundation applications

Built-in foundation applications should reuse Cavetto foundations and shared components by default. They may define task-specific information architecture, workflows, and specialized presentation where justified.

Being built in does not mean every application must look like a generic settings page or be constrained to identical layouts.

### 10.3 Third-party independent applications

Third-party applications remain independent products with their own identity and interface.

Cavetto may provide optional tokens, components, patterns, and conformance guidance. It must not force third-party applications to use Cavetto branding or visual design.

This boundary is consistent with [Cavetto Brand Usage](../brand/brand-usage.md) and the [Built-in Foundation Applications & Open Application Ecosystem Plan](../BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md).

## 11. Design Review Requirements

Every substantial screen, component, or interaction change should be reviewed against the applicable questions:

1. What user goal does this solve?
2. Is the information hierarchy understandable?
3. Are essential actions discoverable?
4. Does the design preserve user control and provide recovery where feasible?
5. Does it follow familiar input conventions without copying an unrelated platform's visual style?
6. Does it work with the available pointer, touch, keyboard, pen, and accessibility inputs?
7. Does it respect system-owned gestures and operating-system services?
8. Does the presentation adapt to available space without changing semantic meaning?
9. Does motion explain a change, remain responsive, and respect reduced-motion settings?
10. Are loading, empty, error, disabled, selected, and destructive states designed?
11. Does the design maintain Cavetto's geometric, flat, structural visual direction?
12. Has it been validated on representative target devices rather than only in a desktop preview?

Not every question applies to every component. Inapplicable criteria should be marked with a reason, not silently ignored.

## 12. Non-Goals

This philosophy does not require:

- Recreating iOS, Android, macOS, Windows, or Material Design.
- Making every platform pixel-identical.
- Forcing a single layout across desktop, tablet, and mobile.
- Hiding features to achieve visual minimalism.
- Introducing gestures solely for novelty.
- Replacing system-owned permission, navigation, picker, sharing, or accessibility behavior.
- Rewriting the existing UI Kit or building a second component runtime.
- Forcing third-party applications to adopt Cavetto branding or interface styling.
- Freezing detailed colors, typography, geometry, breakpoints, motion parameters, or component APIs before their dedicated validation.

## 13. Downstream Specifications and Status

This document establishes P0 principles and boundaries. It does not complete the downstream specifications.

| Phase | Specification | Status |
|---|---|---|
| P0 | Design philosophy and product scope | Accepted direction; recorded here |
| P1 | Visual language and semantic design tokens | Not started |
| P2 | Interaction model and platform adaptation | Direction established; detailed specification not started |
| P3 | Motion system | Direction established; detailed specification not started |
| P4 | Component guidelines and adaptive presentation | Not started |
| P5 | Cross-platform reference samples and validation | Not started |
| P6 | Integration with the existing Cavetto UI Kit and Cavetto application | Not started |

Detailed specifications should reference this document rather than redefine its principles. If a downstream specification reveals a genuine conflict, record the conflict and revise the higher-level decision deliberately.
