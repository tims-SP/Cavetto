# Cavetto Platform Integration Architecture

- **Status:** Proposed architecture RFC; approval and implementation status are tracked separately
- **Scope:** Cross-platform host integration for operating systems, devices, hardware, window systems, browsers, and platform services
- **Related contracts:** [Host-First Platform API & Capability Authorization](./PLATFORM_NATIVE_API_DESIGN.md), [Platform Capability Inventory](./PLATFORM_CAPABILITY_INVENTORY.md), [Runtime Evidence Event Catalog](./RUNTIME_EVIDENCE_EVENT_CATALOG.md)
- **Product boundaries:** DOM-CAP Platform Capabilities; DOM-SCN Scene & Rendering; DOM-DEV Development Runtime

## 1. Problem and decision

Cavetto must be able to add operating-system families, OS releases, device classes, hardware capabilities, window systems, browser hosts, and alternative native API implementations without turning the Runtime into a growing collection of platform/version conditionals.

The architecture must also support permission handling across platforms without introducing a second authorization engine or claiming that operating-system permission behavior is identical everywhere.

**Decision proposal: use a shared Platform Integration Core with typed domain contracts and independently registered platform Providers. Keep Environment observation separate from application Capability invocation, and route all application-facing capability access through the existing Capability Registry and Dynamic Permission Engine.**

The shared core standardizes provider discovery, feature declarations, state and provenance, lifecycle coordination, bounded delivery, and diagnostics. It does not attempt to standardize every domain's native operations or erase host-specific behavior.

### 1.1 Design goals

1. Add a new OS or browser host by composing providers, not by rewriting the Runtime.
2. Add a new OS release by updating the relevant provider's runtime API detection and implementation, not by creating a complete adapter for every OS version.
3. Add a new hardware or service domain without adding its domain-specific fields to unrelated core snapshots.
4. Allow multiple providers for one domain and partial implementations of a domain.
5. Preserve support, availability, authorization, observation, and deployment readiness as distinct facts.
6. Ensure application access remains default-deny and auditable through the existing Capability Registry.
7. Preserve native API semantics, errors, permissions, threading, resource ownership, and lifecycle.
8. Make provider behavior testable without fabricating production hardware or bypassing OS security.

### 1.2 Non-goals

- A lowest-common-denominator API that makes all operating systems behave identically.
- One universal PlatformManager containing every window, camera, sensor, media, storage, and network operation.
- A provider plug-in marketplace, arbitrary runtime native-code loading, or third-party native extensions.
- A second permission database, permission state machine, or authorization prompt engine.
- Treating GPUI layout bounds as device or display geometry.
- Promising that a platform supports a capability merely because its SDK contains a corresponding API.

## 2. Architecture overview

~~~text
                 Operating System / Browser / Hardware
                                  |
                   Native APIs / SDKs / Protocols
                                  |
                    Platform Adapter Composition
                  (platform-specific provider assembly)
                                  |
             +--------------------+--------------------+
             |                    |                    |
        Window Provider      Sensor Provider      Media Provider
        Display Provider     Power Provider       Storage Provider
        Input Provider       Permission Provider Network Provider
             |                    |                    |
             +--------------------+--------------------+
                                  |
                     Platform Integration Services
                +-----------------+------------------+
                |                                    |
         Environment Service                  Capability Boundary
         - snapshots                            - Capability Registry
         - observations                         - Dynamic Permission Engine
         - subscriptions                         - OS Permission Providers
         - bounded event delivery                - resource handles
                |                                    |
                +------------------+-----------------+
                                   |
                         Runtime Consumers
             +---------------------+---------------------+
             |                     |                     |
        GPUI Host Renderer    Cavetto Motion       Application APIs
        Layout / Geometry    Lifecycle updates    Authorized operations
             |
        Dev Runtime / Evidence (diagnostics and correlated observations)
~~~

The diagram shows logical responsibilities, not a requirement to create one Crate for every box. Existing crates remain the implementation owners where their responsibilities already match these boundaries.

UI backend selection is a separate architectural concern from platform/provider selection. A UI Host may reuse toolkit-native window/input/rendering facilities and existing Providers, with one explicit owner per responsibility. UI backend identity, graphics path and actual device/OS availability are distinct from permission authorization. The [UI Backend Architecture](UI_BACKEND_ARCHITECTURE.md) reserves this distinction without adding a second platform abstraction, provider system or current backend.

### 2.1 Four distinct planes

| Plane | Responsibility | Primary owner |
|---|---|---|
| Provider plane | Connect to real OS APIs, SDKs, protocols and hardware; discover runtime support | Platform adapters and domain Providers |
| Environment plane | Publish read-only host facts and state changes with provenance, freshness and revisions | Platform Environment Service |
| Capability plane | Authorize and execute application-facing operations and own native resources | Existing Capability Registry, Dynamic Permission Engine and capability backends |
| Evidence plane | Record diagnostics, authorization decisions, lifecycle transitions and correlated observations | Existing Runtime Evidence Collector / Dev Runtime |

These planes may share provider metadata and lifecycle context. They must not share ownership in a way that creates a second source of truth.

## 3. Platform adapters and provider composition

### 3.1 Platform Adapter is a composition root

A platform adapter is the build-target-specific assembly of providers required by that host. It is not a monolithic implementation of every platform service.

Examples:

- Android assembles Android window, display, input, lifecycle, power, permission, media, sensor and hardware providers as they become available.
- Apple hosts may share selected Foundation-level infrastructure while UIKit and AppKit remain distinct where their window, permission, media or lifecycle semantics differ.
- Windows may compose Win32, Windows Runtime and device-specific providers.
- Linux may compose Wayland, X11, desktop portal, PipeWire, V4L2, BlueZ and other host services.
- Web composes browser-host providers and preserves browser security restrictions. It must not claim access to native OS functionality the browser does not expose.

The adapter composition is selected for the target at build/startup. The set of features available from that composition is resolved at runtime.

### 3.2 Provider is a domain implementation, not an OS implementation

A Provider owns one bounded domain or a coherent subdomain. A platform may register many Providers; a domain may have multiple implementations; and a Provider may implement only a subset of the domain contract.

Illustrative composition:

~~~text
Linux Host
  Window / Display
    - Wayland window provider
    - X11 window provider
    - compositor-specific display feature provider
  Media
    - PipeWire capture provider
    - V4L2 camera provider
  Audio
    - PipeWire provider
    - ALSA provider
  Permissions
    - desktop portal provider
    - host policy / capability backend
~~~

The same rule applies to Windows API families, Android SDK and extension APIs, Apple frameworks, and browser APIs. Do not create complete Android14Provider, Android15Provider, or Windows11Provider stacks merely because an API changed.

### 3.3 Provider registration contract

The registry is an in-process typed composition and discovery mechanism. It is not a public plug-in system and does not imply dynamic native-code loading.

Each registered Provider declares:

| Descriptor field | Meaning |
|---|---|
| provider_id | Stable, namespaced identity, e.g. android.window.insets |
| domain_id | Domain contract implemented |
| implementation | Native API, SDK, protocol or library source |
| implemented_features | Exact feature subset implemented |
| target_constraints | OS family, architecture, host/window system and other relevant constraints |
| api_requirements | Minimum or optional API / protocol / extension requirements |
| threading_model | Required callback and execution threads |
| update_model | Snapshot, ordered event, or sample stream |
| resource_model | Whether the Provider owns long-lived native resources |
| diagnostic_identity | Provider version and source information needed for evidence |

Registration metadata is stable for a running host. Runtime resolution is a separate result and may change when hardware, permissions, system services, displays, or lifecycle state changes.

Domain-specific traits remain typed. Do not create a generic stringly typed invoke(provider, method, json) interface as the universal Provider API.

### 3.4 Provider independence and composition

The registry must support:

1. Multiple Providers within one platform and domain.
2. Feature-level partial implementations rather than all-or-nothing domain support.
3. Providers that appear, disappear, or become temporarily unavailable at runtime.
4. Independent failure or refresh of a Provider without invalidating unrelated Providers.
5. Multiple data sources contributing to one domain snapshot when the domain contract defines a valid merge.
6. Source attribution on merged values and explicit diagnostics when sources conflict.

Composition policy belongs to the domain contract. A Provider registry must not use implicit last-writer-wins behavior.

A domain may define one of these explicit policies for a particular fact:

- **Authoritative source:** one API is the authority for that fact; other APIs may provide diagnostics or fallback only under declared conditions.
- **Field composition:** providers contribute disjoint fields to one snapshot.
- **Aggregation:** multiple devices or sources are combined only when the domain defines the aggregation semantics.
- **Unresolved conflict:** preserve both source observations and report a conflict; do not silently choose a value.

Provider priority is not a substitute for source authority. A preferred implementation may be selected only under a domain-defined policy.

## 4. Platform resolution and version evolution

### 4.1 Resolve by actual runtime conditions

Provider selection and feature support may depend on several independent facts:

| Resolution dimension | Examples |
|---|---|
| Build target | OS family, architecture, native vs Web |
| OS / runtime | OS release, API level, browser engine/version |
| API surface | SDK extension, framework API, protocol global/version |
| Host environment | Wayland vs X11, compositor, desktop portal, browser security context |
| Hardware | Device class, available sensor/camera/display feature, driver presence |
| Lifecycle | Active, background, suspended, terminating |
| Authorization | Application grant and current OS/browser authorization |

Do not reduce this to one OS-version number or a single is_supported Boolean.

### 4.2 Compile-time and runtime responsibilities

- Compile-time target selection (cfg, platform-specific build targets and dependencies) prevents unavailable native APIs from entering the wrong binary.
- Runtime feature detection determines whether an API, SDK extension, protocol version, host service or browser feature is actually present.
- Hardware probing determines whether the current host exposes the relevant physical device or resource.
- Permission resolution determines whether the current app can invoke the operation.
- Deployment validation determines whether required entitlements, manifest declarations, signing or browser policies are present.

Version-specific branches belong inside the narrowest Provider that owns the affected external API. The rest of Cavetto consumes the Provider's stable domain contract and its explicit support/availability result.

### 4.3 External API changes

A Provider is responsible for:
- Detecting optional and newly introduced APIs at runtime.
- Selecting a supported implementation path for the current host.
- Preserving behavior differences where old and new APIs are not equivalent.
- Emitting diagnostics for deprecated, unavailable, or behaviorally restricted paths.
- Testing each claimed API path.

Do not keep obsolete internal Cavetto APIs merely because an older Provider once used them. The repository's clean-break rule applies to internal contracts; external OS and library contracts remain boundaries that must be adapted.

### 4.4 Privacy and host fingerprinting

Platform resolution should collect only technical facts required to select and diagnose Providers. Do not collect stable device identifiers, account identifiers, location or other personal information as generic platform metadata. Sensitive facts must stay within the owning capability's authorization and data-minimization boundary.

## 5. Shared state model: support, availability, authorization and observation

These are four separate dimensions. They must not be collapsed into one enum or inferred from one another.

| Dimension | Question | Representative values |
|---|---|---|
| Support | Does this Provider/target implement the feature? | Supported / Unsupported / Unknown |
| Availability | Can it operate in the current host state? | Available / TemporarilyUnavailable / Unavailable / Misconfigured |
| Authorization | Is this application allowed to invoke it, and what does the OS allow? | NotRequested / PromptRequired / Granted / Denied / Restricted / Revoked / Unknown |
| Observation | Have we obtained a value, and is it still fresh? | NeverObserved / Current / Stale / Failed |

These dimensions have different owners:
- Provider resolution reports technical support.
- The host/Provider reports runtime availability and observation.
- The existing Dynamic Permission Engine reports Cavetto application authorization.
- The OS Permission Provider reports native OS/browser authorization facts.
- Packaging/deployment diagnostics report entitlement and manifest readiness.

For example, an API can be Supported while hardware is absent; hardware can be Available while OS authorization is Denied; and authorization can be Granted while no observation has arrived yet.

### 5.1 Do not overclaim absence

- A Provider that has not completed discovery reports Unknown or NeverObserved, not Unsupported.
- An explicit empty result is an observed empty result, not a missing callback.
- A stale snapshot remains stale until a successful update; it must not be silently presented as current.
- Unsupported is used only when the target or concrete host genuinely lacks the feature.
- Permission denial is not hardware absence.
- A transient driver/service failure is not permanent lack of support.

### 5.2 Provenance and freshness

Every published observation includes, as appropriate:

- Provider ID and source API/protocol.
- Host/window/device scope.
- Monotonic observation timestamp and clock domain.
- Environment revision or stream sequence.
- Freshness.
- Relevant API/Provider version metadata.
- Structured error or availability reason.

Do not compare monotonic timestamps from unrelated clock domains without an explicit conversion basis. Sensitive payload values should not be copied into logs or Evidence by default; record metadata and redacted summaries unless the owning contract explicitly permits more.

## 6. Platform Environment Service

The [Shell and Skin proposal](APPLICATION_SHELL_AND_SKIN_ARCHITECTURE.md) consumes environment changes through ordinary application APIs. Platform providers report facts and supported input. The selected home owns the layout and navigation response.

### 6.1 Responsibility

The Environment Service publishes read-only facts needed by trusted Runtime consumers and, where permitted, by applications. It owns:
- Current snapshots and their revisions.
- Subscriptions and change notifications.
- Observation freshness and source provenance.
- Snapshot replacement and domain-defined Provider composition.
- Bounded delivery and lifecycle-aware refresh.

It does not own OS permission grants, application authorization, or long-lived camera/sensor/media resource sessions. Those stay behind the Capability Registry and the relevant resource backend.

### 6.2 Environment domains

The core does not define one universal DeviceInfo structure. Each domain owns its typed data model. Initial domain families may include:

- Window and Display.
- Input, IME and system interaction regions.
- Lifecycle, power and thermal state.
- Locale and platform configuration.
- Media route and audio-session facts.
- Host service and runtime health.

Camera capture, microphone capture, location tracking, Bluetooth sessions and other sensitive or streaming operations are application capabilities, not merely passive Environment fields. A minimal device-presence fact may be observed internally only where it is genuinely available without crossing a permission boundary.

### 6.3 Snapshot and revision rules

- Each domain snapshot has its own revision and freshness.
- A host-wide environment revision may correlate changes across domains, but does not replace domain revisions.
- EnvironmentRevision is independent of SceneRevision, GPUI FrameId, Motion state, and App Generation.
- Consumers can identify which environment revision they read.
- An update is committed atomically at the snapshot boundary for that domain.
- A partial Provider update cannot expose a half-written snapshot.

The Host Renderer and Motion Engine may subscribe directly as trusted Runtime consumers. Application-facing reads go through registered Capability/permission policy and must not become a bypass around that boundary.

## 7. Delivery contracts: snapshot, ordered event and sample stream

Not all platform data has the same delivery semantics. The Runtime must expose three distinct mechanisms.

| Delivery class | Suitable data | Contract |
|---|---|---|
| Latest-state snapshot | Window size, scale, safe area, display mode, current power state | Bounded latest-value delivery; obsolete intermediate states may be coalesced |
| Ordered event | Permission revocation, lifecycle transition, resource connect/disconnect, authorization result | Bounded ordered queue; preserve required order and surface overflow/failure |
| Sample stream | Sensor samples, audio/video frames, continuous tracking | Bounded ring buffer or stream; explicit sampling, backpressure, drop policy and cancellation |

Rules:

1. Do not put high-frequency samples into Scene mutations or an unbounded general task queue.
2. Coalesce only data whose contract is state replacement. Never silently coalesce an ordered event that carries a required transition.
3. Every queue has an explicit capacity and overflow behavior.
4. Stream consumers can cancel; cancellation requests local work to stop but does not guarantee rollback of external side effects.
5. Callback threads publish immutable updates through a bounded handoff. They do not mutate GPUI state or call application framework callbacks directly.
6. Runtime owner-thread processing drains mailbox/queues; wakeups are scheduling hints, not a one-to-one guarantee that each message has a matching event-loop wake.

## 8. Geometry domain contract

Geometry is one Environment domain and the first validation target. It is not the whole Platform Integration API.

### 8.1 Explicit coordinate spaces

At minimum, geometry types distinguish:

- Physical pixels.
- Display logical coordinates.
- Window-frame logical coordinates.
- Window-content logical coordinates.
- Scene-node local coordinates.
- Normalized transition progress (not a spatial coordinate).

Every point, size, rectangle, inset and transform declares its unit and coordinate space. Conversions are explicit and carry the relevant scale/transform context. Do not implicitly mix physical pixels, logical units, and normalized progress.

### 8.2 Distinguish geometry semantics

- **Viewport:** current layout area and its size.
- **Safe area:** edge constraints derived from the platform's relevant system restrictions.
- **Occlusion regions:** actual areas occupied or obscured by a keyboard, hinge, cutout, or other obstacle.
- **Interaction-restricted regions:** areas reserved for OS gestures or system interaction; these are not necessarily visually occluded.
- **IME geometry:** observed keyboard state/area and animation when the platform exposes it.
- **Display/window placement:** display identity, display bounds, rotation, posture and available display features.

Edge Insets may be a convenient projection of edge constraints. They are not a sufficient source model for internal hinge regions, floating keyboards, or arbitrary occlusions.

### 8.3 Consumers and existing geometry features

- Platform Providers supply actual Window/Display facts.
- GPUI Host Renderer consumes them as window/layout constraints.
- FTR-SCN-003 continues to capture actual Scene-node layout bounds in window-logical coordinates.
- cavetto-motion consumes EnvironmentChanged and re-resolves layout targets under its own transition and frame barriers.
- OS-managed window decorations and system transitions remain outside Cavetto's control unless a host API explicitly exposes them.

Do not merge device geometry with Scene layout geometry. They describe different layers of reality.

## 9. Permission architecture and OS authorization

### 9.1 Reuse one application authorization engine

The existing Rust Capability Registry and Dynamic Permission Engine remain the sole authority for Cavetto application-level permission admission. Platform Integration must not create a parallel permission registry, grant database, state machine, or prompt coordinator.

The extension is a set of OS Permission Providers and typed capability-backend integrations that let the existing engine observe and execute host-specific permission operations.

### 9.2 Four facts to keep distinct

| Fact | Owner | Example |
|---|---|---|
| Cavetto application grant | Dynamic Permission Engine | This Application Instance may invoke media.camera |
| Native OS/browser authorization | OS Permission Provider / host API | Android camera permission is denied; macOS TCC is restricted; browser permission is prompt |
| Deployment readiness | Build/package/host diagnostics | Missing entitlement, Android manifest declaration, signing profile, CSP or Permissions Policy |
| Resource availability | Domain resource Provider | Camera device busy, audio route absent, sensor service unavailable |

An application grant never substitutes for OS authorization. A successful OS permission check never creates an application grant.

Static entitlements, manifest declarations, signing requirements, browser security policy and user-granted runtime permission are related but not interchangeable. Some deployment failures cannot be fixed by presenting a runtime permission prompt.

### 9.3 Permission Provider responsibilities

A platform Permission Provider may expose typed operations for:
- Querying an OS permission status when the platform allows it.
- Initiating the native prompt when requestable and appropriate.
- Observing revocation, scope changes or authorization updates.
- Opening the correct system settings page where the platform supports it.
- Reporting limited, one-time, foreground-only, selected-resource or restricted grants.
- Reporting when status cannot be queried without attempting the operation.

Not every platform implements every operation. An inability to query status is Unknown, not Granted. Do not call the OS prompt repeatedly when its rules require a settings round-trip.

### 9.4 Authorization flow

~~~text
Application capability request
          |
          v
Capability Registry lookup + target support
          |
          v
Dynamic Permission Engine evaluates app grant and scope
          |
          +---- app denied / prompt required ----> reject or host-owned async prompt
          |
          v
OS Permission Provider evaluates native authorization
          |
          +---- OS denied / restricted ----------> preserve native result
          |
          +---- OS prompt required --------------> native async prompt
          |
          v
Host resource backend acquires resource
          |
          v
Opaque handle scoped to App Generation + capability scope
          |
          v
Use / observe / cancel / close
~~~

The backend must still handle OS denial or resource failure at acquisition and during use. A cached authorization observation does not guarantee that the next native operation succeeds.

### 9.5 Preserve native permission semantics

Do not force platform differences into the existing application-level PermissionState enum. Keep the Dynamic Permission Engine's current states for Cavetto's grant decision, and separately retain a typed OS authorization observation with platform-specific detail.

OS observations may need to represent:
- Granted, denied, restricted, limited or selected-resource access.
- One-time or foreground-only access.
- Promptable vs permanently denied / settings-only.
- Unknown or unqueryable status.
- Revoked or expired authorization.

These are examples of semantic distinctions, not a mandatory identical enum on all targets. A Provider maps its native API into the closest truthful shared facts and retains native detail where it cannot be represented losslessly.

### 9.6 Revocation and lifecycle

- OS permission changes synchronize with the Dynamic Permission Engine as revocation or scope-change inputs; they do not directly mutate the grant store from an arbitrary callback thread.
- Revoke or restrict access before permitting another sensitive operation.
- Close or suspend associated native resource handles according to the domain contract.
- Resource handles are scoped to their owning App Generation and are released on revocation, cancellation, or generation teardown.
- Prompting is asynchronous and does not block the GPUI owner thread.
- Test Control overrides must be explicit, scoped, and recorded with intervention provenance. They must not claim to change real OS grants or bypass real OS security for production operations.

## 10. Resource ownership and lifecycle

The shared infrastructure standardizes handle identity, ownership, validity, cancellation, callback delivery and release. It does not make every resource lifecycle identical.

A camera session, sensor subscription, audio route, BLE connection, file handle and background transfer retain domain-specific acquire/pause/resume/close semantics.

All long-lived handles declare:
- Owning Runtime Process Instance and App Generation.
- Owning capability and effective authorization scope.
- Provider and native-resource identity (opaque to application code).
- Lifecycle behavior for inactive/background/suspended states.
- Cancellation and terminal error semantics.
- Release behavior on revocation, App Generation teardown and Runtime shutdown.

Reuse the existing AppLifecyclePhase and Capability Gateway resource ownership boundaries. Do not create a second lifecycle bus.

## 11. Diagnostics, Evidence and support claims

Provider diagnostics should identify the failing boundary instead of returning generic Unsupported.

A diagnostic should carry, where applicable:
- Provider ID and domain feature.
- Target and relevant OS/API/protocol version.
- Resolution facts used to choose the implementation.
- Support, availability, authorization and observation status separately.
- Native error code and a safe explanation.
- Resource/session identity when relevant.
- Environment/domain revision and event sequence.
- Test intervention provenance, if the result came from a Fake/Stub/Fault override.

Do not log secrets, raw media, location, personal content or stable hardware identifiers by default. Evidence should retain redacted metadata unless the owning capability contract authorizes more.

A platform support claim requires both:
1. A Provider/API path exists and resolves on that target.
2. Relevant behavior is verified on the claimed runtime/device class.

Compilation alone does not prove device support.

## 12. Testing and compatibility strategy

Test the architecture at its boundaries. Do not attempt every Cartesian combination of OS release, device, hardware, permission and lifecycle state.

### 12.1 Required test layers

1. **Core contract tests:** Provider registration, partial support, status separation, provenance, revisions, merge policy, bounded queue behavior and lifecycle cleanup.
2. **Provider tests:** API detection, version/extension gates, native error mapping, permission mapping and callback behavior.
3. **Host integration tests:** Real OS API execution, permission grant/denial, revocation, device/service absence and lifecycle transitions.
4. **Cross-platform conformance tests:** The same domain invariants are tested against each claimed provider without requiring identical native semantics.
5. **Regression tests:** Every discovered defect has a minimal source-controlled reproduction and preserves first-failure evidence.

Use combinatorial coverage for interactions that can change outcomes. Use real hardware or an accurately configured emulator when the claim depends on hardware. Test-only Fake/Stub/Fault injection belongs to the existing Test Control boundary and must carry provenance; it is not proof that real hardware works.

All repository-owned tests follow [DEBUG_FIRST_TESTING_STANDARD.md](./DEBUG_FIRST_TESTING_STANDARD.md). GUI acceptance uses the real GPUI Host input path and existing Dev Runtime / Evidence infrastructure.

### 12.2 Minimum architecture acceptance gates

- Adding a provider does not require adding fields to unrelated domain contracts.
- Adding an OS release does not require a new whole-platform adapter.
- Adding a platform assembles providers without changing existing domain semantics.
- A domain can register multiple partial providers with deterministic, explicit composition.
- Unsupported, unknown, unavailable, denied, stale and failed are distinguishable.
- Provider callback threads never mutate GPUI or application-owned state directly.
- Snapshot coalescing, ordered event overflow and stream backpressure are explicit and tested.
- OS permission revocation invalidates affected resource access and reaches the existing Dynamic Permission Engine.
- App Generation teardown releases all owned resources.
- Evidence correlates provider/source, environment revision, lifecycle, and authorization decision without leaking sensitive values.

## 13. Mapping to current Cavetto ownership

| Current owner | Responsibility under this architecture |
|---|---|
| crates/cavetto-gpui-*-backend | Platform adapter composition and GPUI-specific Window / Display / Input provider implementations |
| crates/cavetto-capability-gateway | Sole Capability Registry, Dynamic Permission Engine, application authorization and host capability backends |
| Platform Environment Service (implementation placement to be decided after the first vertical slice) | Read-only environment snapshots, provider observations, revisions and bounded subscriptions |
| crates/cavetto-gpui-host-renderer | Consume window environment; preserve actual Scene layout and bounds responsibilities |
| crates/cavetto-motion | Consume environment changes and maintain transition/layout continuity |
| crates/cavetto-dev-runtime and crates/cavetto-evidence-store | Diagnostics, trace correlation and evidence; never a second hardware collection path |

Do not create a new crate solely because a box appears in the architecture diagram. First establish a stable, independently tested contract at the Android vertical slice and one desktop host. Extract a standalone shared crate only when the same core contract is genuinely consumed across multiple targets and the dependency boundary is clear.

The Platform Environment Service placement and exact crate boundaries remain an implementation decision, not a prerequisite for freezing the architecture.

## 14. Incremental validation path

The design is validated through representative vertical slices, not by attempting to implement all domains at once.

1. **Window / Display Environment:** Android WindowMetrics, Insets, IME and foldable window features; prove coordinate, observation, revision, callback-thread and bounded-update contracts.
2. **Second window host:** Linux Wayland or an Apple host; prove that the same Environment contract survives genuinely different native semantics without platform checks leaking into consumers.
3. **Permission path:** Android camera or another permission-gated resource; prove Cavetto grant, OS authorization, deployment readiness, resource availability, revocation and App Generation cleanup remain distinct.
4. **Runtime consumers:** Connect EnvironmentRevision to Host Renderer / Layout and Motion H16; verify resize or posture changes retarget active motion without discontinuity.

These slices are validation targets. They do not imply that other platforms or hardware domains are already implemented or verified.

## 15. Decisions intentionally left open

The following should be decided only when implementation evidence requires them:

- Final Crate placement and whether Environment Service deserves its own Crate.
- Exact Provider registration macro / constructor ergonomics.
- Per-domain Provider merge policy and conflict resolution.
- Public TypeScript API naming and subscription shape.
- Exact exported permission observation schema for each domain.
- Provider restart and recovery policy for each host service.

Do not pre-build a dynamic native plug-in system, generalized workflow engine, or universal fallback framework to resolve these open implementation details.

## 16. Governing principle

**Unify extension mechanics, not native behavior.**

Cavetto should have one coherent way to register, resolve, observe, authorize, diagnose, test and release platform integrations. Each domain and platform Provider remains responsible for truthful native behavior. That separation is what allows the platform surface to grow without making the Runtime core grow in proportion.
