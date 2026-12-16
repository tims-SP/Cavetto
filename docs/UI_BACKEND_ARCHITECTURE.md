# Cavetto UI Backend Architecture — Long-term Extension Boundary

- **Status:** Accepted architectural reservation only; GPUI remains the sole supported product UI backend. No second backend implementation, stable plug-in ABI, migration or new delivery milestone is authorized by this decision.
- **Decision date:** 2026-12-12
- **Owner:** `DOM-SCN` — Scene & Rendering (`CTR-UI-BACKEND-ARCH`)
- **Current source baseline:** main `caa65ac486a665d41239f23844fe1918a46da97d`; PRs [#30](https://github.com/tims-SP/Cavetto/pull/30), [#33](https://github.com/tims-SP/Cavetto/pull/33), [#34](https://github.com/tims-SP/Cavetto/pull/34), [#42](https://github.com/tims-SP/Cavetto/pull/42), [#43](https://github.com/tims-SP/Cavetto/pull/43).
- **Related contracts:** [Framework Host](FRAMEWORK_HOST_CONTRACT.md), [Motion](MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md), [Platform Integration](PLATFORM_INTEGRATION_ARCHITECTURE.md), [Dev Runtime](DEV_RUNTIME_DESIGN.md), [Application Update](LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md), [GPUI Upstream](GPUI_UPSTREAM_INTEGRATION_PLAN.md). Implementation/verification status remains exclusively in the [product catalog](product/catalog.json).

## 1. Product intent and decisions

Cavetto should make developing, delivering and evolving lightweight applications economical. Retain productive JS/TS application authoring, reusable components, fast development feedback and application updates without requiring a bundled general-purpose browser engine (as in Electron/CEF) for every application. Reuse mature GUI infrastructure rather than maintaining the entire rendering stack ourselves. Backend choice is a means to those goals, not a new product requirement that every toolkit be supported.

| ID | Accepted direction |
|---|---|
| A01 | Cavetto owns application identity, lifecycle, state/behavior contracts, Scene/Mutation semantics, permissions, update and development services. A GUI toolkit is an implementation choice for the UI execution boundary, not the Runtime identity. |
| A02 | Distinguish application framework, JS engine, UI backend, OS/platform provider and lower-level graphics/presentation backend. They are independent architectural concerns, though an implementation may combine several of them. |
| A03 | GPUI is the current sole product UI backend for the six platform families. Future support for a different UI backend is optional and target-specific; no universal platform × backend matrix or automatic feature parity. |
| A04 | Standardize portable semantics and capability discovery, not the least capable toolkit's primitive set. Preserve advanced implementations and declared backend-specific extensions; unsupported behavior is explicit. |
| A05 | Own the public semantic contract; reuse the selected toolkit's mature layout, text, input, accessibility, rendering and composition mechanisms where they satisfy it. A custom mapping is justified by a real semantic or performance gap, not uniform internal architecture. |
| A06 | Exactly one authoritative execution owner per logical UI responsibility/root/frame. Backend-native retained objects, caches and transient state are derived implementation state, not a second freely mutable application Scene. |
| A07 | Add no mandatory extra process, IPC, per-node serialization, display-list conversion, full-tree copy, readback or duplicate layout/paint pass merely to support interchangeable backends. Preserve direct in-process paths and backend-native batching/resource lifetime. |
| A08 | Prefer selecting a backend at build/composition time. The shipped product includes only the required implementation and dependencies. No runtime backend hot swapping, general native-code plug-in ABI or marketplace is required. |
| A09 | Keep application updates separate from the native Host/backend release. Existing Artifact validation, Full Reload, HMR and generation/revision semantics remain the authority; native backend changes normally require a new Host build/deployment. |
| A10 | Keep one Dev Runtime, CLI/MCP/Test SDK and evidence system. Observe and act through the actual active Host, with backend/profile provenance; no mirrored test engine or invented visual/interaction success. |
| A11 | Preserve existing provider authorization, application/Surface ownership, VM isolation and platform lifecycle constraints. Technical render capability does not grant application permissions. |
| A12 | Reserve the conceptual boundary now. Extract concrete interfaces only at demonstrated integration needs; no speculative crate hierarchy, adapter implementation, duplicate engine or scheduled second-backend project. |
| A13 | **Unified drawing semantics, shared computation, native rendering, backend autonomy & third-party engine boundary (synced with AGENTS.md and architecture-policy.json, 2026-12-16):** Each backend prioritizes its own mature computation, rendering, caching and resource management; do not force uniform internal algorithms/data structures or treat GPUI as the sole computation provider or rendering standard. Shared computation and backends exchange computation results and resource references bidirectionally on demand only where official public APIs allow and deliver actual net value. For third-party engines and libraries, use only official public APIs or confirmed public extension points: private APIs, forks and intrusive patches are forbidden. **The sole approved exception is the current GPUI UI backend**: Cavetto maintains a controlled downstream patch set on pinned Zed GPUI v1.30.2 (scope, script list, content hashes and exit criteria live in [`architecture-policy.json`](architecture-policy.json) `gpui_exception`), limited to the L4 UI backend adapter; GPUI types must not leak into L1–L3, Core or applications; any expansion of the patch set requires explicit architecture review, and the exception must shrink or exit once upstream or an alternative backend covers those capabilities. Prefer public API composition, non-intrusive extension or explicit graceful degradation. Govern all decisions by actual functionality, performance, stability, cross-platform compatibility and long-term maintenance cost under Open–Closed and minimal-sufficient principles, ensuring compute providers and render backends can be independently attached, upgraded, removed and replaced. |

### 1.1 Reference models, not dependencies

| Reference | Useful design lesson | Not a conclusion for Cavetto |
|---|---|---|
| [Telegram Desktop](https://github.com/TelegramOrg/Telegram-desktop/blob/dev/.gitmodules) / [lib_ui](https://github.com/desktop-app/lib_ui) | Product-owned UI components, behavior and presentation can be built on reusable Qt-based infrastructure rather than accepting the toolkit as the product architecture. | Telegram is not itself evidence of a universal interchangeable GUI interface. |
| [OpenWebF architecture](https://github.com/openwebf/webf/blob/main/docs/ARCHITECTURE.md) / [How it works](https://openwebf.com/en/docs/learn-webf/how-it-works) | WebF maps its own JS/DOM/CSS semantics through commands, element adapters and specialized Flutter RenderObjects, reusing Flutter's render pipeline. This is a precedent for domain-owned UI semantics and selective delegation into a mature toolkit, including deeper custom render objects where needed. | Do not import DOM/CSS compatibility, QuickJS, Flutter widgets or its FFI arrangement as Cavetto requirements. |
| [Flutter architecture](https://docs.flutter.dev/resources/architectural-overview), [Android RenderNode](https://developer.android.com/reference/android/graphics/RenderNode), [Apple Core Animation](https://developer.apple.com/documentation/quartzcore) | UI semantics, layout, drawing recording, compositing and actual presentation are distinguishable responsibilities. Different implementations group and schedule them differently. | Do not impose Flutter's RenderObject pipeline, Android's render tree or Core Animation's layer model on every backend. |
| [Slint backends and renderers](https://docs.slint.dev/latest/docs/slint/guide/backends-and-renderers/backends_and_renderers/) | Window/platform integration and rendering can be composed independently, with build-specific implementation selection. | No commitment to Slint or its dynamic selection model. |

These references establish feasibility of individual architectural approaches, not Cavetto compatibility, performance parity or a measured replacement for GPUI.

## 2. Abstraction placement

Keep portable intent above the UI backend; leave actual execution as close to the chosen toolkit as possible.

~~~text
App / Skin / reusable application Surface
  Solid 2.0 UI authoring, business state, application Actions
                  |
  Cavetto Runtime: VM + typed Mutation -> committed Scene
  App identity/lifecycle, resource/capability authorization, updates
                  |
  Shared UI semantic / execution contracts (logical boundary)
        Motion evaluation | normalized events | observation
                  |
  Selected UI Host implementation (today: Cavetto GPUI Host Renderer)
    toolkit-native layout / text / focus / hit testing /
    presentation / compositing / graphics resource ownership
                  |
  Backend-specific window/platform integration and graphics path
   (today e.g. GPUI WGPU, Metal, DX11 and target-specific window glue)
                  |
  OS / browser / device / display

  Dev Runtime observes and controls the SAME active Host.
  Platform Integration providers supply actual OS facts and authorized services.
~~~

This is a responsibility diagram, not a mandatory new middleware layer. A UI backend may implement several boundaries together and call its engine directly. Backend-specific public SDK paths may in future be exposed as explicit target-bound extensions; they must not become the portable Scene vocabulary by accident. A native graphics context or toolkit handle remains local to its owner.

In particular, `gpui_windows`, `gpui_apple`, `gpui_wgpu`, Vulkan, Metal, DX11 and WebGL2 are *inside* the current GPUI implementation/target paths, not separate Cavetto UI backend choices. Solid is the application framework, not the UI backend. A future Flutter integration would not imply replacing Solid or Hermes.

### 2.1 Varying delegation depth

- **Toolkit-element mapping**: like current GPUI, map committed Scene nodes to native elements; delegate constraints, layout, text, focus and composition to the toolkit.
- **Custom render-object/subtree mapping**: a toolkit such as Flutter may provide enough native lifecycle, painting and compositing while Cavetto implements selected custom layout or node behaviors. Reuse the toolkit's existing measurement/pipeline rather than force a Widget or display-list adapter for every node.
- **Direct draw or immediate-mode integration**: a backend such as Dear ImGui, or a custom CPU renderer, may consume a retained semantic projection and issue immediate commands. The adapter must own the identity, event and supported-state mapping needed for real interaction. No assumption of identical control/layout/accessibility semantics.
- **Constrained/embedded integration**: LVGL or a CPU/framebuffer implementation may have different resource budgets, text/font and input capabilities; a bounded supported profile may be appropriate. It is not required to embed the full current Host/VM stack on an MCU. Thin Host/remote rendering, if needed, is a separate deployment decision.
- **Lower-level rendering only**: an engine such as a CPU rasterizer or a future CPUI candidate may provide drawing but not a full GUI lifecycle, layout or input. Missing functions must have one explicit owner; the adapter must not claim it is a complete UI Host because it can paint.

These are options for later feasibility work, not approved implementations or selected integration modes. GPUI, Flutter, Dear ImGui, CPUI and LVGL are not necessarily peers at the same layer. Evaluate the actual code and support level of each candidate when a need arises. Do not require every backend to ingest the same flattened display list, rebuild the same flex tree, use the same text engine, or create an independent compositor.

## 3. Reserved contracts and execution ownership

The following are **logical contract groups**, not six new Rust traits, runtime services, crates or a frozen wire schema. Implement them through existing boundaries where possible. The concrete shape, ownership split and versioning of any new interface must be validated against a real second consumer; do not add placeholders now.

| Group | Common meaning / integration seam | Current GPUI execution owner / future delegation |
|---|---|---|
| UI lifecycle | Create/mount a UI root, apply committed revisions atomically, schedule invalidation, unmount/dispose; suspend/resume and target/window loss as supported. Keep App Generation, root, Window and resource lifetimes distinct. | GPUI Host and platform integration own real window/element lifecycle; Runtime owns app/VM lifecycle. A backend may manage persistent objects or rebuild derived elements. |
| Layout & measurement | Typed intent, available constraints, intrinsic content measure where needed, order, invalidation, logical coordinate mapping and authoritative geometry tied to revision/frame. Distinguish layout bounds, effective transformed bounds, clip, visibility and no-layout/virtualized state. | GPUI layout/prepaint and text engine are authoritative today. A backend may delegate, substitute selected layout/text algorithms or use a common algorithm where justified, but never run a second authoritative layout pass merely for diagnostics. |
| Presentation & composition | Content, geometry, typed transforms, ordering, opacity/grouping, clip/mask, effects, drawing/resources, external content and frame completion. Distinguish base Scene intent from effective Motion values. | GPUI Element/Canvas/compositor/renderer; future implementations may use native objects, render objects, draw commands or other internal plans. No required universal display list or intermediate presentation tree. Reuse native textures/handles with explicit lifetime; no per-frame pixel serialization for media. |
| Interaction | Actual normalized pointer/keyboard/text/IME/scroll/gesture lifecycle, focus, capture, semantic/point targeting, listener generation, actual hit/routing result, controlled-state feedback. | GPUI normal input, hit test and focus route today, plus Host event mapping into the existing owner-thread VM path. Use one authoritative result consistent with effective presentation; delegate OS IME, accessibility and system gesture ownership where supported. Direct JS invocation is distinct. |
| Render capability | Identify active UI backend and version/profile, underlying graphics path, feature support and declared fallback/unsupported reason; distinguish runtime availability/device loss, deployment and evidence. | Current `RendererCapabilities` plus verified target/build and Host/environment data. When multiple UI backends actually exist, derive support from the selected implementation, not only OS/target cfg. Reuse existing provider/permission boundary for authorized native operations. |
| Observation & verification | Real committed/rendered revision, frame identity, actual geometry, style/motion, focus/hit evidence, diagnostics, supported screenshot/readback, timing and resource evidence. | Existing Host observation, GCP, Motion snapshots, Dev Runtime `HostDriver` and Evidence Store. Query bounded projections and preserve exact-vs-approximate/unavailable and capture provenance; no shadow renderer or second control plane. |

### 3.1 Identity, input and ownership invariants

- The logical Scene remains the authority for committed nodes, identity, child order, listener registration and base properties. Backend object identity is scoped by App Generation, root/window and lifetime. Stale handles/listeners cannot survive disposal or incompatible reload.
- Actual geometry and hit testing must agree with the active presentation, including transform, clipping, ordering, overlays and input ownership. Do not use a synthetic second hit/layout engine to fabricate readback. Use generation/revision-aware selection and actual backend dispatch in DevTools.
- Preserve framework-owned callbacks and controlled values; backend transient cursor, focus, scroll, capture and platform resources are not application business state. Thread ownership, re-entry avoidance and scheduling follow the actual Host/runtime integration; no universal threading mandate.
- Normalize length/coordinate semantics (window logical, content origin, scale, explicit local/window/display/pixel transforms). Do not import GPUI types or toolkit-specific units into portable public contracts; existing GPUI logical pixel behavior stays unchanged.
- Keep portability and extension separate: future portable applications could declare required/optional capabilities; target-specific applications can intentionally require a backend extension. This is a future compatibility policy, not a manifest schema change now. No automatic silent substitution or layout/pixel parity promise. Reject incompatible requirements or use only an explicit semantically acceptable fallback.

### 3.2 Motion, Surface and Platform Integration

- `cavetto-motion` remains the shared model/evaluator; one Motion Domain and time-dependent evaluation authority for the relevant Window/transition. Backend integration applies effective values at the correct layout/presentation stage, schedules frames and reports actual support. Native acceleration/delegation is permitted only if it preserves one authoritative execution/clock and the observable transition behavior. Do not run a parallel evaluator or emit every motion sample as JS Scene mutations.
- An application-owned interactive Surface (including a Surface embedded by a Skin) retains its provider's business state, Action and authorization boundaries. It is not equivalent to a low-level native texture or external rendering resource. Attaching a Surface does not transfer the provider's private data/permissions or require a separately selected GUI engine for that Surface. Multi-backend coexistence/composition is not part of this decision.
- The selected UI Host may use existing platform/window/input providers or toolkit-native facilities, with an explicit ownership relationship. Keep OS/device identity, UI backend identity and underlying GPU/software graphics path distinct. Platform support, availability, application authorization and observed behavior remain separate. No new permission engine or provider plug-in system.

### 3.3 Hot update and development

Application dev/edit/build/activation belongs to existing Application Update and Dev Runtime contracts. Full Reload and supported HMR are shared semantics, not native-code hot reload. Validate target/ABI/artifact and declared capabilities; preserve state only according to the existing verified revision and generation rules. A native Host/backend build or dependency upgrade is a distinct deployment, with its own compatibility and rollback handling.

The common Agent and human development experience is semantic selectors, real input by point or resolved ID, state/source/Scene inspection, live development, Motion, frame capture, test/replay and evidence. A backend must report what it can really observe and execute, not reimplement these services. Golden profiles include the real renderer/platform, fonts, scale and color configuration. A render receipt, GPU completion and physical display present are separate claims; unsupported or unmeasured physical present stays unavailable.

## 4. Repository audit and actionable boundary

The following is a source/contract audit, not a fresh six-platform performance or runtime verification. The audited main includes the GPUI compositor convergence (#30), DevTools convergence (#33), scoped doc governance (#34), catalog evidence convergence (#42) and Android toolchain fix (#43). Existing feature statuses and historical evidence are retained.

| Existing code / contract | Observation at baseline | Treatment now / extraction when justified |
|---|---|---|
| [`cavetto-scene-mutation`](../crates/cavetto-scene-mutation/src/lib.rs) and [typed contract](../crates/cavetto-scene-mutation/src/contract.rs) | Transactional Scene revisions and typed layout/visual/event/paint vocabulary; no direct GPUI Cargo dependency. | Keep common semantics here; validate new fields independently of GPUI library types. Do not introduce another Scene or new binary protocol for this decision. |
| [`cavetto-gpui-host-renderer`](../crates/cavetto-gpui-host-renderer/src/renderer.rs) and [HostStateTable](../crates/cavetto-gpui-host-renderer/src/host_state.rs) | Real GPUI Element request_layout/prepaint/paint, compositor application, GPUI FocusHandle/ScrollHandle/transforms, bounds, per-host state and Motion Domain. | Keep all these paths intact. Backend-native handles belong here. Extract only portable behavior needed by a real new adapter; derived state remains valid implementation-local state. |
| [`cavetto-motion`](../crates/cavetto-motion/src/value.rs) | No direct GPUI crate dependency, but RendererCapabilities constructors, diagnostic wording and for_host_platform() represent the current GPUI-specific target mapping. | Valid for the one backend today. When another supported backend requires it, pass the selected Host's capability profile into MotionDomain and keep GPUI-specific defaults/mapping near its integration; avoid standalone speculative refactoring. |
| [`cavetto-platform-core`](../crates/cavetto-platform-core/Cargo.toml), [Platform Integration](PLATFORM_INTEGRATION_ARCHITECTURE.md) | Provider/environment boundary already distinct from GUI implementation. | Reuse it; do not create a second platform abstraction or universal device API. |
| [`cavetto-dev-runtime` HostDriver](../crates/cavetto-dev-runtime/src/protocol.rs) | Driver boundary already abstracts live GPUI vs test harness; Scene, geometry, frame/input/capture and supported operations can be consumed by shared control services. Some defaults are GPUI-era or harness-oriented. | Preserve it; do not mistake a DevTools driver for a complete production UI backend interface. Future drivers must supply real coherent observations and unsupported results, not inherit synthetic evidence as production behavior. |
| [Framework renderer](../renderers/solid.js), [Runtime and Update](LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md), UI Kit | Portable application intent already flows through shared Scene; current rendering features and UI Kit implementation target GPUI. | Preserve existing Solid and Hermes decisions, app artifacts/updates, UI Kit component APIs, and GPUI upstream work. Additional framework or engine migration is out of scope. |

## 5. Delivery boundary and later evidence gates

**P0 — current delivery: document the accepted reservation and align direct contracts.** The acceptance is a discoverable owning contract, consistent definitions and a clean catalog check. No source/ABI change, no second backend code, no benchmark status promotion, no new active feature or CI matrix.

**P1 — opportunistic guardrails only:** when implementing existing features, prefer meaningful public semantics and backend-local implementation types; keep actual capability and observation ownership explicit. No independent refactor backlog or requirement to restructure existing GPUI.

**P2–P4 — deferred and not scheduled:**
- P2: only when a product/deployment need cannot be met economically by the existing Host, select *one* prospective backend and the smallest representative slice. Compare the candidate's native implementation, its Cavetto integration and the GPUI baseline. Audit library/runtime size, licensing/distribution, target/OS/architecture, feature gaps, upstream maintenance, accessibility/input/IME and lifecycle boundaries.
- P3: only if P2 demonstrates product value and acceptable implementation cost, extract the smallest common concrete interfaces, build a real adapter and prove the same retained semantics and actual control/observation within its declared profile. Use the existing build, test and evidence system, not a new one.
- P4: only if subsequent demand merits it, consider broader developer backend selection and targeted compatibility/package profiles. No implicit runtime swap, mixed-backend Surface composition, universal plug-in ABI or feature/target expansion.

A future slice should exercise keyed node updates and disposal, constrained text/layout, real Button/Input/Dialog/scroll/IME/focus interaction as applicable, transform/clip hit consistency, one interruptible Motion, resource lifecycle, application reload/HMR and real DevTools observation/frame evidence. A constrained target can choose an explicitly narrower profile; do not represent reduced coverage as full parity.

Performance is a design constraint, not a promise that all backends are equivalent. Before any switch, agree workload/profile and tolerances from product requirements; compare same device, OS, workload, Release configuration and capture policy. Measure cold start and deployed artifact size (only selected dependency closure), idle/peak memory, CPU/GPU work, Scene commit/mapping, layout/paint/composition, input-to-render latency P50/P95/P99, long frames, sustained updates, resource churn and capture overhead. Use the native toolkit baseline to isolate adaptation overhead and the existing GPUI baseline to assess product trade-offs. Inspect copy/allocation/dispatch/FFI and extra passes; verify no unnecessary hot-path regression and no unsupported feature passes via synthetic evidence. Use [ACCEPTANCE.md](ACCEPTANCE.md) and its actual measured-stage rules. Reject or revise the integration if a clear product benefit and acceptable cost cannot be demonstrated. Do not require pixel-identical output between dissimilar backends.

**Stop after P0 for this decision.** Continue current product development on GPUI; later gates activate only by a separate evidence-backed decision.

### Composition and lab evidence (December 2026)

The [Scene composer](../crates/cavetto-scene-mutation/src/surface.rs) stages mounts together against the original shell. Each mount has an exclusive slot and nonzero namespace. Local IDs stay private. Unchanged shell nodes share snapshots. Mounted nodes currently require ID rewriting. The Web surface set is fixed at first publication until reset. Local provider tracks use a Host-assigned `@surface/{namespace}/` prefix for elements and track IDs. Shell authors reserve that prefix. Host consumes each immutable provider log with its own cursor, drops the presentation on hide or discontinuity and never replays old commands on remount. Use current layout properties for resting values. Only a generation reset may reuse a namespace for another source. Root policy changes, groups, state machines and shared transitions from mounted providers fail before publication. Shell Motion stays independent.

Prepared non-text masks require linear coverage without glyph-specific gamma correction. Include resource kind, revision, scale and format in cache invalidation and release ownership with the last consumer. [R4](https://github.com/tims-SP/github-actions-lab/actions/runs/49165797542) validated the image-alpha path in the lab. Report path rasterization, retained geometry, atlas upload, CPU copy, readback, virtual-window acknowledgement and physical display separately. [R5](https://github.com/tims-SP/github-actions-lab/actions/runs/49166944380) includes forced readback. Its timings cannot justify adding a readback to normal GPUI presentation.
