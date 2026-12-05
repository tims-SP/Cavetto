# Provider-Owned Surface & Application Composition Design

- **Status:** Proposed technical design; implementation not implied
- **Version:** 0.1
- **Parent plan:** [Built-in Foundation Applications & Open Application Ecosystem Plan](./BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md)
- **Related contracts:** [Application Interoperability](./APPLICATION_INTEROPERABILITY_DESIGN.md), [Application Data Model](./APPLICATION_DATA_MODEL_DESIGN.md), [Resource Exchange](./APPLICATION_RESOURCE_EXCHANGE_DESIGN.md)
- **Scope:** Provider-owned interactive capabilities, embeddable UI, business-operation orchestration, and composition of multiple Applications inside one GPUI Runtime Program

## 1. Purpose

Define how an Application can publish interactive capabilities that other Applications can request and compose without taking ownership of the provider's UI implementation or private business backend.

A published interface is not limited to an editor. It may be a picker, browser, preview, form, confirmation step, business workflow, status view, progress panel, or a small reusable interactive component.

More importantly, the provider may own the complete business Operation behind that interface. The caller should not need to understand or reimplement the provider's private accounts, credentials, encryption, storage, synchronization, network, retry, or persistence behavior.

## 2. Core concepts

| Concept | Responsibility |
|---|---|
| Feature | Published business capability owned by an Application |
| Operation | Provider-defined action or workflow that performs the business work |
| Surface | A provider-owned interactive UI entry point used during an Operation or independently where declared |
| Embeddable Component | A smaller, independently described interactive UI unit intended for composition |
| Surface Session | One mounted/running instance of a Surface |
| Feature Invocation Session | The complete invocation lifecycle connecting caller, provider, Operation, Surface, resources, tasks, and result |
| Composition Host | Runtime/application that arranges and coordinates multiple provider-owned Surfaces |
| Composition Blueprint | Declarative description of a composed interface and its typed connections |

An Application's ordinary internal UI components are not automatically public Embeddable Components. A provider exposes only stable, meaningful interaction units with a public contract.

A Surface is not a shared component tree, a copied template, or a promise to expose every internal editor widget.

## 3. Provider-owned interactive capability

A provider may publish an Operation whose execution combines:
- input validation;
- one or more provider-owned Surfaces;
- private business logic and state;
- Model reads or writes;
- Resource access;
- Tasks and progress events;
- host capability calls;
- user confirmation;
- a final typed result or receipt.

The provider remains responsible for the business outcome.

### 3.1 Interaction modes

Each Operation declares one of these interaction modes:

| Mode | Meaning | Example |
|---|---|---|
| headless | No Surface is needed | Audio transcode |
| surface_required | User interaction through a provider Surface is required | Choose an encrypted WebDAV destination |
| surface_optional | Provider can execute with saved/default choices or present a Surface | Save to default notebook or choose a notebook |
| host_mediated | Runtime-owned confirmation or input UI is required by policy | Confirm a sensitive action |

The mode is per Operation, not a property that forces every Feature to have a UI.

## 4. Surface categories

The following categories are examples, not separate runtime types:

| Category | Examples |
|---|---|
| Picker / Selector | File, directory, photo, audio, account, notebook, destination, location |
| Browser / Navigator | File browser, album browser, notebook browser, feed browser |
| Viewer / Preview | Photo viewer, video preview, document preview, article reader |
| Editor | Photo editor, note editor, Markdown, spreadsheet, subtitle editor |
| Form / Configuration | Export options, storage connection, conversion options |
| Confirmation / Approval | Save confirmation, overwrite confirmation, payment approval |
| Business Workflow | Note capture, file save, account connection, import, share |
| Status / Task | Upload progress, sync queue, transcode progress, conflict resolution |
| Embeddable Component | Compact preview, destination card, account status, quick-capture panel |

A Surface may have multiple presentation modes: standalone, fullscreen, modal, panel, inline, or floating. The supported set is chosen by the Runtime Host and the declared Surface constraints; no external OS application view embedding is implied.

## 5. Surface Manifest

A published Surface descriptor SHOULD define:

- Surface ID and contract version;
- owning Application and Feature;
- the Operation(s) that can create or use it;
- input ports and accepted Model/Resource references;
- output ports and result references;
- emitted events;
- presentation modes;
- minimum/maximum dimensions and resize behavior;
- layout and composition slots;
- theme policy;
- focus, keyboard, pointer, touch, scrolling, and accessibility semantics supported by the GPUI Host;
- lifecycle: create, mount, update, suspend, resume, unmount, and dispose;
- state ownership and persistence scope;
- Resource and Task bindings;
- required application permissions and Host capabilities;
- failure, cancellation, and provider-unavailable behavior.

The manifest describes the public interaction contract. It does not expose private implementation code or promise that arbitrary internal components are composable.

## 6. Surface ownership and host composition

A provider owns:
- its Surface implementation and internal component state;
- its Application and Feature business logic;
- provider-private Models and storage;
- credentials, secrets, encryption, network configuration, and synchronization;
- provider-side Tasks and business rules;
- its declared outputs and events.

A consumer or Composition Host owns:
- the overall page/window layout;
- which declared Surface instances to request;
- container sizing and placement;
- which declared input references to pass;
- how to connect public output ports to another Operation;
- how the enclosing user workflow proceeds.

The GPUI Host owns actual layout, input dispatch, focus integration, and rendering.

The provider's UI tree and application-owned state MUST NOT be handed to the consumer as mutable objects. Applications MUST NOT directly import another Application's live component instance, JS closure, framework component tree, or GPUI Element pointer.

Each Surface Session has an independent logical UI root and provider ownership. The Host composes the roots through a narrow Surface contract. The exact representation within the existing Shared Scene/Host Renderer architecture remains an implementation design, but it must preserve per-provider root ownership and must not let one Application mutate another's Scene.

## 7. Keep private backend work behind the provider

A provider-owned Surface is not merely a visual picker that returns a path and pushes all subsequent work to the caller.

For example, File Manager may already hold WebDAV accounts, credentials, encryption configuration, remote directory metadata, upload queues, retry policy, and synchronization state.

Its files.save Operation can:
1. accept a caller-provided ResourceRef and filename/metadata;
2. open the File Manager's destination-picker Surface when needed;
3. let the user select one of the File Manager's configured storage accounts and a destination;
4. validate provider-owned account and destination permissions;
5. receive/read the input resource under a bounded lease;
6. encrypt, stage, upload, retry, synchronize, and reconcile conflicts using its own backend;
7. publish bounded progress and status events;
8. return a SaveReceipt and, where meaningful, a resulting EntityRef/ResourceRef.

The consumer does not receive the WebDAV credential, encryption key, remote protocol details, private database, or raw network client. It does not need to implement WebDAV or manage the provider's upload queue.

The same principle applies to:
- Notes encrypting and saving a note through notes.capture;
- Photo Library generating an edited image through photo.edit;
- Feed Reader extracting/importing article content through its own workflow;
- Video Player managing playback state through its own player Operation.

A provider may use the Host Capability Registry internally for genuine host functions. This does not turn Application-to-Application calls into platform IPC.

## 8. Invocation and Surface lifecycle

A Surface may be launched as part of a Feature Invocation Session. The invocation associates:
- caller/provider identity;
- Feature and Operation;
- validated input;
- Surface Session IDs;
- Model and Resource references;
- Task references;
- event subscriptions;
- authorization and user-confirmation state;
- result and terminal status.

Typical Surface lifecycle:

~~~text
request Operation
    |
authorize and validate input
    |
create Surface Session if required
    |
mount provider-owned UI root
    |
user interaction / provider execution
    |
emit declared events and Task progress
    |
commit provider-owned result
    |
deliver typed result to caller
    |
unmount and release invocation-scoped resources
~~~

The Surface may be suspended and resumed only when its provider and the Runtime can preserve the required state. A disposed session cannot be revived by reusing stale handles.

The provider decides whether an intermediate draft survives closing the Surface, whether an Operation can resume, and whether a completed result is persistent.

## 9. Composition of multiple providers

A Composition Host may combine independently owned Surfaces and Operations into one user experience.

Example: a video comments workflow:

1. Video Player exposes the current Video and Comment context.
2. Photo Library exposes a Photo picker/editor Surface.
3. The edited result is delivered as a Photo EntityRef and/or ResourceRef.
4. Notes exposes a notes.capture Operation with its editor Surface.
5. Notes owns the draft, encryption, and final persistence.
6. Notes returns a NoteRef/receipt to the Composition Host.
7. Video Player may display a completion state or retain a link to the created Note.

The Video Application does not implement Photo editing or Notes storage. The Photo provider does not receive Notes credentials. Notes does not need to know how the original video comment was rendered.

A second example is a Note Application requesting File Manager's files.pick Surface. File Manager browses its own local and remote locations and returns an authorized ResourceRef; Notes decides whether to attach the reference or import a copy.

## 10. Composition Blueprint and AI host

An AI Application may act as a Composition Host. It discovers published Features and Surfaces, plans a composition, and asks the Runtime to validate and instantiate it.

The AI MUST NOT directly import provider code or generate arbitrary access to provider-private state. It produces a declarative **Composition Blueprint**.

A Blueprint SHOULD include:
- composition identity and version;
- provider Application / Feature / Operation references;
- Surface instances and presentation constraints;
- layout, hierarchy, and composition slots;
- typed input and output ports;
- data-flow edges between ports;
- Event connections;
- state bindings explicitly allowed by contracts;
- Model and Resource references;
- required dependencies and permissions;
- user-confirmation points;
- lifecycle, cancellation, and error behavior;
- fallback behavior when a provider or Surface is unavailable.

The Runtime validates every provider identity, contract version, port type, mapping, permission, side effect, and lifecycle rule before creating the composition.

AI planning is not authorization. The user or an explicit policy authorizes sensitive operations. The provider still executes its own business Operation.

### 10.1 Temporary and saved compositions

- **Ephemeral Composition:** exists for the current task/session and can be discarded when finished.
- **Saved Composition:** stores its Blueprint, dependencies, and user configuration so it can be opened and edited later.
- **Published Composition:** a later optional packaging path that turns a validated composition into an installable Application or Mini App profile.

A saved composition stores references to provider capabilities; it does not copy provider secrets or private databases into the composition.

## 11. Relationship to Application Profiles and UI Kit

Mini App, Quick Action, Widget, Composite App, and Personal App are Application presentation/deployment profiles, not independent UI runtimes.

The GPUI UI Kit provides reusable native components for an Application's own interface. A public Embeddable Component is a provider-owned interaction contract designed for use by other Applications. An ordinary internal UI Kit Button or TextField does not become public merely because it is a reusable component inside one Application.

The Composition Host can use its own UI Kit components around provider-owned Surface roots. It must not require providers to use the same JS framework or share their internal component tree.

## 12. Explicit non-goals

- No external OS application or native-view embedding contract.
- No assumption that a Surface is only an editor.
- No requirement that every Feature expose UI.
- No requirement that every Operation show a Surface.
- No transfer of provider credentials or private application state to callers.
- No direct cross-Application component-tree, closure, or mutable object sharing.
- No AI-generated arbitrary code as the required composition format.
- No automatic authorization from Surface composition or package installation.

## 13. Acceptance scenarios

1. A File Manager provider exposes a save Operation that includes destination selection, private WebDAV credentials, encryption, upload, retry, progress, and a SaveReceipt. The caller only supplies a ResourceRef and handles the result.
2. A Notes provider exposes a capture Operation with an editor Surface and private persistence/encryption. A Video application passes context and receives a NoteRef.
3. A Notes application requests File Manager's picker Surface and receives a ResourceRef without receiving File Manager credentials or private storage paths.
4. A Photo provider exposes both a headless transform Operation and an interactive editor Surface backed by the same business implementation.
5. An AI Composition Host connects Photo Picker -> Photo Editor -> Notes Capture or File Manager Save using a validated Blueprint.
6. Two providers may use different JS frameworks while the GPUI Host composes their independently owned UI roots.
