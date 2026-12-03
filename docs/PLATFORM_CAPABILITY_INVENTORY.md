# Platform Capability Investigation Inventory

- **Status:** Research inventory; no platform-service API decisions implied
- **Authority:** Scope/navigation aid for future platform-specific investigations
- **Related decision:** [Host-First Platform API Design](./PLATFORM_NATIVE_API_DESIGN.md)

## 1. Purpose and interpretation

This document records platform capability areas previously identified for GPUI Runtime investigation. It is not a runtime subsystem specification, API catalogue, Provider Registry, Capability Registry, feature commitment or requirement to implement every item.

The inventory exists to prevent previous research topics from disappearing while keeping undecided topics undecided.

Each item must be promoted only when a concrete application/runtime requirement exists. Its investigation must identify the real host API/library, supported targets, platform-specific behavior, security and permission requirements, lifecycle, failure modes and verification evidence.

Do not create a generic TypeScript facade or a mandatory common provider interface from this list.

## 2. Decision status

| Area | Current decision/status | Boundary |
|---|---|---|
| HTTP/HTTPS networking | **Architecture accepted:** GPUI Network Gateway; native reqwest, Web Fetch; URL scope and per-redirect authorization | See [Network Gateway Design](./NETWORK_GATEWAY_DESIGN.md). Exact TS API and per-target implementation remain pending |
| Runtime evidence persistence | **Design accepted:** project + target-scoped SQLite evidence store, with target-specific persistence behavior | See [Persistent Evidence Store Design](./PERSISTENT_EVIDENCE_STORE_DESIGN.md). This is not an application database API |
| Application database and business storage | **Not decided** | Application storage remains separate from Runtime evidence. Select database/library based on application needs and target constraints |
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

## 4. Promotion and review

A capability area should receive a dedicated design only when a real requirement or concrete blocker exists. The design should be as small as possible and answer:

1. What application or runtime behavior requires it?
2. Which actual host API or established library implements it?
3. Which platform differences must remain visible?
4. What is the minimum bridge required, if any?
5. What security, privacy, permission and lifecycle behavior applies?
6. What concrete test proves the claimed behavior on each target?

Do not create a product Domain, Feature ID, generic facade or shared provider contract merely to make this inventory look complete.

**Default:** investigate a real capability, expose the real host, and stop when the requirement is met. Do not build a platform-services framework in advance.
