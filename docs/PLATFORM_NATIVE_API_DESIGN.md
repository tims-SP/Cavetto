# Host-First Platform API & Capability Authorization Design

- **Status:** Accepted architectural design (amended for unified Capability Registry & Dynamic Permission Framework)
- **Authority:** Normative constraint for application-facing platform, host, and network capability access
- **Scope:** TS/JS access to operating-system, device, browser-host, and network capabilities
- **Parent architecture:** [Cavetto Platform Integration Architecture](./PLATFORM_INTEGRATION_ARCHITECTURE.md)
- **Related architecture:** [Agent-Native GPUI Framework Runtime](./DEVTOOLS_ARCHITECTURE.md)

## 1. Decision

All application-facing native capabilities and HTTP/HTTPS egress register in one **Rust Capability Registry** and pass through a **Dynamic Permission Framework** (default-deny admission, permission state machine, persistent grant store, dynamic authorization prompt/policy, and scope validation), while preserving **Host-First native semantics** at the capability boundary.

**Principle: Unified Capability Admission + Host-First Native Semantics.**

- Register every application-facing host capability (starting with the Cavetto Network Gateway and host-supported system/storage/integration APIs) in the Rust `Capability Registry` with explicit target availability (`supported` / `unsupported`), parameter/scope schema, and audit metadata.
- Govern admission through one Rust **Dynamic Permission Engine**: default-deny until granted by policy or dynamic user prompt, backed by a permission state machine (`not_requested` / `prompt_required` / `granted` / `denied` / `revoked` / `unsupported`) and persistent grant store.
- Preserve platform-specific API semantics, parameters, return values, errors, OS permissions, lifecycle, threading, and behavioral constraints; do **not** flatten distinct hardware/OS features into lowest-common-denominator business abstractions.
- An application-level Capability grant never replaces OS or browser authorization (for example, macOS TCC, Android runtime permissions, iOS entitlements, or Web Permissions/CORS).

## 2. Scope and boundaries

This principle governs application-facing APIs for operating-system, hardware, browser-host, network, and platform services, including areas such as HTTP/HTTPS networking, filesystem access, application/secure storage, clipboard, notifications, camera, audio, location, sensors, background execution, application integration, and system UI.

It works alongside—without replacing—the runtime's other bounded shared contracts:

- The framework-neutral Scene and typed Mutation protocol used to connect the supported application renderer to the GPUI host.
- The Cavetto GPUI Host Renderer and the UI-level abstractions GPUI needs for windows, layout, focus, input, and rendering.
- The minimum Rust/JS bridge transport, typed message envelopes, thread-affinity rules, handle ownership, cancellation, and resource-release mechanics.
- Internal Agent Runtime, Test Control, inspection, trace, and evidence protocols that serve their own bounded responsibilities.

### 2.1 Relationship to Platform Integration Architecture

[PLATFORM_INTEGRATION_ARCHITECTURE.md](./PLATFORM_INTEGRATION_ARCHITECTURE.md) defines the cross-platform Provider composition, runtime feature resolution, Environment observation and bounded-delivery architecture. This document remains the authoritative contract for **application-facing capability admission and authorization**. The Environment Service must not create a second permission registry or expose an application bypass around the Capability Registry. Platform Providers supply native facts and OS authorization observations; this document's existing Dynamic Permission Engine remains the sole owner of Cavetto application grants.

## 3. Host API & Capability Registry model

**Multi-application design requirement.** Resolve the calling App from trusted Runtime context before checking a grant. Partition grants, prompts, handles and revocation by subject or equivalent isolated storage. A selected shell receives no provider grants. See the [Shell and Skin proposal](APPLICATION_SHELL_AND_SKIN_ARCHITECTURE.md) for acceptance cases that remain to be verified.

The execution host remains the source of truth for each capability's behavior, while the Rust `Capability Registry` and `Permission Engine` own registration, discovery, scope checking, and authorization state.

~~~text
TS/JS application
    |
    | capability invocation (opaque capability ID + typed request)
    v
Rust Capability Registry & Dynamic Permission Engine
    |-- Check capability registration & target support (supported vs unsupported)
    |-- Evaluate Permission State Machine + Persistent Grant Store + Scope
    |-- If prompt_required: trigger host-owned GPUI authorization prompt / policy
    |-- Emit Evidence Catalog audit event (capability.permission.evaluated)
    |
    +-- Native target (Host-First Backend)
    |      +-- Rust / native OS API or established native library
    |
    +-- Web target (Browser-Host Backend)
           +-- Browser Web API / Fetch (browser CORS/CSP/permissions intact)
~~~

The exact binding route depends on the target. Native targets expose host bindings through Rust/JSI behind the Capability Registry; Web targets mediate browser APIs or Fetch through the browser-host Gateway without faking native OS capabilities.

API names and module paths do not force identical signatures where platforms differ. Where a capability is unavailable on a target (such as absent hardware on a headless Linux VM), the Capability Registry reports `unsupported` honestly with structured diagnostics rather than synthesizing a fake success.

## 4. Preserve platform semantics

A platform-specific difference is part of the API contract, not noise to be erased.

Keep differences visible when platforms vary in:

- Available operations, supported formats, hardware features, or target restrictions.
- Function signatures, parameters, units, result types, and error conditions.
- Permission model, authorization scope, OS user prompt, and revocation behavior.
- Foreground/background behavior, process lifetime, callbacks, and resource ownership.
- Thread affinity, scheduling, cancellation, and completion semantics.
- System integration and browser security policy.

Do not silently emulate an unavailable capability, convert a platform-specific failure into a success-shaped fallback, or claim equivalent support when behavior is materially different.

## 5. Bridge mechanisms are not business API uniformity

The Capability Registry and Permission Engine standardize **admission, scoping, auditing, handle lifetime, and cancellation**, not flattened business semantics across unrelated OS features.

A shared authorization state machine or transport envelope does not make a camera capture session, file descriptor, clipboard read, notification, or HTTP response stream behave identically across OSes. Keep platform-specific implementation and error details visible behind the bridge.

## 6. Optional adapters and shared APIs

A cross-platform wrapper may sit above host capabilities when a concrete use case justifies it. An optional adapter must:

1. State the use case and the behavior it can genuinely make consistent.
2. Preserve access to the underlying native capability details and errors.
3. Expose unsupported operations and platform-specific differences explicitly instead of silently discarding them.
4. Route every underlying host call through the same Capability Registry and Permission Engine so adapters cannot bypass authorization.

## 7. Unified Capability Registry & Dynamic Permission Framework

### 7.1 Required components

The Runtime owns:

1. **Capability Registry**: typed registration of capability IDs, target availability matrix (`supported` / `unsupported` / `reason`), parameter/scope validators, and backend implementations.
2. **Permission State Machine & Persistent Grant Store**: tracks per-app/per-capability/per-scope grants (`not_requested`, `prompt_required`, `granted`, `denied`, `revoked`, `unsupported`) durably in Runtime-owned storage; JS/TS application code cannot mutate or self-approve the grant store.
3. **Dynamic Authorization Flow**:
   - Interactive mode: displays a host-owned GPUI permission prompt (outside the untrusted application Scene) when a capability policy requires user confirmation;
   - Automated/Test Control (`D4`) mode: allows explicit operator/test-fixture policy overrides recorded with audit provenance, never silent JS auto-approval.
4. **Audit Integration**: emits typed `capability.permission.evaluated` and `network.gateway.request` records into the Runtime Evidence Collector.

### 7.2 Separation from Development Runtime Inspection & Test Control

This application-facing Capability & Permission subsystem does not replace or merge with Development Runtime extension points:

- Module registration and `DebugStateProvider` / Debug Provider for application-state inspection.
- Framework Inspection Adapters for framework-owned reactive/component state.
- Test Control dependency ports and registered providers for Stub, Fake, Spy, and Fault Injection.
- Optional Route Provider for read-only route observation and declared test-entry behavior.

### 7.3 Permission boundary with OS and browser

An internal Capability grant enforces GPUI application policy, URL/path scopes, and audit admission. **It does not replace or imitate OS/browser authorization.**

The native host/OS/browser remains responsible for OS-level prompting, one-time/limited grants, revocation, and entitlements. A Capability grant (`granted`) means the Cavetto Runtime permits invoking the host backend; the OS may still deny or prompt at the OS boundary, and both states remain observable.

### 7.4 Lifecycle, background work, and cancellation boundary

- Runtime Process Instance, App Generation, and Development Session lifecycle bind to a unified `AppLifecyclePhase` bus (`active` / `inactive` / `background` / `suspended` / `terminating`); moving out of `active` or tearing down an `App Generation` pauses/terminates active hardware capture, audio, Bluetooth, location, and sensor subscriptions cleanly rather than leaking OS sessions across reloads or backgrounding.
- OS permission-revocation events synchronize immediately with the `Dynamic Permission Engine`, transitioning cached grants to `revoked`, terminating bound hardware streams/surfaces, and emitting redacted `capability.permission.evaluated` evidence.
- Opaque resource handles (camera/media `Surface` handles, bounded async sensor/audio/BT streams, file handles, response bodies) are scoped to their owning `App Generation` and released automatically on teardown, revoke, or cancellation; high-frequency stream frames use bounded drop-newest or latest-value ring buffers over the TypedArray/binary channel rather than unbounded `Scene` mutations.
- All authorization prompts are strictly async and non-blocking via GPUI overlay sheets (`prompt_required` -> pending async prompt -> resolution), and OS user-mediated pickers (`Attachment` / XDG Desktop Portal file chooser) satisfy per-selection consent without redundant double-prompting.
- Cancellation requests local work to stop; it does not guarantee rollback of external side effects.

### 7.5 Network Gateway integration

HTTP/HTTPS application egress is governed by [Network Gateway Design](./NETWORK_GATEWAY_DESIGN.md) and is registered as a first-class capability in the `Capability Registry`, enforcing default-deny URL scopes, redirect re-authorization, loopback/private-network isolation (protecting the local Agent control port), and body-stream handle limits through the Permission Engine.

### 7.6 OS Permission Provider boundary

Platform-specific OS permission operations are implemented by typed OS Permission Providers behind the existing capability backends. They may query native status, request permission, observe revocation/scope changes, or direct the user to system settings only where the host supports those operations. They do not own a second grant store or permission state machine.

Keep these facts separate:

- Cavetto application authorization, evaluated and persisted by the Dynamic Permission Engine.
- Native OS/browser authorization, observed and requested through the relevant host Provider.
- Deployment readiness, including entitlements, manifest declarations, signing requirements and browser policy.
- Resource availability, reported by the resource-owning Provider.

Do not force native states such as limited, selected-resource, one-time, foreground-only, restricted, permanently denied, or unqueryable into a lossy application-level Boolean. Preserve these details as a typed OS authorization observation and retain native diagnostics. If status cannot be queried, report Unknown rather than Granted. Static deployment requirements that cannot be satisfied by a runtime prompt must be reported as deployment diagnostics.

The existing application permission states remain authoritative for Cavetto grants. OS changes are delivered to the Dynamic Permission Engine through the owner-thread/lifecycle-safe path; revocation or scope reduction invalidates associated resource handles according to the domain contract. Test overrides carry explicit intervention provenance and do not change real OS authorization or bypass OS security.

## 8. Implementation and verification requirements

Before marking a capability implementation complete:

1. **Registry & Scope**: Capability is registered with explicit target support and scope validation rules.
2. **Dynamic Permission & Denial**: Missing grant fails closed (`denied` / `prompt_required`), prompt/grant/revoke transitions persist across restarts and sync with OS revocation, and untrusted JS cannot bypass or forge grants.
3. **Host fidelity & Honest `unsupported`**: Native implementation probes and executes against real OS/host APIs (on Linux: `V4L2`/`PipeWire`/`cpal`, `BlueZ D-Bus`, `GeoClue2 D-Bus`, `XDG Desktop Portal`, `sysfs`/`iio`) and reports `unsupported` honestly when hardware or host services are absent (e.g., camera/BT/NFC/GPS on headless Linux VMs). Never fabricate synthetic hardware readings in production backends; fault/device simulation belongs strictly to explicit `D4` Test Control injection with recorded provenance.
4. **Auditability**: Grant/denial/revocation/invocation decisions emit redacted typed evidence records.
5. **Verification**: Automated tests verify both authorized execution (or honest `unsupported` probe + explicit `D4` test injection when hardware is absent) and default-deny rejection on each claimed target.

## 9. Non-goals

This design does not aim to:

- Make native OS/device services behave identically across all six platforms when hosts fundamentally differ.
- Bypass OS entitlements, system permission prompts, or browser CORS/CSP security models.
- Allow JS application code to self-grant permissions or silently downgrade denied/unsupported capabilities into fake successes.
- Merge OS hardware capabilities with Development Runtime Debug/Test Providers.

### Installation-scoped local storage and retirement

Native AppGateway selects the configured platform backend. Local file-backed providers use the same atomic publication and fail-closed parsing for existing KV and credential maps. These files do not establish hardware-backed secret protection. Exclusive file leases explicitly unlock before descriptor drop because a child process may transiently share the descriptor. macOS reuses hardware inventory observations for up to 30 seconds across activations. Permission checks, grant revocations and OS consent remain independent of this cache.
