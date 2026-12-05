# In-Program Application Interoperability & Dependency Design

- **Status:** Proposed technical design; implementation not implied
- **Version:** 0.1
- **Product direction:** [Built-in Foundation Applications & Open Application Ecosystem Plan](./BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md)
- **Related contracts:** [Application Data Model](./APPLICATION_DATA_MODEL_DESIGN.md), [Resource Exchange](./APPLICATION_RESOURCE_EXCHANGE_DESIGN.md), [Surface Composition](./APPLICATION_SURFACE_COMPOSITION_DESIGN.md)
- **Scope:** Application identity, package dependencies, Feature discovery, provider invocation, and application-to-application authorization inside one GPUI Runtime Program

## 1. Purpose

Define how independently designed applications hosted by one GPUI Runtime Program discover and use one another's published capabilities.

The ecosystem lets an application:
- publish selected business capabilities without exposing implementation internals;
- declare dependencies on another application's specific Feature;
- invoke a provider-owned operation with typed inputs and results;
- request a provider-owned interactive surface when user participation is required;
- exchange domain entities and resources through explicit contracts;
- preserve the provider's ownership of private state, storage, credentials, and business execution.

This document defines an in-program application ecosystem. It does not define integration between arbitrary applications installed separately in an operating system.

## 2. Non-negotiable runtime boundary

A **GPUI Runtime Program** is the host program that manages the application ecosystem. Multiple logical Applications and Application Instances can be installed and run inside that program.

Application A and Application B are not assumed to be separate OS processes. Their interaction is a Runtime-managed, typed, in-program call.

The common application integration path MUST NOT depend on:
- Windows App Services or COM IPC;
- macOS XPC;
- iOS App Extensions or NSItemProvider as an application-to-application transport;
- Android Binder, Intents, or ContentProvider as the internal broker;
- Linux D-Bus or XDG Desktop Portal as the internal broker;
- browser MessagePort or Worker messaging as a cross-application transport;
- HTTP/RPC merely to imitate cross-process boundaries.

These technologies solve different host or external-process integration problems. They are not the foundation of the GPUI Runtime's internal application ecosystem.

The Host Capability Registry remains responsible for genuine host operations such as filesystem access, network egress, secure storage, devices, and OS integration. An application provider may use those capabilities internally, subject to existing Host-first authorization rules. The fact that A calls B does not itself require a platform-specific transport adapter.

The Runtime may optimize same-process dispatch using direct typed calls, internal queues, or opaque handles. It MUST preserve declared contracts, authorization, ownership, and lifecycle semantics regardless of the internal optimization. It MUST NOT force every call through JSON serialization or an IPC-like envelope.

## 3. Identity and lifecycle entities

Keep product identity, distributable package identity, and runtime identity separate.

| Entity | Meaning | Identity / lifecycle |
|---|---|---|
| GPUI Runtime Program | Host that owns the application ecosystem | One host-program identity and lifecycle |
| Publisher | Software publisher identity | Stable publisher namespace and trust metadata |
| Application | Independently identifiable software product | Stable application_id |
| Package | Installable/distributable unit | package_id, release, and digest |
| Package Release | Immutable published package version | Version, publisher signature, and content digest |
| Package Source | Registry/repository that distributes packages | source_id and trust configuration; not part of application identity |
| Installation | Package installed in the current GPUI Program | Installed release and dependency state |
| Application Instance | One running instance of an Application | Runtime-owned instance identity and lifecycle |
| Feature | A capability explicitly exposed by an Application | Stable feature_id |
| Feature Contract | Versioned public agreement for a Feature | Contract identity and compatibility range |

Recommended public identity fields:

- application_id: stable, namespaced application identity;
- publisher_id: publisher identity;
- package_id: package identity;
- package_release: immutable release/version;
- source_id: trusted package source;
- artifact_digest: integrity identity of the exact package artifact;
- feature_id: public capability identity;
- contract_version: public Feature contract version.

The source is not the application's identity. A publisher may distribute the same Application through more than one trusted source. A download URL is a mutable locator, not a permanent identity.

Platform-native application identifiers are out of scope for this in-program identity model. The package manager installs packages into the GPUI Program's own application environment; it does not invoke an operating system installer to install B as a separate system application.

## 4. Package and dependency model

### 4.1 Dependency target

An Application dependency SHOULD identify the exact provider Application and the Feature it needs.

It MUST NOT be only a display name or an unqualified package name.

~~~yaml
dependencies:
  - application_id: "org.example.photo-studio"
    feature_id: "photo.viewer"
    contract_version: ">=1.2.0 <2.0.0"
    provider_policy: "exact"
    requirement: "required"
    resolution: "on_demand"
~~~

| Field | Purpose |
|---|---|
| application_id | Stable identity of the provider Application |
| feature_id | Specific capability required from that provider |
| contract_version | Compatible Feature contract range |
| provider_policy | Exact provider or explicitly compatible alternative |
| requirement | required, optional, or recommended |
| resolution | install_time, on_launch, or on_demand |

The default provider policy SHOULD be exact. Alternative-provider substitution is a separate explicit policy because equal method names do not guarantee equal data semantics, privacy, side effects, or user experience.

### 4.2 Dependency timing

- **install_time:** inspect and resolve the dependency while installing the consumer package;
- **on_launch:** verify the dependency when the consumer starts;
- **on_demand:** resolve it when the dependent Feature is first used.

The recommended default is on_demand. A Feature used only by a narrow workflow should not force every user to install its provider during the consumer's initial installation.

### 4.3 Package forms

Two local package forms are useful:

- **Application Package:** installs an Application with its identity, private state boundary, Features, and lifecycle.
- **Feature Package:** installs a reusable implementation asset that can be hosted by the Runtime without requiring a full standalone Application product.

A Feature Package does not automatically inherit a full Application's private account state, credentials, database, or live service. If an Operation requires those provider-owned resources, it must execute in the owning Application Instance.

The exact package archive format, dependency lock format, signature format, upgrade policy, and source protocol remain open. They must be decided independently from the Feature invocation contract.

## 5. Dependency resolution

The Runtime-owned Dependency Resolver performs the following steps:

1. Read the consumer's declared dependency.
2. Resolve the provider by application_id, not display name.
3. Check that the required feature_id is exposed.
4. Verify the provider's Feature Contract version.
5. Determine whether the provider Application or an eligible Feature Package is installed.
6. If missing, query configured trusted Package Sources for a compatible release.
7. Produce an installation plan identifying publisher, package, version, source, digest, and dependent Features.
8. Present required installation details and obtain the user's approval where policy requires it.
9. Install the package into the current GPUI Program's application environment.
10. Verify package integrity and publisher identity, register its Features, and resolve the dependency again.

Suggested states:

- installed
- missing
- incompatible
- unsupported
- untrusted_source
- install_pending
- install_failed
- permission_required

Finding a package with a similar name is not dependency resolution. A dependency is satisfied only after identity, Feature presence, contract compatibility, and installation integrity have been verified.

Installation and invocation authorization are separate. Installing B does not grant A permission to call every Feature or access B's private data.

## 6. Feature publication and discovery

An Application publishes only the Features it intentionally exposes. Internal functions, modules, database tables, component state, and credentials remain private unless explicitly represented in a public contract.

A Feature descriptor SHOULD identify:
- Feature ID and contract version;
- provider Application ID;
- published Operations and their input/output contracts;
- published Model contracts and supported query operations;
- available Surface and Component entry points;
- events and subscriptions;
- resource types and access modes;
- required permissions and data scopes;
- declared side effects and cancellation behavior;
- availability and lifecycle constraints.

The Feature Registry stores discovery metadata and contract references. It does not become a copy of provider business data or a second application database.

Feature publication is opt-in. Built-in status does not grant a provider exclusive control over a capability category, and callers are not required to use built-in providers.

## 7. Application API Broker and invocation

The Application API Broker resolves a caller's request to a provider Application Instance and a published Feature Operation.

Responsibilities:
1. identify caller and provider Applications;
2. resolve the Feature and Operation contract;
3. validate input and contract compatibility;
4. authorize the requested operation and data scope;
5. route the invocation to the provider-owned implementation;
6. associate any Surface, Resource, Event subscription, and Task with the invocation;
7. deliver a typed result or structured failure;
8. release invocation-scoped handles and subscriptions at terminal completion.

The Broker is an in-program runtime service. It is not an OS IPC compatibility layer, network server, or public unrestricted object router.

### 7.1 Feature Invocation Session

A FeatureInvocationSession represents one complete provider invocation, including any interaction and asynchronous work.

It associates:
- invocation ID;
- caller Application and caller Instance;
- provider Application and provider Instance;
- Feature and Operation IDs;
- contract version;
- input and output references;
- authorization grant and scope;
- Surface Sessions created for this invocation;
- Resource Handles and leases;
- Task and Event subscriptions;
- cancellation and terminal result.

An invocation may be headless, interactive, or a mixture of both. API calls, UI interaction, progress, and final results are facets of the same invocation rather than unrelated subsystems.

### 7.2 Provider-owned Operation

An Operation is the provider-defined business action. The provider is responsible for its business rules and implementation.

Examples:
- files.save: select a destination if needed, validate naming rules, store the content, perform remote upload/sync, retry according to provider policy, and return a SaveReceipt;
- notes.capture: create a draft, display the note editor, encrypt and persist the note, and return a NoteRef;
- photo.edit: open an editor, apply edits, create a result resource, and return the resulting Photo or Resource reference;
- audio.transcode: process an input resource without requiring a Surface and return a Task result.

The caller supplies declared inputs and handles the declared result. It does not need to reimplement the provider's private credentials, database, encryption, synchronization, network, retry, or storage behavior.

## 8. Application execution context and private state

Each Application owns a logical execution and state boundary inside the GPUI Program.

The boundary includes, as applicable:
- Application identity and Instance identity;
- application-owned business state;
- private persistent storage;
- provider-owned credentials and secret material;
- module and service roots;
- published Feature registrations;
- active Operations, Tasks, and Surface Sessions;
- lifecycle and teardown hooks.

The Runtime MUST NOT treat a shared OS process as permission to share arbitrary application objects. A consumer receives only declared values, references, handles, events, and results.

The exact Hermes VM / Realm arrangement and the strength of isolation against hostile third-party code are not frozen here. In-process logical isolation is not equivalent to an OS process security boundary. The implementation must state its actual trust model and must not promise process-level isolation from same-process execution.

## 9. Authorization boundaries

Application-to-application authorization is distinct from Host Capability authorization.

Application-level grants identify:
- caller Application;
- provider Application;
- Feature and Operation;
- Model or Resource scope;
- read/write or command rights;
- lifetime and revocation policy.

The Dynamic Permission Engine and audit infrastructure may be reused where appropriate, but the Host Capability Registry and Application Feature Registry remain separate registries with different subjects.

If provider B needs filesystem, network, device, or secure-storage access, B requests those host capabilities through the existing Host-first Capability Registry. A's grant to call B does not grant B additional host permissions, and B's host permission does not grant A direct access to B's private state.

Default-deny applies to application calls unless an explicit application policy or user grant permits the operation. Sensitive actions may require a provider-owned confirmation Surface.

## 10. Lifecycle, errors, and concurrency

Invocation and provider lifecycle must define:
- provider unavailable or stopping;
- Application Instance creation, reuse, suspension, and teardown;
- duplicate or concurrent invocations;
- reentrancy and nested provider calls;
- deadline and timeout;
- cancellation propagation;
- provider failure;
- stale invocation, resource, and Surface handles;
- event subscription cleanup;
- idempotency where retry is safe;
- partial completion and external side effects.

Cancellation requests local work to stop; it does not imply rollback of an already completed external side effect.

Application Instance lifecycle is not the same as OS process lifecycle. Multiple Application Instances may be hosted in one process, and a logical Application may expose more than one Surface or Task at a time. The Runtime must not infer one process per Application.

## 11. Explicit non-goals

- No operating-system cross-process IPC layer for internal Application A-to-B calls.
- No mandatory JSON/RPC serialization for in-program calls.
- No automatic exposure of internal functions, objects, databases, or UI components.
- No automatic permission grant merely because a package is installed.
- No assumption that every provider must have a visible main window.
- No assumption that every Feature must be a separate Application Package.
- No claim that same-process logical isolation equals protection against arbitrary hostile native code.
- No OS-native app installation or app-identity mapping in this internal package model.

## 12. Acceptance scenarios

The following scenarios define intended behavior, not existing implementation status.

### A. Missing provider Application

A Comic Reader package depends on org.example.photo-studio/photo.viewer. Photo Studio is not installed in the current GPUI Program. The Runtime resolves the trusted package source, presents the package identity and release, installs it into the GPUI application environment after approval, verifies it, and then resolves the Feature contract. It does not ask the operating system to install a separate Photo Studio application.

### B. Provider-owned cloud save

Comic Reader calls files.save with a content Resource. File Manager displays its own destination picker, uses its existing WebDAV account and private credentials, performs upload/retry/synchronization, and returns progress plus a SaveReceipt. Comic Reader does not receive the WebDAV secret or implement WebDAV.

### C. Provider-owned note capture

Video Player passes a typed capture context and an edited Photo reference to Notes. Notes displays its own editor, persists the note using its own storage/encryption policy, and returns a NoteRef.

### D. Headless operation

An application calls an audio conversion Feature. The provider performs the operation without displaying a Surface and returns Task progress and an output reference.

Passing a TypeScript compile check alone is not sufficient. Verification must prove identity and version resolution, authorization, provider ownership, lifecycle cleanup, and declared result semantics.
