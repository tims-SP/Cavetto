# Agent-Native GUI Runtime — Implementation Plan

- **Status:** Planned
- **Architecture:** AGENT_GUI_RUNTIME_ARCHITECTURE.md
- **Rule:** Build the smallest live Agent-controlled GPUI loop first. Do not expand into a test framework or per-platform automation system.

## 1. Goal and completion standard

Deliver a running system where an external Agent can interact with a real GPUI application without prewriting a test script: attach to a live app; inspect semantics and rendered output; dynamically choose the next action; dispatch pointer/keyboard input through GPUI's live event path; verify state changes; inspect errors; rebuild/reload and continue; export an evidence trace.

This goal is not met by unit tests, Scene protocol tests, scripted benchmark loops, screenshot-only checks or direct JS listener calls.

## 2. Current baseline

Branch baseline: design/js-ts-widget-testing-v0.1 at 880f9860b809bffc72e8b9bf91b8b941a24f306b.

Existing foundations:
- Hermes + Svelte/Solid custom renderer;
- shared non-DOM Scene;
- Rust transactional Mutation/Scene;
- native GPUI live benchmark view;
- GPUI Web/WASM live bridge;
- Android and iOS integration paths.

Existing but insufficient:
- shared/scene.js dispatchEvent() directly invokes JS listeners;
- tools/test-protocol.mjs runs a Node VM protocol smoke test;
- platforms/web/gpui-web-live-driver.js runs fixed benchmark phases;
- native benchmark view displays a benchmark-specific subset of Scene data.

Missing core:
- in-process Agent GUI Runtime;
- persistent control session and endpoint;
- semantic metadata and stable IDs;
- Scene-ID-to-GPUI-layout-bounds mapping;
- live GPUI event dispatch control;
- revision-aware observe/wait/events;
- actual-frame capture proof;
- CLI client and MCP adapter;
- exploration trace and scenario promotion.

## 3. Decisions to freeze before implementation

1. One Rust runtime. Embed it in the actual GPUI application process. No per-platform GUI Driver hierarchy.
2. GPUI is the platform abstraction. Use GPUI App/Window/Platform APIs; do not duplicate input, focus, hit testing or window logic.
3. One primary E2E input path. Agent operations enter the live GPUI window through PlatformInput and Window::dispatch_event. Record this honestly as agent_runtime, not OS/hardware input.
4. One source of semantic structure. Project the committed Hermes Scene into GCP semantics; do not build a DOM or a parallel UI tree.
5. Geometry comes from real layout. Bind public Scene IDs to bounds captured during GPUI layout/prepaint.
6. CLI first, MCP second. MCP must be a thin adapter over the same Rust request API.
7. No fixed test sequence. Exploration remains Agent-directed. Trace is evidence; regression scenarios are explicitly promoted later.
8. No Playwright/Appium/WebDriver or framework test DSL. Existing framework tests remain independent.
9. No screenshot claims without pixel evidence. Implement one capture API and prove it against the pinned GPUI backend; otherwise report the capability blocker.
10. No new daemon until needed. The app process owns the endpoint; CLI launches/attaches and manages session metadata.

## 4. Phases and gates

### P0 — Prove the pinned GPUI integration seam

Problem: Need to prove the pinned GPUI version can receive controlled input through the live Window and provide the required context/geometry hooks.

Work:
- inspect the exact pinned GPUI revision and existing app event loop;
- verify WindowHandle::update / AsyncApp scheduling;
- verify Window::dispatch_event(PlatformInput, &mut App) visibility and input event constructors;
- verify how the app registers active window handles;
- identify a safe layout/prepaint hook to publish Scene element bounds;
- verify frame capture from GPUI renderer or its existing Platform capture APIs.

Deliverable: docs/GPUI_RUNTIME_INTEGRATION.md with exact symbols, source locations, proven call sequence and unresolved gaps.

Gate: A small Rust spike sends one pointer event to the running native GPUI app through the normal Window dispatch path. No JS listener shortcut.

### P1 — In-process runtime and live observation

Problem: Agent cannot inspect a running target or keep a session.

Work:
- add gpui-agent-runtime library and development-only registration API;
- register live GPUI window and app generation;
- expose target description, capabilities, Scene snapshot and monotonic revision;
- add bounded event cursor for Scene commit, input dispatch, frame completion and diagnostics;
- add stable public semantic ID metadata to Scene nodes.

Deliverable: In-process runtime can return a revision-consistent semantic snapshot to an internal Rust caller.

Gate: Snapshot reflects committed Scene and updates after a real UI state change.

### P2 — Layout mapping and visual observation

Problem: Semantic nodes cannot yet be reliably targeted or visually inspected.

Work:
- map Scene public IDs to actual GPUI final layout bounds;
- identify coordinate space and scale;
- implement capture_frame;
- distinguish renderer frame capture from platform surface capture;
- attach frame ID and Scene revision to each observation.

Deliverable: One observation returns semantic tree, geometry and a real image artifact.

Gate: Screenshot is from the running app's actual GPUI output; bounds align with visible controls. If capture cannot be proven, block this gate and document the GPUI backend work required.

### P3 — Runtime input and closed-loop action

Problem: Agent cannot operate the running UI through the actual GPUI event path.

Work:
- implement pointer move/down/up/click/drag/scroll using GPUI PlatformInput;
- dispatch through the live Window::dispatch_event on the foreground context;
- resolve semantic targets using current bounds and reject stale revisions;
- implement keyboard operations;
- implement text insertion through GPUI's input handler path, not framework setters;
- return operation receipts and post-action revision/event references.

Deliverable: Typed ui.act API.

Gate: Agent click on a semantic target triggers actual framework behavior, a Scene revision increment and corresponding visible frame change. A direct shared/scene.js dispatchEvent() call does not count.

### P4 — Local control protocol and CLI

Problem: Runtime works only from inside the app; external Agent cannot connect.

Work:
- define versioned request/response/event envelopes;
- implement loopback-only authenticated endpoint in native app process;
- implement Rust CLI client and session discovery;
- add observe, inspect, act, wait, logs, status and artifact commands;
- bound payloads and add deadlines/cancellation.

Deliverable: gpui-lab can attach to a running app and operate it.

Gate: CLI can perform the P3 interaction from another process and retrieve resulting observation.

### P5 — Dynamic development loop and trace

Problem: Agent actions and code generations cannot be correlated.

Work:
- record append-only exploration trace;
- stamp session ID, app generation, source/build identity, window, Scene revision and event sequence;
- add build/restart integration without replacing the user's normal code-editing tools;
- preserve session identity while incrementing app generation;
- return bounded diagnostic windows and artifact references.

Deliverable: Trace export and continuous development session.

Gate: Agent can inspect, act, change code, rebuild/restart, reconnect and continue; exported trace distinguishes old and new app generations.

### P6 — MCP adapter

Problem: MCP-capable Agents need structured tools.

Work:
- implement MCP tools as adapters over the same Rust client/Core operations;
- expose only session, observe, inspect, act, wait, diagnostics and trace tools initially;
- keep CLI fully functional without MCP.

Deliverable: MCP server.

Gate: The same action through CLI and MCP produces equivalent operation receipts and state changes.

### P7 — Regression promotion and replay

Problem: Useful exploration is not yet reusable.

Work:
- define declarative scenario format with setup, typed actions, predicates, timeout and capability requirements;
- let Agent create candidate scenarios from trace evidence;
- replay in a fresh/reset session;
- require repeated validation before marking stable;
- keep exploration trace separate from scenario.

Deliverable: Scenario validate/replay and promotion report.

Gate: A promoted scenario replays independently and verifies the same behavior without requiring the original Agent exploration session.

### P8 — Reuse on other GPUI targets

Problem: Runtime must follow the same GPUI architecture outside the first native target.

Work:
- reuse the exact Rust runtime, semantics, actions, trace and CLI/MCP model;
- add only transport glue required by each execution environment;
- do not create platform-specific GUI control implementations;
- verify Web/WASM and mobile integration constraints separately.

Deliverable: Target matrix with capability and limitation evidence.

Gate: Same operation contract and scenario format work on each supported GPUI target. Unsupported transport/capture behavior is reported explicitly.

## 5. First vertical slice

Use the existing native GPUI + Hermes app and a simple interactive counter.

Required proof:
1. Start app with development runtime enabled.
2. CLI attaches and gets session/window identity.
3. CLI/Agent observes the actual counter and button.
4. Agent selects the button from semantic ID and current bounds.
5. Runtime dispatches pointer down/up through GPUI Window::dispatch_event.
6. Framework updates counter through normal event listener.
7. Rust Scene commits a new revision.
8. GPUI renders the new value.
9. Agent observes new semantics and actual frame.
10. Agent chooses another action based on the new state.
11. Export trace with build generation, operations, revisions and evidence.

Do not begin with all frameworks, all platforms, OS-level physical input, visual baselines, AI planning, test DSLs or a generalized plugin system.

## 6. Risks and investigations

| Risk | Why it matters | Required proof |
|---|---|---|
| GPUI API mismatch | Latest docs may differ from pinned GPUI | Inspect pinned source and compile spike |
| App context scheduling | External requests must not re-enter GPUI unsafely | Foreground command queue proof |
| Scene/layout mapping | Scene tree has no final layout bounds by itself | Render adapter exports final bounds |
| Text input | Keyboard events alone may not model text/IME | Use GPUI input handler path |
| Frame capture | GPUI platform capture is feature/backend dependent | Real frame artifact proof |
| Hermes mutation timing | Need correlate JS update, Rust commit and GPUI render | Revision/event causality trace |
| Hot reload/restart | Replacing process invalidates old handles | App generation and reconnect design |
| Endpoint security | In-process control port is powerful | Loopback binding, random token, dev-only default |

## 7. Current status

- Architecture: proposed, consolidated.
- Existing Hermes/GPUI rendering: present in repository.
- Agent runtime: not implemented.
- External CLI control: not implemented.
- MCP: not implemented.
- GPUI event injection from Agent: not implemented.
- Semantic geometry mapping: not implemented.
- Actual-frame capture: not yet proven for the pinned target.
- Trace/replay: only existing benchmark traces; not Agent exploration traces.
- Acceptance: not met.

The next engineering task is P0. Prove the exact pinned GPUI integration seam before committing to runtime APIs.
