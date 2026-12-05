# Built-in Foundation Applications & Open Application Ecosystem Plan

- **Status:** Product and runtime architecture plan; implementation is not implied
- **Scope:** First-party built-in applications, reusable application implementations, and application-to-application composition inside the GPUI Runtime
- **Related architecture:** [Host-first Platform API & Capability Authorization](./PLATFORM_NATIVE_API_DESIGN.md), [Agent-Native GPUI Framework Runtime](./AGENT_GUI_RUNTIME_ARCHITECTURE.md), [GPUI UI Kit](./ui-kit/README.md)

## 1. Goal

Build an application ecosystem in which the platform offers both:

1. Open, low-level development capabilities: host APIs, native platform capabilities, and primitives for drawing and constructing interfaces.
2. Complete, first-party built-in applications that users can use directly and developers can selectively reuse or invoke.
3. An open provider model in which third-party applications may expose their own interfaces, services, resources, and workflows to other applications.

The built-in applications are **Platform Built-in Foundation Applications**. They are real products shipped with the platform, not demos, sample-only projects, third-party plugins, or mandatory dependencies.

The intended outcome is that developers can build independently, reuse mature implementations where useful, and connect applications when a concrete workflow benefits from it.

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

The runtime may provide shared registration, authorization, lifecycle, and transport mechanisms. It must not erase meaningful platform differences by forcing unrelated native capabilities into misleading lowest-common-denominator APIs. This follows the Host-first rule in [PLATFORM_NATIVE_API_DESIGN.md](./PLATFORM_NATIVE_API_DESIGN.md).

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

An application may invoke an interface or capability that remains owned and executed by another running application. This is useful when the caller needs the provider's live behavior rather than a copy of its implementation.

Runtime invocation is different from importing a template or component:

- **Reusable implementation:** the caller incorporates an editable implementation into its own application.
- **Provider-owned runtime surface:** the provider owns the live interface and behavior; the caller requests and hosts it through an explicit contract.
- **Service/resource invocation:** the caller uses the provider's business capability or data without adopting its UI.

The runtime must not assume that arbitrary native views from one process can be embedded identically on all six targets. A provider-owned UI surface needs an explicit host/runtime composition contract, with target-specific support reported honestly.

### 3.4 Combine approaches freely

An application may draw its own primary interface, reuse a page or component implementation from one provider, call a service from another provider, and obtain resources from a third. These choices can coexist in one application and can be changed independently.

## 4. Capability exposure model

The following capability categories describe what an application may choose to expose. They are conceptual categories for planning, not a finalized wire protocol or API naming specification.

| Capability | Meaning | Example |
|---|---|---|
| **UI Surface** | A provider-owned interface that another application can request or host through a runtime contract | Image picker, article reader, subtitle selector |
| **Service** | A callable business operation without requiring the provider's UI | Image conversion, feed refresh, media metadata lookup |
| **Resource** | Data or resource access under an explicit ownership and authorization contract | Photo collection, article, book, file stream |
| **Workflow** | A composed operation with inputs, progress, results, and possible user interaction | Import a book, collect and deliver content |
| **Background Capability** | A provider-owned task or subscription that continues under runtime lifecycle policy | Feed refresh, synchronization, media indexing |

An application may expose one or several categories. A UI surface does not have to expose its underlying data model; a service does not have to provide a UI; a resource provider does not have to expose a complete application workflow.

### 4.1 Multiple providers and selection

- The runtime should be able to discover multiple providers for the same capability category.
- Capability discovery should describe provider identity, supported operations, input/output contracts, version compatibility, target support, and required permissions.
- The caller or user should be able to choose a provider where more than one is available.
- Applications must not silently assume that the built-in provider is the only implementation.

Provider discovery, ranking, conflict resolution, and fallback behavior require later contracts; they are not settled by this plan.

## 5. First-party built-in foundation applications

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

## 7. Application-to-application composition and data exchange

Application integration is an internal capability of the GPUI Runtime ecosystem. It should not depend on Windows App Services, macOS XPC, iOS app extensions, Android Binder/Intents, Linux D-Bus, or other OS-level cross-process mechanisms as the common foundation. Those mechanisms remain relevant only when a genuine integration with external OS processes or services is required.

Within the runtime, applications should exchange more than files. The model needs to accommodate:

- Typed structured data and domain objects.
- Resource references with explicit ownership, access rights, and lifetime.
- Bounded data streams for large or incremental content.
- Operation requests, progress, cancellation, and typed results.
- User-mediated selection or confirmation when the operation requires it.

The runtime should mediate provider discovery, authorization, invocation, lifecycle, and result delivery. This is distinct from the lower-level OS Capability Registry: application-level capabilities build on platform capabilities but do not replace or bypass them.

### 7.1 Example workflows

- A comic application requests an image from the Staging Board; the selected image is delivered through an authorized resource reference, with File Manager available as a storage provider where needed.
- Video Player requests a subtitle from File Manager, including a remote subtitle stream when supported.
- File Manager hands an image to Image Library for editing.
- A browser or another application imports an article into Feed Reader.
- Feed Reader delivers an article to Notes.
- E-book Reader sends an excerpt to Staging Board while preserving the source book, chapter, and reading location.
- A chat application requests an image picker from Image Library.
- Notes saves an attachment through File Manager.
- A third-party mapping application exposes a place selector to a travel application.

The relationship is bidirectional: one application can request a capability from another, and it can also expose its own capabilities to callers. This is not limited to a system share sheet.

## 8. Resource and cost principles

- Do not make paid online AI models a default dependency of built-in applications.
- A local model is not cost-free: downloads, storage, CPU/GPU, memory, battery, and update costs remain real.
- Keep core product functions usable without optional AI models. OCR, transcription, and semantic enrichment can be separately installable or user-selected enhancements.
- Treat executable modules, model weights, and data resources (maps, dictionaries, offline content, fonts) as different resource types with different licensing, integrity, update, and lifecycle requirements.
- Download large models, language packs, map data, and offline resources only when needed; users should be able to remove optional resources.
- Do not build a commercial platform dependency on public free quotas or undocumented third-party allowances.
- Optional online services must state their cost, data flow, and provider dependency clearly.

## 9. Architecture boundaries and later technical contracts

This plan establishes product direction, not the final implementation protocol. Follow-up design must define, without prematurely forcing a universal abstraction:

1. **Provider description and discovery:** identity, exposed capability categories, operations, versioning, target support, and compatibility.
2. **Reusable implementation distribution:** source/package boundaries, licensing and provenance, pinning, upgrades, local modifications, and removal.
3. **Runtime UI surface:** host composition contract, input/focus/accessibility behavior, lifecycle, sizing, and target-specific limitations.
4. **Invocation contract:** typed inputs/results, progress, cancellation, errors, reentrancy, concurrency, and provider availability.
5. **Resource exchange:** reference versus copy, streams, ownership, permissions, lifetime, persistence, and large-resource handling.
6. **Authorization and user intent:** provider permissions, caller permissions, data-specific grants, user confirmation, revocation, and auditability.
7. **Background capability lifecycle:** foreground/background restrictions, scheduling, synchronization, teardown, and resource release.

These contracts should use the existing Host-first permission and lifecycle architecture where appropriate. They must not turn the runtime into an OS IPC compatibility layer or flatten all provider capabilities into one generic CRUD interface.

## 10. Recommended implementation sequence

The sequence reduces uncertainty before expanding the built-in product portfolio.

### Phase A — Freeze the ecosystem model

- Confirm the distinction between platform APIs, reusable implementation assets, provider-owned runtime surfaces, and service/resource/workflow invocation.
- Define the provider and caller roles, opt-in exposure, and multiple-provider selection principles.
- Keep this architecture independent of operating-system cross-process IPC.

### Phase B — Specify the first six applications

- Write a capability inventory for Image Library, File Manager, Feed Reader, Video Player, Staging Board, and E-book Reader.
- Record each application's user-facing responsibility, capability exposure, data ownership, and explicit non-goals.
- Keep Notes and Audio Player in the candidate list until separately approved.

### Phase C — Define implementation reuse

- Decide which assets can be source/package reuse and which require provider-owned runtime execution.
- Validate editability and replacement before optimizing for black-box runtime reuse.
- Do not assume arbitrary provider UI can be embedded uniformly across all targets.

### Phase D — Define application invocation and resource exchange

- Specify discovery, authorization, invocation, result delivery, resource references, streams, and lifecycle.
- Keep application capability authorization separate from OS-level capability permission, while routing both through the correct runtime boundaries.

### Phase E — Prove a narrow vertical slice

Use **File Manager + Staging Board + Feed Reader** to validate the ecosystem:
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
- Do not assume all platforms support arbitrary cross-application view embedding.
- Do not adopt OS-specific cross-process IPC as the common internal application integration layer.
- Do not add Notes, Audio Player, or other candidates to the approved first group without a separate decision.
- Do not claim that these planned capabilities are implemented or verified.

## 12. Current decisions and unresolved items

**Accepted direction**
- First-party built-in foundation applications are complete, directly usable products and optional ecosystem providers.
- Low-level development APIs and drawing capabilities remain open.
- Developers may independently build, reuse editable implementations, invoke provider-owned runtime capabilities, or combine these approaches.
- Third-party applications may selectively expose their own UI, services, resources, workflows, and background capabilities.
- Multiple providers may coexist; caller choice is preserved.
- The first accepted application group contains the six applications in Section 5.

**Not yet decided**
- Final names and branding for the Staging Board and any future application portfolio.
- Package/source distribution format and versioning rules.
- Provider discovery UX, conflict resolution, and default-provider policies.
- Exact runtime UI surface protocol and per-target composition behavior.
- Final typed data/resource exchange schemas and permission granularity.
- Whether and when Notes, Audio Player, or other candidates are promoted.

This document records planning decisions only. Each independently implementable capability should be promoted into the product catalog with explicit behavioral scope and acceptance criteria before implementation status is tracked.
