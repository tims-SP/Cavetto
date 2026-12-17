# Platform Capability Investigation Inventory

- **Status:** Accepted capability inventory for unified Capability Registry integration
- **Authority:** Scope/navigation aid for host capability implementations behind the Rust Capability Registry
- **Provider architecture:** [Cavetto Platform Integration Architecture](./PLATFORM_INTEGRATION_ARCHITECTURE.md)
- **Related decision:** [Host-First Platform API & Capability Authorization Design](./PLATFORM_NATIVE_API_DESIGN.md)

## 1. Purpose and interpretation

This document records platform capability areas integrated into or evaluated for the Cavetto Runtime `Capability Registry` and `Dynamic Permission Framework`.

Under the Linux-first full-stack execution plan, capabilities available on the active host (such as the `Cavetto Network Gateway`, application/file storage, secure credentials, clipboard, notifications, OS/shell integration, and environment/platform health) are registered in the `Capability Registry`, governed by the dynamic permission engine, and backed by genuine Linux host APIs. Capabilities requiring hardware or OS services absent on a target (such as camera, microphone, BLE, NFC, or biometrics on a headless Linux VM) MUST still be modeled cleanly in the registry and explicitly report `unsupported` with factual diagnostics—never mocked as fake successes.

This inventory describes **capability areas and target support**, not the Provider interface or platform composition mechanism. Provider registration, OS/API resolution, domain isolation, Environment observation, permission-provider coordination, and bounded data delivery are governed by [PLATFORM_INTEGRATION_ARCHITECTURE.md](./PLATFORM_INTEGRATION_ARCHITECTURE.md). A target matrix entry is not proof that a concrete Provider or device path is implemented and verified.

## 2. Decision status

| Area | Current decision/status | Boundary |
|---|---|---|
| HTTP/HTTPS networking | **Accepted & registered:** Cavetto Network Gateway; native reqwest, Web Fetch; URL scope, per-redirect authorization, and Capability Permission Engine integration | See [Network Gateway Design](./NETWORK_GATEWAY_DESIGN.md). |
| Runtime evidence persistence | **Design accepted:** project + target-scoped SQLite evidence store, with target-specific persistence behavior | See [Persistent Evidence Store Design](./PERSISTENT_EVIDENCE_STORE_DESIGN.md). Separate from application storage. |
| Application database and business storage | **Core-managed App Sandbox boundary:** Provider-owned business files/DB under App Sandbox `business/` via Host-only `Core::data_dir` / `business_dir`; regenerable data under `cache/` via `Core::app_cache_dir` / `CleanupScope`; existing `storage.app` capability is bounded KV only | Provider owns schema/migration/retention; no generic application database Provider is implied; separate from Runtime evidence and `Cavetto Home`. |
| Filesystem and document access | **Not decided** | Preserve OS sandbox, file picker, bookmark/URI grant, permission and browser File System Access differences |
| Secure storage and credentials | **Not decided** | Keychain, Android Keystore, desktop credential stores and browser storage have different guarantees; no common security claim yet |
| Runtime/OS permissions | **Partially constrained** | Internal policy/audit may be shared where necessary; native prompts, scopes, statuses and revocation remain host-specific |
| Application and OS lifecycle | **Partially constrained** | Runtime Process Instance, App Generation and Development Session are defined; mobile OS lifecycle and background execution are separate |
| Background work and transfers | **Not decided** | Foreground task, OS-scheduled work, push-triggered work and persistent transfer are not interchangeable |
| OS integration and app activation | **Not decided** | Notifications, clipboard, share, deep links, app links, file associations, shortcuts, tray/menu and shell integration |
| Hardware and peripherals | **Not decided** | Camera, microphone, audio routes, sensors, location, Bluetooth, NFC, USB, serial, HID, MIDI, printers and gamepads |
| Media and communication | **Not decided** | Audio session/focus, interruption, background playback, media session, PiP, capture and streaming retain host-specific behavior |
| Accessibility | **Partially covered at UI model level** | Scene semantics and GPUI accessibility metadata do not prove complete VoiceOver, TalkBack, NVDA, Narrator or switch-control support |
| Window, display and system UI | **Partially covered at GPUI UI level** | Advanced safe areas, status/navigation bars, orientation, refresh, HDR, color space, external displays and screen capture need target verification |
| Identity and authentication | **Not decided** | Passkeys, OAuth, native credential managers, biometric confirmation and device identity must follow host security models |
| Personal data providers | **Not decided** | Contacts, calendar, photos, health, documents and media libraries require purpose-specific authorization and data-minimization review |
| Environment and platform health | **Not decided** | Locale, timezone, power, battery, thermal state, memory pressure, storage pressure and process health |
| Distribution and entitlements | **Cross-cutting implementation requirement** | Signing, provisioning, Android manifest/runtime permissions, macOS entitlements/notarization and Web CSP/Permissions Policy are target-specific release constraints |

## 3. Cross-cutting rules for future investigations

### 3.1 Permissions and authorization

Do not equate a shared internal permission/audit mechanism with identical OS permission behavior.

A future design must preserve, where relevant:

- the platform's actual permission states and scope;
- when and how the OS/browser prompts the user;
- one-time, foreground-only, persistent or limited grants;
- denial, restriction, revocation and "ask again" behavior;
- purpose strings, privacy disclosures and entitlements;
- the difference between application authorization and OS authorization.

The runtime may enforce its own application scope before calling the host. That check does not replace OS authorization.

### 3.2 Lifecycle and background execution

The Runtime's process/session identities do not imply a universal background-task contract.

A future design must distinguish:

- a task owned by the current foreground process;
- work allowed to continue while the app is backgrounded;
- OS-scheduled/deferred work;
- push-triggered execution;
- persistent upload/download managed by the OS;
- work interrupted by process death, device restart or browser suspension.

Do not promise continuous execution, exact scheduling or uninterrupted callbacks when the host cannot guarantee them. Persisted task state, cancellation and recovery are application-level decisions unless a specific host API requires a bridge mechanism.

### 3.3 Resource ownership and cancellation

Share only the minimum bridge mechanics needed for cross-boundary handles: ownership, validity, cancellation, callback delivery and release.

Do not assume a camera session, audio stream, file descriptor, browser stream, BLE connection and background transfer have the same lifecycle. The host-specific contract defines acquisition, interruption, suspension, resume, close and terminal errors.

Cancellation means the local operation is asked to stop; it does not imply that an external side effect was rolled back.

### 3.4 Diagnostics and support claims

A target support matrix is evidence documentation, not an application-facing capability registry. It should identify:

- the exact host API/library and version where relevant;
- OS/browser and architecture target;
- tested hardware/device class where relevant;
- build, signing, permission and entitlement requirements;
- verified operations and known unsupported cases;
- evidence date and test environment.

Do not report support from compile-time presence alone.

### 3.5 Provider modularity and platform evolution

- One platform may assemble multiple Providers for different API families or host services; a domain may have multiple Providers or partial implementations.
- OS release differences belong inside the Provider that owns the affected external API. Do not create complete per-release platform adapters.
- New hardware domains receive their own typed domain contracts. Do not add unrelated hardware-specific fields to existing Window, Display, or Environment structures.
- Provider support, current availability, authorization and observation freshness remain separate facts.
- Provider composition and fallback must be explicit and source-attributed. Do not use silent last-writer-wins merging.
- Provider callbacks use bounded handoff and never mutate GPUI or application state from arbitrary OS callback threads.

## 4. Promotion and registration

Every host capability exposed to JS/TS must be registered in the Rust `Capability Registry` and declare:

1. Which real host API or established library implements it on each supported platform.
2. Which platform differences in parameters, errors, permissions, and lifecycle remain visible.
3. Its permission scope schema, default-deny rule, and dynamic prompt/policy behavior.
4. Which targets return `unsupported` honestly (e.g. absent physical hardware on headless VMs).
5. Which concrete automated tests verify both authorized execution and permission denial on each claimed target.

**Default:** expose real host behavior behind the unified Capability Registry and Dynamic Permission Engine; never flatten OS semantics or fabricate unsupported hardware results.
