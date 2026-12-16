# Cavetto Core Architecture — R9 baseline proposal

- **Status:** Working design baseline for development, with an integrated slice delivered by [PR #51](https://github.com/tims-SP/Cavetto/pull/51). The wider R9 proposal ([#48](https://github.com/tims-SP/Cavetto/pull/48)) is still under review. See [integration evidence](CORE_VERIFICATION.zh-CN.md) for current coverage and the outstanding acceptance gates.
- **Baseline:** main `09101cb373805296a5c1703001e9eceed81394f0`, 2026-12-13.
- **Execution and acceptance:** [Core implementation plan](CAVETTO_CORE_IMPLEMENTATION_PLAN.md).
- **Direction:** [AGENTS.md](../AGENTS.md); [product system](product/README.md); [Application Ecosystem](APPLICATION_ECOSYSTEM_ARCHITECTURE.md); [Foundation Apps](BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md).
- This document proposes the cross-domain ownership baseline, not a replacement for detailed owning contracts or a second feature/status catalog. Until accepted and reconciled, the existing contracts govern implementation.

## 1. Product and decisions

Cavetto is a lightweight, open, composable, modifiable application environment for Windows, Linux, macOS, Android, iOS and Web. Users can use applications, organize their own environment, and create or modify software. The product is neither a JS engine nor a GUI toolkit, app launcher or IDE alone. First-party apps are usable products, not compulsory dependencies.

| ID | Proposed baseline decision |
|---|---|
| A01 | Cavetto product identity is independent of JS engine and UI backend. |
| A02 | Core supplies mechanisms; App/Provider and Skin own business and presentation policy. |
| A03 | Skin is an ordinary Cavetto App eligible for the Shell role; trusted selection/recovery/consent remain Host-owned. |
| A04 | Application, installation, execution, Surface presentation and Task lifetimes are distinct. |
| A05 | Feature, Operation, Model, Surface and Resource have explicit provider ownership. |
| A06 | Typed application collaboration is in-process first; do not require OS IPC or network RPC for local calls. |
| A07 | Host Capability and Application Feature registries remain semantically separate. |
| A08 | Trusted Host determines the calling principal; production authority differs from authorized development control. |
| A09 | No central database owning all application business data. |
| A10 | GPUI is the current UI backend and the sole approved exception to the third-party engine boundary: it is consumed as a pinned upstream (Zed GPUI v1.30.2) plus the controlled downstream patch set recorded in [`architecture-policy.json`](architecture-policy.json) `gpui_exception`, limited to the L4 adapter and never expanded without explicit architecture review. GPUI types must not leak into Core or applications. |
| A11 | SpiderMonkey is the target production JS engine per proposal #46; do not freeze Hermes/HBC/JSI into product contracts or maintain a permanent dual-engine compatibility layer. Actual migration gates remain open. |
| A12 | Clean break for Cavetto-owned internals where it produces a better result; no unnecessary legacy paths. Preserve required external contracts, user data and historical evidence. |
| A13 | Separate execution and presentation ownership. Responsiveness is a cross-cutting quality goal, not a mandatory additional compositor or fixed thread count. |
| A14 | DevTools observe/control the actual runtime and Host under authorized development policy; no second GUI/test runtime. |
| A15 | Validate a real first-party collaboration slice before expanding the ecosystem. |

The existing default state-management direction is Redux Toolkit for first-party apps/templates; Solid 2.0 is the sole current UI framework. Neither requires a global shared application store. Changing technology is possible under the evolvability principle in AGENTS.md. No new general multi-engine or multi-renderer implementation is required.

## 2. Responsibility and dependency model

    Apps / Skin / personal tools / Agent apps
                    |
    Application SDK (Solid, UI Kit, Motion, Feature and Host APIs)
                    |
    Core coordination: Application | Interoperability | Resource
                       Task/Event | Authorization | Presentation
                    |
    Execution host | UI Host (GPUI) | Rust services
                    |
    Platform integration / native and browser providers

    DevTools -> authorized observation/control of actual owners at each level

This is a logical ownership model, not a stack that every call traverses, six new crates, or new DOM identifiers. Composition roots wire concrete services. Dependencies flow toward the required contract/owner, not a concrete upper-layer consumer. Trusted Rust providers can call each other directly. Cross-boundary identities, results, errors and ownership matter more than a uniform transport. Avoid cyclic dependencies and synchronous UI-to-JS-to-UI waits. Keep engine objects, toolkit handles and thread-local resources inside their owners; callbacks/events carry scoped references or values rather than private runtime pointers. Define an abstraction only at a real ownership/replacement boundary.

| Core responsibility | Owns | Does not own | Existing owning domains/contracts |
|---|---|---|---|
| Application | Publisher/App/Package/Release/Installation, dependency resolution, activation, instance lifecycle, recovery | app pages, business DB, toolkit window internals | DOM-ECO, DOM-FRM, Application Ecosystem |
| Interoperability | Feature discovery/version selection, typed invocation, caller/provider context, composition coordination | private provider behavior, business persistence | DOM-ECO, Application Ecosystem |
| Resource | identity/ref/handle/lease resolution and bounded access/transfer coordination | universal filesystem or business model store | DOM-ECO + DOM-CAP, Ecosystem / Platform API |
| Task/Event | task discovery, routing, subscriptions, cancellation delivery, bounded event delivery | actual work, authoritative outcomes, provider durable history | DOM-ECO, Task/Event |
| Authorization | trusted subject, grant and resource-scope checks, host/feature admission coordination | replacing OS authorization or provider business validation | DOM-CAP + DOM-ECO, Platform Native API / Ecosystem |
| Presentation | Surface instance, mount/presentation lifecycle, owner routing and coordination | business state, replacement layout engine, mandatory navigation or Shell layout | DOM-ECO + DOM-SCN + DOM-INP, Framework Host / Motion / Shell proposal #45 |

Execution (DOM-FRM) owns module loading, JS jobs/timers, context affinity, interruption and execution budgets. UI Host owns actual layout, focus, input and rendering through GPUI, plus Cavetto Scene/Motion adapters. Platform providers supply actual OS/environment facts, capabilities, errors and resource lifetimes; do not flatten platform differences. Rust services can support data preparation, IO, decoding, storage and computation with bounded work and explicit ownership. Dev Runtime / Test / Evidence / CLI-MCP-SDK keep their existing domain ownership (DOM-DEV/TST/OBS/IFC). DOM-PLT owns target acceptance and benchmarks. DOM-UIK consumes Host semantics.

## 3. Identity, state and lifetimes

Application is stable product identity, Publisher is provenance, Package is distribution unit, Release is immutable versioned content, Installation is local installed selection. An independent logical Instance has an executing incarnation (Generation), and may expose multiple Surface instances. A Surface definition declares a provider-owned interaction entry; a Surface instance is live interaction state. A Presentation is a particular mount of an eligible Surface in a container/window. A Scene/root has local node IDs; the Host resolves their trusted scope and generation. A Task is provider-owned work, not a window. Entity identity and Resource identity are distinct.

    Application -- Installation -- active Release
         |
         +-- logical Instance -- Generation / code revision
         |         +-- Surface instance -- Presentation -- Window/display
         |         +-- scoped execution resources
         +-- provider-owned Tasks / private business data

This is an association diagram, not a single ownership tree: tasks and persisted business data may outlive a generation, and presentation may move without changing the instance. Durable references are not transient handles. Scope identifiers where necessary; do not mandate global UUIDs for every node or repeat all IDs on every mutation.

- Installation, execution, presentation and Task state evolve independently. Singleton, multi-instance, per-task and stateless are activation/retention policies, not four engines. Closing a view is not terminating an App. Suspending an execution context does not permit pretending its JS continues to run.
- Default target execution policy follows #46 (independent runtime per independent App Instance, Web Worker/WASM isolation default); physical topology can evolve within the same product contracts. Realm, thread, process, resource budget and security sandbox are distinct. No claim of hostile-code security from logical VM separation.
- Persistent application activity (document, selection, reading position or draft) is restorable by its owner; no requirement to serialize arbitrary JS heap or live handles. Invalidate stale generation/code/pause/input references as appropriate. Distinguish full reload from verified module refresh.
- Mount/reparent/close and App termination have explicit cleanup semantics: cancel captures, restore valid focus, release subscriptions/leases and temporary resources. Retained exit visuals are not live callback targets.

## 4. Startup, installation and recovery (R8-01,06,07,11)

Boot only required services and recovery state; resolve the chosen compatible installed Skin; create its execution context; commit and present a valid first Surface; then accept normal user operations. Load other apps, databases, assets and services on demand unless authorized startup behavior requires otherwise. Headless operations do not initialize the UI merely for architectural uniformity. Core must provide a trusted recovery route independent of the selected Skin, including a platform-appropriate restart path for a blocked UI/process.

An install/update prepares and verifies publisher/source trust, integrity, compatibility, dependency plan and authorization needs before making a release active or registering its callable Features. Download/compile preparation must not execute target code merely to check installation readiness. Staged artifact publication and active-version selection must be crash-consistent. Provider owns data migration and compatibility. Artifact rollback is not database rollback; do not activate old code against incompatible data or claim reversal of external side effects. Keep old valid release until new activation is safe, or provide explicit repair/recovery when irreversible migration has occurred. Exact journal/migration schema and health policy follow implementation.

Dependency version applies to the declared Feature contract, not just the package version. Required/optional/recommended and install/launch/on-demand resolution are explicit; missing optional dependency should not break unrelated actions. Exact provider default; substitution only when consumer permits it and semantic compatibility holds. Distinguish dependency installation from invocation permission. Resolve dependency cycles without recursively activating an unbounded set of apps.

Local edits/derived releases preserve provenance and independent update policy; do not masquerade as official publisher output or inherit developer authority. A derived app may need a new identity or explicit user-approved binding, not implicit reuse of grants. Uninstall separates package removal, execution shutdown, grant/handle revocation, data retention/deletion and broken reference recovery. Never automatically delete independently owned user files. Reinstall/rebind only by verified identity and supported resource semantics, not display names.

## 5. Interoperability, resources and authorization (R8-02,03,08,12)

A Feature may expose a subset of Operation, Action, Model, Surface/Component, Resource, Event or Task contracts. Provider owns its complete business flow, private state and credentials. The caller supplies intent, declared input and authorized resource references. Resolve compatible provider/version and bind the invocation to that contract until completion or explicit failure/recovery. Async by default across execution owners; do not mandate JSON, RPC, copies or async for a trusted local Rust operation. An Invocation Session tracks caller/provider, scoped inputs/outputs, authorization, deadline/cancellation and associated Surface/Task lifetime. Nested calls preserve authority, allow legitimate reentrancy and avoid actual wait cycles. Transport timeout is not execution cancellation. Provider result/receipt reports actual outcome, not merely accepted request or closed UI.

Keep authorization distinct:
- Application Feature grant checks real caller, provider, operation, scope/side effects and relevant consent. A Provider uses its own Host Capability authorization for actual system work. Neither authorizes arbitrary use of the other's privileges.
- Resource delegation is bounded to allowed resources, operations and lifetime, and cannot exceed legitimate caller/provider authority. Provider validates user intent and declared input; avoid confused-deputy paths. Do not require a consumer to obtain the provider's private credentials or all of its implementation capabilities.
- Dynamic Permission Engine retains application/subject-scoped grants and applicable scopes; OS/browser authorization remains separate. A Skin is an ordinary caller; mounting a Surface supplies no general right to call the provider's business API. Internal controls run under provider semantics and policy. Generated code does not self-authorize.
- On revoke, block new access, invalidate scoped leases/handles and propagate actual stop/release to owners. Audit actual cleanup separately from requested cleanup. Cannot revoke already completed independent copies or irreversible effects. Trusted developer control is explicit and separate from production code.

ResourceRef is not a permission or path. Resolve identity, representation, revision, availability and authorization separately. EntityRef expresses business identity and optional revision. Define read/shared read, copy, derive, transfer and provider-controlled write transaction semantics. Conditional update when supported; conflict prompts/typed outcomes or save-as instead of silently overwriting newer versions. Providers disclose when conditional atomic writes are unavailable. Use bounded streams, range reads, lazy projection, cursors and immutable buffer reuse where safe; never force media through Scene mutations/JS heap or expose raw native handles across owners.

Context is scoped, selected and authorized, with provenance and revisions; not a global Redux store or unconditional event broadcast. Use Composition Blueprint when a saved composition actually requires declared typed connections, permissions and fallback. Incompatible Model mappings must not be silently guessed. Skill is optional usage knowledge, not a second implementation. Agent/automation uses the same production contracts; developer intervention remains separate.

## 6. Tasks, events and persistence (R8-04,05)

Provider owns the business Task, revision, result, cancellation safe points, idempotency/conflict rules and durable history. Actual execution may belong to a JS context, Rust worker, OS service or future remote service. Declare durability, detach behavior and shutdown/recovery independently; persistent state does not prove continuation after process termination. Observation lifetime is separate from execution. Provider cancellation acknowledgement is not terminal cancelled; success/failure may win the race. A lost response means outcome may be unknown: verify receipt/resource or use declared idempotency before retry. Do not rewrite immutable terminal outcomes or promise exactly-once external effects.

Reuse the Task/Event contract: race-free snapshot + cursor + live stream, bounded subscriber queues, coalescing of transient progress, durable provider history where declared, explicit gap/resync, no global event order. Business facts, task updates and developer evidence are separate. Task/notification centers are projections and routes back to provider UI, not authoritative work owners.

## 7. Presentation, Skin and responsiveness (R8-06,10)

Skin has Shell role with user-selected home, launch/navigation/layout and optional workspaces. App UI retains provider-owned business state. The Host owns actual composition, layout, hit testing, focus/capture, environment and trusted recovery/consent. Surface contract declares supported presentation modes, number of simultaneous mounts, state sharing/independence and interaction lifetime. A single App can have multiple independent views of shared business data; cannot assume arbitrary concurrent mounting of the same interactive root. Scope focus, layout, input and motion by actual presentation and owner.

Prepare and validate a new Skin before committing selection; release previous roots after successful activation, retain unrelated apps/tasks under their own policy. Recover from missing/incompatible/failed Shell. Trusted recovery in the same UI cannot prove recovery from a blocked UI thread; establish independent supervision/restart as needed. No compulsory Skin Studio, layout DSL, Workspace Manager, global page router or second widget engine. Default Skin is one usable policy, not the public Core API.

Separate logic commit, activation, effective presentation and actual frame/display evidence. User input/Host motion must not require an unnecessary JS round trip; business outcomes stay provider-owned. Reconcile stale updates, use actual GPUI input/geometry, bound queues, preserve continuous/interruptible motion and prepare content before it is needed. Use GPUI as a whole, including its public layout/render/input/frame interfaces. Do not create a parallel compositor or claim animations continue while GPUI itself is stalled. Detailed Scene storage, publication, scheduling, cache and responsiveness decisions belong to #47; backend extension belongs to #44. Do not freeze speculative implementation here.

## 8. Storage and deployment (R8-09)

| Data | Owner / lifetime |
|---|---|
| Installed releases, source metadata, selections | Core durable metadata; crash-consistent publication |
| Grants/consent | Authorization owner; independent revocation and audit |
| Business DB, credentials, drafts, provider tasks/outbox | Provider; explicit migration, retention and safe storage |
| Skin preferences/compositions | owning Skin/user; not destroyed by switching Shell |
| Package/source/assets/fonts/SVG | immutable/versioned asset store; supply/cache infrastructure |
| Compiled Stencil or other engine caches, decoded images | regenerate/reclaim within owner budgets; not portable source of truth |
| User files/independent copies | actual resource owner; preserve on unrelated uninstall |
| Development evidence | existing Evidence Store, separate from business persistence |

SQLite is a possible implementation, not a compulsory global DB. Shared storage services can support distinct ownership. Resource Center means software/runtime asset supply, distribution, cache, optional gateway/OTA; it is not the personal file/content catalog. File Manager, Image Library, Staging Board and Application Center own distinct product experiences; no central private data index.

Execution, resource, rendering, presentation and input locations are distinct. Prefer local/in-process collaboration now. Future network resources, remote Operations, activity continuation and Thin Host are separate extension levels. Remote calls add authentication, network failure, latency and result uncertainty; do not assume transparent distributed memory, transfer local handles, force cloud relay or design a universal transport before need. Device class is not a sufficient environment description: use actual window/viewport/display/input/focus/accessibility and OS lifecycle facts. Platform Providers declare availability/support independently of permission. Do not promise identical background execution or TV/embedded support. Reserve future options, not implementations.

## 9. Public API, product scope and authority

SDK logical entry points: Runtime identity/environment, Host capability, Application Feature discovery/invocation, Resource access, Surface presentation, UI/Motion authoring, authorized Development control. Exact names, schemas and package split are deferred until a real slice proves the consumer needs; business and backend-specific operations remain distinct. No full Node/Bun/browser API compatibility requirement; add compatibility for actual dependency needs through authorized Host mechanisms. No portable bytecode requirement; use source artifact and regenerable engine-local cache per #46.

Six approved Foundation Apps remain Image Library, File Manager, Feed Reader, Video Player, Staging Board, E-book Reader. First slice: File Manager + Feed Reader + Staging Board, selected as in Foundation Apps Phase E. Default Skin plus a minimal different Skin prove replaceability. More complex media/editor scenarios are later contract stress cases, not new initial apps. Home/Apps/Collections/Manage are candidate default Skin entries, not frozen UI. Do not require all six apps for the first slice; preserve their independent product scope.

### Related independent workstreams

- [#44 UI backend reservation](https://github.com/tims-SP/Cavetto/pull/44): GPUI current backend; no second implementation/plug-in ABI.
- [#45 Shell/Skin](https://github.com/tims-SP/Cavetto/pull/45): role, mount authorization, recovery and presentation contracts.
- [#46 SpiderMonkey](https://github.com/tims-SP/Cavetto/pull/46): target engine, embedding, caches and SM0–SM7 migration gates.
- [#47 responsiveness](https://github.com/tims-SP/Cavetto/pull/47): Scene/interaction/prepare/scheduling/presentation and DevTools research; no implementation authorization.

All were open at the original R9 baseline. #46 and #47 have since entered main; #51 integrates the Core development slice. The review state of a proposal does not determine implementation or verification status. Detailed decisions take effect through the owning contracts, not by this summary. Review overlap with existing authority documents and generated catalog when accepting/merging. #44 references the then-current Hermes decision; #46 changes target direction. Keep historical implementation descriptions truthful. No silent merge, no new feature status claim.

## 10. Freeze and revision rule

Freeze the above responsibility and product baseline after review, not the byte representation, Crate count, schema, concrete engine topology, Scene data structure, scheduler algorithm, storage backend, UI layout or performance numbers. Keep unresolved security, distribution, six-target execution and rendering feasibility explicit. Reopen decisions when evidence changes a material assumption; update owning contracts, actual consumers and tests, not a second authoritative document for every detail. Assign catalog Feature IDs only to independently scoped behavior with acceptance and dependencies. The [implementation plan](CAVETTO_CORE_IMPLEMENTATION_PLAN.md) is a proposed dependency sequence, not a competing permanent constraint. R8-01–12 are scenario-derived design corrections, not 12 mandatory new subsystems.

### Foundation source applications on #53

On native hosts the trusted composition binds Reader, Board and Files to separate Core Subjects. It registers and resolves Collect v1 and Save v1 through Exchange and grants only the Reader → Board and Board → Files pairs. Reader moves its bounded text representation into Exchange. Board persists content IDs, never leases. Reopening Save obtains a fresh lease and a delegation to the selected Files generation. Files accepts it at destination confirmation. Cancellation releases it, and stale permission, revision or expiry prevents starting a writer. The five-minute picker lifetime is a Foundation policy. A started save retains its existing cancellation/commit and durable receipt semantics.

Web retains its OPFS/IndexedDB adapter and trusted four-Worker coordinator. Its picker stores a short-lived reference and resolves the current entry at confirmation. The browser does not run native Exchange. The [installation component](../crates/cavetto-install/src/lib.rs) owns source authentication, version pins and exclusive store leases. Core builds with the Foundation packaging feature disabled unless requested by another consumer. The Rust store and the signed group registry keep separate persistent formats and readiness checks. The former binds the declared publisher and supports schema migration. The latter pins the operator key and rotates per-role authority on uninstall. A group trial requires a usable rendered Reader frame.
