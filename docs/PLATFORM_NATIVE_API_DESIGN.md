# Host-First Platform API Design

- **Status:** Accepted architectural principle
- **Authority:** Normative constraint for application-facing platform and host APIs
- **Scope:** TS/JS access to operating-system, device, browser-host and other execution-host capabilities
- **Related architecture:** [Agent-Native GPUI Framework Runtime](./AGENT_GUI_RUNTIME_ARCHITECTURE.md)

## 1. Decision

The runtime exposes the real capabilities of the execution host. Application code chooses which host and platform API it needs. The runtime must not pre-emptively create a universal cross-platform business API by flattening platform differences.

**Principle: Host-First, Platform-Native, Abstraction-on-Demand.**

- Prefer the actual native API, an established platform library, or the browser's own API.
- Use the GPUI host and its bridge to make host capabilities available to TS/JS where a bridge is required.
- Preserve platform-specific API shape, parameters, return values, errors, permissions, lifecycle, threading and behavioral constraints.
- Let application developers choose a platform-specific capability when they need it.
- Add a common wrapper only when a concrete use case proves it useful. Keep that wrapper optional and above the native host surface.

The objective is not to make every platform look alike. It is to let application code use the capabilities that each platform actually provides without hiding differences or restricting access to a lowest common denominator.

## 2. Scope and boundaries

This principle governs application-facing APIs for operating-system, hardware, browser-host and platform services, including areas such as filesystem access, networking, camera, audio, notifications, location, sensors, background execution, application integration and system UI.

It does **not** prohibit all shared contracts in the runtime. In particular, it does not invalidate:

- The framework-neutral Scene and typed Mutation protocol used to connect Svelte, Solid, Vue and React renderers to the GPUI host.
- The GPUI Framework Host Renderer and the UI-level abstractions GPUI needs for windows, layout, focus, input and rendering.
- The minimum Rust/JS bridge transport, typed message envelopes, thread-affinity rules, handle ownership, cancellation and resource-release mechanics.
- Internal Agent Runtime, Test Control, inspection, trace and evidence protocols that serve their own bounded responsibilities.

Those contracts solve specific runtime integration problems. They are not permission to create a generic application-facing API for every platform service.

GPUI's UI-level platform abstraction must not be interpreted as a requirement to normalize unrelated operating-system and device services.

## 3. Host API model

The execution host remains the source of truth for a capability.

~~~text
TS/JS application
    |
    +-- Native target
    |      |
    |      +-- Explicit platform host binding
    |              |
    |              +-- Rust / native bridge
    |                      |
    |                      +-- OS API or established native library
    |
    +-- Web target
           |
           +-- Browser Web API and browser-host capabilities
~~~

The exact binding route depends on the target. Native targets may expose platform-specific host bindings through Rust, JSI or the required native glue. A browser target may use browser APIs directly, or a browser-host binding where the runtime needs to mediate access.

Do not assume every target must use the same JS import path or bridge implementation. Do not route a browser capability through a fake native equivalent merely to make the call sites look identical.

API names and module paths are deliberately not frozen by this principle. Define them against the actual host APIs and implementation boundary when a concrete capability is designed.

## 4. Preserve platform semantics

A platform-specific difference is part of the API contract, not noise to be erased.

Keep differences visible when platforms vary in:

- Available operations, supported formats, hardware features or target restrictions.
- Function signatures, parameters, units, result types and error conditions.
- Permission model, authorization scope, user prompt and revocation behavior.
- Foreground/background behavior, process lifetime, callbacks and resource ownership.
- Thread affinity, scheduling, cancellation and completion semantics.
- System integration and browser security policy.

Do not silently emulate an unavailable capability, convert a platform-specific failure into a success-shaped fallback, or claim equivalent support when behavior is materially different.

Unsupported behavior must be explicit. The caller should be able to determine which host API it selected and what that API guarantees on the current target.

## 5. Bridge mechanisms are not business API abstractions

A common bridge mechanism is allowed when it solves a real integration problem. It may standardize only the mechanics that need to be shared, for example:

- Crossing the JS/Rust/native boundary.
- Encoding and validating typed messages.
- Scheduling work on the required owner thread.
- Managing opaque handles and resource lifetime.
- Cancellation, callback delivery and release.
- Common diagnostic correlation and security enforcement.

A shared transport envelope does not require platform APIs to share the same business operation, signature or semantics. A common cancellation primitive does not make platform tasks behave identically. A shared permission audit record does not make native permission prompts or authorization states interchangeable.

Keep platform-specific implementation and behavior behind the bridge without forcing unrelated platforms to implement an artificial common provider interface.

## 6. Optional adapters and shared APIs

A cross-platform adapter may be introduced when a concrete application need justifies it. It belongs in an independent, optional layer above the host APIs.

An adapter must:

1. State the use case and the behavior it can genuinely make consistent.
2. Preserve access to the underlying native APIs rather than making the adapter the only path.
3. Expose unsupported operations and platform-specific differences instead of silently discarding them.
4. Remain optional, independently evolvable and replaceable.
5. Avoid becoming a mandatory dependency of the base runtime.

A shared API is justified only when the relevant host implementations have sufficiently equivalent semantics, or when the adapter explicitly documents the narrower behavior it chooses to support. A common name or similar-looking function signature is not evidence of semantic equivalence.

Applications may use their own wrappers, third-party packages or project-specific adapters. The base runtime does not need to own or standardize every such abstraction.

## 7. Avoid premature capability frameworks

Do not create a universal Capability API, Provider Registry, capability inheritance tree or cross-platform service facade merely to catalogue or normalize platform features.

Do not introduce generic permission, lifecycle, resource, task or event services solely because multiple platforms have concepts with similar names. First identify the actual shared mechanism that must be implemented.

Small internal metadata or diagnostics are acceptable when needed to report facts such as target availability, implementation provenance or an explicit unsupported state. Such metadata is not a substitute for the platform API and must not become a public business contract.

Permission checks and security governance may share narrowly scoped enforcement, auditing or policy infrastructure where necessary. They must preserve native authorization flows, scopes, platform-specific states and user-facing behavior.

### 7.1 Existing Runtime Provider mechanisms are not prohibited

This decision does not remove or prohibit the following bounded mechanisms already defined in the Development Runtime:

- Module registration and DebugStateProvider / Debug Provider for explicit application-state inspection.
- Framework Inspection Adapters for framework-owned reactive/component state.
- Test Control dependency ports and registered providers for Stub, Fake, Spy and Fault Injection.
- Optional Route Provider for read-only route observation and declared test-entry behavior.

These are opt-in inspection and test-control extension points with their own bounded contracts. They are not a universal provider interface for operating-system or hardware services. Preserve their existing semantics and ownership.

Likewise, a target-support matrix used by documentation, build verification or diagnostics is evidence metadata, not a runtime Capability Registry.

### 7.2 Permission boundary

A narrow internal authorization layer may enforce GPUI-specific application policy, URL scopes, target/session ownership, audit and request admission. It must not replace or imitate OS/browser authorization.

The native host remains responsible for prompting, grant scope, one-time/limited access, revocation and platform-specific permission states. A Gateway or runtime policy grant does not imply that the OS has granted access.

### 7.3 Lifecycle and background work boundary

Runtime Process Instance, App Generation and Development Session lifecycle are internal Runtime concepts. They do not define a universal OS application lifecycle.

Do not infer that a task can continue in the background because the Runtime has a task queue, session or persistent evidence store. Background execution, scheduled work, push-triggered work and OS-managed transfers require their actual host APIs and target-specific constraints.

### 7.4 Resource and cancellation boundary

The bridge may share opaque-handle ownership, callback routing, cancellation signaling and release mechanics when they are necessary to cross JS/Rust/native boundaries.

The resource itself keeps host semantics. A camera capture session, audio stream, file handle, HTTP response body, BLE connection and OS background transfer must not be forced into one common resource lifecycle.

Cancellation requests local work to stop; it does not guarantee rollback of external side effects. Terminal states and late callbacks must be defined by each host integration.

### 7.5 Network Gateway exception

HTTP/HTTPS application egress has an explicitly chosen security boundary: application TS/JS requests pass through the GPUI Network Gateway. Native uses a Rust reqwest Client; Web uses browser Fetch without bypassing browser security. This is a narrow, security-driven transport boundary, not a precedent for introducing a generic facade for all platform services. Its normative design is [Network Gateway Design](./NETWORK_GATEWAY_DESIGN.md).


## 8. Implementation and review requirements

Before introducing an application-facing platform API or abstraction, answer:

1. **Host source:** Which actual OS, browser or established library API provides this capability?
2. **Target scope:** Which targets expose it, and which do not?
3. **Semantic fidelity:** Which differences in parameters, results, errors, permissions and lifecycle must remain visible?
4. **Bridge necessity:** What must cross the JS/Rust/native boundary, and what can use the host API directly?
5. **Abstraction value:** What concrete use case requires a shared wrapper, and why can it not remain an optional application-level adapter?
6. **Loss check:** Does the proposed abstraction remove a capability, hide a meaningful difference or promise behavior that a host cannot provide?

Reject the abstraction when its main justification is API uniformity, fewer names, fewer branches or a presumed reduction in complexity.

A capability implementation is not complete merely because a common TypeScript signature exists. Its documentation and verification must identify the real host implementation, target support, permission and lifecycle behavior, failure semantics and any unsupported cases.

## 9. Non-goals

This decision does not aim to:

- Provide one universal API for every operating system and browser capability.
- Make native host services behave identically across all six targets.
- Replace platform SDKs or mature platform libraries with new GPUI subsystems.
- Force all providers to implement the same business-level interface.
- Hide platform-specific options from application developers.
- Create a complete capability registry before concrete requirements exist.

**Default rule:** expose the host capability first; introduce an abstraction only after a real use case demonstrates its value.
