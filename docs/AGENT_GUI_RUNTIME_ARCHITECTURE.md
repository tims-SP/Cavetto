# Agent-Native GUI Runtime — Architecture

- **Status:** Integrated design proposal
- **Version:** 0.2
- **Authority:** Canonical architecture for Agent-driven GUI exploration and E2E development
- **Implementation status:** Not implemented as a complete control runtime. Existing GPUI/Hermes/Scene execution paths and benchmark harnesses are not equivalent to this system.

## 1. Product goal

Build a Rust-native GUI control and observation runtime on top of GPUI so an external Agent can develop and test a real running application through an open-ended feedback loop.

The Agent must be able to attach to a running app; observe semantic UI state and rendered pixels; choose operations based on the latest observation; click, type, press keys, scroll and drag through the live GPUI event path; wait for observable state changes; inspect errors; modify source code using its normal coding tools; rebuild/reload and continue; preserve exploration evidence; and optionally promote a verified behavior into a repeatable regression scenario.

The Agent does not need to pre-author a test script. The next operation is selected dynamically after every observation. Operation order is intentionally unconstrained.

The product is not a test framework. It is a live GUI development environment that gives an Agent the essential capabilities a human developer uses to inspect and operate a running app, with machine-readable state and evidence.

## 2. Correct architectural boundary

### 2.1 GPUI already owns platform abstraction

GPUI is the cross-platform GUI framework in this project. It already owns the platform event loop, window abstraction, layout, hit testing, focus, rendering and platform backend integration.

Do not create a second set of per-platform GUI Drivers, input implementations, window managers or renderers in GPUI Runtime Lab.

The Lab uses GPUI's existing abstractions:
- App / AsyncApp and WindowHandle for access to the live application and windows;
- Window::dispatch_event(PlatformInput, &mut App) for runtime input injection through normal GPUI event routing;
- GPUI's layout/render lifecycle to associate public Scene nodes with geometry;
- GPUI's existing platform/render capabilities for frame capture where available.

The pinned GPUI revision must be checked during implementation. Do not assume current docs.rs APIs exactly match the vendored/pinned GPUI revision.

### 2.2 One Rust runtime, one GUI execution path

The core runtime is a Rust library embedded in the same process as the GPUI application. It receives external commands, schedules them onto the GPUI application context, observes committed UI state and returns evidence.

It is not a second application process that independently manipulates the OS. It does not reimplement mouse/keyboard handling. It does not maintain a shadow widget tree.

~~~text
External Agent
     |
 CLI / MCP
     |
Rust client + versioned control protocol
     |
in-process Rust Agent GUI Runtime
     |
GPUI App / WindowHandle
     |
 +---+----------------------------+
 |                                |
Observe                          Act
 |                                |
Scene + semantic metadata         PlatformInput
GPUI layout bounds                Window::dispatch_event
render/frame evidence             normal GPUI hit-test/focus/event routing
 |                                |
 +---------------+----------------+
                 |
         Real running GPUI app
                 |
         Hermes / framework renderer
                 |
          Scene -> GPUI -> frame
~~~

### 2.3 One runtime across targets

The same Rust runtime, command model, observation schema, action semantics, trace format and CLI/MCP behavior are used wherever the GPUI application runs.

A transport bridge may differ where the execution environment requires it (for example, a WASM host cannot open the same local listener as a native process). That is a transport constraint only. It must not create a second GUI-control implementation or a platform-specific Driver architecture.

The first implementation target is the existing native GPUI + Hermes path because it permits a persistent in-process runtime and a local CLI connection. Web/WASM transport is integrated later without changing the GUI operation model.

## 3. Explicit non-goals

Do not build:
- a replacement for Vue, React, Solid or Svelte testing frameworks;
- a JS/TS test DSL as the main interaction API;
- a Flutter test runner or a Rust-authored test API exposed to users;
- Playwright, Selenium, WebDriver, Appium, browser DevTools or DOM automation dependencies;
- a per-platform GUI Driver hierarchy;
- an LLM or autonomous planner embedded in the Rust runtime;
- a requirement that the Agent write a complete scenario before interacting;
- a permanent recording of every exploratory action as a regression test.

Flutter is a reference for the shape of a unified, platform-independent interaction API and deterministic waiting/observation concepts only. It is not a dependency, implementation target or test-authoring model.

## 4. Main components

### 4.1 Agent

The Agent decides the goal, interprets observations, chooses the next operation, edits code and decides when evidence is sufficient.

It may use CLI, MCP and its normal repository/code tools. It is not required to use a fixed workflow. It may change direction after any observation.

### 4.2 gpui-agent-runtime — in-process Rust library

This is the core implementation. It is registered with the GPUI App during development/test startup.

Responsibilities:
- register live GPUI windows and stable window IDs;
- accept bounded control requests from the local client;
- schedule requests onto the GPUI foreground/application context;
- expose a semantic projection of the committed Scene;
- associate Scene node IDs with actual GPUI layout bounds;
- dispatch runtime input through GPUI PlatformInput and Window::dispatch_event;
- observe Scene commits, input results, focus changes, render completion and runtime diagnostics;
- maintain monotonic revisions and event cursors;
- record trace events and artifact metadata;
- enforce timeouts, cancellation, request size limits and development-mode access.

It must not expose arbitrary Rust closures, unrestricted JSI evaluation, arbitrary JavaScript execution or shell/filesystem access.

### 4.3 GPUI integration

GPUI remains responsible for:
- window and application lifecycle;
- coordinate spaces and scale factors;
- layout and hit testing;
- focus and keyboard routing;
- pointer, keyboard, scroll and touch event dispatch;
- rendering and platform backend behavior.

The runtime submits PlatformInput to the live Window on the GPUI application context. It must not call a JS framework listener directly.

The public GPUI API documents Window::dispatch_event as dispatching mouse/keyboard input through window routing; WindowHandle::update provides access to a live window through an application context. These are the key integration points; validate them against this repository's pinned GPUI version before coding. References: https://docs.rs/gpui/latest/src/gpui/window.rs.html and https://docs.rs/gpui/latest/gpui/struct.WindowHandle.html.

### 4.4 Scene Probe

The current Hermes custom renderer already emits a framework-neutral Scene mutation stream. Extend this existing path instead of introducing a DOM or a parallel component tree.

The Probe reads the committed Scene and publishes a normalized semantic view:
- stable public ID;
- role and accessible name/label;
- text/value;
- enabled, visible, focused, selected, expanded and checked states where applicable;
- parent/child relationships;
- bounds in a named coordinate space;
- supported semantic actions;
- source Scene node ID for diagnostics only.

Internal numeric node IDs are not stable public selectors. Public IDs must be explicitly supplied or derived from a documented stable identity rule.

Framework adapters remain responsible only for converting framework output into the existing Scene model. The Agent control runtime is framework-neutral and does not call framework testing APIs.

### 4.5 Layout observation

A Scene snapshot alone does not contain final layout geometry. Geometry must come from the GPUI layout/render path.

The GPUI renderer integration must build a mapping from public Scene node ID to final window-space bounds during the real GPUI layout/prepaint phase. This mapping must be tied to the same committed Scene revision and rendered frame.

If a node has no measurable bounds (for example, it is virtualized, offscreen or not rendered), return that state explicitly. Do not invent bounds from tree structure.

### 4.6 Frame capture

The runtime exposes one capture_frame operation. It returns pixels from the actual GPUI render output or an explicitly identified GPUI platform capture source.

Capture metadata includes capture kind (renderer_frame or platform_surface), window ID and Scene revision, dimensions, scale factor, color format, capture timestamp and artifact ID.

A semantic snapshot is not an image. A reconstructed Scene preview must not be labelled as a captured application frame.

GPUI has a Platform-level screen-capture capability in supported configurations, but availability is feature/backend dependent. The first implementation must inspect the pinned backend and prove a capture path; otherwise report capture_frame as unsupported rather than silently substituting a different renderer.

### 4.7 Local control endpoint

The runtime is embedded in the target process. A small Rust endpoint accepts requests from CLI/MCP clients and forwards them to the GPUI foreground context.

For the native first slice, use a loopback-only local transport with:
- an unpredictable per-session token;
- process/session identity;
- protocol version negotiation;
- bounded request/response sizes;
- request IDs, deadlines and cancellation;
- no unauthenticated network exposure.

Do not add a permanently running system daemon at the beginning. The application process owns its endpoint and lifecycle.

For Web/WASM, retain the same request schema and runtime operations, but connect through the existing Rust/WASM host bridge. This is a transport adapter, not a platform GUI Driver.

### 4.8 CLI

gpui-lab is the stable shell interface for project/build discovery and orchestration, launching/stopping/restarting the app, listing and attaching to sessions, inspecting UI and runtime state, performing one GUI operation at a time, collecting traces and artifacts, and replaying promoted regression scenarios.

CLI output is concise by default and supports stable --json output. Large trees, screenshots and traces are stored as artifacts and returned by reference.

### 4.9 MCP

MCP is a thin Agent-facing adapter over the same CLI/Core request model. It must not contain separate GUI logic or maintain an independent session model.

CLI remains sufficient to operate the runtime. MCP is an additional transport for Agents that prefer structured tool calls.

## 5. Observation model

One observe request returns a bounded, revision-consistent observation:

~~~ts
interface UIObservation {
  protocolVersion: string;
  sessionId: string;
  appGeneration: number;
  windowId: string;
  sceneRevision: number;
  frameId?: number;
  semanticTree?: SemanticNode[];
  screenshot?: ArtifactRef;
  focus?: FocusInfo;
  recentEvents?: RuntimeEvent[];
  diagnostics?: DiagnosticSummary;
  capabilities: CapabilitySet;
}
~~~

semanticTree and screenshot are independently optional. Their absence must be explicit. A large tree can be summarized and queried by ID to avoid wasting Agent context.

A semantic node:

~~~ts
interface SemanticNode {
  id: string;
  role?: string;
  name?: string;
  label?: string;
  text?: string;
  value?: unknown;
  states: {
    visible?: boolean;
    enabled?: boolean;
    focused?: boolean;
    selected?: boolean;
    checked?: boolean;
    expanded?: boolean;
  };
  bounds?: {
    x: number; y: number; width: number; height: number;
    coordinateSpace: "window-logical";
  };
  actions?: string[];
  children?: SemanticNode[];
}
~~~

This is a machine-facing semantic projection, not a promise that all controls automatically expose every accessibility property. The application/renderer must provide the metadata it knows.

## 6. Action model

All actions are submitted to the same Rust runtime and are executed against the actual running GPUI window.

Initial actions:
- pointer.move / pointer.down / pointer.up / pointer.click / pointer.double_click / pointer.drag;
- keyboard.down / keyboard.up / keyboard.press;
- text.insert;
- scroll;
- window.resize, only through supported GPUI window APIs;
- semantic.invoke, only for explicitly declared application actions.

An action may identify a target by public semantic ID or use an explicit point in window-logical coordinates. Semantic targeting resolves current node bounds and then generates the corresponding GPUI input sequence. Coordinate targeting is available for custom drawing, canvas-like controls and missing semantics.

The operation receipt records action and arguments, target/window, input source (agent_runtime), coordinate space and scale, pre-action Scene revision, GPUI dispatch result where available, post-action Scene revision, resulting state/events and artifact references.

### 6.1 Input path guarantee

~~~text
Agent action
   -> Rust runtime request
   -> GPUI application foreground context
   -> live Window::dispatch_event(PlatformInput)
   -> GPUI hit testing / focus / event propagation
   -> framework/Scene state update
   -> GPUI render
   -> new observation
~~~

This is real interaction with the running application and its normal GPUI event dispatch. It is not a claim that the operating system or physical hardware generated the event. Reports must call it agent_runtime input.

The system does not need a separate OS-injection Driver to meet its primary goal. If physical OS input is later required for a specific acceptance test, it is an explicitly separate capability and must not replace or complicate the unified GPUI runtime.

### 6.2 Text input

Keyboard shortcuts and text insertion are distinct operations. text.insert must use the GPUI text/input-handler path appropriate to the focused control and preserve selection/IME semantics where supported. It must not mutate a framework state variable or call an input component's setter directly.

If the pinned GPUI public API does not provide a safe general text insertion route, implement the narrowest GPUI-side input adapter needed and document IME limitations. Do not fake text entry by invoking JS callbacks.

### 6.3 Operation completion

A successful dispatch only means the event was accepted by the GPUI dispatch path. It does not mean the intended behavior succeeded.

After a mutating action, the runtime returns the dispatch receipt and the Agent observes the new state. wait_until can wait for a Scene revision to advance, a semantic node/property predicate, a named runtime event, a render/frame completion marker or a diagnostic/error event.

Avoid fixed sleeps. Waits have explicit deadlines and return the last observation on timeout.

## 7. Open-ended Agent exploration

The runtime does not enforce a test-step sequence. The Agent may interleave any read or write operation:

~~~text
observe
  -> inspect a control
  -> click
  -> inspect result
  -> inspect logs
  -> change code using normal coding tools
  -> build/reload
  -> observe same session's new app generation
  -> explore another branch
  -> compare states
~~~

A session records each operation, but does not infer that the operation sequence is a valid test.

### 7.1 Session identity and code generations

A session identifies the target process and its current application generation. A rebuild/restart creates a new generation linked to the same development session.

Every observation and trace event is stamped with session ID, app generation, source revision/dirty state where known, build artifact digest, window ID, Scene revision and monotonic event sequence.

This prevents evidence from different builds being mixed silently.

## 8. Trace, evidence and regression promotion

Keep three artifacts separate.

### 8.1 Exploration trace

Append-only operation and event record. It captures what happened, not what should always happen.

### 8.2 Evidence bundle

A bounded set of snapshots, screenshots, logs, errors, build metadata and operation receipts attached to a trace or failure.

### 8.3 Regression scenario

A minimal, explicit, repeatable scenario created after the Agent understands the behavior. It includes starting conditions, required actions, observable postconditions, timeouts and capability requirements.

Promotion flow:

~~~text
Exploration trace
    -> Agent selects a meaningful behavior/failure
    -> Agent drafts a minimal scenario
    -> Replay in a clean/reset session
    -> pass consistently: promote
    -> fail/flaky: return to exploration
~~~

A successful one-off Agent run is not sufficient to mark a regression scenario stable. Scenario replay must be independently verifiable. The initial scenario format should be declarative JSON/YAML with typed operations and predicates, not a required general-purpose scripting language.

## 9. CLI and MCP surface

Initial CLI commands:

~~~bash
gpui-lab doctor --json
gpui-lab project status --json
gpui-lab build --profile dev
gpui-lab app launch
gpui-lab app status --session <id>
gpui-lab app logs --session <id> --tail 100
gpui-lab app restart --session <id>
gpui-lab app stop --session <id>

gpui-lab session list
gpui-lab ui observe --session <id> --summary
gpui-lab ui tree --session <id> --out artifacts/ui.json
gpui-lab ui inspect --session <id> --element <public-id>
gpui-lab ui screenshot --session <id> --out artifacts/frame.png
gpui-lab ui act --session <id> --action pointer.click --target <public-id>
gpui-lab ui wait --session <id> --predicate <json>

gpui-lab trace export --session <id> --out artifacts/exploration.trace
gpui-lab artifact list --session <id>
gpui-lab scenario validate <path>
gpui-lab scenario replay <path>
~~~

Initial MCP tools map to the same operations: session_list, session_attach, session_status, ui_observe, ui_inspect, ui_act, ui_wait, runtime_logs, runtime_events, trace_export and artifact_get.

Do not expose dozens of tiny tools initially. A small typed action surface is easier for an Agent to understand and combine.

## 10. Protocol and safety

The request/response/event schema is transport-independent and versioned.

Every request includes protocol version, request ID, session ID, window ID when relevant, method, typed parameters, expected Scene revision when relevant and deadline.

Every response includes operation status, structured data or stable error code, before/after revision where applicable and artifact references.

Safety constraints:
- development/test build only by default;
- loopback-only listener with unpredictable token;
- no arbitrary code evaluation;
- no shell or filesystem endpoint;
- no hidden app data extraction;
- bounded screenshots, tree depth, log volume, event history and action duration;
- mutating operations are explicit and traceable;
- stale IDs/revisions fail instead of silently targeting another element;
- endpoint is disabled in production unless explicitly enabled by the app owner.

## 11. Current repository alignment

Existing code already provides Hermes execution and framework custom renderers; a shared non-DOM shared/scene.js; typed Rust ui-mutation decoding and transactional Scene application; Native GPUI live Hermes/Scene integration; GPUI Web/WASM live bridge; Android and iOS GPUI/Hermes integration paths; benchmark scripts and deterministic workloads.

These are execution/rendering foundations, not an Agent GUI control runtime.

Specific gaps:
1. No embedded Rust Agent GUI runtime registered with the live GPUI App.
2. No persistent control session endpoint and external CLI client.
3. No public semantic metadata contract consistently projected from Scene.
4. No mapping from Scene public IDs to final GPUI layout bounds.
5. No Agent action path through the live Window::dispatch_event.
6. No revision-aware observation/wait/event API.
7. No unified actual-frame capture implementation verified against the pinned GPUI backend.
8. Existing shared/scene.js dispatchEvent() invokes JS listeners directly; it is a local helper and must not be used as the E2E input path.
9. tools/test-protocol.mjs uses Node VM and is a protocol smoke test, not live GUI E2E.
10. Existing Web live driver is a fixed benchmark workload, not an Agent-controlled operation loop.

## 12. Implementation order

The first vertical slice must prove the central idea before adding secondary capabilities:

1. Integrate a minimal Rust runtime into the existing native GPUI/Hermes app.
2. Register the live GPUI window and establish the GPUI foreground-context command queue.
3. Expose one committed Scene snapshot with stable public IDs and revision.
4. Expose one real rendered window-frame capture, or explicitly document the pinned backend blocker.
5. Expose element bounds from the GPUI layout phase.
6. Implement pointer move/down/up and click by dispatching PlatformInput through the live Window::dispatch_event.
7. Verify a click changes actual framework state, Scene revision and rendered output.
8. Add keyboard and text input through GPUI's real input path.
9. Add local Rust CLI session attach and the same observe/act/wait operations.
10. Add trace and app-generation tracking.
11. Add MCP as a thin adapter only after CLI works.
12. Add scenario promotion/replay after live exploration works.
13. Connect Web/WASM and mobile integration paths by reusing the same runtime API; only transport glue may vary.

No broad framework matrix, physical OS automation, full visual regression system or autonomous Agent is required to prove the first slice.

## 13. Acceptance criteria

The core is accepted only when an external Agent can, without prewriting a test script:
1. launch or attach to the actual GPUI application;
2. obtain a semantic observation and actual rendered frame;
3. locate a visible control by public semantic ID;
4. click it through the live GPUI Window::dispatch_event path;
5. observe the expected framework state change and a newer Scene revision;
6. inspect the resulting frame and runtime logs;
7. modify code, rebuild/reload and observe the new app generation;
8. choose a different next operation based on the new observation;
9. export a trace that correlates operations, revisions, build generation and evidence.

The acceptance report must distinguish implemented, tested and unsupported capabilities. A tool-call success is never sufficient proof of UI behavior.
