# Agent-Native GPUI Framework Runtime — Implementation Plan

- **Status:** Planned
- **Architecture:** AGENT_GUI_RUNTIME_ARCHITECTURE.md
- **Version:** 0.2
- **Goal:** Turn the existing Hermes + shared Scene + GPUI benchmark pipeline into a real four-framework GPUI host and Agent-controlled live development loop.
- **Rule:** Do not implement Agent APIs on top of a summary-only benchmark view. First complete the actual framework-to-GPUI render and event round trip.

## 1. Completion criteria

An external Agent can:
1. start or attach to a live Hermes + GPUI application;
2. observe the actual framework-generated UI, not a benchmark summary;
3. locate controls by stable semantics or actual rendered geometry;
4. interact with the live GPUI host and deliver the event to the correct framework callback in Hermes;
5. observe framework reactive updates, Scene commit and the corresponding GPUI frame;
6. freely choose the next operation based on the new result;
7. modify code using normal coding tools, rebuild/reload and continue;
8. export evidence linking operations, Scene revisions, frame IDs and app/build generations;
9. optionally promote useful behavior into an independently replayed regression scenario.

No fixed test script is required for exploration. The common contract must support all four frameworks, but the first vertical slice may use existing Svelte and Solid adapters.

## 2. Existing baseline and gaps

### Existing
- Hermes VM integration with JSI mutation sink.
- Rust typed Mutation and transactional Scene.
- Shared non-DOM JS Scene graph.
- Svelte 5 custom renderer.
- SolidJS universal renderer.
- Listener closures remain in JS; Rust Scene stores listener-presence metadata.
- Native GPUI benchmark view consumes selected Scene data and renders a separate summary.
- Web/WASM GPUI path and mobile integration work.

### Missing
- Vue and React custom renderer adapters.
- GPUI Framework Host Renderer for the complete Scene.
- Bounded host element/property/layout contract.
- Stable public semantics and Scene-to-GPUI geometry mapping.
- Reverse GPUI-to-Hermes event bridge.
- Safe Hermes owner-thread command queue and framework commit/flush completion.
- Actual frame capture tied to Scene/frame revision.
- Rust Agent Runtime, persistent session and external control endpoint.
- CLI and MCP.
- Exploration trace and regression promotion.

### Important distinction

The JS dispatchEvent helper directly calls a JS listener and is useful only as a low-level framework callback smoke path. It does not prove that the real GPUI host received input, hit-tested the rendered Scene node or completed the GPUI-to-Hermes event round trip.

The native benchmark view is a benchmark/summary view, not the framework Host Renderer. Do not use it as evidence that a real framework UI is already rendered.

## 3. Phases and gates

### P0 — Freeze the Framework Host Contract

**Problem:** Framework adapters emit a generic Scene, but no complete contract describes which elements, properties, layout, semantics and events GPUI can render.

**Work:**
- inventory actual Scene node types, attributes, mutation operations and listener registration for Svelte/Solid;
- inspect React and Vue custom renderer requirements without implementing adapters yet;
- define host node catalog and supported properties;
- define text, container, control, image, scroll and repeated-child behavior;
- define layout/style value types and unsupported-property diagnostics;
- define semantic role/name/label/states and stable public ID rules;
- define event types and listener registration/removal lifecycle;
- define framework commit boundary and mutation batch semantics.

**Deliverables:**
- docs/FRAMEWORK_HOST_CONTRACT.md;
- versioned host element/property schema;
- adapter conformance checklist for Svelte, Vue, React and Solid.

**Gate:**
- Every required node/property/event maps unambiguously or is explicitly unsupported.
- Contract does not assume browser DOM or complete CSS compatibility.
- Same contract can be implemented by all four adapters.

### P1 — Implement GPUI Framework Host Renderer

**Problem:** Current native BenchView renders a separate summary, not the framework Scene.

**Work:**
- add reusable Rust Host Renderer consuming committed Scene revisions;
- map supported Scene nodes to actual GPUI elements and controls;
- preserve hierarchy, ordering, text, properties and supported styling/layout;
- attach Scene node identity to rendered GPUI elements;
- collect final layout bounds in the actual GPUI layout/prepaint path;
- invalidate/rebuild on Scene commit;
- report unsupported nodes/properties and layout states;
- keep benchmark instrumentation separate from production Host Renderer.

**Deliverables:**
- a dedicated Rust crate/module, proposed name gpui-framework-host;
- native live app renders a complete Svelte Scene using GPUI;
- Scene revision to GPUI geometry map.

**Gate:**
- Visible interface corresponds to the complete framework Scene.
- Text, nested containers, button, input and scroll behavior render correctly.
- Bounds correspond to actual rendered elements and correct Scene revision.
- No benchmark-specific hardcoded field extraction exists in the Host Renderer.

### P2 — Implement the bidirectional Hermes Event Bridge

**Problem:** Existing JSI bridge sends mutations Hermes → Rust only. Listener closures remain in Hermes, and direct JS dispatch bypasses actual GPUI host input.

**Work:**
- design typed GPUI host event → Scene node → Hermes event command;
- preserve listener add/remove and node disposal;
- route events from actual GPUI host elements;
- implement thread-affine Hermes command queue to prevent runtime re-entry while HBC evaluation is active;
- define pointer, keyboard, text, focus, scroll and form event normalization;
- define framework flush/commit completion signal;
- return event delivery and Scene commit receipts;
- invoke the framework's registered listener, not a synthetic state setter.

**Deliverables:**
- Rust/C++/JS event bridge;
- event registry and queue;
- documented callback lifecycle and thread ownership.

**Gate:**
- Clicking a GPUI-rendered Svelte button invokes its original Svelte callback in Hermes.
- Svelte reactive state changes and emits Scene mutations.
- Rust commits a new Scene revision.
- GPUI renders the updated value.
- Acceptance path does not call the direct JS dispatchEvent helper.

### P3 — Framework Host conformance: Svelte then Solid

**Problem:** Validate the shared Host contract against more than one framework before freezing the boundary.

**Work:**
- implement a real Svelte application against Host Renderer;
- verify mount/update/unmount, listener lifecycle, nested layout, form controls, list insert/move/remove;
- port the same app/interaction cases to Solid;
- compare behavior and diagnostics without framework internals in Agent Runtime.

**Deliverables:** Svelte and Solid live applications on the same GPUI Host and shared conformance evidence.

**Gate:** Same semantic observations and user actions work in both frameworks. No framework-specific code is added to Agent Runtime or GPUI Host Renderer.

### P4 — Integrate Vue and React adapters

**Problem:** The project target is four frameworks; only Svelte and Solid currently have adapters.

**Work:**
- add Vue custom renderer adapter;
- add React reconciler host-config adapter, with reconciler API version pinned and isolated;
- map framework operations to the same Host Contract;
- test mount/update/unmount, event lifecycle, keyed movement and form controls.

**Deliverables:** Vue and React adapters plus four-framework conformance report.

**Gate:** All four frameworks render through the same Rust Host Renderer. The Agent operation contract has no framework-specific branches.

### P5 — Build Agent Runtime observation and action

**Problem:** No shared external Agent control surface exists.

**Work:**
- add in-process Rust Agent Runtime bound to live GPUI App/Window and Host Renderer;
- implement session/window registry and app generation;
- implement observe, semantic query, inspect and actual-frame capture;
- implement typed pointer, keyboard, text, scroll and drag actions through GPUI host;
- implement wait on Scene revision, framework commit, frame completion and diagnostics;
- return stage-aware operation receipts and capabilities.

**Deliverables:** gpui-agent-runtime Rust library and versioned observation/action protocol.

**Gate:** An internal Rust client can observe and operate a real framework-generated app. Operations correlate to listener delivery, Scene revision and rendered frame. Capture is proven with real pixels or explicitly unsupported.

### P6 — CLI, session control and development loop

**Problem:** Runtime is not accessible to an external Agent and does not preserve development context across rebuilds.

**Work:**
- add native in-process authenticated loopback endpoint;
- implement CLI session discovery, attach, observe, inspect, act, wait, logs and artifacts;
- add app launch/restart/build orchestration while source editing remains in normal coding tools;
- preserve logical development session across process restart and increment app generation;
- add deadlines, cancellation and bounded outputs.

**Deliverables:** gpui-lab CLI and persistent live development session.

**Gate:** Agent can use CLI from another process to explore, operate, rebuild/restart and continue against the new generation.

### P7 — MCP adapter

**Problem:** MCP-capable Agents need structured tools without a separate GUI implementation.

**Work:**
- expose session, observe, query, inspect, act, wait, logs, events and trace through MCP;
- map each tool to the same Rust endpoint and protocol as CLI;
- use concise default output and artifact references for large content.

**Deliverables:** GPUI Lab MCP server.

**Gate:** Equivalent CLI and MCP operations produce equivalent results and receipts. MCP contains no separate locator, input, session or observation implementation.

### P8 — Exploration trace and regression promotion

**Problem:** Agent exploration must be useful for debugging and future regression without forcing exploration into a fixed sequence.

**Work:**
- append-only trace of operations, target IDs, coordinates, input source, app generation, Scene revisions, frame IDs and diagnostics;
- artifact store for screenshots, semantic snapshots, logs and build metadata;
- allow Agent to draft minimal candidate scenarios from selected evidence;
- define declarative typed scenario format and observable predicates;
- replay in reset/fresh session and require repeated stable results before promotion.

**Deliverables:** Trace export/artifact retrieval and candidate scenario validate/replay/promote.

**Gate:** Exploration traces are not automatically tests. Promoted scenarios run independently and verify their own postconditions.

### P9 — Reuse across GPUI execution targets

**Problem:** Same Rust Agent Runtime must be usable on native, Web/WASM and mobile configurations.

**Work:**
- retain one operation model, semantic contract, Scene/Host renderer and trace format;
- reuse GPUI platform APIs wherever they already cover the capability;
- add only transport adaptation where process/network constraints require it;
- verify capture and lifecycle capability per execution target;
- do not fork GUI input or observation logic by platform.

**Deliverables:** Target capability matrix and integration report.

**Gate:** Same framework app, action semantics and Agent API work on each claimed supported target. Missing capabilities are explicit and evidence-backed.

## 4. First vertical slice

The first vertical slice is not a GPUI-native test button and not a Scene JSON smoke test.

1. Run the existing Svelte application inside Hermes.
2. Render its complete shared Scene through the new GPUI Framework Host Renderer.
3. Display actual nested content and interactive controls in the GPUI window.
4. Agent Runtime observes the real rendered Scene and bounds.
5. A click reaches the GPUI host element.
6. Host event bridge routes to the original Svelte callback in Hermes.
7. Svelte updates reactive state and emits mutations.
8. Rust commits the next Scene revision.
9. GPUI renders the updated interface.
10. Runtime returns updated semantics and actual frame evidence.
11. Repeat the same contract with Solid before declaring the Host framework-neutral.

Minimum UI coverage: nested container/text, button/counter, text input, scrollable list with insert/move/remove, mount/unmount and listener cleanup.

## 5. Critical path

~~~text
P0 Host Contract
      |
      v
P1 GPUI Host Renderer
      |
      +------------------------+
      |                        |
      v                        v
P2 Hermes Event Bridge    Geometry / Semantics
      |                        |
      +------------+-----------+
                   |
                   v
          P3 Svelte + Solid proof
                   |
                   v
          P4 Vue + React adapters
                   |
                   v
          P5 Agent Runtime
                   |
                   v
          P6 CLI + Session
                   |
                   v
          P7 MCP
                   |
                   v
          P8 Trace / Regression
                   |
                   v
          P9 Other GPUI targets
~~~

Frame capture investigation runs alongside P1/P5 because it depends on the actual GPUI renderer/backend. Do not let screenshot capture assumptions block the semantic/action design without evidence.

## 6. Risks

| Risk | Impact | Required response |
|---|---|---|
| Host element/property scope | Browser-like surface area could explode | Bounded host catalog; explicit unsupported properties |
| GPUI Element composition | Dynamic Scene may not map cleanly to Element APIs | Prototype recursive Host Renderer and measure update behavior |
| Hermes re-entry | Event callback can collide with active HBC evaluation | Owner-thread queue and safe drain point |
| Framework event differences | Callback conventions differ | Normalize at adapter boundary; preserve framework semantics |
| Scene revision vs frame | Stale bounds can target wrong node | Tie geometry to Scene revision and frame generation |
| Text/IME | Text insertion differs from key shortcuts | Dedicated GPUI text input route and explicit IME coverage |
| Capture | Actual pixels may not be exposed uniformly | Prove real capture; report capability honestly |
| Long-lived session | Rebuild may invalidate VM/window handles | Session identity plus app-generation transition |
| Endpoint exposure | GUI control is powerful | Dev-only, loopback, random token, bounded requests |

## 7. Acceptance status

| Gate | Status |
|---|---|
| P0 Host Contract | Not started |
| P1 GPUI Framework Host Renderer | Not started |
| P2 Hermes Event Bridge | Not started |
| P3 Svelte + Solid conformance | Not started |
| P4 Vue + React adapters | Not started |
| P5 Agent Runtime | Not started |
| P6 CLI/session/development loop | Not started |
| P7 MCP | Not started |
| P8 Trace/regression | Not started |
| P9 Other GPUI targets | Not started |

Existing benchmark success does not automatically pass any of these gates.
