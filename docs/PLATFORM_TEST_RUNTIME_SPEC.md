# Platform-Owned GUI Test Runtime — Specification

> **Superseded design:** Superseded for UI/component/widget test architecture by [JS_TS_UI_TESTING_SPEC.md](JS_TS_UI_TESTING_SPEC.md). This earlier platform-oriented design is retained for historical context only. Do not implement its per-platform Probe, host Driver, IPC or remote test-endpoint architecture as the foundation of widget testing.


- **Status:** Superseded — retained for historical context
- **Version:** 0.1
- **Related contracts:** [GCP 0.1](GUI_CONTRACT_SPEC.md), [Agent Development Interface](AGENT_DEVELOPMENT_INTERFACE.md)
- **Implementation status:** Design only; the unified Probe and platform Drivers described here are not yet implemented.

## 1. Purpose and boundary

This specification defines how GPUI Runtime Lab observes and tests its own applications on the platforms already present in the repository: Native desktop GPUI, GPUI Web/WASM, Android GPUI, and the official GPUI iOS integration.

The implementation is owned by this repository. It must not require a third-party GUI automation library, browser automation framework, device automation service, DOM automation layer, or external accessibility tree as its control plane.

Playwright and similar systems may inform command ergonomics and failure reporting, but they are reference material only. The target-side Probe, host-side Drivers, event injection, capture, trace, session lifecycle, and protocol are implemented in this project.

This does not mean reimplementing operating systems or GPU stacks. The project may call documented platform APIs and use its existing GPUI/Hermes integrations. The boundary is that no external GUI automation product controls or observes the test target.

## 2. Core architecture

Separate the **control plane** from the **target data plane**.

~~~text
Agent / Human / CI
        |
    gpui-lab CLI
        |
    Lab Core
        |
 Project Control Protocol
        |
+-------+--------------------+
|                            |
Host-side Platform Driver    Evidence Store
|                            |
| launch / connect / input   | snapshots
| process / window / capture | traces
|                            | screenshots
+-------------+--------------+ reports
              |
       Target Test Endpoint
              |
        GCP Probe
              |
       GPUI Test Runtime
       /       |        \
   Scene    Event Path  Render Hooks
   State    Scheduler   Capture
              |
     Existing GPUI Backend
              |
       Operating System
~~~

The target Test Endpoint is compiled into development/test builds. It exposes a narrow, explicit protocol. It is not an unrestricted shell, script evaluator, or arbitrary application command endpoint.

The Host Driver is owned by this repository and adapts to the existing target platform. The same test scenario and result schema are used across platforms; process launch, transport, input, and capture remain platform-specific.

## 3. Dependency rule

No third-party GUI automation dependency is allowed in this architecture.

Do not make external browser automation/DevTools control libraries, Selenium/WebDriver-compatible automation, Appium-style device automation, third-party accessibility wrappers, remote device farms, hosted browser services, or external GUI testing products part of this system.

The platform may use the project's existing GPUI, Hermes, Scene, Renderer and platform backends; existing Rust/JavaScript runtime facilities; documented operating-system/vendor platform APIs; and the repository's own versioned JSON control protocol.

A platform API is not an automation framework. Every OS-level capability must still be explicit and capability-reported. Runtime-level event injection must never be represented as physical input.

## 4. Target-side Test Runtime

The Test Runtime is integrated into the application process, next to the existing GPUI event/render lifecycle.

Its responsibilities are:
1. Publish the GCP semantic tree and atomic snapshots.
2. Publish committed revision and event sequence numbers.
3. Expose a bounded set of named semantic actions.
4. Receive test-runtime input through the same GPUI platform event ingress used after OS event decoding.
5. Record input provenance and causal trace IDs.
6. Expose lifecycle, framework, renderer, Scene, and error diagnostics.
7. Capture pixels only through a real render-target or platform capture capability.
8. Enforce test-mode permissions and resource limits.

The Probe consumes existing Scene/runtime state rather than maintaining another copy of the application's UI. A GCP snapshot is a semantic projection of committed application state, not a parallel widget tree.

### 4.1 Integration with existing Scene and Mutation

The project already has a typed Mutation protocol and transactional Scene application.

~~~text
Hermes / Framework Renderer
          |
       Mutation
          |
     Scene Commit
          |
     Revision Advance
          |
    +-----+----------------+
    |                      |
 GCP Snapshot          Mutation Trace
    |                      |
    +----------+-----------+
               |
          Test Runtime
               |
      Agent / Test Oracles
~~~

Only committed batches advance the observable revision. A failed transactional batch must not publish a partially applied semantic snapshot.

GCP public IDs come from application/runtime metadata. Internal numeric node IDs remain diagnostic references and are not durable test selectors.

### 4.2 Runtime build mode

The Probe is enabled only in explicit development/test configurations or through a deliberately enabled diagnostic mode. A release build must not accidentally expose the local control endpoint. Build identity and Probe capabilities are included in each session result.

## 5. Project-owned control protocol

Use one versioned request/response/event model independent of transport.

A request contains protocol version, request ID, session and target instance ID, method, structured parameters, expected GCP revision when relevant, and deadline.

A response contains the matching request ID, operation state, structured result or stable error, before/after revision where relevant, and artifact references.

An event contains producer ID, per-producer monotonic sequence, target instance/window ID, event type and timestamp, causal operation ID when available, and GCP revision when relevant.

Do not assume one global event counter across multiple producers. Target Probe, platform host, renderer, and scheduler may each produce their own ordered stream.

### 5.1 Initial methods

Read-only methods:
- describe target;
- list windows/surfaces;
- list capabilities;
- get GCP snapshot;
- query element by public ID or semantic properties;
- read bounded diagnostics;
- subscribe from an event cursor;
- capture supported render output.

Mutating methods:
- invoke a named GCP semantic action;
- inject a runtime pointer/keyboard/touch event;
- begin/stop a named test scenario;
- enable/disable a bounded trace category in test mode.

The protocol must not expose arbitrary JavaScript, shell execution, filesystem access, or arbitrary Rust function invocation.

### 5.2 Transport mapping

The wire contract stays identical while transport differs:

| Target | Transport direction | Initial design |
|---|---|---|
| Native desktop | Host to application process | Local IPC using OS-supported local sockets/pipes |
| Web/WASM | Host to browser-hosted WASM target | Repository-owned host bridge and explicit WASM exports; built-in Web messaging transport |
| Android | Host to app process | App-integrated test endpoint using platform-supported process/device communication |
| iOS | Host to app process | App-integrated test endpoint using platform-supported development/simulator communication |

These are transport choices, not separate protocols. The exact Android/iOS transport must be verified against current app packaging and sandbox constraints before implementation. Do not assume desktop loopback IPC works unchanged inside mobile sandboxes.

## 6. Platform adapters

### 6.1 Native desktop

Integrate with the existing native GPUI application and window lifecycle.

Target-side responsibilities:
- register the Test Runtime with the GPUI application;
- expose window identity, geometry, scale factor and focus state;
- observe committed Scene/GCP revisions;
- accept runtime-input events at the GPUI platform event ingress;
- correlate event dispatch, state commit and render callbacks;
- expose application logs and crash state.

Host-side responsibilities:
- build and launch the existing native target;
- attach to the correct app instance;
- communicate over local IPC;
- enumerate target windows through the owned adapter;
- provide physical OS input only where the relevant OS permits it;
- capture the actual target surface through a documented platform/render capture path.

The adapter must not pretend that a runtime-injected pointer event is equivalent to a hardware/OS-delivered pointer event.

### 6.2 Web and WebAssembly

The target is the repository's existing GPUI Web/WASM runtime, not an HTML page controlled by an external automation package.

Extend the Rust/WASM boundary already used by the Web integration. Existing exports such as gpui_web_get_state and gpui_web_push_hermes_batch are benchmark-specific starting points. The new Probe should expose explicit, typed functions for:
- target description and capability discovery;
- GCP snapshot retrieval;
- bounded event subscription/polling;
- runtime-input submission;
- trace and diagnostic retrieval;
- renderer-backed capture, where the Web render backend can provide it.

The repository-owned Web host shim connects those exports to the host control protocol. It may use built-in browser messaging facilities, but must not depend on browser automation libraries, DevTools protocols, DOM selectors, or arbitrary page evaluation.

Input rules:
- Runtime input enters the GPUI Web backend's own event ingress.
- The Web backend then performs its normal coordinate conversion, focus/hit-testing and event dispatch.
- Dispatching a DOM event or calling a framework handler directly is not a physical-input test.
- Physical mouse/keyboard input requires an owned host adapter to deliver OS-level input to the actual browser window. If unavailable, advertise physical input as unsupported.

Capture rules:
- Prefer readback from the actual GPUI Web render surface when supported.
- A semantic snapshot is not a screenshot.
- A generated Scene preview must not be labelled as a captured screen.
- If the backend cannot read back actual rendered pixels, report that limitation rather than silently using an external browser screenshot service.

The Web host bridge is part of this repository and is built with the application. The browser is the Web runtime host, not a separate automation product.

### 6.3 Android

Integrate the Probe into the existing Android GPUI app/backend.

Target-side responsibilities:
- register the Test Runtime during explicit development/test startup;
- map app/window/surface identity and density/coordinate space;
- observe GPUI platform event ingress and render completion;
- provide runtime touch, pointer and keyboard injection through the owned GPUI adapter;
- expose GCP snapshots, event cursors and diagnostics.

Host-side responsibilities:
- launch the existing APK/app target;
- select a specific package/process/device instance;
- connect through the verified app-integrated test endpoint;
- request bounded captures and retrieve result artifacts;
- implement physical input only through an explicitly verified Android platform path.

Do not use an external mobile automation framework. If physical-input support depends on emulator-only or privileged platform facilities, its capability must say so. Runtime touch injection and real device touch delivery remain separate test classes.

### 6.4 iOS

Integrate the Probe into the existing official GPUI iOS app/backend.

Target-side responsibilities:
- register the Test Runtime in development/test builds;
- expose app/window/surface identity, scale and coordinate space;
- observe the GPUI event ingress, Scene commit and render lifecycle;
- accept runtime touch/keyboard events through the owned GPUI platform adapter;
- expose GCP snapshots, event cursors, diagnostics and supported captures.

Host-side responsibilities:
- launch the existing simulator/device app artifact;
- identify the exact app instance and build generation;
- connect using a transport proven compatible with the app sandbox;
- retrieve bounded evidence.

Do not assume that an iOS app can inject arbitrary OS-level touch events. Physical-input support must be separately verified for Simulator and real-device targets. Where platform policy prevents it, keep runtime-input integration coverage and report physical input as unsupported.

## 7. Input model

Three input modes must remain explicit.

| Mode | Entry point | What it validates | What it does not validate |
|---|---|---|---|
| Semantic action | Named GCP action | App action and resulting state transition | Pointer coordinates, OS delivery, focus routing |
| Runtime input | Owned GPUI event ingress | GPUI event routing, focus, hit testing, handlers, update and render path | OS compositor/window delivery and hardware |
| Physical input | Native platform event facility | The supported OS-to-app input path | Anything beyond the measured OS boundary |

Every input result records source mode, event kind/arguments, target/window identity, coordinate space and scale factor, input sequence ID, pre/post GCP revision, resulting state assertion, and trace/artifact references.

A stale target revision must fail or require explicit re-resolution. Never silently redirect an input to a different element.

## 8. Render capture and visual evidence

Capture is a platform capability, not a generic assumption.

Distinguish:
1. **Semantic snapshot:** GCP structure and state.
2. **Renderer capture:** pixels read from the actual GPUI rendering surface.
3. **OS surface capture:** pixels captured from the actual app/window/display through a platform API.

Each capture records dimensions, scale factor, color format, target/window identity, timestamp, and capture method.

A renderer capture can validate project output pixels but may not include platform decorations, compositor effects, or final display output. An OS surface capture may include those layers but has platform-specific permissions and limitations.

Visual regression must compare captures from the same capture class and controlled environment. Never compare a synthetic Scene rendering with an OS screenshot and call them equivalent baselines.

## 9. Determinism, trace and replay

The Test Runtime should support explicit control of scenario seed, framework action sequence, runtime event sequence, virtual/controlled clock where permitted, scheduler gates at defined test boundaries, render completion conditions, and trace categories/event cursors.

Do not claim full determinism when OS scheduling, GPU execution, compositor timing, real hardware input, or network behavior remain uncontrolled.

A replay bundle includes source commit and dirty-tree state, framework and target, build profile and artifact digest, initial GCP snapshot, scenario version and random seed, event/input sequence and source mode, scheduler/clock metadata when supported, Probe/platform adapter versions, snapshots, traces, logs, captures and assertion results.

Shrinking is valid only if the reduced sequence preserves the required setup and still reproduces the original failure.

## 10. Capability negotiation

Each platform Probe returns a capability document. Example:

~~~json
{
  "protocolVersion": "0.1",
  "target": {
    "platform": "web",
    "architecture": "wasm32",
    "framework": "solid",
    "buildProfile": "debug"
  },
  "capabilities": {
    "gcpSnapshot": true,
    "eventStream": true,
    "runtimePointerInput": true,
    "runtimeKeyboardInput": true,
    "physicalPointerInput": false,
    "physicalKeyboardInput": false,
    "rendererCapture": true,
    "osSurfaceCapture": false,
    "controlledClock": false
  },
  "limitations": [
    "Physical input requires a separately implemented OS host adapter."
  ]
}
~~~

This is illustrative, not a statement that those capabilities are currently implemented.

The Test Engine validates scenario requirements against this document before launching the test. A missing capability produces a typed unsupported result rather than an implicit fallback.

## 11. CLI and Agent integration

The platform runtime does not know whether its caller is a human, CLI, CI, or Agent.

The CLI calls the shared Core, which selects a build artifact and target, launches or attaches to the matching platform app, negotiates protocol and capabilities, sends bounded operations, waits for state/event conditions, collects GCP snapshots and traces, evaluates assertions, stores artifacts, and returns a versioned operation receipt.

MCP, when implemented, calls the same Core functions. It does not open a second control path into the app.

## 12. Implementation sequence

Do not implement every platform at once. Prove the shared protocol on the existing Web runtime, then implement the same contract on existing Native and Mobile targets.

| Step | Work | Required proof |
|---|---|---|
| P0 | Define protocol messages and capability document | Schema validation and protocol tests |
| P1 | Add GCP Probe over existing Scene | Snapshot revision matches committed Scene |
| P2 | Extend Web Rust/WASM bridge | Read snapshot and event cursor without external automation |
| P3 | Add runtime input at GPUI Web event ingress | Input triggers normal GPUI dispatch and a verified state change |
| P4 | Add renderer-backed capture where possible | Capture corresponds to actual GPUI output |
| P5 | Add native GPUI Probe/IPC adapter | Attach to app and reproduce the same scenario |
| P6 | Add Android/iOS app Probe adapters | Capability-negotiated runtime test on each existing backend |
| P7 | Add physical OS input per supported platform | Independent proof of OS-delivered input; unsupported platforms remain explicit |

The first vertical slice is P0–P3 on Web. It proves the project can operate its own running target without an external automation framework. P4 is separate because pixel readback is not guaranteed by semantic inspection.

## 13. Acceptance criteria

1. Target inspection and runtime input work through project-owned code on the existing Web target.
2. The Web test path does not use browser automation libraries, DOM selectors, or DevTools protocols.
3. Native, Android and iOS can implement the same Probe contract without adopting a third-party GUI automation framework.
4. GCP snapshots come from committed target state, not reconstructed from screenshots.
5. Runtime input enters the GPUI platform event ingress and is distinguishable from semantic action.
6. Physical input is only reported supported after the native OS-to-app path is verified.
7. Capture metadata distinguishes semantic, renderer, and OS-surface evidence.
8. Capability negotiation prevents unsupported paths from being silently simulated.
9. CLI and CI can execute the same scenario and receive the same versioned result contract.
10. Each failure can be tied to a target instance, build artifact, GCP revision, event sequence and trace.

## 14. Current repository facts and migration boundary

The repository already contains separate Native, Web, Android and iOS live GPUI integration paths and a transactional Rust Scene implementation. Those are the starting points for the owned Test Runtime.

There is also an existing Web benchmark verifier that currently imports Playwright and is installed by existing Web benchmark workflows. This is a current benchmark dependency, not a requirement of this specification. Keep the present benchmark check until an owned Web host/Probe/capture path provides equivalent evidence; then migrate that workflow and remove the Playwright dependency deliberately.

No claim is made here that the new Probe, host transport, runtime input, renderer capture, or physical OS input has already been implemented or validated.
