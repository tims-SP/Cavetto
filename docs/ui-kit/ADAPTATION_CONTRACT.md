# Cavetto UI Kit Component Adaptation Contract

- **Status:** Draft contract for implementation planning
- **Owner:** `DOM-UIK`
- **Consumers:** Design System, Native Primitives, framework component packages, component tests and registry.

## 1. Purpose

Define how a shadcn/ui component is transformed into a GPUI-native component while preserving useful composition and API conventions without inheriting browser implementation details.

The adapted component is the product implementation. The upstream component is evidence and a reference.

## 2. Preserve, Replace, Remove

| Upstream concept | GPUI adaptation | Decision |
|---|---|---|
| Component inventory and taxonomy | Same catalog where useful | Preserve |
| Root / Trigger / Content / Item composition | Framework-native compound components | Preserve when useful |
| Variants and sizes | Typed component variants | Preserve semantics |
| Controlled/uncontrolled state | Framework-owned state | Preserve |
| onOpenChange / onValueChange | Framework callbacks | Preserve semantics |
| Theme tokens | Typed Design Tokens | Reimplement |
| Tailwind classes | Style Recipes and slots | Replace |
| CVA class generation | Typed variant resolution | Replace |
| Radix / Base UI DOM primitives | GPUI Native Primitives | Replace |
| DOM elements | Supported host nodes/native primitives | Replace |
| Portal | GPUI Overlay Host | Replace |
| z-index | GPUI paint ordering and semantic overlay scopes | Remove from public component contract |
| CSS transitions/keyframes | GPUI Animation contract | Replace |
| DOM refs | Host Node Reference where genuinely required | Replace |
| DOM events | GPUI Host Input + framework callbacks | Replace |
| Arbitrary className/CSS overrides | Not supported by default | Remove |
| HTML attributes | Explicit supported component props | Restrict |
| asChild | Explicit Slot/Composition contract | Replace; no DOM cloning assumptions |

Do not preserve a browser API merely because it exists in the upstream component. Preserve user-facing intent when it has a valid GPUI equivalent.

## 3. Component Contract

Every adapted component must specify:

| Section | Required content |
|---|---|
| Identity | Stable component name and upstream source identity |
| Purpose | User-visible problem solved |
| Public API | Props, events, variants, sizes, controlled/uncontrolled behavior |
| Composition | Root, Trigger, Content, Item, slots and nesting rules |
| State | State owner, state machine, state attributes if exposed |
| Interaction | Pointer, keyboard, focus, dismissal and touch behavior |
| Accessibility | Role, name, description, state, announcements and platform limits |
| Native dependencies | Required Host primitives and minimum host capability |
| Styling | Tokens, recipes, slots, visual states and theme behavior |
| Lifecycle | Mount, open, close, exit, detach, disposal |
| Upstream differences | Intentionally removed/changed API and reason |
| Tests | Contract, visual, input, accessibility and lifecycle cases |

A component must not introduce a private replacement for a primitive that already exists in the shared Host Runtime.

## 4. Framework API Policy

Solid is the first implementation target. Svelte is the second conformance target. React and Vue follow only after their framework adapters exist.

The public concepts should align across frameworks, but source syntax must follow each framework:

- React: props, children, hooks and React lifecycle.
- Vue: props, emits, slots and Vue lifecycle.
- Svelte: props, snippets/slots supported by the pinned Svelte version, and Svelte lifecycle.
- Solid: props, children, signals and Solid lifecycle.

Do not force all frameworks into a synthetic component API or shared JS state engine.

## 5. State Ownership

- Framework owns component state such as `open`, `value`, `selected`, and business validation.
- GPUI owns physical input, hit testing, focus execution, pointer capture, native text input, and presentation.
- Host callbacks notify the framework; framework state changes flow back through the normal adapter/Scene commit path.
- GPUI may maintain transient interaction machinery (for example, a focus scope or pointer capture) but must not become a second authoritative copy of component state.
- Native interaction must not bypass the framework's controlled state.

## 6. Styling Contract

The Cavetto UI Kit does not require general CSS or Tailwind runtime support.

Style is expressed by:

1. typed Design Tokens;
2. typed component recipes;
3. explicit variants and sizes;
4. component slots;
5. state-specific recipe entries;
6. theme selection.

An optional build-time converter for a bounded set of static utility classes may be investigated only if it reduces migration cost. It must output typed recipe data and must not create a general selector/cascade runtime.

Arbitrary user CSS and arbitrary `className` overrides are intentionally outside the initial compatibility promise.

## 7. Component Acceptance

A component cannot be marked implemented merely because it builds or renders a static snapshot. Acceptance requires all applicable behavior, lifecycle, visual, real GPUI input, and framework conformance tests. Unsupported capabilities must be reported explicitly.
