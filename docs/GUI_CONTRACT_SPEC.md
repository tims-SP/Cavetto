# GUI Contract Protocol (GCP) — Design Specification

- **Status:** Draft for review
- **Version:** 0.1
- **Scope:** Framework-neutral, platform-neutral GUI semantics and observation contract
- **Repository baseline:** `main` at `a0ae5d2ac4c4bd2c871e844ae3e4f547fdb090a5`
- **Implementation status:** Not implemented; this document freezes the proposed contract, not a claim of conformance.

## 1. Purpose

GCP defines a stable machine-readable contract for describing and observing a running GUI. It is intended to make GUI applications as inspectable, composable, testable, and automatable as Unix-style tools.

GCP is **not** a GUI framework, widget toolkit, test runner, CLI, or platform input automation library. It is the contract shared by those tools.

The design separates four concerns:

1. **GUI Contract** — what the application exposes: windows, semantic elements, state, actions, and geometry.
2. **GUI Runtime** — how the application updates its state and renders it.
3. **Probe Protocol** — how an external client inspects and observes the running application.
4. **Drivers and Tools** — how platform-specific input, screenshots, test scenarios, and reports are produced.

The CLI is one client of GCP. IDE inspectors, test runners, debuggers, CI agents, and accessibility tooling may use the same contract.

## 2. Design principles

GCP follows these principles.

### 2.1 Semantic before visual

External clients identify controls by stable semantic identity and role, not by pixel coordinates, framework component names, CSS selectors, or tree position.

Coordinates remain available for low-level input and visual diagnostics, but are not the primary identity mechanism.

### 2.2 Stable identity, replaceable implementation

A logical UI element keeps the same public ID across re-renders and framework reconciliation as long as it represents the same logical control. Its runtime instance and backend references may change.

### 2.3 Observe without controlling internals

The Probe exposes a documented view of UI semantics and committed state. It does not expose React Fiber, Vue refs, Solid signals, Svelte internals, arbitrary JavaScript evaluation, or private application stores.

### 2.4 Separate semantic actions from physical input

An accessibility action such as `invoke` is not proof that a real mouse, keyboard, or touch interaction works.

GCP distinguishes:
- semantic action requests;
- physical input injected by a platform Driver;
- internal application events used by unit/integration tests.

E2E tests that claim to test the user path must use physical input through the Driver.

### 2.5 Deterministic observation

Snapshots must represent one committed revision. Events must have monotonic sequence numbers. A test must be able to say which revision it inspected and which input caused a state transition.

### 2.6 Capability-based portability

The shared contract is portable; each platform advertises the capabilities it can actually provide. An unsupported capability must be reported as unsupported, never simulated silently.

### 2.7 Small composable operations

The protocol exposes small operations (describe, list, query, snapshot, subscribe, capture). Higher-level scenarios compose them. The protocol does not embed a monolithic test workflow.

## 3. Terminology and object model

GCP defines these public objects:

| Object | Meaning |
|---|---|
| Application | A running application instance |
| Window | A top-level application surface |
| Element | A semantic UI element within a window |
| Action | An action the element supports |
| State | A normalized, externally meaningful property |
| Bounds | Element geometry in a named coordinate space |
| Snapshot | An atomic view of one committed UI revision |
| Event | An ordered runtime observation |
| Revision | Monotonic version of a window's committed semantic tree |

The semantic tree is not required to be identical to the framework render tree, GPUI element tree, scene graph, DOM, or platform accessibility tree. It is a deliberately curated public projection of the interactive UI.

A rendering-only decoration may be omitted. A logically interactive control must be represented, even if it is drawn into a canvas.

## 4. Element identity

Each exposed Element MUST have an application-defined `id`.

### 4.1 Public ID

- Unique across the active application instance (not merely unique among siblings).
- Stable across renders and state changes while the logical element remains the same.
- Human-readable where practical, using dot-separated namespaces (for example, `player.controls.play`).
- Not derived from array index, screen coordinate, generated framework key, memory address, or render order.
- Reused only when the same logical control is present again; a distinct logical control MUST use a different ID.

The fully qualified identity is:

`application.instanceId / window.id / element.id`

### 4.2 Runtime identity

`instanceId` identifies the current concrete instance. It may change when a framework replaces a node during reconciliation. It is diagnostic and MUST NOT be used as a durable test selector.

`backendRef` (React Fiber pointer, GPUI internal ID, DOM node handle, platform object ID) MUST remain private and MUST NOT appear in the portable GCP contract.

### 4.3 Duplicate IDs

A duplicate active public ID within one application instance is a contract violation. In development/test builds, the Probe MUST emit a diagnostic and mark the snapshot invalid. It MUST NOT silently pick the first matching element.

### 4.4 GPUI identity mapping

In the pinned GPUI 1.30.2 source:
- `Element::id()` participates in GPUI's internal cross-frame identity path.
- `GlobalElementId` is composed from identified ancestors and is used to derive the AccessKit node identity.
- `Element::a11y_role()` and `Element::write_a11y_info()` define the accessibility node.

These internal identities are not the GCP public ID. AccessKit has an author-provided automation identifier (`author_id`), and it is present in the pinned AccessKit 0.24.1 dependency. GPUI's `Element::write_a11y_info()` hook receives the AccessKit node, so the first implementation spike should set `author_id` there and verify that each platform adapter actually exposes it to automation clients. The API's documented uniqueness rule is sibling-scoped; GCP's stronger app-instance-wide uniqueness rule remains in force.

Do not fork GPUI or change its internal identity algorithm unless a compile-tested integration proves it necessary.

## 5. Element schema

The following is the proposed canonical JSON representation. Fields marked required are mandatory for every emitted semantic node unless explicitly stated otherwise.

```json
{
  "id": "player.controls.play",
  "instanceId": "inst-7f21",
  "parentId": "player.controls",
  "role": "button",
  "name": "Play",
  "description": "Start playback",
  "value": null,
  "states": {
    "enabled": true,
    "focused": false,
    "visible": true,
    "selected": false,
    "checked": null,
    "expanded": null,
    "busy": false
  },
  "actions": ["focus", "invoke"],
  "bounds": {
    "x": 24,
    "y": 16,
    "width": 40,
    "height": 40,
    "coordinateSpace": "window-logical",
    "scaleFactor": 1.0
  },
  "children": [],
  "extensions": {}
}
```

### 5.1 Machine-readable schemas

The canonical JSON Schema files are:
- [Element](../schemas/gcp/0.1/element.schema.json)
- [Snapshot](../schemas/gcp/0.1/snapshot.schema.json)
- [Event](../schemas/gcp/0.1/event.schema.json)

These schemas validate object shape and field types. They cannot validate runtime invariants such as uniqueness across a nested tree, monotonic revisions, or causal event ordering; those require conformance tests.

### 5.2 Required fields

| Field | Type | Rule |
|---|---|---|
| `id` | string | Stable public identity |
| `role` | string | Standard semantic role or namespaced custom role |
| `states` | object | Normalized state values; empty object permitted |
| `actions` | string array | Supported semantic actions; empty array permitted |
| `children` | array | Child semantic elements; empty array permitted |

### 5.3 Optional fields

| Field | Meaning |
|---|---|
| `instanceId` | Ephemeral concrete instance identifier |
| `parentId` | Parent public ID |
| `name` | Accessible name |
| `description` | Additional accessible description |
| `value` | Current meaningful value (string/number/boolean/null) |
| `bounds` | Geometry when available |
| `extensions` | Namespaced, non-portable additional metadata |

A missing field means “not supplied or not applicable”; it MUST NOT be interpreted as false, empty, or zero. Explicit `null` means the property is applicable but currently has no value.

### 5.4 Roles

Use the shared role vocabulary already represented by AccessKit / WAI-ARIA wherever possible (for example: `button`, `checkbox`, `textbox`, `slider`, `list`, `listitem`, `tab`, `tabpanel`, `dialog`, `status`, `progressbar`).

GCP MUST NOT create duplicate role names for standard controls. Framework or product-specific widget types belong in namespaced extensions, not in `role`.

A custom role MUST use a namespace, for example `com.example.waveform-editor`, and SHOULD also provide a human-readable role description.

### 5.5 Accessible name and description

`name` is the accessible name used to identify the control to users and assistive technology. It is not necessarily the same as visible text. `description` supplements the name and MUST NOT be used as a substitute for it.

A control that has no meaningful accessible name SHOULD produce a conformance warning.

### 5.6 Normalized states

GCP standardizes common states:
- `enabled`
- `focused`
- `visible`
- `selected`
- `checked`
- `expanded`
- `busy`
- `required`
- `readOnly`
- `invalid`

`visible` means the element is present and not hidden/collapsed from the current semantic interface; it does not guarantee that the element is within the current viewport or unobscured. Values are boolean or null when the state is not applicable/known. Widget-specific state may be added under `extensions`.

Do not publish framework-private state stores or arbitrary component props as GCP state.

## 6. Bounds and coordinate spaces

Bounds are optional because some semantic nodes do not occupy a hit-testable rectangle.

A Bounds object MUST specify its coordinate space:
- `window-logical`: logical coordinates relative to the content origin of the window.
- `screen-logical`: logical coordinates relative to the desktop/screen origin.
- `screen-physical`: physical pixel coordinates relative to the desktop/screen origin.

It MUST include `x`, `y`, `width`, and `height`. If applicable, it SHOULD include `scaleFactor`, `displayId`, and a transform.

Coordinates MUST NOT be compared or combined across coordinate spaces without an explicit transform. A Driver performing real pointer input MUST resolve the element's bounds into the coordinate space expected by the platform input API.

Off-screen, clipped, virtualized, or not-yet-laid-out elements may have no bounds. The Probe must report this accurately rather than inventing geometry.

## 7. Actions and input boundaries

### 7.1 Semantic actions

An Element may advertise semantic actions such as:
- `focus`
- `blur`
- `invoke`
- `set-value`
- `increment`
- `decrement`
- `scroll-into-view`
- `expand`
- `collapse`
- `select`

The list is capability-based. An action MUST only be advertised when the element can actually support it.

Semantic actions are intended for accessibility integration and targeted semantic tests. A semantic `invoke` MUST NOT be reported as a physical click.

### 7.2 Physical input

Physical input belongs to platform Drivers, not to the application Probe. Drivers may support:
- pointer move/down/up/click/double-click;
- keyboard key down/up and text input;
- touch start/move/end;
- scroll and drag;
- window focus and activation.

Input events must be sent through the platform's real event path. A GUI E2E test MUST use this path when validating pointer, keyboard, or touch behavior.

### 7.3 Internal test events

Internal state dispatch or framework test hooks are allowed for unit and integration tests and benchmarks. They MUST be identified as internal/test events in reports and MUST NOT satisfy a physical-input E2E assertion.

## 8. Snapshot and revision consistency

A Snapshot represents one atomically observed committed semantic tree. Its `eventStreamId` and `eventSequence` form a cursor into the Probe's event stream; they do not refer to Driver or runtime streams.

```json
{
  "protocolVersion": "0.1",
  "application": {
    "id": "com.example.player",
    "instanceId": "app-01"
  },
  "window": {
    "id": "main",
    "instanceId": "win-01"
  },
  "revision": 44,
  "eventStreamId": "probe-01",
  "eventSequence": 910,
  "capturedAtMonotonicNs": "91827364500",
  "root": {
    "id": "app.root",
    "role": "group",
    "states": {},
    "actions": [],
    "children": []
  }
}
```

Rules:
1. `revision` is monotonic within a window instance.
2. A revision advances when the committed semantic projection changes, not for every paint if semantics did not change.
3. All nodes in one snapshot MUST belong to the same revision.
4. `eventStreamId` + `eventSequence` identifies the latest Probe event included in or preceding the snapshot.
5. `capturedAtMonotonicNs` is a monotonic clock value, not a wall-clock timestamp; it is comparable only within the same declared clock domain.
6. A client may request a snapshot after a specific revision; the Probe may return a full snapshot or a supported diff.
7. A stale element instance reference must return a `stale-reference` error or be re-resolved by a locator. It must not be applied to a different element silently.

A client should prefer a locator (public ID + optional semantic constraints) over retaining a runtime element handle.

## 9. Query and locator model

The portable locator supports:
- exact public ID;
- role;
- accessible name;
- normalized state predicates;
- parent/ancestor scope;
- optional exact matching.

Example:

```json
{
  "id": "player.controls.play",
  "role": "button",
  "name": "Play",
  "match": "exact"
}
```

Resolution behavior:
- zero matches: `not-found`;
- one match: success;
- more than one match: `ambiguous`;
- stale instance: re-resolve the locator or report `stale-reference`.

Public ID is the preferred selector. Role/name selectors are useful for reusable tests and for validating accessible naming. Positional selectors and coordinate selectors are low-level fallbacks, not preferred locators.

## 10. Event stream

Events are append-only observations. Each event MUST contain:
- `streamId`: identity of the producer stream (a Probe restart creates a new stream);
- `sequence`: strictly increasing integer within that stream, not globally across all processes;
- `producerInstanceId`: identity of the Probe, runtime, or Driver process instance;
- `clockDomainId`: identifies the clock that produced the timestamp;
- `timestampMonotonicNs`: monotonic timestamp within that clock domain;
- `type`: namespaced event type;
- `source`: `probe`, `runtime`, or `driver`;
- `applicationInstanceId`;
- `windowInstanceId`, when window-scoped;
- `revision`, when associated with a semantic commit;
- `correlationId`, when associated with an input or test operation;
- `elementId`, when applicable;
- `data`: event-specific payload.

Sequence values from different streams MUST NOT be compared. Monotonic timestamps from different clock domains MUST NOT be compared directly. A test-run recorder may assign an additional collector-local sequence to record the order in which events were observed, but it must preserve the original stream and clock metadata. `correlationId` links the Driver input observation to application-side effects; it is not, by itself, proof of causation.

Initial event types:
- `application.started`, `application.exited`
- `window.opened`, `window.closed`, `window.focused`
- `element.added`, `element.removed`, `element.updated`
- `focus.changed`
- `action.requested`, `action.completed`, `action.failed`
- `input.observed` (emitted by a Driver)
- `semantic-tree.committed`
- `render.completed`
- `runtime.error`

The Probe and Driver produce separate event streams. Reports MUST retain stream and clock metadata rather than merge them into an apparently authoritative global order.

Events MUST NOT include password contents, authentication tokens, raw clipboard contents, or other sensitive input by default. Text input capture must be explicitly opted into by a local test configuration and support redaction.

## 11. Probe protocol surface

GCP 0.1 defines the following logical methods. The wire protocol may use JSON-RPC 2.0; transport details are negotiated separately.

### Read-only Probe methods

| Method | Purpose |
|---|---|
| `gcp.describe` | Protocol version, app metadata, capabilities |
| `gcp.app.list` | Enumerate application instances |
| `gcp.window.list` | Enumerate windows |
| `gcp.tree.snapshot` | Read an atomic semantic snapshot |
| `gcp.element.query` | Resolve a locator |
| `gcp.element.get` | Read one element by public ID |
| `gcp.events.subscribe` | Subscribe to event notifications |
| `gcp.screenshot.capture` | Request a window screenshot, if supported |
| `gcp.trace.export` | Export a bounded diagnostic trace, if supported |

The 0.1 Probe is observation-first and read-only. It does not expose arbitrary command execution or JavaScript evaluation.

### Driver methods (separate capability)

| Method | Purpose |
|---|---|
| `driver.window.activate` | Activate a target window |
| `driver.input.pointer` | Inject pointer input |
| `driver.input.keyboard` | Inject keyboard input |
| `driver.input.touch` | Inject touch input |
| `driver.input.scroll` | Inject scroll input |
| `driver.capture.screenshot` | Capture the real platform surface |

Driver APIs are platform-specific adapters behind a common capability description. A Driver must identify whether an operation was physically injected, delivered through a platform accessibility API, or simulated internally.

## 12. Transport and framing

JSON-RPC 2.0 is the proposed request/response model because it is transport-agnostic and supports request IDs, structured errors, and notifications. Event subscriptions may use notifications on the same session.

Proposed local transports:
- Unix-like systems: Unix domain socket.
- Windows: named pipe.
- Browser: a fixed Playwright/DevTools adapter with a versioned bridge; do not expose arbitrary page JavaScript execution as a public API.
- Android/iOS: platform test harness channel (ADB/UI Automator or XCTest), with the Probe connection relayed through the harness where appropriate.

Transport choice MUST NOT change the semantic contract.

GCP 0.1 does not require a public TCP listener. Remote control is out of scope until authentication, authorization, lifecycle, and network threat models are designed.

## 13. Capabilities and compatibility

The initial `gcp.describe` response includes:
- protocol version;
- application identity and build type;
- platform and window-system;
- supported methods;
- supported semantic roles/actions;
- supported coordinate spaces;
- supported event types;
- screenshot and trace capabilities;
- privacy/redaction mode.

Clients MUST check capabilities before using optional functionality. Unsupported features return `unsupported-capability`; they are not emulated silently.

Compatibility rules:
- additive optional fields are allowed within a minor version;
- meaning changes and removals require a major version;
- custom fields MUST be namespaced;
- clients MUST ignore unknown optional fields;
- enum values unknown to a client must be preserved or surfaced as unknown, not coerced to a different meaning.

## 14. Errors

The common error codes are:
- `invalid-request`
- `unsupported-method`
- `unsupported-capability`
- `not-found`
- `ambiguous`
- `stale-reference`
- `permission-denied`
- `timeout`
- `invalid-state`
- `backend-unavailable`
- `internal-error`

Errors should include a concise message and optional structured details. A failed query must not return an arbitrary first match.

## 15. Security and privacy

- Probe is disabled by default in production builds.
- Test/diagnostic mode must require explicit opt-in.
- Local IPC is preferred; do not bind an unauthenticated public network socket.
- The Probe is read-only in 0.1.
- No arbitrary code execution, eval, shell access, or unrestricted filesystem APIs.
- Sensitive values must be redacted by default.
- Screenshots, traces, and logs must be stored as test artifacts with explicit retention policies.
- A production accessibility tree remains available through the platform accessibility backend independently of the test Probe.

## 16. Mapping onto GPUI Runtime Lab

Current relevant implementation:
- `shared/scene.js`: cross-framework scene graph and mutation recording.
- `shared/workload.js`: current framework workload and assertions.
- `crates/ui-mutation`: Rust-side scene mutation protocol and snapshot.
- `platforms/web/gpui-web-live-driver.js`: browser-side Hermes/GPUI Web orchestration.
- `platforms/web/verify-gpui-live.py`: Playwright-driven wait, diagnostics, and capture.
- `platforms/native/bench_view.rs`: native GPUI live scene and render measurements.

Current gaps against GCP:
1. The JS scene graph has internal numeric node IDs and arbitrary attributes, but no normalized semantic projection.
2. The Rust Scene snapshot is a render/scene representation, not a full accessibility contract.
3. Element role, accessible name, state, action capabilities, focus, and geometry are not consistently exposed across the framework adapters.
4. Existing `__gpuiDrive` and direct `dispatchEvent` paths are useful for integration/benchmark work but do not prove real physical input.
5. Current screenshot checks prove visible output heuristically; they do not prove semantic discoverability or user-operable keyboard/focus behavior.

### 16.1 Do not overload the Mutation protocol

The existing Mutation enum is a rendering/scene update protocol. GCP is an observation contract. Do not add accessibility and automation fields to every Mutation merely to create GCP.

First implement a semantic projection at the host/GPUI boundary. Only add mutation fields if a concrete use case demonstrates that the semantic projection cannot be maintained independently.

### 16.2 Proposed mapping

| GCP concept | GPUI / Lab source |
|---|---|
| Public `id` | App-authored automation ID, mapped to AccessKit author ID where verified |
| Runtime `instanceId` | Probe-generated ephemeral ID |
| `role` | AccessKit role |
| `name` / `description` / `value` | AccessKit node properties |
| `states` | AccessKit properties plus normalized Probe projection |
| `bounds` | GPUI layout/accessibility bounds, with declared coordinate space |
| `actions` | AccessKit action capabilities plus Driver capabilities |
| Snapshot `revision` | Probe semantic-tree commit counter |
| Event `sequence` | Probe event sequencer |
| Physical input | Platform Driver, not framework test hooks |

### 16.3 Public ID verification task

Before changing GPUI or adding a wrapper crate, build a tiny compile-time spike against the exact pinned Zed v1.30.2 / AccessKit 0.24.1 graph:

1. Produce an element with a public app-authored automation ID.
2. Set its AccessKit `author_id` through the available accessibility-node hook.
3. Inspect the resulting platform accessibility representation on one desktop target and Web where supported.
4. Confirm the ID survives state updates and framework re-renders.
5. Confirm IDs are unique and that replacing the concrete node does not change the logical ID.

If the platform adapter does not propagate `author_id` consistently, keep the public GCP ID in the Probe's own semantic snapshot and document the missing platform capability. Do not silently substitute GPUI's internal `ElementId`.

## 17. Conformance and acceptance tests

A GCP implementation is not conformant because it can emit JSON. It must pass behavioral tests.

### Contract tests

- Required fields and types validate against the schema.
- Public IDs are unique within an application instance.
- IDs remain stable across re-render when the logical element remains the same.
- Runtime instance IDs may change without changing public identity.
- A duplicate public ID fails loudly.
- Role, name, state, action, and bounds fields have documented semantics.
- Unknown extensions do not break old clients.

### Snapshot/event tests

- Snapshot is internally consistent at one revision.
- Revision increments on semantic commits and not on paint-only frames.
- Event sequence is strictly monotonic.
- Snapshot event sequence corresponds to its observation point.
- Locator resolution reports not-found and ambiguous conditions accurately.
- Stale references do not silently bind to another element.

### Driver/E2E tests

- Physical pointer input reaches the application through the platform input system.
- Physical keyboard input moves focus and activates controls where required.
- Driver-reported input is correlated with application events and the resulting semantic revision.
- A semantic action test is reported separately from a physical-input test.
- Screenshot capture corresponds to the same named window/session and records dimensions and scale factor.
- Unsupported capabilities fail explicitly.

### Accessibility tests

- Interactive controls have meaningful accessible names and supported roles.
- Keyboard-operable controls have documented focus and activation behavior.
- Focus and selected state are not conflated.
- The platform accessibility tree is checked independently from the internal Probe snapshot where the platform adapter permits it.

## 18. Delivery phases

The design should be implemented in small independently verifiable increments.

| Phase | Deliverable | Exit criterion |
|---|---|---|
| D0 | This contract and JSON schema | Review resolves identity, semantics, revision, and boundary rules |
| D1 | GPUI/AccessKit identity spike | Public automation ID observed on a real accessibility backend |
| D2 | Semantic projection | One GPUI window can emit a valid GCP snapshot |
| D3 | Read-only Probe | Query/snapshot/subscribe work over local transport |
| D4 | Web Driver conformance | Real browser input plus Probe observation passes |
| D5 | Native desktop Driver | Real OS input plus Probe observation passes |
| D6 | Mobile Driver | Android/iOS harness can run the same semantic scenarios |
| D7 | CLI and scenario runner | CLI composes contract methods and Drivers without adding a second semantics model |

D0–D3 should precede broad test CLI implementation. D4 should be the first E2E proof. Do not start all platform Drivers before the Probe and Web vertical slice are proven.

## 19. Initial decisions and open questions

### Decisions frozen for 0.1

1. GCP is a semantic observation contract, not a replacement renderer.
2. Public automation ID is distinct from GPUI internal ElementId and runtime instance ID.
3. Semantic tree is distinct from render tree and Rust scene snapshot.
4. Probe 0.1 is read-only.
5. Physical input is owned by platform Drivers.
6. JSON-RPC 2.0 is the proposed transport-independent RPC model; local transports are preferred.
7. Every snapshot is revisioned; every event is sequenced.
8. Unsupported capabilities must be explicit.

### Open questions for the implementation spike

1. Does GPUI's `write_a11y_info()` path allow application components to set `author_id` without forking standard GPUI elements, and does each platform adapter propagate it?
2. Can the Web backend expose the same semantic nodes to Playwright's accessibility interface, or does it need a Web-specific adapter?
3. What is the least invasive place to collect final layout bounds and committed semantic nodes in GPUI v1.30.2?
4. Should the first Probe transport be UDS/named pipe only, with browser and mobile relays implemented in their respective Drivers?
5. Which states should be first-class beyond the common normalized set?

These are implementation questions; they do not block the core 0.1 data contract.

## 20. References

- [GPUI v1.30.2 Element trait](https://github.com/zed-industries/zed/blob/v1.30.2/crates/gpui/src/element.rs)
- [GPUI v1.30.2 accessibility guide](https://github.com/zed-industries/zed/blob/v1.30.2/crates/gpui/src/_accessibility.rs)
- [AccessKit architecture](https://github.com/AccessKit/accesskit/blob/main/ARCHITECTURE.md)
- [AccessKit Node API](https://docs.rs/accesskit/0.24.1/accesskit/struct.Node.html)
- [WAI-ARIA Authoring Practices](https://www.w3.org/WAI/ARIA/apg/)
- [JSON-RPC 2.0 specification](https://www.jsonrpc.org/specification)
- [Slint UI Testing](https://docs.slint.dev/latest/docs/slint/guide/development/ui-testing/)
- [Engraft: An API for Live, Rich, and Composable Programming (UIST 2023)](https://doi.org/10.1145/3586183.3606761)
