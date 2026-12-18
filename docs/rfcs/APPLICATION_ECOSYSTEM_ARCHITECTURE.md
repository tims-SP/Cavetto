# Application Ecosystem Architecture

The broader architecture remains a proposal. The [Rust Reading desk](../product/features/FTR-ECO-001-reading-desk.md) and [SpiderMonkey Foundation applications](../product/features/FTR-ECO-003-article-save.md) implement bounded, first-party workflows. Untrusted third-party distribution and hot-loading require separate execution isolation and explicit filesystem, credential and background-task capabilities.

- **Scope:** Application identity, feature contracts, provider-owned operations and surfaces, application data models, in-runtime data exchange, and composition inside one Cavetto Runtime Program
- **Product direction:** [Built-in Foundation Applications & Open Application Ecosystem Plan](./BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md)
- **Cross-domain baseline proposal:** [Cavetto Core Architecture](../specs/runtime-and-core.md) and [Core Implementation Plan](../specs/runtime-and-core.md); proposed responsibility alignment, not an implementation claim.
- **Related runtime boundaries:** [Agent-Native GPUI Framework Runtime](../specs/dev-runtime-control-plane.md), [Host-first Platform API](../specs/capability-and-platform.md), [Network Gateway](../specs/capability-and-platform.md), [Framework Host Contract](../specs/scene-and-host.md), [Cavetto UI Kit](../ui-kit/README.md)
- **Task/Event contract:** [Application Task & Event Delivery Design](./APPLICATION_TASK_EVENT_DESIGN.md)

## Current implementation boundary

[Core](../../crates/cavetto-core/README.md) runs trusted Rust applications inside one process. It pins publisher and release identities, resolves declared operation versions, scopes execution and grants to live generations, and coordinates leases, presentation and local save tasks. [Reading desk](../product/features/FTR-ECO-001-reading-desk.md) exercises the three-app local workflow. [Desktop host](../../crates/cavetto-desktop-host/src/main.rs) is an L6 **transitional** production composition root binding six bundled applications to native GPUI views and a user-selected library; going forward, upper-layer UI will ONLY be authored in SolidJS (TSX via SpiderMonkey + Scene/Host), not new direct Rust/GPUI application views. The two Hosts have separate state, input routes and acceptance evidence.

The [SpiderMonkey development Host](../../crates/cavetto-dev-host/src/sm_host.rs) loads the Shell, Reader, Board and Files as four independent JavaScript instances. The [Foundation Host](../../crates/cavetto-foundation-host/src/lib.rs) coordinates native operations, and the [browser adapter](../../platforms/web/cavetto-foundation.js) uses origin-private storage. [Signed Foundation releases](../product/features/FTR-ECO-004-signed-install.md) update those four bundles together on desktop and Web.

The following sections describe the larger design. Desktop currently performs some filesystem, media and network operations in its own Rust modules as part of that transitional slice. Migrating remaining desktop capabilities (such as Images, Video and Books) into SolidJS applications, end-to-end mediation through the capability registry, general provider composition and third-party isolation remain separate work.

## 1. Purpose

Define an application ecosystem inside one Cavetto Runtime Program.

The program hosts multiple logical applications. An application may publish selected business capabilities for other applications in the same program to invoke, compose, or present. A provider can expose not only a callable API or an editor, but also a complete provider-owned interaction: its UI, business rules, private state, credentials, data access, background work, and result handling.

The consumer should describe the user intent and supply the required input. It should not have to reimplement the provider's internal business workflow.

Examples:

- A comic application asks the File Manager to save content. The File Manager presents its own destination selector and handles its local or WebDAV storage, credentials, encryption, upload, retry, and final receipt.
- A note application asks the File Manager to select an attachment. The File Manager owns browsing and storage access; the Notes application receives a bounded entity/resource reference.
- A video application opens a photo-editing surface supplied by the Image Library, then passes the edited result to the Notes application, which owns its editor, encryption, and persistence.
- An AI application composes already-installed provider surfaces and operations into a temporary tool or a saved personal application.

This is an internal application ecosystem. Application A and Application B are not assumed to be separate operating-system applications or processes.

## 2. Non-negotiable system boundary

### 2.1 One Cavetto Runtime Program

The application ecosystem described here exists inside one running Cavetto Runtime Program. GPUI is the current UI Host. Under the [UI backend architecture reservation](../specs/gpui-backend.md), application identity, provider-owned Operations and Surface lifecycle do not derive from the toolkit. Surface composition uses the active Host; mounting a Surface neither transfers the provider's business permissions nor implies mixed-backend composition.

- Application identity, package installation, provider discovery, invocation, data exchange, surface composition, and application lifecycle are managed by the Cavetto Runtime.
- Application-to-application calls use Runtime-managed in-process dispatch and typed contracts.
- The architecture does not depend on Windows App Services, XPC, Android Binder/Intent, Linux D-Bus, browser MessagePort, or other operating-system cross-application IPC as its internal foundation.
- The architecture does not install Application B as a separate OS application. It installs or activates B as an application package within the current Cavetto program.
- The architecture does not require a separate process, operating-system window, or OS-level app handoff to compose a provider surface.

Operating-system APIs remain relevant when an application performs genuine host work, such as file access, networking, credentials, device access, or secure storage. Those calls continue through the existing Host Capability Registry and platform backends. They are not the transport between Application A and Application B.

### 2.2 Applications remain independent logical owners

Being in one program does not mean all applications should share one global application state.

Each application retains explicit ownership of:

- its application identity and package;
- its features and public contracts;
- its business state and private storage;
- its provider-owned operations and tasks;
- its UI roots and surface state;
- its resources and entity models;
- the capabilities it chooses to expose.

A consumer uses only the declared provider contract. It does not import or mutate another application's internal modules, database schema, framework component tree, or private objects.

### 2.3 In-process separation is not OS process isolation

Applications running in one process do not receive the same isolation guarantee as applications running in separate operating-system processes.

The Runtime must enforce logical boundaries through application contexts, restricted host APIs, typed invocation, ownership checks, resource leases, and explicit permissions. It must not claim that ordinary in-process object separation protects against arbitrary malicious native code.

If the threat model later requires strong isolation against hostile third-party executable code, that is a separate sandboxing decision. It must not be smuggled into this design by pretending that an in-process API broker is a process sandbox.

### 2.4 Host capabilities and application features are different systems

Keep these boundaries separate:

- **Host Capability Registry:** operating-system, device, browser-host, filesystem, networking, secure-storage, and other host capabilities.
- **Application / Feature Registry:** business capabilities voluntarily exposed by applications inside the Cavetto program.

The two may reuse lower-level permission evaluation, auditing, resource-lifecycle mechanics, and transport plumbing where appropriate. They must not share one undifferentiated registry or erase the distinction between host operations and application business features.

## 3. Core vocabulary and asset hierarchy

The following terms describe different architectural entities. They must not be collapsed into a generic Plugin or Resource type.

| Concept | Responsibility |
|---|---|
| Runtime Program | The active Cavetto host process and runtime environment that contains the application ecosystem |
| Application | An independently identified software product inside the Runtime Program |
| Publisher | The identity that publishes an application or package |
| Package | A versioned distribution unit installed into the Runtime Program |
| Package Source | A trusted source from which package metadata and package content are obtained |
| Package Release | One immutable versioned package artifact |
| Installation | The Runtime Program's installed state for an application/package |
| Application Instance | A live logical execution instance of an application |
| Feature | A business capability an application chooses to expose |
| Feature Contract | The versioned public contract of a Feature |
| Operation | A named business operation provided by a Feature |
| API | A programmatic entry point for querying or commanding a Feature |
| Action | A discoverable operation intended for a person, Agent, launcher, or workflow |
| Model | A declared semantic data type |
| Entity | A model instance with identity and provider-owned lifecycle |
| Surface | A provider-owned UI root representing an interaction entry or workflow |
| Component | A smaller reusable interactive UI unit that may be composed into a Surface |
| Event | A typed fact that something happened |
| Task | A long-running operation with observable status and cancellation semantics |
| Resource | Content or a data source that may require bounded or deferred access |
| Artifact | A result produced by an operation or workflow |
| Invocation Session | The lifecycle context of one request to a provider-owned operation |
| Composition | A runtime arrangement of multiple provider capabilities, operations, models, and surfaces |
| Workflow | A declared sequence/graph of operations and data dependencies |
| Skill | Knowledge and instructions that help an Agent use capabilities correctly; it is not the capability implementation itself |

### 3.1 Product identity is not package identity

An Application ID identifies the logical software product inside the Cavetto ecosystem. A Package ID identifies a distribution unit. A Package Release identifies one immutable version.

A single application may publish multiple packages or feature packages. The same package source may distribute several applications. Package Source is provenance and location, not the application's identity.

Do not use platform-native application identifiers such as Bundle IDs, Android package names, Windows Package Family Names, or Flatpak IDs as the primary identity model for applications hosted inside the Cavetto program. They are outside this internal application model unless a separate external-system integration explicitly needs them.

### 3.2 Stable identifiers

The logical identity model should include:

- Application ID;
- Publisher ID;
- Package ID and Package Release ID;
- Feature ID;
- Feature Contract Version;
- Model ID and Model Schema Version;
- Operation ID;
- Surface ID and Component ID;
- Entity ID scoped to its owning provider/model;
- Resource ID;
- Task ID;
- Invocation Session ID;
- Composition ID and Instance ID.

Identifiers must remain stable within their defined identity scope. Runtime object addresses, JS object references, GPUI element pointers, and transient handle values are not durable identities.

## 4. Package installation, dependency declaration, and resolution

The current [package format](../../crates/cavetto-core/src/package.rs) carries a manifest and one opaque payload. The Host authenticates the envelope with an independent SHA-256 pin or a detached Ed25519 signature from a key scoped to the expected publisher. It supplies trusted implementation bindings. A [stopped provider migration](../../crates/cavetto-core/src/migration.rs) may stage a bounded replacement for ordinary private business files. The first activation selects compatible code and data together. The local resolver checks exact operation versions and considers only explicitly permitted alternate providers. Required install and launch dependencies block their respective stages. On-demand resolution and permission checks happen separately. The [package tests](../../crates/cavetto-core/tests/packages.rs) cover cycle rejection, failed activation, interrupted updates and revocation. The version ranges and download policy below describe future extensions.

### 4.1 Meaning of installation

Installation means that the Package Manager makes an application package available inside the current Cavetto Runtime Program.

It does not mean installing another native operating-system application.

The Package Manager owns:

- package metadata and release records;
- trusted package sources;
- package integrity and publisher verification;
- dependency resolution;
- package download and local installation;
- upgrade, pinning, rollback policy, and removal;
- registration of installed applications and published features.

A package source must be explicitly trusted. A name or download URL alone does not authenticate a publisher. Package releases should bind publisher identity, release identity, and artifact integrity metadata.

### 4.2 Application dependencies target Features

A consumer should depend on the particular Feature it needs, not on an application's private implementation.

Illustrative manifest:

~~~yaml
dependencies:
  - provider:
      application_id: "org.example.photo-studio"
      feature_id: "photo.viewing"
    contract_version: ">=1.2.0 <2.0.0"
    provider_policy: "exact"
    delivery: "application_package"
    requirement: "required"
    resolution: "on_demand"
~~~

The fields express:

- provider application and feature identity;
- required Feature Contract compatibility range;
- whether the caller requires an exact provider or permits a declared compatible provider;
- the required package/delivery form;
- whether the dependency is required, optional, or recommended;
- when the dependency should be resolved.

The example is conceptual. It is not a frozen manifest schema.

### 4.3 Dependency classes

- **Required:** the dependent operation cannot be used without the provider.
- **Optional:** the application remains usable, but a dependent capability is unavailable.
- **Recommended:** the provider improves the experience but is not required.

### 4.4 Resolution timing

- **Install-time:** check or install required dependencies when the consumer package is installed.
- **Launch-time:** verify dependencies when the application starts.
- **On-demand:** resolve a dependency when the user first invokes the dependent capability.

On-demand resolution should be the default for optional and infrequently used features. Do not inflate the installation of Application A by automatically installing every provider it might possibly use.

### 4.5 Dependency resolution flow

1. Read the consumer's dependency manifest.
2. Resolve the Application ID and Feature ID in the internal registries.
3. Check whether a compatible provider package is installed.
4. Validate Feature Contract compatibility, not merely application version.
5. If missing, query trusted package sources.
6. Produce an installation plan identifying publisher, package, release, source, dependencies, and required permissions.
7. Ask for user approval according to installation policy.
8. Install the package into the current Runtime Program.
9. Verify publisher and artifact integrity.
10. Register the installed application's Features and re-run dependency resolution.
11. Evaluate the requested use separately from installation. For a provider-owned view, check mount admission. For direct calls or data access, check the consumer against the published contract. Prompt only when policy requires consent that has not already been given.

Installing an application does not automatically authorize another application to invoke every one of its Features.

### 4.6 Provider selection

The initial safe default is an exact declared provider. Compatible provider substitution may be supported later only when the consumer explicitly permits it and the replacement declares a compatible contract.

Matching method names or similar UI is not enough to establish semantic compatibility. Model semantics, side effects, persistence, privacy, and failure behavior must also match the declared contract.

## 5. Feature Contract: one capability, multiple public interfaces

A Feature is the public business capability boundary. It may expose any combination of:

- API operations;
- user/Agent Actions;
- one or more Surfaces;
- reusable Components;
- Model Contracts;
- Events;
- Resource access;
- Tasks and Artifacts.

A Feature does not have to provide every category. A headless transformation Feature may expose only API operations and Tasks. A file-storage Feature may expose complete user-facing Operations and Surfaces. A data-provider Feature may expose Models and Queries without exposing an editor.

### 5.1 API interaction categories

- **Query:** reads or searches provider-owned state without requesting a business mutation.
- **Command:** asks the provider to perform a business operation and may have side effects.
- **Event:** reports a typed occurrence or state transition.
- **Task:** represents work that may continue beyond the initial request and exposes status, progress, cancellation, and result.

Do not force every Feature into generic CRUD. A payment provider should expose operations such as create, confirm, and cancel rather than allowing callers to assign a paid flag. A notes provider may expose create, capture, search, update, and open operations with its own validation and persistence rules.

### 5.2 Feature Contract contents

A Feature Contract should describe:

- Feature ID and contract version;
- provider Application ID;
- public Operations and API methods;
- Action declarations and invocation intent;
- Model IDs and Schema versions;
- Surface and Component declarations;
- input and output schemas;
- EntityRef, ResourceRef, TaskRef, and ArtifactRef semantics where used;
- Event schemas, stream identity/ordering, delivery class, retention, and subscription/recovery rules;
- typed errors and recoverability;
- permission scopes and user-confirmation requirements;
- declared side effects and idempotency behavior;
- Task lifecycle, cancellation acknowledgement, Task lifetime, and concurrency semantics;
- lifecycle and availability requirements.

The contract describes public behavior, not the provider's internal database, encryption format, framework internals, or private service graph.

### 5.3 API, Action, Surface, Model, and Operation are not synonyms

- API describes how software invokes a capability.
- Action describes a discoverable user- or Agent-facing intent.
- Surface describes the interface through which a person interacts.
- Model describes the semantic data used or produced.
- Operation is the provider-owned unit of business execution that can connect these elements.

One Operation may be invoked by an API call, exposed as an Action, and use one or more Surfaces. These are different entrances to the same provider-owned behavior, not duplicate implementations.

## 6. Provider-owned Operations and Invocation Sessions

### 6.1 Provider-owned business workflow

A provider may expose a complete operation rather than merely a UI fragment or low-level API.

The provider may retain ownership of:

- validation and business rules;
- private storage and database;
- account sessions and credentials;
- encryption and decryption;
- network configuration and remote drivers;
- retries, synchronization, conflict handling, and queues;
- internal helper operations and UI state;
- result persistence and receipt generation.

The consumer supplies the declared input and user intent. It should not need to learn or reimplement the provider's internal implementation.

Example: the File Manager's save operation can accept content and a filename, present a provider-owned destination picker, apply conflict policy, write locally or upload to WebDAV, retry transient failures, and return a SaveReceipt. The consumer does not receive WebDAV credentials or implement upload logic.

Example: Notes can expose a capture operation with a note editor Surface. The Notes provider owns its private draft, encryption, save, and synchronization. A video application passes permitted context and content references; it does not write into the Notes database.

### 6.2 Operation interaction modes

An Operation may declare one of these interaction modes:

| Mode | Meaning |
|---|---|
| headless | No UI is required |
| surface_required | A provider-owned Surface or Component is required to complete the operation |
| surface_optional | The provider may execute without UI or offer an interactive route |
| host_mediated | The Runtime presents a host-owned confirmation or selection step where policy requires it |

The chosen mode is a property of the Operation, not a global rule for the entire Feature.

### 6.3 Feature Invocation Session

One invocation session coordinates the complete lifecycle of an Operation.

It may associate:

- caller and provider identities;
- Feature and Operation identities;
- validated input and result contracts;
- authorization decisions and user intent;
- created Surface instances;
- EntityRef and ResourceRef grants;
- Task identity and progress subscriptions;
- cancellation and deadlines;
- emitted Events;
- final result or failure receipt.

An Invocation Session is a logical Runtime record. It is not an operating-system IPC session and does not imply a separate process.

### 6.4 Results and receipts

An Operation returns a typed result. Long-running work may initially return a TaskRef and later produce a final result.

A result should state what actually happened, for example:

- a note was created and return a Note EntityRef;
- an image edit produced a new Photo/Resource revision;
- a file save completed and return a SaveReceipt;
- an upload task failed and expose a recoverable failure class.

Do not report success merely because the UI closed or a request was accepted.

### 6.5 Task and Event delivery

A short Operation may return a completed typed result. Work that continues beyond the initial invocation returns a provider-owned TaskRef. The provider owns Task state, cancellation handling, final result, and declared retention/recovery policy; the Runtime provides lifecycle validation, routing, subscriptions, and bounded delivery mechanics.

Task state and Event notifications are not interchangeable. A Task snapshot is authoritative for current work state. Task lifecycle notifications report changes to that Task. Domain Events report application facts such as `file.saved` or `image.edited`. A Task may cause a Domain Event, but neither replaces the other.

The normative lifecycle, cancellation, delivery, cursor, replay, resynchronization, and backpressure contract is defined in [Application Task & Event Delivery Design](./APPLICATION_TASK_EVENT_DESIGN.md).

## 7. Provider-owned Surfaces and Components

### 7.1 Surface means an interactive capability entry, not only an editor

A Surface may be a full editor, but it may also be:

- file, directory, image, audio, or destination picker;
- account or storage-provider selector;
- save, import, export, share, or confirmation flow;
- browser or media viewer;
- note capture/editor;
- task progress, retry, conflict-resolution, or queue view;
- property inspector or detail panel;
- any bounded interactive experience the provider deliberately exposes.

A provider may expose a complete multi-step business workflow through one Surface/Operation. The consumer does not need to orchestrate hidden internal steps.

### 7.2 Surface and Component

- **Surface:** a coherent provider-owned UI root with declared inputs, outputs, events, layout requirements, and lifecycle.
- **Component:** a smaller interactive unit that can be embedded inside another Surface or composition when its contract is stable and meaningful.

Do not publish every private button or internal visual component. Expose stable, semantically meaningful UI units.

Both are provider-owned and may be requested by other applications. They do not require the consumer to import the provider's framework component tree.

### 7.3 Presentation modes

A Surface or Component may declare supported Runtime presentation modes:

- standalone;
- fullscreen;
- modal;
- panel;
- inline;
- floating.

These modes describe composition inside the Cavetto program. They are not promises about arbitrary operating-system window embedding.

### 7.4 Provider and consumer responsibilities

The provider owns its Surface implementation, internal state, validation, business rules, and declared output.

The consumer/composition host controls the surrounding layout and supplies only declared inputs. It may subscribe to public events and receive declared outputs, but it cannot reach into provider-private UI state.

The GPUI Host owns actual rendering, layout, focus, input dispatch, and window lifecycle.

### 7.5 Isolated UI roots

For embedded views, dispatch user input directly to the owning provider. Private handlers can remain private. Direct consumer calls use declared interfaces and independent authorization. A placement can be removed without terminating an unrelated provider Task.

Each provider Surface must have an explicit root and ownership boundary. Do not directly share framework component instances, JavaScript object references, callback closures, or GPUI Element pointers across applications.

The implementation should use Runtime-managed Surface instances and typed communication. The provider's framework adapter and state remain provider-owned. The Host composes the resulting roots through the shared GPUI rendering path.

The [GPUI Host Renderer](../../crates/cavetto-gpui-host-renderer/src/renderer.rs) renders committed Scenes. [Presentation](../../crates/cavetto-core/src/presentation.rs) scopes local node identities and input to mounted roots. Reusable third-party Surface protocols and arbitrary nested composition require additional contracts.

## 8. Application Data Model System

### 8.1 Semantic data models are distinct from transport forms

A data model describes what information means and how it relates to other information. A transport form describes how that information is delivered.

Do not treat all business data as files or ResourceRefs. A Note, Photo, Video, Person, CalendarEvent, Order, Conversation, and Location are different semantic models even if some of their content is backed by files or binary resources.

### 8.2 Model categories

The initial model taxonomy should cover:

| Category | Meaning | Examples |
|---|---|---|
| Primitive | Basic scalar value | string, boolean, integer, number, date/time, duration |
| Value Object | Typed value without independent entity identity | Money, Quantity, Color, Coordinates, Rectangle |
| Domain Entity | Identified business object owned by a provider | Note, Photo, Video, Person, Order, Conversation |
| Document / Media | Structured or binary content with domain meaning | Markdown, spreadsheet, image, audio, video, 3D asset |
| Collection / Query | A potentially large, filterable set of entities | Album, Notebook, Playlist, Comments, Contacts |
| Relationship | A typed relation between entities | contains, attached-to, references, member-of, authored-by |
| Event / Activity | A typed fact or action that occurred | note.updated, file.saved, playback.changed |
| Draft / Edit / Transaction | In-progress state not necessarily committed as a durable entity | NoteDraft, PhotoEditSession, FormState, OrderDraft |
| Context | Task-oriented, bounded set of relevant facts and references | VideoCommentContext, SelectionContext, AgentContext |

This is an extensible taxonomy, not a mandatory universal object hierarchy. A domain should define only the categories it needs.

### 8.3 Model Contract

A Model Contract describes the public semantic schema independently of the provider's internal database representation.

It should define:

- Model ID and schema version;
- identity scope and identity resolution;
- properties and Value Object types;
- relationships and cardinality;
- field constraints and validation;
- optional/deferred properties;
- mutability and provider ownership;
- sensitivity/classification metadata;
- supported projections;
- query, sorting, and pagination capabilities;
- lifecycle and revision behavior;
- related ResourceRefs and Event types.

A public Model Contract must not expose internal SQL tables, encryption layout, private file paths, or implementation-only identifiers.

### 8.4 Provider-owned canonical data

The provider remains authoritative for its domain entities.

The Model Registry stores model definitions and discovery metadata; it does not become a central database containing every application's user data.

Consumers access provider-owned entities through declared APIs, queries, projections, and references. If a consumer needs an independent durable copy, that must be an explicit export, copy, or transformation operation.

### 8.5 Entity identity and EntityRef

An Entity is an identified instance of a Model. Its identity is scoped by the provider and model.

Illustrative reference:

~~~json
{
  "provider": "org.example.notes",
  "model": "org.example.notes.note",
  "id": "note-123",
  "revision": 8
}
~~~

An EntityRef identifies the business object and optionally the revision being referenced. It does not itself grant unrestricted access. The Runtime and provider still validate the caller's authorization.

### 8.6 EntityRef is different from ResourceRef

- EntityRef identifies a semantic business object, such as a Note or Photo.
- ResourceRef identifies content or a data resource, such as image bytes, an audio stream, or a document body.

A Photo Entity may reference an image Resource. A Note Entity may reference a collection of attachment Resources. One entity may reference many resources; one resource may be used by several entities when ownership and permissions allow it.

Do not use one generic handle to erase these distinctions.

### 8.7 Projections: Summary, Detail, Full, and Custom

Large entities must not be loaded in full by default.

Support bounded projections such as:

- **Summary:** fields needed for list rows or cards.
- **Detail:** fields needed for one opened entity.
- **Full:** complete declared data, only when justified and authorized.
- **Custom:** caller-selected fields from the provider's allowed projection set.

Deferred properties should be resolved only when requested. For example, a Notebook query should not load the full content and every attachment of thousands of Notes.

### 8.8 Collection and Query contracts

A Collection is not necessarily an in-memory array. It may be backed by a provider query.

Queries should support, where meaningful:

- filters;
- sorting;
- field projection;
- pagination or cursors;
- count or summary;
- batch EntityRef resolution;
- incremental change subscription.

The provider controls query cost, allowed fields, and authorization. Do not expose arbitrary database queries or unrestricted provider storage.

### 8.9 Relationships

Relationships are typed links between models, not merely nested JSON values. Define relation identity, direction, cardinality, and ownership where relevant.

Examples include Note contains Attachment, Video has Comment, Album contains Photo, and Conversation contains Message.

Avoid recursively loading arbitrary object graphs. Traverse relationships explicitly and lazily.

### 8.10 Events and Activities

An Event reports a typed fact or state change. An Activity may express who performed what action on which object.

Entity state answers what is true now; Events answer what happened. Event payloads should carry entity references and bounded change information rather than duplicate entire entities.

Subscriptions need filters, bounded push delivery, cancellation, and a defined recovery/resynchronization story. Do not promise lossless infinite in-memory event history. Application Domain Event streams and Task lifecycle notifications follow [Application Task & Event Delivery Design](./APPLICATION_TASK_EVENT_DESIGN.md); they are separate from Development Runtime evidence Events.

### 8.11 Drafts, Edit Sessions, and Transactions

An in-progress edit is not automatically a durable Entity.

The provider may expose Draft, EditSession, FormState, or Transaction models. It owns validation, temporary state, commit, abort, revision checks, and conflict behavior.

For example, a new Note can be a NoteDraft before Save. The Notes provider owns the draft and creates a durable Note only after successful submission.

### 8.12 Context models

Context is task-scoped information, not a generic copy of all data.

A Context Bundle may contain:

- task description and user intent;
- selected EntityRefs;
- ResourceRefs with explicit access grants;
- bounded metadata and snapshots;
- source application and provenance;
- current operation state and permitted next actions.

Context should reference large or sensitive data rather than embedding it. The consumer receives only the context fields and resource access that were declared and authorized.

## 9. Model access and data representation

### 9.1 Access operations

The basic access families are:

- Read an entity or declared projection.
- Query a collection.
- Create an entity/draft through a provider operation.
- Update through provider-defined mutation operations.
- Delete through an explicit provider operation.
- Subscribe to events or changes.
- Invoke a domain Command.

Do not require all models to support generic CRUD. Business invariants remain provider-owned.

### 9.2 Runtime representations

Semantic models may be represented or transferred as:

| Representation | Purpose |
|---|---|
| Inline Value | Small bounded scalar or object |
| EntityRef | Identity of provider-owned semantic data |
| Snapshot | Bounded immutable view at a declared revision |
| Collection Cursor | Lazy access to a large query result |
| ResourceRef | Reference to content or a data resource |
| Stream | Incremental or continuous data |
| TaskRef | Reference to long-running work |
| ArtifactRef | Reference to a produced result |

The representation does not redefine the semantic model.

### 9.3 Control plane and data plane

Keep control and payload responsibilities logically separate:

- Control includes identity, operation, authorization, schema, progress, cancellation, and result routing.
- Data includes values, snapshots, content, resource reads/writes, and stream chunks.

This is a logical separation inside the Runtime, not a requirement to build a network protocol or operating-system IPC layer.

Use direct typed in-process calls and Runtime-owned resource references where possible. Introduce serialization only at boundaries that genuinely require it, such as package metadata, persisted definitions, external network APIs, or explicit export/import.

### 9.4 No forced JSON/Base64 transport

- Small control values may use JSON where it improves tooling and debuggability.
- Typed Rust/JS bridge structures may use a suitable typed representation.
- Large binary data must not be converted to Base64 and embedded in JSON messages.
- High-frequency binary data must not be represented as repeated Scene mutations.
- Do not introduce multiple encodings or compression layers without measured need.

The contract defines semantics; implementation chooses an efficient in-process representation.

## 10. Resource ownership and large-data performance

The local [Exchange](../../crates/cavetto-core/src/exchange.rs) stores inline articles or a temporary snapshot prepared by a provider. Readers pull up to 64 KiB per request. A lease is checked on every range and stops working after revocation, release or source replacement. The 16 MiB combined publication budget per owner excludes live media streaming and unbounded transfers. Desktop file references and the video player's own transfer path have separate limits.

### 10.1 Resource identity, handle, and lease

Keep these concepts distinct:

- **Resource ID:** stable logical identity of a resource.
- **Resource Handle:** Runtime-owned access mechanism used by an application instance.
- **Resource Lease:** authorization, access mode, scope, and validity interval for that handle.
- **Resource Owner:** provider/application that controls the resource's lifecycle and semantics.

A handle is not a file path, native pointer, raw file descriptor, or JS object reference.

### 10.2 Ownership and mutation modes

Support explicit access semantics:

- **Read:** access without modifying provider-owned content.
- **Copy:** create an independent resource.
- **Transfer:** transfer ownership when the provider and resource type permit it.
- **Shared Read:** allow multiple bounded readers where safe.
- **Write Transaction:** provider-controlled edit/write followed by explicit commit or abort.

Do not make arbitrary shared mutable memory the default. For document or media editing, define whether the result is a new revision, a new resource, or a write to the original.

### 10.3 Large and continuous data

Large resources should be read or written incrementally. A Stream should define:

- chunk boundaries or maximum read sizes;
- bounded in-flight data;
- producer/consumer backpressure;
- cancellation;
- terminal states and errors;
- close/release;
- concurrent-reader semantics;
- resource lifetime and stale-handle behavior.

A slow consumer must not cause unbounded queue growth.

### 10.4 Performance requirements

- **Lazy loading:** do not fetch properties or content that the caller has not requested.
- **Field projection:** only return required fields.
- **Pagination/cursors:** do not materialize large collections in one response.
- **Batch resolution:** resolve many EntityRefs efficiently when the provider permits it.
- **Bounded caches:** cap retained model snapshots, resource buffers, and decoded content.
- **Backpressure:** bound every producer/consumer queue.
- **Cancellation:** propagate cancellation to the actual provider operation and data source.
- **Range access:** use partial reads when the underlying resource supports them.
- **Copy avoidance:** reuse in-process immutable buffers or provider-owned resources where safe.
- **Quota:** enforce per-application limits for active operations, streams, buffers, and retained resources.
- **Lifecycle cleanup:** release handles, subscriptions, and temporary artifacts when their owning session or instance ends.

Thresholds for inline values, chunk sizes, buffer budgets, cache sizes, and concurrency must be determined through representative measurements. Do not invent a universal byte threshold before the implementation path exists.

### 10.5 UI and frame-time boundary

Large data processing must keep the GPUI UI thread and the application execution owner responsive.

Media decode, image processing, and large transformations should use provider-owned workers/services and bounded delivery. Do not send video frames, decoded audio, or large binary payloads through ordinary Scene Mutation messages. Use the appropriate host rendering/media path and send only the required state/events through the UI contract.

## 11. Provider-owned secrets, private state, and security

### 11.1 Keep private implementation private

A provider may need to keep internal data that the consumer must never receive, such as:

- WebDAV or remote-service credentials;
- encryption keys;
- account tokens and session state;
- private database paths and schema;
- network configuration;
- internal retry queues;
- implementation-specific metadata.

The provider owns these values and exposes only the business operations and results needed by the consumer.

For example, File Manager may use a logged-in WebDAV account internally. A consumer calls files.save with content and intent; it does not receive the WebDAV password, server configuration, or upload queue internals.

### 11.2 Application permissions

Application-to-application permission is separate from Host Capability permission.

The Runtime should validate:

- caller Application ID;
- provider Application ID;
- Feature and Operation;
- Model and Entity scope;
- Resource access mode;
- sensitive fields or projections;
- whether a Surface or user confirmation is required;
- duration and revocation behavior.

Default-deny is the safe baseline. Installing a provider does not grant access. Opening a provider Surface does not bypass authorization. AI-generated compositions do not self-authorize provider access.

### 11.3 Host permission remains in force

When a provider performs network, filesystem, device, or secure-storage work, it must still use the existing Host Capability Registry and Dynamic Permission Engine. Application-level grants do not substitute for host capability grants.

### 11.4 Logical isolation

Application contexts, provider-private state, restricted APIs, typed references, and resource leases provide the intended logical separation. This design does not claim OS-process-level security against arbitrary native code in the same process.

## 12. Composition Runtime and AI-created applications

### 12.1 Composition is a first-class asset

A Composition connects declared provider capabilities, Operations, Models, Surfaces, Events, and data references into a new experience.

The composition host controls the overall layout and connections. Each provider continues to own its internal operation and surface behavior.

### 12.2 Composition Blueprint

A Blueprint should describe:

- referenced Applications, Features, Operations, Models, and contract versions;
- Surface and Component instances;
- layout and presentation modes;
- typed input and output ports;
- data and event connections;
- state bindings explicitly allowed by the contracts;
- resource access requirements;
- user-confirmation and permission requirements;
- task/progress presentation;
- lifecycle and failure/fallback behavior.

A Blueprint is a declarative composition description, not arbitrary generated code and not permission to inspect provider internals.

### 12.3 Model Mapping and transformation

Different providers may expose semantically different models. Similar field names do not prove compatibility.

A connection should be classified as:

- **Compatible:** the declared schemas and semantics are directly compatible.
- **Transformable:** an explicit, versioned transformation converts the source model into the destination model.
- **Incompatible:** no declared safe mapping exists; reject the connection or ask for a user-directed transformation.

A transformation must declare field mapping, omitted fields, lossy behavior, identity preservation, resource copy/reference semantics, and any required confirmation.

### 12.4 AI as a Composition Host

An AI application may discover installed Features and build a Composition Blueprint from user intent.

The AI can select and connect available providers, but the Runtime must validate:

- package and Feature availability;
- contract versions;
- type compatibility;
- permission scope;
- side effects;
- resource ownership;
- operation sequencing and lifecycle.

The AI does not directly call arbitrary internal functions or bypass provider contracts.

### 12.5 Ephemeral and saved compositions

- **Ephemeral Composition:** temporary composition for the current task; it can be closed and cleaned up without becoming a separately installed application.
- **Saved Composition:** a persistent personal tool with a name, layout, dependencies, and reusable configuration.
- **Published Composition:** a later distribution option that packages a declared composition for use by others, subject to package provenance and dependency rules.

A saved composition may become a Mini App or Personal App profile. It does not require a new underlying application runtime.

## 13. Application profiles and personal software

An Application can also declare eligibility for the user-selected shell role. This role can coexist with other profiles and grants no implicit business or native access. See the [Shell and Skin proposal](APPLICATION_SHELL_AND_SKIN_ARCHITECTURE.md) for selection, recovery and widget composition.

Mini App should be a lightweight product/interaction profile of an Application, not a separate technical runtime or a synonym for a plugin.

Possible profiles include:

- Quick Action: short, focused operation;
- Mini App: lightweight but complete interaction;
- Widget: compact persistent display or interaction;
- Composite App: composition of multiple Features;
- Personal App: user-created or user-customized application.

These profiles share the same Application, Feature, Model, Operation, Surface, Resource, and Permission contracts.

Temporary AI compositions may later be saved as personal applications. Users can start from provider capabilities and progressively customize the result rather than rebuilding every component and service.

## 14. Relationship to existing Cavetto Runtime architecture

This design adds application-level contracts; it does not replace existing Runtime responsibilities.

| Existing subsystem | Boundary and relationship |
|---|---|
| Rust + GPUI | Hosts trusted native applications and the JavaScript development path. The current JS engine is [SpiderMonkey](../specs/runtime-and-core.md) (SM7 converged active code and CI; Hermes/HBC evidence is historical and archived) |
| Framework adapters and Shared Scene | Providers retain framework state; separate roots are composed by the Host |
| Cavetto GPUI Host Renderer | Owns actual layout, input, focus, and rendering of composed UI roots |
| UI Kit | Supplies host-owned primitives and design-system components; it is not the provider business UI |
| Host Capability Registry | Owns OS/device/browser-host/network capability admission |
| Dynamic Permission Engine | May provide reusable low-level policy machinery; application Feature authorization remains a distinct domain |
| Network Gateway | Used by providers for actual HTTP/HTTPS egress; not used as A-to-B transport |
| Resource Manager | Application-level entity/resource access and lifecycle; not the Development Runtime evidence artifact store |
| Development Runtime | Debugs and tests the runtime; it is not a production Automation Runtime |
| Persistent Evidence Store | Stores development/test evidence; it is not application business data or the application's Resource Manager |
| Automation Runtime | Executes user production workflows; it remains separate from Scenario replay/Test Control |

### 14.1 Shared Scene is not the data exchange protocol

Scene and Mutation describe UI structure and updates. They must not carry arbitrary business object graphs, large collections, file contents, media frames, or application-to-application payloads.

The UI may display a Model projection or Resource preview, but the data contract and access path remain separate.

### 14.2 Reuse mechanisms without merging responsibilities

Runtime internals may reuse typed bridge queues, scheduling, tracing, cancellation, resource-lifetime helpers, and permission primitives. Reuse does not justify merging Application Feature Registry with Host Capability Registry, production Task management with Development Runtime operations, or application Resources with evidence Artifacts.

## 15. End-to-end scenarios

### 15.1 Video comment photo to Notes

1. Video application receives a user request to open a photo attached to a comment.
2. Video application invokes the Image Library's photo-edit Operation.
3. The provider presents its photo viewer/editor Surface.
4. The provider owns editing state and produces an edited Photo Entity or Resource revision.
5. The composition host routes the declared result to Notes capture.
6. Notes presents its own capture/editor Surface.
7. Notes owns the draft, encryption, validation, save, and synchronization.
8. Notes returns a Note EntityRef and SaveReceipt.
9. The video application may display a reference to the saved note without acquiring private Notes storage access.

### 15.2 Comic Reader saves through File Manager

1. Comic Reader invokes File Manager's save Operation with an authorized content ResourceRef and filename metadata.
2. File Manager presents its destination/account selector if needed.
3. File Manager owns WebDAV account selection, encryption, directory semantics, conflict policy, upload, retry, and task state.
4. File Manager returns a TaskRef and progress events.
5. On completion it returns a SaveReceipt and, where appropriate, a provider-owned EntityRef/ResourceRef.
6. Comic Reader handles only the user-facing result and its own comic workflow.

### 15.3 Notes selects a remote attachment

1. Notes invokes File Manager's pick Operation.
2. File Manager browses local or provider-managed remote locations.
3. The user selects a file.
4. File Manager returns a scoped ResourceRef, not a server credential or raw private path.
5. Notes reads only the permitted content and attaches, references, or imports it according to its own model.

### 15.4 Audio conversion without UI

1. Consumer invokes Audio Transcode Feature with an input ResourceRef and options.
2. Provider creates a Task.
3. Provider reads the input incrementally and uses bounded buffers.
4. Provider emits progress and supports cancellation.
5. Provider returns an output Artifact/ResourceRef.
6. No Surface is required.

### 15.5 AI builds a personal photo workflow

1. AI discovers Photo Picker, Photo Editor, Notes Capture, and File Manager Save Features.
2. AI creates a Composition Blueprint linking their declared ports.
3. Runtime checks package availability, contract compatibility, Model mappings, permissions, resource ownership, and side effects.
4. User approves required operations and data access.
5. Runtime creates provider Surface instances and connects outputs to inputs.
6. User completes the composition.
7. The composition may be discarded or saved as a Personal App.

## 16. Recommended design and validation sequence

The sequence validates the contracts before creating a broad platform ecosystem.

### Phase A — Identity and Feature contracts

- Application, Publisher, Package, Source, Release, Feature, and contract identity.
- Package manifest and dependency declarations.
- Application/Feature discovery and version compatibility.
- Provider selection and installation into the Cavetto Runtime Program.

**Acceptance:** a consumer declares a Feature dependency; the Runtime resolves an installed provider or identifies and installs the required package into the current program. No OS application installation or app-to-app IPC is involved.

### Phase B — Data Model contracts

- Primitive and Value Object types.
- Domain Entity identity and EntityRef.
- Relationships.
- Model Schema and versioning.
- Summary/Detail/Full/Custom projections.
- Collections, queries, and cursors.
- Events, Drafts, Edit Sessions, Transactions, and Context.

**Acceptance:** Notes, Photo, Video, Comment, File, Person, Calendar Event, and Conversation examples can be represented without collapsing them into one Resource type or leaking provider-internal database schemas.

### Phase C — Provider-owned Operations and resources

- Query/Command/Event/Task semantics, including provider-owned Task lifecycle and push-based Event delivery.
- Invocation Session.
- Resource ID/Handle/Lease.
- Ownership, read/copy/transfer/write transaction.
- Streaming, backpressure, cancellation, quota, and release.
- Provider-private state and permission scopes.

**Acceptance:** a provider can complete a business operation while keeping its credentials, private data, retries, and backend implementation hidden from the consumer.

### Phase D — Provider-owned UI and composition

- Surface and Component contracts.
- Surface lifecycle and isolated roots.
- Layout, focus, event, and result contracts.
- Composition Blueprint and model connections.
- Host rendering and UI ownership.

**Acceptance:** a provider-owned picker/editor/save UI can be composed inside another application's workflow without direct component-tree or private-state sharing.

### Phase E — Vertical-slice proof

Start with **Feed Reader → Staging Board → File Manager**, as defined in [Foundation Phase E](BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md#phase-e--prove-a-narrow-vertical-slice). Check the saved bytes, matching receipt, rejection of stale references, conflicts, cancellation and restart. The implementation uses bounded article text and a provider-owned local destination.

The earlier five-party scenario with File Manager, Notes, Image Library, Video Player and a minimal consumer remains a later stress case. Notes is a candidate. The broader scenario would additionally verify the following behaviors.

1. package and Feature dependency resolution;
2. provider-owned save/pick operation;
3. structured Model and EntityRef exchange;
4. large Resource and Stream exchange;
5. provider-owned Surface composition;
6. private account/credential preservation;
7. progress, cancellation, error, and final receipts;
8. lifecycle cleanup and memory bounds.

### Phase F — Composition and personal applications

- Action Registry integration;
- typed Pipeline and Automation IR;
- AI-generated Composition Blueprint;
- ephemeral and saved compositions;
- Personal App/Mini App profiles.

Production Automation must remain distinct from the Development Runtime Scenario Engine.

## 17. Decisions and unresolved items

### 17.1 Direction established by this architecture proposal

- The application ecosystem is internal to one Cavetto Runtime Program.
- Applications A and B are logical applications in the same program, not separate OS applications.
- Application-to-application calls use Runtime-managed in-process dispatch, not OS IPC.
- The provider owns exposed business Operations and may retain private state, credentials, storage, and backend behavior.
- A Surface is any provider-owned interactive experience, not merely an editor.
- Features can expose API, Action, Surface, Component, Model, Event, Resource, and Task contracts as appropriate.
- Semantic data Models are distinct from Resource transport and include entities, relationships, collections, events, drafts, transactions, and context.
- EntityRef and ResourceRef are separate concepts.
- The Runtime must support lazy projections, bounded collections, streams, backpressure, cancellation, and resource quotas.
- Task observation uses a race-free snapshot/cursor/live-stream handshake; it does not rely on polling.
- Task lifecycle notifications, application Domain Events, and Development Runtime evidence Events remain separate contracts.
- AI may compose declared provider capabilities but cannot bypass their contracts or permissions.
- Host OS capabilities remain behind the existing Host Capability Registry.

Use the [product catalog](../product/catalog.json) to distinguish accepted behavior from the additional design directions in this section.

### 17.2 Unresolved technical decisions

- Public distribution schemas and interoperability beyond the local v1 package.
- JS runtime isolation, execution limits and recovery across the [engine migration](../specs/runtime-and-core.md).
- Whether Features can be independently installed, and the package boundary for shared dependencies.
- Exact Invocation Session state machine and concurrency/reentrancy policy.
- Model Schema representation and compatible-version rules.
- Query, cursor, snapshot, and change-subscription semantics.
- Resource implementation, buffering, quotas, and cache budgets.
- Transaction, revision-conflict, and multi-editor semantics.
- Surface/Component wire and lifecycle contracts over the internal Runtime bridge.
- Composition Blueprint schema and validation rules.
- Provider availability, failure recovery, and package upgrade behavior.
- Threat model and required degree of isolation for third-party executable code.

Do not resolve these by adding a generic platform abstraction before a concrete vertical slice requires it.

## 18. Explicit non-goals

- No OS-level cross-application IPC architecture for Application A and B.
- No assumption that Application B is a separate Windows/macOS/Linux/Android/iOS application.
- No dependency on XPC, Binder, D-Bus, App Services, Intents, MessagePort, or system app extensions for internal application calls.
- No forced serialization of in-process calls into JSON/network messages.
- No Base64 encoding of large binary payloads for ordinary internal exchange.
- No generic CRUD requirement for every Model.
- No central database that owns every application's business entities.
- No direct sharing of private framework objects, component trees, JS closures, GPUI element pointers, or raw memory pointers.
- No claim that same-process logical boundaries equal OS process security isolation.
- No forced use of provider UI; headless invocation remains valid.
- No claim that all proposed contracts or runtime components are implemented.

## 19. References within this repository

- [Built-in Foundation Applications & Open Application Ecosystem Plan](./BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md)
- [Host-first Platform API & Capability Authorization](../specs/capability-and-platform.md)
- [Network Gateway](../specs/capability-and-platform.md)
- [Agent-Native GPUI Framework Runtime](../specs/dev-runtime-control-plane.md)
- [Framework Host Contract](../specs/scene-and-host.md)
- [Development Runtime](../specs/dev-runtime-control-plane.md)
- [Persistent Evidence Store](../specs/evidence-replay-and-testing.md)
- [Cavetto UI Kit](../ui-kit/README.md)
