# Built-in Foundation Applications & Open Application Ecosystem Plan

The broader architecture remains a proposal. The [Rust Reading desk](../product/features/FTR-ECO-001-reading-desk.md) and [SpiderMonkey Foundation applications](../product/features/FTR-ECO-003-article-save.md) implement bounded, first-party workflows. Untrusted third-party distribution and hot-loading require separate execution isolation and explicit filesystem, credential and background-task capabilities.

- **Scope:** First-party built-in applications, reusable application implementations, and application-to-application composition inside the Cavetto Runtime
- **Related architecture:** [Host-first Platform API & Capability Authorization](../specs/capability-and-platform.md), [Agent-Native GPUI Framework Runtime](../specs/dev-runtime-control-plane.md), [Cavetto UI Kit](../ui-kit/README.md)

## Implementation guide

[Foundation workspace](../product/features/FTR-ECO-002-foundation-workspace.md)（[`crates/cavetto-foundation-host`](../../crates/cavetto-foundation-host/README.md)）承载全部上层应用：SolidJS/TSX 经 SpiderMonkey + Scene/Host 渲染，L2/Host crates 提供存储、WebDAV、图片/元数据、电子书解析、视频会话、Feed 与 Home 状态能力。过渡性 Rust/GPUI 桌面宿主与 `apps/desktop/tests` 已删除，上层不再新增 Rust/GPUI 视图。

| Application | Current entry point and behavior | Limit to keep visible |
|---|---|---|
| Feed Reader | [Feed host](../../crates/cavetto-host-feeds/src/lib.rs) + [TSX](../../apps/foundation/feed-reader.tsx) imports RSS, Atom and JSON Feed from the library or public HTTPS and caches reading state | A summary can be shorter than the full article |
| Staging Board | [TSX](../../apps/foundation/staging-board.tsx) + Foundation Host reference board for collected articles | Portable text files do not confer access to local files on another device |
| File Manager | [File host](../../crates/cavetto-host-files/src/lib.rs) + [TSX](../../apps/foundation/file-manager.tsx) handles local exports and conflicts | Remote WebDAV accounts remain optional platform adapters |
| Image Library | [Image host](../../crates/cavetto-host-images/src/lib.rs) + [TSX](../../apps/foundation/images.tsx) organizes library images, edits and exports PNG | Export is create-only and omits original metadata |
| Video Player | [Video host](../../crates/cavetto-host-video/src/lib.rs) + [TSX](../../apps/foundation/video.tsx) validates playlist, playback position and subtitles | [Embedded decoding](../product/features/FTR-ECO-002-foundation-workspace.md#embedded-video) replaces the external player. Hardware decoding and output require platform verification |
| E-book Reader | [Books host](../../crates/cavetto-host-books/src/lib.rs) + [TSX](../../apps/foundation/books.tsx) parses text/Markdown/HTML/EPUB and manages bookmarks/excerpts | Publisher scripts, DRM and fixed layouts are omitted |
| Home | [Home host](../../crates/cavetto-host-home/src/lib.rs) + [TSX](../../apps/foundation/home.tsx) manages layout placements, previous-layout recovery and reset | Add/reorder/resize/hide/remove only over built-in News/Files providers |

> **存储边界（强制）**：表中应用的业务状态统一由 Provider 在 App Sandbox `business/` 持久化，可再生缓存使用 `cache/`，小型设置走 `storage.app`，用户文件留在 `Cavetto Home`，开发证据走独立 `cavetto-evidence-store`。应用 UI、桌面过渡实现和 Web 适配器不得新建平行数据库/缓存接口或把私有业务状态写入用户 Home；详见 [ARCHITECTURE_CLEANUP_PLAN.zh-CN.md](../ARCHITECTURE_CLEANUP_PLAN.zh-CN.md) §4.5。

The [Reading desk example](../product/features/FTR-ECO-001-reading-desk.md) remains a minimal three-app Rust workflow with local RSS and file output. Optional remote services and hardware require their own platform verification.

For the [SpiderMonkey workflow](../product/features/FTR-ECO-003-article-save.md), run `npm run dev` after installing dependencies. The bundled Reader imports local RSS or Atom. Files owns the destination picker, write, cancellation and verified receipt. The [Dev CLI workflow](../../tools/e2e/run-foundation-cli.py) exercises the shared window on a selected target.

## 1. Goal

Build an application ecosystem in which the platform offers both:

1. Open, low-level development capabilities: host APIs, native platform capabilities, and primitives for drawing and constructing interfaces.
2. Complete, first-party built-in applications that users can use directly and developers can selectively reuse or invoke.
3. An open provider model in which third-party applications may expose their own interfaces, services, resources, and workflows to other applications.

The built-in applications are **Platform Built-in Foundation Applications**. They are real products shipped with the platform, not demos, sample-only projects, third-party plugins, or mandatory dependencies.

The intended outcome is that developers can build independently, reuse mature implementations where useful, and connect applications when a concrete workflow benefits from it.

The detailed in-runtime identity, Feature, Operation, Surface, application data-model, resource, invocation, and composition architecture is defined in [Application Ecosystem Architecture](./APPLICATION_ECOSYSTEM_ARCHITECTURE.md). That document is the technical design reference for the boundaries summarized here.

## 2. Non-negotiable principles

### 2.1 Low-level APIs remain open

- Developers retain direct access to the platform's documented development APIs and host capabilities.
- Developers can draw and construct their own interfaces without depending on any built-in application's UI.
- Built-in applications do not replace, hide, or monopolize lower-level APIs.
- Reuse and runtime invocation are optional choices, not mandatory layers in an application architecture.

### 2.2 Built-in applications are complete first-party products

- Each built-in application must provide direct user value and be usable on its own.
- Its reusable interfaces and capabilities are additional ecosystem value, not its only purpose.
- Being built in does not grant an application exclusive access or privileged ownership of a capability.
- A third-party application may offer the same kind of capability. Multiple providers can coexist.

### 2.3 Providers choose what to expose; callers choose what to use

An application may expose only selected surfaces or capabilities, or expose nothing at all. A caller may use a provider's interface, call its service, access a resource, invoke a workflow, or ignore the provider entirely.

No application is required to expose its internals, and no caller is required to depend on a built-in provider.

### 2.4 Preserve platform semantics

The runtime may provide shared registration, authorization, lifecycle, and transport mechanisms. It must not erase meaningful platform differences by forcing unrelated native capabilities into misleading lowest-common-denominator APIs. This follows the Host-first rule in [PLATFORM_NATIVE_API_DESIGN.md](../specs/capability-and-platform.md).

## 3. Progressive development: independently composable paths

These are alternative and combinable development choices, not mandatory sequential stages.

### 3.1 Build independently from primitives

A developer can create an application from the low-level APIs, host capabilities, drawing primitives, and UI components. The resulting application need not use any built-in application.

### 3.2 Reuse existing implementations

A developer can reuse selected implementation assets and incorporate them into their own application:

- Page templates and page-level compositions.
- UI components and interaction patterns.
- Functional modules and business logic.
- Data models, adapters, and resource-handling code.
- Example projects and reference implementations.

Where practical, these should be consumable as editable source or versioned packages that become part of the caller's own application. The caller should be able to adapt, replace, or remove the reused implementation rather than being permanently locked to a black-box provider.

The exact distribution mechanism (source copy, package dependency, generated project asset, or another form) remains a technical design decision. It should be chosen according to updateability, licensing, versioning, dependency size, and maintainability.

### 3.3 Invoke provider-owned runtime capabilities

An application may invoke an interface or capability that remains owned and executed by another logical application inside the same Cavetto Runtime Program. Application A and Application B are not separate operating-system applications or processes in this model. The Runtime resolves the provider and dispatches typed in-process operations through the Application API Broker.

Runtime invocation is different from incorporating reusable implementation:

- **Reusable implementation:** the caller incorporates an editable implementation or package asset into its own application.
- **Provider-owned runtime capability:** the provider retains ownership of the live business operation, private state, data, credentials, backend services, and any exposed UI.
- **Service/model invocation:** the caller uses a provider's operation, model, query, event, or resource contract without adopting its UI.

Provider-owned UI roots are composed by the GPUI Host within the current program. This does not use OS-level cross-application IPC or arbitrary native-view embedding. Platform differences matter only when a provider performs an actual host operation, such as filesystem or network access, through the existing Host Capability Registry.

### 3.4 Combine approaches freely

An application may draw its own primary interface, reuse a page or component implementation from one provider, call a service from another provider, and obtain resources from a third. These choices can coexist in one application and can be changed independently.

## 4. Capability exposure model

The following capability categories describe what an application may choose to expose. They are conceptual categories for planning, not a finalized wire protocol or API naming specification.

| Capability | Meaning | Example |
|---|---|---|
| **Feature** | A versioned business capability boundary containing the public contracts it chooses to expose | Photo viewing, note capture, file storage |
| **Operation / API** | A provider-owned business action with typed inputs, outputs, errors, side effects, and lifecycle | Save content, edit photo, search notes |
| **UI Surface** | A provider-owned interactive experience; not limited to editors | File picker, destination selector, note editor, upload/retry flow |
| **Component** | A smaller stable interactive unit that can be composed into a Surface | Image thumbnail selector, account selector, upload status card |
| **Model** | A semantic data contract for values, entities, relationships, collections, drafts, or context | Note, Photo, Comment, Person, Conversation |
| **Event / Task** | A provider-owned notification or long-running operation state | Photo edited, upload progress, export completed |
| **Resource** | Content access with explicit identity, ownership, permission, and lifetime | Image bytes, audio stream, document content |
| **Workflow** | A composed sequence/graph of provider-owned operations | Import a book, collect and deliver content |

An application may expose any useful subset. A Surface may execute a complete provider-owned workflow and hide private implementation details; it is not merely a view over data that the caller must process itself. A Feature may expose headless APIs without a Surface. Model contracts describe semantic data and are distinct from Resource transport representations.

### 4.1 Multiple providers and selection

- The runtime should be able to discover multiple providers for the same capability category.
- Capability discovery should describe provider identity, supported operations, input/output contracts, version compatibility, target support, and required permissions.
- The caller or user should be able to choose a provider where more than one is available.
- Applications must not silently assume that the built-in provider is the only implementation.

Provider discovery, ranking, conflict resolution, and fallback behavior require later contracts; they are not settled by this plan.

## 5. First-party built-in foundation applications

The proposed official home is a replaceable Cavetto App using the same discovery, launch and composition contracts as third-party Skins. Use first-party panels such as recent files and an RSS list to validate the [Shell and Skin proposal](APPLICATION_SHELL_AND_SKIN_ARCHITECTURE.md).

The following six applications are the currently accepted first group. They are first-party products and reusable capability providers at the same time.

### 5.1 Image Library

**Product responsibility:** Manage image assets and image collections, not merely display individual files.

Core user-facing scope:
- Browse and view images; organize albums, collections, and tags.
- Search and inspect image metadata.
- Edit, transform, export, and manage image assets.
- Select images for use by other applications.

Potential exposed capabilities:
- Image viewing surface and image picker.
- Image editor and image-processing services.
- Image collection, metadata, and resource-reference access.

**Boundary:** The Image Library owns image-oriented organization and workflows. The File Manager owns general file and storage access. The two may cooperate, but the Image Library should not duplicate the storage system or require every image to be physically copied into its own collection. Collections should be logical organization where possible.

### 5.2 File Manager

**Product responsibility:** Provide a user-facing entry point for file access, storage locations, and file operations across local and remote sources.

Core user-facing scope:
- Browse, search, preview, select, save, upload, and download files.
- Copy, move, rename, delete, share, and manage folders where the backing provider supports those operations.
- Connect local storage and supported remote sources such as WebDAV, SFTP, SMB, S3-compatible object storage, and private-cloud services.

Potential exposed capabilities:
- File, folder, and destination pickers.
- File/resource access, upload/download, preview, and storage-provider operations.
- Resource references or streams for other applications.

**Boundary:** Do not pretend every storage backend is a POSIX filesystem. A remote object store may model directories as key prefixes; rename or move may require copy-and-delete; random access, in-place modification, resumable upload, and metadata support vary by provider. Capabilities must be described instead of silently emulated.

### 5.3 Feed Reader

**Product responsibility:** Manage subscription sources and reading flows across feed formats and aggregated articles.

Core user-facing scope:
- RSS, Atom, and JSON Feed source management.
- Content fetching and refresh, article aggregation, reading, saving, and offline access.
- Article list, article detail, and subscription organization.

Potential exposed capabilities:
- Article-reading surface and article-card/body-rendering components.
- Feed/source picker and subscription management.
- Article list/detail access, import/export, and content-fetch services.

**Boundary:** Reading UI should be separable from the RSS/feed data source so developers can reuse the reader with their own article data. RSS content may contain only summaries; full-article extraction is a separate capability. Importing an article and adding a subscription source are different operations.

### 5.4 Video Player

**Product responsibility:** Provide a complete video playback experience for local and remote media.

Core user-facing scope:
- Local and remote playback, queues/playlists, subtitles, playback progress and speed.
- Audio output/device selection and casting or remote playback where supported.

Potential exposed capabilities:
- Player surface and playback-control service.
- Subtitle selection, media information, and playback-session access.
- Device discovery, connection, remote playback, and control workflows.

**Boundary:** Casting is more than a playback button. It includes target discovery, connection, remote playback, and control. File Manager may supply a remote subtitle resource; the player should be able to consume an authorized resource reference or stream instead of requiring a full temporary copy.

### 5.5 Staging Board

**Product responsibility:** Collect, stage, organize, synchronize, and deliver content. It is broader than an operating-system clipboard.

Core user-facing scope:
- Current clipboard contents, clipboard history, staging area, saved items, cross-device synchronization, and delivery history.
- Content types include text, images, files, links, and structured data.
- Support both explicit save and platform-permitted automatic capture.

Potential exposed capabilities:
- Content picker and history access.
- Save, collect, and deliver operations.
- Cross-device content transfer and structured payload access.

**Boundary:**
- Do not turn the Staging Board into a second File Manager. It owns the collection and delivery workflow; the File Manager may provide storage backends.
- Content can be stored independently or represented through resource references and metadata (source, timestamp, ownership, and state).
- Clipboard capture differs across platforms. Background observation must be capability- and permission-aware; identical always-on capture across all six targets is not an acceptance requirement.
- Copy and cut are different. Cut represents a pending move, not permanent duplication. Cross-device move must confirm successful receipt at the destination before deleting the source.

### 5.6 E-book Reader

**Product responsibility:** Manage long-form books and publications with continuous reading state, rather than treating all content as feed articles or generic documents.

Core user-facing scope:
- Library, import, parsing, chapter navigation, reading progress, typography and themes.
- Bookmarks, highlights, annotations, excerpts, search, and optional read-aloud.

Potential exposed capabilities:
- Reading surface, chapter navigation, and reading settings.
- Book import/parsing, reading-progress, bookmark, annotation, and excerpt services.
- Excerpt delivery with source-book, chapter, and location metadata.

**Initial format direction:** EPUB 3, TXT, HTML, and Markdown; FB2 may be considered. PDF belongs to document-reading capability rather than the core e-book model. Comic archives and image sequences are not part of the initial core scope.

**Boundary:** Feed Reader manages subscription streams and articles; E-book Reader manages long-form publications and chapter-based reading; PDF/document reading is a separate responsibility.

## 6. Candidate applications for later evaluation

These are candidates, not approved members of the first group.

### High-value candidates

- **Notes:** Notes and collections, Markdown/rich-text editing, tags, attachments, links between notes, search, import/export, and synchronization. Potential provider capabilities include an editor surface and note save/query services.
- **Audio Player:** Music library, queues, lyrics, podcasts/chapters, playback control, EQ, and audio output. It has domain-specific behavior distinct from video playback, while lower-level media infrastructure may be shared.

### Other candidates

Calendar, contacts, task management, voice recording, scanner, maps, browser, password manager, whiteboard/drawing, email, and document editing may be evaluated later.

Do not promote candidates merely to increase the application count:
- Scanning may initially be a reusable File Manager capability rather than a separate application. Capture, crop, perspective correction, and PDF generation do not require OCR.
- Voice recording can stand alone; transcription is optional and should not be a default requirement.
- Maps require a realistic plan for map data, tiles, geocoding, routing, offline datasets, and operating cost. Open map rendering does not imply free global map services. Keep map-provider choice open rather than making a public tile service a platform dependency.
- Browser, password manager, email, and similarly security-sensitive products need separate scope and risk analysis before selection.

## 7. Application composition and data exchange inside the Runtime

Application integration is an internal capability of one Cavetto Runtime Program. Application A and Application B are logical applications hosted by that program. Their calls use Runtime-managed in-process dispatch and typed contracts. The design does not depend on OS-level cross-application IPC, native app identities, or separate OS application installation.

The detailed normative proposal is in [Application Ecosystem Architecture](./APPLICATION_ECOSYSTEM_ARCHITECTURE.md). This product plan records the important product-level consequences:

- Providers expose selected Features; consumers depend on Feature contracts, not provider internals.
- A provider may expose a complete provider-owned Operation, including UI, private state, accounts, credentials, data access, backend execution, retry, and result handling.
- A Surface may be a picker, destination selector, editor, browser, confirmation flow, task monitor, or another purposeful interaction. It is not limited to a document or media editor.
- Consumers supply declared input and user intent, then receive typed results, EntityRefs, ResourceRefs, TaskRefs, or receipts as appropriate.
- Provider-owned Models remain authoritative in their provider. Model contracts are distinct from internal database schemas and from Resource transport.
- Data exchanged between applications includes primitive values, structured data, domain entities, relationships, collections, documents/media, events, drafts, transactions, context, resources, streams, tasks, and artifacts.
- Large data uses references, projections, cursors, lazy access, bounded streams, backpressure, and cancellation. It is not Base64-encoded into ordinary JSON messages or pushed through Scene mutations.
- The Runtime coordinates discovery, invocation, permission, resource access, Surface composition, lifecycle, and result delivery.
- Host filesystem, network, device, and security operations remain under the existing Host Capability Registry. The Host layer is not the A-to-B application communication channel.

### 7.1 Example workflows

- Comic Reader invokes File Manager's save Operation. File Manager presents its own destination/account UI and owns WebDAV credentials, encryption, upload, retries, and the final SaveReceipt.
- Notes invokes File Manager's pick Operation and receives an authorized ResourceRef without learning the remote storage credentials or private path.
- Video Player invokes Image Library's photo-edit Operation, then routes the edited result to Notes capture. Notes owns its draft, editor, encryption, and persistence.
- Video Player requests a subtitle Model/Resource from File Manager, including an incremental stream when needed.
- File Manager hands a Photo Entity/Resource to Image Library for editing.
- Feed Reader delivers an Article Model to Notes while preserving source metadata.
- E-book Reader delivers an excerpt Model to Staging Board with source book, chapter, and reading location.
- A chat or AI application requests an image picker, file selector, note editor, or storage workflow from a provider.
- A mapping application may expose a Place selector and Route Models to a travel application within the same Runtime Program.

The relationship is bidirectional: each application may both consume and selectively expose Features. This is not limited to a share-sheet action or file transfer.

### 7.2 No platform IPC dependency for internal application calls

Do not introduce Windows App Services, macOS XPC, iOS App Extensions, Android Intents/Binder, Linux D-Bus, browser MessagePort, or other OS cross-application mechanisms as the common transport between applications hosted by the Cavetto Runtime.

Those mechanisms solve a different problem: communication between external OS processes or applications. They are outside this internal ecosystem design. A provider may still use platform-specific Host Capability implementations to access external files, networks, credentials, devices, or services; those host operations remain separate from internal application invocation.

## 8. Resource and cost principles

- Do not make paid online AI models a default dependency of built-in applications.
- A local model is not cost-free: downloads, storage, CPU/GPU, memory, battery, and update costs remain real.
- Keep core product functions usable without optional AI models. OCR, transcription, and semantic enrichment can be separately installable or user-selected enhancements.
- Treat executable modules, model weights, and data resources (maps, dictionaries, offline content, fonts) as different resource types with different licensing, integrity, update, and lifecycle requirements.
- Download large models, language packs, map data, and offline resources only when needed; users should be able to remove optional resources.
- Do not build a commercial platform dependency on public free quotas or undocumented third-party allowances.
- Optional online services must state their cost, data flow, and provider dependency clearly.

## 9. Architecture boundaries and technical contracts

The technical design reference is [Application Ecosystem Architecture](./APPLICATION_ECOSYSTEM_ARCHITECTURE.md). It defines the proposed boundaries and the unresolved contracts without implying implementation.

The follow-up contracts cover:

1. **Application/package identity and trusted sources:** Application, Publisher, Package, Package Source, Package Release, integrity, pinning, upgrade, and removal.
2. **Feature discovery and dependency resolution:** provider discovery, Feature identity, contract compatibility, required/optional dependencies, and on-demand installation into the current Runtime Program.
3. **Feature Contract and provider-owned Operation:** typed inputs/results, APIs, Actions, side effects, errors, progress, cancellation, concurrency, and Invocation Session lifecycle.
4. **Application Data Model:** Model Schema, Entity identity, EntityRef, relationships, projections, collection queries, drafts, transactions, events, and Context.
5. **Surface and Component:** provider-owned interactive workflows, isolated UI roots, composition, focus/input, lifecycle, and result delivery.
6. **Resource/data exchange:** EntityRef versus ResourceRef, ownership, read/copy/transfer/write transaction, streams, bounded buffers, backpressure, and cleanup.
7. **Application authorization:** caller/provider identity, Feature/Operation scope, Model/Entity/Resource scope, user intent, revocation, and audit.
8. **Composition:** Composition Blueprint, typed ports, Model Mapping/Transformation, temporary and saved compositions.
9. **Provider lifecycle:** application instances, operation/task lifecycle, availability, teardown, and recovery.
10. **Task & Event delivery:** provider-owned Task state machine, cancellation acknowledgement, Task lifetime, typed Domain Events, push subscriptions, cursor/replay/resynchronization, and bounded backpressure. See [Application Task & Event Delivery Design](./APPLICATION_TASK_EVENT_DESIGN.md).

These contracts use existing Host-first permission and lifecycle mechanisms where appropriate. They do not turn the Runtime into an OS IPC compatibility layer, nor require every Model to expose generic CRUD.

## 10. Recommended implementation sequence

These phases describe product goals. Check the implementation guide above and the [product catalog](../product/catalog.json) for the current scope.

### Phase A — Freeze the ecosystem model

- Freeze Application/Publisher/Package identity and Feature-level dependency declarations inside the Cavetto Runtime Program.
- Define Feature Contract, Model Contract, provider-owned Operations, and Invocation Sessions.
- Keep application calls in-process; do not add OS IPC or native external-app identity mappings.

### Phase B — Specify the first six applications

- Write a capability inventory for Image Library, File Manager, Feed Reader, Video Player, Staging Board, and E-book Reader.
- Record each application's user-facing responsibility, capability exposure, data ownership, and explicit non-goals.
- Keep Notes and Audio Player in the candidate list until separately approved.

### Phase C — Define implementation reuse

- Decide which assets can be source/package reuse and which require provider-owned runtime execution.
- Validate editability and replacement before optimizing for black-box runtime reuse.
- Do not assume arbitrary provider UI can be embedded uniformly across all targets.

### Phase D — Define application invocation, data models, and resource exchange

- Specify Query/Command/Event/Task and Invocation Session contracts, including Task state transitions, cancellation, Event stream delivery, cursor-based recovery, and bounded push subscriptions.
- Specify EntityRef, ResourceRef, projections, collections, and bounded streams.
- Keep application Feature authorization separate from OS Host Capability permission. A provider's network/filesystem work uses the Host Capability Registry; A-to-B calls do not use OS IPC.

### Phase E — Prove a narrow vertical slice

Use **Feed Reader → Staging Board → File Manager** as the first collaboration workflow. Reading desk implements collection of a referenced article, a confirmed local destination, a save task and a receipt. The remaining acceptance work includes broader reuse and target coverage.
- Request and return a typed resource or structured content payload.
- Reuse a reading UI implementation with a caller-owned data source.
- Invoke a provider-owned picker or surface where the target supports it.
- Validate permission, cancellation, lifecycle, and cross-target capability reporting.

### Phase F — Expand only after evidence

Use the vertical-slice evidence to refine the contracts before expanding the other built-in applications or promoting candidate applications.

## 11. Explicit non-goals for this planning stage

- Do not force every application to depend on built-in applications.
- Do not classify built-in foundation applications as third-party plugins or demo projects.
- Do not require every application to expose its UI or internal services.
- Do not treat copying a UI implementation and invoking a provider-owned runtime UI as the same mechanism.
- Do not treat provider Surfaces as OS-level cross-application native views; they are roots composed by the GPUI Host inside the current program.
- Do not adopt OS-specific cross-process IPC as the internal application integration layer.
- Do not add Notes, Audio Player, or other candidates to the approved first group without a separate decision.
- Keep the local implementations distinct from unverified capability, platform and product goals.

## 12. Current decisions and unresolved items

**Accepted direction**
- First-party built-in foundation applications are complete, directly usable products and optional ecosystem providers.
- Low-level development APIs and drawing capabilities remain open.
- Developers may independently build, reuse editable implementations, invoke provider-owned runtime capabilities, or combine these approaches.
- Applications inside the Cavetto Runtime Program may selectively expose Features, provider-owned Operations, Surfaces/Components, Models, Events, Resources, Tasks, and Workflows.
- Multiple providers may coexist; caller choice is preserved.
- The first accepted application group contains the six applications in Section 5.

**Not yet decided**
- Final names and branding for the Staging Board and any future application portfolio.
- Source distribution, key governance and version negotiation beyond the local Core package format.
- Provider discovery UX, conflict resolution, and default-provider policies.
- Exact runtime UI surface protocol and per-target composition behavior.
- Final typed data/resource exchange schemas and permission granularity.
- Whether and when Notes, Audio Player, or other candidates are promoted.

This plan records product direction and points to the current implementations. The corresponding proposed technical boundaries are documented in [Application Ecosystem Architecture](./APPLICATION_ECOSYSTEM_ARCHITECTURE.md). Each independently implementable capability should be promoted into the product catalog with explicit behavioral scope and acceptance criteria before implementation status is tracked.
