# Cavetto Framework Host Contract — GPUI Implementation

- **Status:** Accepted contract v0.1 (`CTR-HOST-CONTRACT-0.1`); implementation and verification status follow the product catalog.

> **Runtime transition:** [SpiderMonkey target architecture](SPIDERMONKEY_RUNTIME_DESIGN.md) is the accepted next-generation engine decision (FTR-FRM-010); [migration and gates](SPIDERMONKEY_RUNTIME_MIGRATION_PLAN.md) govern implementation order. The Hermes/HBC/JSI specifics below describe the existing implementation and evidence, not the target engine. Preserve applicable behavior and security boundaries; replace engine-specific mechanisms and re-verify them at cutover.

- **Accepted v0.1** under [`CTR-HOST-CONTRACT-0.1`](product/catalog.json). The [feature catalog](product/feature-catalog.md) tracks implementation and verification by capability.
- The [runtime architecture](DEVTOOLS_ARCHITECTURE.md) governs this contract. The [UI backend architecture](UI_BACKEND_ARCHITECTURE.md) defines the long-term backend boundary. This contract owns retained Scene and Host behavior.
- **Consumers:** Current application renderer (see [DOM-FRM](product/domains/framework-runtime.md)); Rust Cavetto GPUI Host Renderer; Agent semantic projection
- **Purpose:** Define the common retained UI model that the supported application renderer can render through the Host

This specification defines the portable semantic meaning and its current GPUI mapping together. GPUI-specific element types, layout and OS integration describe the sole supported implementation, not a permanent requirement for every future UI backend. No new adapter interfaces or changes to current wire semantics follow solely from the reservation.

## 1. Contract principles

1. The Scene is a project-owned retained UI model, not a browser DOM.
2. Frameworks retain their own component, reactive, lifecycle and event semantics.
3. Adapters translate framework renderer operations into Scene mutations.
4. The selected Host renders committed Scene revisions through its actual UI execution path (GPUI today). It must not render a hand-picked benchmark summary.
5. The Host Contract describes supported UI primitives and properties. It does not promise full HTML/CSS compatibility.
6. The application renderer uses the same shared Scene and Host Renderer.
7. Agent-facing identity and semantics are explicit; internal numeric node IDs are implementation details.
8. Unknown elements or properties are diagnosed, not silently approximated.

## 2. Existing Scene model

The current Scene mutation model supports:
- node kinds: fragment, element, text, comment;
- create, insert/move, remove, text update, attribute update and event-presence mutations;
- ordered parent/child relationships;
- arbitrary JSON attribute values;
- JS-side event listener closures retained in Hermes.

The mutation format covers structural changes. The following sections extend it with Host behavior. See the [typed Scene contract](../crates/cavetto-scene-mutation/src/contract.rs) and [renderer](../crates/cavetto-gpui-host-renderer/src/renderer.rs) for the corresponding implementation.
- accepted element names and their GPUI meaning;
- typed layout/style properties;
- stable public IDs versus internal numeric IDs;
- accessibility/semantic role and state projection;
- event payload and listener identity/lifecycle;
- framework commit/flush boundaries;
- actual layout bounds and frame association.

## 3. Host node categories

Each mounted Scene has its own local node IDs. The [Reading desk example](product/features/FTR-ECO-001-reading-desk.md) keeps per-mount renderer state and validates the mount, revision and listener against the live provider. A local node ID alone cannot identify a target across roots.

The Host Renderer maps supported Scene element names into a small set of GPUI host primitives.

| Category | Initial element names / aliases | Meaning |
|---|---|---|
| Container | panel, div, section, container | Generic layout container |
| Text | label, text, span, paragraph, p | Text content |
| Button | button | Focusable and clickable control |
| Text input | input | Single-line editable control |
| Multiline input | textarea | Multi-line editable control |
| Checkbox | checkbox | Boolean control |
| Switch | switch | Boolean toggle control |
| Image | image, img | Image content with explicit source |
| List | list | Repeated/scrollable content container |
| Row | row | Horizontal layout container |
| Column | column | Vertical layout container |
| Scroll container | scroll | Scrollable viewport |
| Divider | divider, hr | Visual separator |
| Spacer | spacer | Flexible or fixed empty space |
| Fragment | fragment | Structural grouping; no visual box |
| Comment | comment | Ignored by layout and paint |

Aliases are convenience mappings to GPUI primitives. They do not imply browser default styles or browser element behavior.

The first vertical slice must render the actual supported application examples, including panel, label, button, list and row. Unsupported elements must produce a structured diagnostic with node ID/name/property.

## 4. Typed property model

Raw framework attributes remain available in Scene for adapter compatibility and diagnostics. The Host Renderer consumes a normalized typed property projection.

### 4.1 Identity and semantics

| Property | Type | Purpose |
|---|---|---|
| id | string | Stable public selector within the application |
| role | string enum / documented extension | Semantic role |
| name | string | Accessible/Agent-facing name |
| label | string | Explicit control label |
| testId | string | Stable test selector fallback |
| disabled | boolean | Interaction state |
| hidden | boolean | Visibility state |
| selected | boolean | Selection state |
| checked | boolean | Boolean selection state |
| expanded | boolean | Expansion state |
| value | JSON scalar | Control value |

Public ID precedence: explicit public id, then explicit testId, then no public selector. Internal numeric Scene IDs must never be presented as durable public IDs.

### 4.2 Layout

Initial layout properties:

| Property | Accepted values |
|---|---|
| direction | row, column |
| display | flex, none |
| width / height | finite number, supported length string, auto |
| minWidth / maxWidth | finite number, supported length string |
| minHeight / maxHeight | finite number, supported length string |
| flex | non-negative number |
| flexGrow / flexShrink | non-negative number |
| gap / rowGap / columnGap | non-negative number |
| padding | number or four-side object |
| align | start, center, end, stretch |
| justify | start, center, end, between, around |
| overflow | visible, hidden, scroll |
| clip | boolean |

Length parsing must be explicit and limited to the Host Contract. Initial numeric values are Cavetto logical pixels, mapped to GPUI logical pixels by the current Host. Unsupported units are diagnostics, not silently reinterpreted values.

### 4.3 Visual properties

| Property | Accepted values |
|---|---|
| background / color | documented color forms |
| borderColor | documented color forms |
| borderWidth | non-negative number |
| radius | non-negative number |
| opacity | 0..1 |
| fontSize | positive number |
| fontWeight | normal, medium, semibold, bold or supported numeric weights |
| textAlign | start, center, end |
| lineHeight | positive number or supported multiplier |
| fit | contain, cover, fill for image |

The color parser and length parser must be shared and deterministic. Do not inherit CSS cascade, selectors, pseudo-elements or browser layout rules.

### 4.4 Control properties

- Button: disabled, label/name, focusability, supported click and keyboard activation.
- Input: value, placeholder, disabled, readOnly, inputType, selection state where GPUI supports it.
- Textarea: value, placeholder, disabled, readOnly, multiline editing.
- Checkbox/switch: checked, disabled, label/name.
- Image: source reference, alternative text, fit.
- Scroll: scroll offset, viewport bounds and content bounds where exposed.

Controlled values flow framework → Scene → Host Renderer. User input flows Host Renderer → Hermes framework callback → framework state → Scene. Do not mutate Scene control values directly as a substitute for framework state updates.

## 5. Mutation and commit contract

The existing operations remain the conceptual base:
- Create
- Insert / Move
- Remove
- Text
- Attribute
- Event registration state

A committed batch is atomic. No partially applied batch becomes visible to the GPUI Host Renderer.

Each successful commit increments a monotonic Scene revision. The Host Renderer consumes a specific committed revision. The renderer must not observe a partially applied mutation batch.

The current mutation protocol has only an event-enabled boolean. The implementation must extend it carefully to represent event registration lifecycle and avoid stale callbacks after listener removal or node disposal. The exact wire encoding is an implementation decision, but it must be versioned and tested.

## 6. Event contract

**Proposed multi-root extension.** For the [Shell and Skin proposal](APPLICATION_SHELL_AND_SKIN_ARCHITECTURE.md), qualify local node IDs by live root when dispatch crosses Scene boundaries. Route capture, focus and events to the owning instance and invalidate stale targets on detach. Single-Scene tests do not establish this behavior.

### 6.1 Event sources

Events originate from GPUI host elements after normal GPUI hit testing, focus and event routing. The host event is mapped to a Scene node ID and normalized before it crosses into Hermes.

Agent actions may target:
- a semantic public ID, resolved against current bounds;
- an explicit window-logical point, used for custom or non-semantic content.

### 6.2 Initial event types

- pointer: click, down, up, move, enter, leave;
- keyboard: key down, key up, focus in, focus out;
- text: insert text, composition lifecycle where supported;
- scroll: scroll delta and position;
- controls: input/change, checked change.

The initial contract must not claim full browser PointerEvent, KeyboardEvent or IME compatibility. It defines the subset the GPUI host can faithfully provide.

### 6.3 Event payload

Every event payload carries:
- event type;
- target Scene node ID;
- stable public ID when present;
- window ID;
- Scene revision at hit-test time;
- frame ID when available;
- pointer position in window-logical coordinates when applicable;
- key/modifier data when applicable;
- text/value data when applicable;
- timestamp/sequence;
- default-prevented and propagation state where supported.

### 6.4 Framework callback dispatch

The JS side owns the callback closures. Rust does not serialize closures or retain JSI function values.

The reverse bridge invokes a narrowly defined JS host entry point with a typed event payload. That entry point looks up the registered listener(s) and calls the framework-provided callback(s), preserving the adapter's registration/removal semantics.

This callback invocation is valid only after the event was generated by the actual GPUI host interaction path. A direct Agent-to-JS listener call is not GUI E2E.

Event propagation must be specified rather than assumed. P0 must decide whether the initial contract supports target-only dispatch or capture/target/bubble phases. Current application and Host input requirements govern the event contract; see §12 and §13.

## 7. GPUI Host Renderer responsibilities

The Rust Host Renderer must:
- consume a committed Scene revision;
- recursively map Scene nodes into GPUI elements;
- preserve sibling order and structural fragments;
- map supported properties to GPUI layout/style/control APIs;
- attach internal Scene node identity to host elements;
- register GPUI event handlers;
- capture final layout bounds from the actual GPUI layout/prepaint lifecycle;
- publish a revision-consistent node-to-bounds index;
- invalidate the window after a new Scene revision;
- report unsupported or unmeasurable nodes explicitly.

The Host Renderer must not:
- parse arbitrary HTML or CSS;
- create a second shadow tree independent of Scene;
- use fixed benchmark-specific fields;
- call Hermes listeners directly during layout or paint;
- claim layout bounds for nodes that were not laid out.

## 8. Geometry and coordinate model

Agent-facing bounds use window-logical coordinates, with origin at the Window content area's top-left (GPUI content area today). The observation includes scale factor and window dimensions.

Every geometry result includes:
- Scene revision;
- frame ID or render generation when available;
- bounds;
- visibility and clipping state;
- whether bounds are exact, approximate or unavailable.

A locator resolved against revision N cannot be blindly reused after revision N+1. The runtime must re-resolve or return a stale-target error.

## 9. Semantics and query contract

Initial semantic roles:
- generic, text, button, textbox, checkbox, switch, image, list, listitem, separator.

Initial queries:
- by public ID;
- by role and accessible name;
- by visible text;
- by label;
- by test ID.

Queries return matching nodes and their current states. Ambiguous matches are reported; the runtime must not silently choose the first match unless the caller explicitly requests that behavior.

Semantics are derived from explicit host properties and GPUI host state. They are not inferred solely from tag names or screenshots.

## 10. Diagnostics and unsupported behavior

Every unsupported mapping produces a structured diagnostic containing code, severity, Scene node ID, public ID if present, property/element name and explanation.

Examples:
- unsupported element;
- unsupported property;
- invalid property type;
- invalid length/color;
- missing image source;
- duplicate public ID;
- stale geometry;
- node not laid out;
- event listener missing;
- event target removed;
- frame capture unsupported.

No silent fallback that changes semantics is allowed.

## 11. Conformance cases

Every framework adapter must pass the same cases:

1. Create nested containers and text.
2. Apply property updates after initial mount.
3. Insert, move and remove keyed children.
4. Register, replace and remove event listeners.
5. Click a rendered button and observe framework state update.
6. Type into a controlled text input and observe value update.
7. Toggle checkbox/switch and observe state update.
8. Scroll a list and inspect viewport/content geometry.
9. Unmount a subtree and prove listeners/host mappings are released.
10. Report unsupported element/property without corrupting the Scene.

The current application renderer conforms to this shared contract without introducing framework-specific Host or Agent Runtime behavior.

## 12. Resolved directional decisions for implementation

P0 locks the following directional resolutions (leaving exact internal Rust struct/wire field names to the implementation crate while keeping tests, schemas, and `docs/ui-kit/NATIVE_PRIMITIVES.md` aligned):

- **Rust `NodeHostState` persistence & GPUI Element composition:** Render recursively from the committed `Scene` revision inside a unified root Cargo workspace pinned to Zed `v1.30.2`, **while persisting transient host machinery (`FocusHandle`, `ScrollHandle`, text cursor/selection + input revision, active `AnimationTrack`s, closing overlay exit snapshots, and native `Surface` bindings) in a Rust-side `NodeHostState` table keyed by `Scene NodeId`**—never discard focus or scroll offsets on GPUI element tree rebuilds.
- **Controlled `Input` revision coordination:** Maintain an input-epoch/revision guard in `NodeHostState` so asynchronous Hermes reactive commits do not clobber newer local keystrokes or jump the cursor.
- **Extended Intermediate Node & Mutation primitives (for the application renderer and Cavetto UI Kit):** Extend `Scene` / `Mutation` cleanly from the start to support:
  1. **Semantic Overlay / Portal & Exit Retention:** `overlay_scope` / `anchor_ref` presentation intent (escaping parent `clip` without exposing raw browser `z-index`), plus visual exit retention so logically removed nodes can complete exit animations as render-only snapshots without firing stale framework callbacks;
  2. **Typed `StyleRecipe` / `ThemeTokens` & Host Interaction States:** support state-specific recipe maps (`normal` / `hover` / `pressed` / `focused` / `disabled`) resolved inside GPUI without per-hover JSI round trips or a browser CSS/Tailwind runtime;
  3. **Independent Animation Track commands:** drive the shared Motion Runtime via typed track commands; apply effective values in GPUI without emitting per-frame `Scene` mutations (see [Motion architecture](MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md));
  4. **`CustomPaint` / Native `Surface` node:** host canvas/chart painting (`FTR-UIK-006`) and opaque native hardware media/camera preview textures (`CAP2`) without serializing pixel frames over JS/JSON;
  5. **Windowed `VirtualList`:** promote windowed/virtualized list rendering (GPUI `UniformList` or windowed viewport) alongside standard `list` so `Data Table` and large lists scale without breaking 1,000-row keyed reorder conformance.
- **Event model & listener lifecycle:** Use **Target + Bubble** dispatch (with `Capture` phase reserved in the protocol enum, `stopPropagation` / `preventDefault`, and pointer capture for Slider/Resizable). Upgrade `Mutation::Event` to carry versioned listener/generation metadata so unmounted nodes and replaced closures never fire stale callbacks. The active [Solid adapter](../renderers/solid.js) owns framework-specific behavior. React, Vue and Svelte adapters are deprecated under the [single-framework decision](SINGLE_FRAMEWORK_SOLID_2_MIGRATION_PLAN.md).
- **Dual JSI Channel:** Retain JSON mutation batches for `G1–G5` benchmark parity while permitting typed binary / JSI `ArrayBuffer` channels for high-frequency events, animation ticks, and capability streams.
- **Text input / IME boundary:** `input` and `textarea` use GPUI `FocusHandle` + `EntityInputHandler` (cursor, selection, backspace, text insertion, basic IME commit).
- **Conformance:** Verify the supported application framework and Button → Input → Dialog behavior on the real Host; see [DOM-FRM](product/domains/framework-runtime.md).
- **Frame capture path:** Expose a narrow `FrameCapture` capability interface; use real GPUI render-target readback where supported, or selected-window capture (including Linux Xvfb/Mesa) only when explicitly requested or allowed by the caller/profile. Report the actual class and provenance; never silently substitute window/screen for exact-frame render capture. Report `unsupported` honestly wherever requested pixels cannot be captured.

## 13. Native DevTools input and rendered observation refinement

This accepted refinement is implemented via DT1–DT4 of the [DevTools plan](./DEVTOOLS_IMPLEMENTATION_PLAN.md). Maintain Host ownership and the real renderer. A direct `framework.invoke` is a separate diagnostic route, not Host input. For `host.input`, a public ID or semantic locator computes a point from the current rendered layout (default center, explicit anchor/offset supported); an explicit Window logical point requires no element. Resolve current geometry and dispatch on the same owning Window context, using the exact pinned GPUI public Window::dispatch_event/PlatformInput path after focused verification. No OS cursor injection, parallel Hit Test implementation, or direct-to-Hermes shortcut in this Host operation. Record requested target, resolved point, actual routed target(s)/listener or unavailable routing evidence; blank areas may have no Scene target. Unknown actions and stale/missing/unlaid-out/ambiguous locators are explicit failures; never silently fall back or auto-scroll. Disabled/covered/clipped targets with valid geometry may receive real point input for testing; do not conflate semantic actionability with input validity. Read-only hit-test inspection must not inject pointer events or mutate state. Use separate deliberate scroll-into-view operation.

Input events preserve normal GPUI focus, key/text/IME, modifiers, pointer down/move/up, scroll, supported click count and gesture semantics. Verify double-click count and listener, edge anchors/offsets, Capture/Target/Bubble as actually supported and capture cancellation on focus loss or node removal. Preserve pointer capture lifecycle and cancellation where supported; maintain actual target/bubble semantics and report Capture or other unimplemented propagation honestly. Host handlers queue typed events to Hermes at safe owner-thread boundaries. Versioned listener/generation identities reject removed/replaced callbacks. Ordered sequences must not interleave unrelated input; cancellation cleans pressed/capture state. Verify touch/multi-pointer/long-press/pinch support on each target; report unsupported rather than emulate a click.

Layout evidence is published with the actual rendered Scene revision, Window/frame, scale, coordinate transform, clipping/visibility/availability, focus and effective presentation. Latest logical Scene can be newer. Window-logical origin is content top-left; image crops convert using captured pixel transform, not global desktop position. Bounds do not prove hit-test or actionability; virtualized nodes and exit-retained render-only nodes are distinct. Use real GPUI layout and style/motion outputs, not a second renderer/layout model. Actual pixel capture follows [Visual Regression Testing](./product/features/FTR-TST-009-visual-regression-testing.md); unsupported readback/window capture is explicit. Render completion, GPU completion and physical presentation are separate evidence.
