# Cavetto Responsiveness Architecture Research

- **Status:** Research draft; R6-C1 through R6-C3 research complete, R6-C4–C7 and R7 open. Not an accepted implementation contract or active implementation milestone.
- **Baseline:** main `caa65ac486a665d41239f23844fe1918a46da97d`; research date 2026-12-13 (Asia/Tokyo).
- **Owners for eventual decisions:** DOM-SCN (Scene/Presentation), DOM-INP (input), DOM-FRM (execution), DOM-ECO (multi-App), DOM-DEV / DOM-TST / DOM-OBS / DOM-IFC (development and evidence). DOM-UIK consumes the resulting contracts.
- **Existing authorities:** [Framework Host Contract](FRAMEWORK_HOST_CONTRACT.md), [Motion Runtime & DevTools](MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md), [Motion design system](design-system/MOTION.md), [Application Ecosystem](APPLICATION_ECOSYSTEM_ARCHITECTURE.md), [Platform Integration](PLATFORM_INTEGRATION_ARCHITECTURE.md), [DevTools Architecture](DEVTOOLS_ARCHITECTURE.md).
- **Related independent proposals:** [PR #44 UI backend boundary](https://github.com/tims-SP/Cavetto/pull/44), [PR #45 Shell/Skin](https://github.com/tims-SP/Cavetto/pull/45), [PR #46 SpiderMonkey migration](https://github.com/tims-SP/Cavetto/pull/46). These were open when this draft was prepared. This work does not merge them, depend on their unmerged file paths, or repeat their scope.

## 1. Goal, decisions and research boundary

Make the application environment responsive under real load: immediate feedback, continuous and interruptible motion, ready content, predictable interaction and stable frame pacing. Preserve rich application behavior and user choice. Windows Phone is an efficiency reference; iOS is an interaction-quality reference; Firefox APZ and Chromium are mechanism references. They are not implementations to transplant wholesale.

User direction for this workstream:

- Use GPUI as an intact library and its public APIs; do not split its internal UI/render pipeline, replace layout, hit testing, or compositor, or create a parallel renderer. Consider a focused upstream extension only when a necessary capability is shown missing; identify the exact gap, alternatives and cross-platform implications first.
- Cavetto-owned implementations, API shapes, Scene formats, bridges, SDK and DevTools contracts may be replaced in a clean break. Do not optimize for the amount of old code retained, introduce migration shims without an actual external requirement, or treat short-term refactoring cost as a veto. Correctness, runtime resource use, product value and long-term maintenance still matter. Preserve user data and historical evidence.
- Embedded Hermes is abandoned as the target direction. SpiderMonkey is the next engine to pursue; its six-platform execution, interruption, embedding and Web feasibility are separate questions in #46. Existing Hermes-specific measurements remain historical evidence only. Do not add a generic multi-engine framework simply to accommodate obsolete implementations.
- This PR is theory and read-only source audit. Do not implement, benchmark, compile, run a runtime experiment, change a public contract, mark a feature verified or claim a performance improvement here. Future verification is specified, not performed. New evidence may invalidate candidate designs.

## 2. Reference evidence and transfer limits

| Reference | Documented mechanism | Cavetto design opportunity | Do not infer |
|---|---|---|---|
| Windows Phone 7.5 Silverlight ListBox [W1] | Off-UI-thread gesture handling connected to compositor; prepared list contents can move despite app UI stalls; exhausted item buffer causes blanking | Predeclared interaction semantics and viewport-oriented preparation, independent of JS turns | All Windows Phone controls behave identically; GPUI can animate while its own UI thread stalls |
| Windows DirectManipulation [W2] | Region behavior/constraints declared before gesture; independent processing of touch | Host-owned fast path for bounded interactions | Windows 8 API is identical to historical Windows Phone internals or a required dependency |
| Firefox APZ [F1] | Async pan/zoom on prepared content, displayport, coordinate conversion, scroll state reconciliation and input arbitration | Separate live interaction state from stale application updates, use actual hit geometry, prepare ahead | Duplicate WebRender/APZ/compositor or assume speculative input is authoritative |
| Chromium cc [C1] | Commit/activate distinction, prepared content, concurrent stages; single-thread vs multi-thread depends on workload | Publish complete state, activate it at a safe point, keep valid older state while preparing replacement | Copy all layer/property trees, raster queues, or mandate more threads |
| Apple Core Animation [A1,A2] | Model targets, in-flight presentation properties, internal render structures; grouped atomic transactions | Distinguish logical targets, effective presentation and backend-private execution | Three full copies of a Cavetto Scene or a new Render Server |
| Apple render loop [A3,A4,A5] | Event, commit, render preparation, GPU execution, display; deadlines and distinct causes of hitches | Measure the whole critical path; reduce repeated layout and expensive effects without obscuring semantics | A fixed two-frame latency on every device; application UI stalls are harmless; independent GPUI composition exists |
| Apple fluid UI / springs [A6,A7] | Immediate, interruptible interactions; spring retargeting and release velocity | Existing Motion graph, velocity continuity, interactive navigation and shared-element transitions | Apple private system animation parameters or exact SpringBoard implementation |
| Apple collection views [A8] | Cell preparation/reuse, prefetch and image preparation | Data and Scene virtualization plus bounded resource preparation | A GPUI uniform_list alone proves scalable data/Scene storage |

Sources (primary material, checked during research; the findings are paraphrased, not imported code):

- W1: [Microsoft, Listbox, Why Art Thou Blanking? (2012)](https://blogs.windows.com/windowsdeveloper/2012/05/16/listbox-why-art-thou-blanking/)
- W2: [Microsoft, Direct Manipulation](https://learn.microsoft.com/en-us/windows/win32/directmanipulation/direct-manipulation-portal); [input processing and threading](https://learn.microsoft.com/en-us/windows/win32/directmanipulation/directmanipulation-processing-input-with-directmanipulation)
- F1: [Mozilla, Asynchronous Panning and Zooming](https://firefox-source-docs.mozilla.org/gfx/AsyncPanZoom.html) (source docs note incompleteness)
- C1: [Chromium, How cc Works](https://chromium.googlesource.com/chromium/src/+/main/docs/how_cc_works.md)
- A1: [Apple, Core Animation Basics](https://developer.apple.com/library/archive/documentation/Cocoa/Conceptual/CoreAnimation_guide/CoreAnimationBasics/CoreAnimationBasics.html) (archived guide; conceptual reference)
- A2: [Apple, CATransaction](https://developer.apple.com/documentation/quartzcore/catransaction)
- A3: [Apple, Explore UI animation hitches and the render loop](https://developer.apple.com/videos/play/tech-talks/10855/)
- A4: [Apple, Find and fix hitches in the commit phase](https://developer.apple.com/videos/play/tech-talks/10856/)
- A5: [Apple, Demystify and eliminate hitches in the render phase](https://developer.apple.com/videos/play/tech-talks/10857/)
- A6: [Apple, Designing Fluid Interfaces (WWDC18)](https://developer.apple.com/videos/play/wwdc2018/803/)
- A7: [Apple, Animate with springs (WWDC23)](https://developer.apple.com/videos/play/wwdc2023/10158/)
- A8: [Apple, Make blazing fast lists and collection views (WWDC21)](https://developer.apple.com/videos/play/wwdc2021/10252/)

## 3. Current source audit (not an implementation claim)

The baseline is still the Hermes-based development host. It is already split into UI and JS execution; do not assume it is a single-threaded application or force exactly two OS threads.

| Baseline source | Observation | Research consequence |
|---|---|---|
| [Native Dev Host, worker creation and publish](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-dev-host/src/lib.rs#L290) | Single application JS worker publishes cloned Scene under SharedHostState Mutex; inspector sync is also in the critical section; unbounded channels are used in several paths | Investigate publication/lock hold, queue bounds, per-App scope, wake coalescing; not a measured bottleneck |
| [Android entry](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-dev-host-android/src/lib.rs) and [iOS entry](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-dev-host/src/bin/cavetto-dev-host-ios.rs) | Reuse start_dev_host and RootHostView | Existing split applies to these development paths; no claim of identical OS scheduling |
| [Web worker creation](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/platforms/web/cavetto-web-runtime.js#L945) | Dedicated worker separates current JS VM from browser-side UI; some worker messages use copied data | Preserve logical boundary, revisit transport for SpiderMonkey, not a six-platform proof |
| [Scene](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-scene-mutation/src/lib.rs#L289) | BTreeMap<u64, Arc<SceneNode>>, local root, transactional candidate clone, Arc::make_mut | Node payload sharing is not equivalent to constant-time snapshot publication; compare alternatives with explicit workload assumptions |
| [JS Scene producer](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/shared/scene.js) | Local node allocation starts at 1; each independent producer may reuse numbers | Never combine raw local identifiers across roots; scope by trusted channel/root/generation |
| [Host state](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-gpui-host-renderer/src/host_state.rs) | Persistent focus, scroll, text input and Motion machinery keyed by local node | Preserve interaction across valid commits, scope ownership and stale events correctly |
| [Renderer motion sampling](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-gpui-host-renderer/src/renderer.rs#L534) | Host steps live motion and requests another GPUI frame while active | Already JS-independent sampling path; still depends on GPUI frame processing |
| [Renderer scrolling](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-gpui-host-renderer/src/renderer.rs#L941) and [virtual list](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-gpui-host-renderer/src/renderer.rs#L1356) | GPUI ScrollHandle and uniform_list over existing child IDs | Reuse native scrolling/layout; investigate bounded data window and Scene realization separately |
| [Motion solver/tests](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-motion/src/lib.rs) | Spring, decay, rubber band, keyframes and velocity-preserving retarget test exist | Reuse correct semantics/algorithms; test actual presentation in future, not only numeric values |

Historical multiple-VM tests on the former engine observed overlapping local Node IDs and independent JS globals. They do not validate SpiderMonkey, GPUI multi-root composition or production isolation. No new benchmark is needed to publish this research draft.

## 4. Candidate responsibility model

    App/Skin execution (SpiderMonkey candidate, Solid 2.0, business state)
       | complete logical Scene transactions / typed actions
       |                         ^ scoped input, acknowledgement, observations
       v                         |
    Cavetto Host coordination (current Scene, effective interaction and Motion)
       | public GPUI APIs
       v
    GPUI as a whole (window / layout / text / input / painting / compositor / GPU)
       |
       v
    Actual display

    Rust services: bounded data queries, IO, image preparation, caches and tasks
       -> supply content to the appropriate owning app or Host resource path

The diagram describes ownership and information flow, not crate count or physical thread count. Production uses the same execution/presentation mechanisms as authorized DevTools. Do not add an independent interaction engine, scheduler, compositor or Render Tree just because a reference has one. Prefer the actual GPUI mechanism whenever it provides the required behavior. Keep UI-owner affinity; workers must not access GPUI's non-Send objects or JS engine objects across ownership boundaries. No synchronous UI-to-JS-to-UI wait cycles.

### 4.1 Input paths and state

Host-owned fast feedback includes focus, press/hover, ordinary scrolling, already-declared motion and suitable bounded drag/slider/zoom behavior. App-owned behavior handles arbitrary business logic. Cooperative interactions allow local visual response while a provider decides the real action (e.g. dragging a file does not mean the file has moved). Use existing GPUI hit test, capture and native text/IME. Respect OS gesture ownership. An application can opt into a cancellable/custom input path where required; fast paths must not silently override application semantics.

The authoritative business state is App-owned. Logical Scene contains committed targets, Host owns transient interaction state, and Motion owns time-varying effective properties. Ordinary refreshes cannot overwrite newer local keystrokes or drag position merely because a stale commit arrives later. Distinguish explicit programmatic commands (e.g. scroll to top), acknowledgement, cancellation, rejection, and unrelated refresh. Reconcile by scoped identity and revision/epoch. Bound continuous sample delivery without dropping discrete input or final semantic outcomes. Hit testing must refer to the effective visible state and current owner; never duplicate a GPUI hit test in JS.

If a platform makes coalesced or predicted touches available through its normal API, study them for reversible visual feedback. Replace predictions with real samples; never use a prediction to confirm a consequential business operation. No feature assumption about GPUI exposing these inputs.

### 4.2 Commit, activate and present

Distinguish producer state, validated logical commit, Host activation, layout/frame evidence, and actual display. An atomic batch becomes visible only as a consistent revision. The Host can retain a previous valid revision while a new one is prepared; avoid waiting for nonessential network resources. No implication of three full Scene trees, separate compositor or new frame loop. Obsolete complete snapshots may be coalesced when correctness permits; dependent incremental transactions cannot be arbitrarily dropped. Explicit base revision, generation, recovery/resync and resource retirement rules are needed.

Per-root Scene identity and Host mount identity must support unrelated applications, same-name nodes, multiple presentations and teardown/reload. Scope identifiers on trusted channels when possible rather than repeat all IDs per mutation. Cross-root updates need explicitly declared atomic groups only when real product semantics require them. Do not introduce global order for independent roots.

### 4.3 Continuous motion and preparation

Use the existing Motion vocabulary: typed tracks, Timeline, State Machine, Signal/Interactive Drivers, Property Mixer, interruption and transition sessions. Preserve instantaneous position and velocity on retargeting when appropriate. Prepare source/target participants, drive from actual gesture, resolve commit/cancel, settle, finalize and release; allow reversal and interruption. Keep accessibility/reduced-motion behavior and focus semantics. Shared elements, shared bounds, container transforms, presence and FLIP may cross Surfaces with explicit ownership/identity; no cross-App sharing of framework objects. Retained exit visuals must not accept stale callbacks.

Use elapsed monotonic time and the backend's frame scheduling; do not mandate a 60/120Hz timer per App. Idle surfaces should not keep a frame loop alive for no reason. Separate paint/transform-only operations from layout-dependent ones when supported; preserve real hit geometry. Keep high-level graphic semantics (simple clip vs arbitrary mask, opacity/transform, blur) so GPUI can choose its own optimal path.

Prepare data, resources and the necessary logical items before entering the viewport, using bounded queues, cancellation, stale-result rejection and cache budgets. Reuse GPUI virtualization; do not force creation of every JS/Scene node for large collections. Decode images at suitable display sizes off the critical path when supported; distinguish downloaded bytes, decoded buffers, textures and present-ready resources. Rapid direction changes invalidate unnecessary work. Choose fallback/placeholder honestly, and measure coverage rather than hiding blanking with good FPS.

### 4.4 Guarantees and non-guarantees

The desired initial result is responsiveness despite JS stalls, not arbitrary GPUI stalls. It is plausible to continue presenting already-committed content and Host motion when JS is busy **if** GPUI is runnable and its required resources remain valid. A blocked UI owner or GPU saturation can still prevent presentation. Windows Phone/Firefox/iOS can rely on compositor mechanisms not proven available through GPUI. Do not claim equivalent independent composition, exact iOS smoothness or six-platform performance without evidence.

## 5. Research ledger (F90–F102)

These IDs refer to discussion findings, not FTR catalog identifiers or implementation tasks.

| ID | Finding |
|---|---|
| F90 | Predeclare bounded interaction behavior, avoid per-sample JS round trips. |
| F91 | Content preparation and immediate presentation are separate; measure blanking. |
| F92 | Async visual state needs source-aware revision reconciliation. |
| F93 | Route input using actual effective presentation/geometry. |
| F94 | Host-owned, application-owned and cooperative paths coexist. |
| F95 | Commit, activate and present are different completion points. |
| F96 | Coordinate transient Host and authoritative App state according to interaction semantics. |
| F97 | Logical targets, effective presentation and backend-private execution are distinct; no forced three trees. |
| F98 | Continuous state, interruptibility and velocity-preserving retargeting. |
| F99 | Spatial continuity across Surfaces with explicit identities and lifetimes. |
| F100 | Time-based motion, frame pacing and demand-driven refresh. |
| F101 | Data/resource preparation, display and recovery/reuse form a lifecycle. |
| F102 | Preserve graphic operation semantics so the backend can select efficient execution. |

## 6. Research sequence and exit criteria

Keep the workstream in this PR and expand the research ledger with evidence, alternatives and remaining questions. R6-C1 covers the reference and source audit. Sections 6.1 and 6.2 record the R6-C2 comparison and R6-C3 interaction traces. R6-C4 is next. All stages remain theoretical. A stage is complete when it identifies a decision-relevant question, compares viable candidates, explains failure modes and defines later falsification. No arbitrary quota of tasks, frameworks or references.

| Stage | Question and candidates | Deliverable / exit |
|---|---|---|
| R6-C2 Scene data structure and commit | Compare current BTreeMap+Arc COW, persistent structures, arenas/SlotMap with generations, selective ECS/SoA, dirty tracking, immutable snapshot/ArcSwap or RCU-style publication, double/triple buffering, command buffers; separate storage, transaction and publication dimensions | Workload/complexity matrix including update locality, traversal, subtree moves, deletes, ABA, reclamation, resource lifetime, rollback, multi-root routing; select a candidate or identify the decisive unresolved assumption. No fixed schema yet. |
| R6-C3 Interaction and Motion | Direct manipulation, gesture arbitration, high-frequency vs reliable events, version coordination, scroll/IME, transition sessions, cancel/retarget/velocity, cross-Surface spatial continuity | State ownership and input/transition semantics tested by theoretical traces (including stale input, focus, nested scroll, partial completion); reuse existing Motion hard cases H01–H20. |
| R6-C4 Content preparation | Data vs Scene vs GPUI virtualization, bounded directional prefetch, cache tiers, decode/upload, resource reuse and memory pressure | Candidate data-window lifecycle, bounded preparation/cancellation rules; compare ordinary, large and variable-height lists, reversals, media and offline access. |
| R6-C5 Execution scheduling | SpiderMonkey owner affinity, App contexts vs threads/processes, GC, cancellation, priority, queue/backpressure, JS jobs, Rust services, hidden surfaces | Candidate topology and task/event classes with fault and resource boundaries. Cross-check #46 rather than repeat engine migration. |
| R6-C6 Frame pipeline | End-to-end input → local feedback or business → commit → activate → GPUI → GPU → display; VSync/variable refresh, deadline/invalidation, stale frame/queue handling | Frame/correlation model, bottleneck attribution and criteria for a GPUI gap. No independent rendering pipeline without evidence. |
| R6-C7 DevTools | Scope observations by App/instance/root/window/generation; correlate input/commit/layout/frame; replay, mock/fake/fault, pressure tests, evidence and debugger behavior | Required observations and future tests using real Host path, not a second driver or fake production proof. |
| R7 handoff | Review findings vs application and Shell/Skin architecture | Compact recommended boundaries, rejected alternatives, open risks, later validation gates. Do not declare runtime implementation completed. |

### 6.1 R6-C2 — Scene storage, transactions and publication

**Decision under study.** Can small changes stay local while a Window, a second mount and an inspector read different complete revisions? First compare sharing one immutable committed revision end to end with the current copies. Keep ordered mutation batches as the unit of validation. For sparse writes, compare a persistent ordered map against the same shared-revision design with today's map. The decisive unknowns are the realized node count, edit locality, callback count and how long readers retain old data. No container, dependency, transport or thread assignment is selected here.

#### What a revision costs today

The Cavetto links refer to the §3 baseline. The frequency and frame cost of each path remain unknown.

| Boundary | Evidence | Consequence |
|---|---|---|
| Producer and bridge | [JS flush](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/shared/scene.js#L85-L100) takes the queue before emitting. Its binary branch encodes JSON. The [native callback](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-hermes-bridge/src/lib.rs#L476-L509) parses an array and applies it. The [Web message handler](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/platforms/web/cavetto-web-runtime.js#L962-L998) queues telemetry and calls [the Web Host](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-gpui-web-host/src/lib.rs#L177-L210), which applies the batch and walks nodes. | Separate transport, validation and publication. Rust rollback alone cannot rewind the producer. A queued telemetry batch does not prove acceptance. Native shared ownership does not cross a Web worker message boundary. |
| Candidate | [Scene and apply_mutations](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-scene-mutation/src/lib.rs#L277-L354) decode first, skip empty batches and clone the Scene for nonempty ones. [Writes and moves](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-scene-mutation/src/lib.rs#L404-L498) use node copy-on-write, ancestor checks and ordered child vectors. | A failed suffix discards the candidate. A successful nonempty batch advances one revision. The clone copies every map entry, Motion log handles, track and identity collections and diagnostics. A first write to a shared node also copies its owned fields, including any large child vector. |
| Publication and paint | [Native dispatch](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-dev-host/src/lib.rs#L360-L379) copies under the shared lock and syncs inspector data there. [RootHostView](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-dev-host/src/lib.rs#L2015-L2088) copies for render and paint evidence. [Click handlers](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-gpui-host-renderer/src/renderer.rs#L1096-L1125) and [virtual lists](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-gpui-host-renderer/src/renderer.rs#L1356-L1384) capture Scene clones. | With N resident nodes and C such captures, copying map entries alone can cost Θ(C × N) per build. Node payloads remain shared. Measure capture count and lifetime even on frames without new commits. Changing only the writer leaves these copies. |
| Activation | [Host synchronization](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-gpui-host-renderer/src/host_state.rs#L229-L338) constructs a live ID set, checks old entries and walks nodes. [Rendering](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-gpui-host-renderer/src/renderer.rs#L449-L461) calls it. | A cheap revision handle still leaves reconciliation, GPUI element construction and layout. Separate structural changes from time, environment and input changes that can require work at the same revision. |

#### Workload and complexity matrix

N counts stored nodes, including detached records still present. V counts nodes visited through child IDs, K distinct records written, H ancestors checked, D total siblings of affected parents, S nodes pruned and T live tracks. Assume bounded key comparisons and fixed branching factor. Charge candidate creation once per nonempty batch in the current map column, including moves and deletes. Add decoding, payload copies, secondary indexes, diagnostic scans and destruction to the structural costs below. The candidates keep ordered child vectors so storage comparisons do not silently change move semantics.

| Workload | BTreeMap with Arc nodes | Persistent ordered map with path copying | Generational arena / SlotMap |
|---|---|---|---|
| Sparse edits to K records or repeated writes to one leaf | Θ(N) candidate map clone, then O(log N) lookup per edit. Up to K first-write payload copies. | O(1) root share, O(log N) path per edit. A private batch can reuse already copied paths. Scattered edits share fewer paths. | O(1) direct indexed lookup with generation check. A local-ID translation table adds its own cost. Isolated writes need an overlay, undo log under exclusive access, or private pages. |
| Read or replace most nodes | Ordered scan Θ(N), traversal O(V log N). A fresh bulk build can avoid copying obsolete rows. | Similar traversal, with indirection and path allocation. Repeated point updates can lose to a fresh build. | Direct traversal O(V) with valid handles. Flat scans may visit vacant slots. Dense storage improves scans at the cost of a handle mapping. |
| Move a large subtree | O((H + 1) log N + D) plus copied payloads. Relink the root, preserve descendants. | Same ancestor and vector work plus copied paths for changed records. | O(H + D + 1) with direct handles. Stable slots do not solve wide sibling reorders. |
| Prune S nodes, then reuse IDs | O(S log N) map removals plus up to O(S × T) track inspection in [pruning](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-scene-mutation/src/lib.rs#L367-L402), before track removals. Numeric reuse needs an incarnation check. | Point removals copy affected paths. Old readers keep removed data alive. A per-node track index helps only if maintained transactionally. | O(S) direct slot removals before index cleanup. Increment slot generation on reuse, retire slots before wrap. Previous readers still need their old version. |
| Late invalid operation, stalled reader | Discard candidate, including its copied index. Sharing a published handle bounds copies per reader but each distinct retained map still costs Θ(N). | Discard private root, reclaim unique paths after last use. Dense edits across many retained revisions can still approach full copies. | Undo must cover edges, free list, generations and side effects. Page copy-on-write charges every touched page, even for a single scattered edit. |

Selective ECS / structure-of-arrays storage could pack frequently scanned typed values when many nodes share a component. It adds joins for hierarchical reads, version alignment across columns and cleanup on moves or deletion. Consider a derived projection only if profiles isolate that scan. Keep ordered topology authoritative. Motion sampling already has a separate owner.

Mechanism references for these comparisons include Rust [Arc](https://doc.rust-lang.org/std/sync/struct.Arc.html), [persistent OrdMap](https://docs.rs/im/latest/im/ordmap/struct.OrdMap.html) and [SlotMap keys and storage](https://docs.rs/slotmap/latest/slotmap/). Costs above describe the stated models, including work outside each collection.

#### Candidate transaction and activation rules

Keep storage details inside Scene. Consumers need a stable read view, ordered child access, scoped lookup and a way to reconcile changes since a known revision. Exposing [the concrete node map](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-scene-mutation/src/lib.rs#L673-L679) couples Host scans to that representation. A later replacement should preserve deterministic diagnostics and child order without making slot keys, lock guards or a choice of backend part of the producer protocol.

1. **Scope at admission.** Bind a trusted producer channel to an App instance, logical root and generation. Serialize commits per root. Distinguish a node incarnation from its local number and a listener registration from that node. A mount has its own Window, lifetime, activation cursor, focus and capture. Two mounts may share immutable logical data. Independent roots can both have node 1 and revision 7.
2. **Check the base.** An ordered command buffer describes edits relative to one committed revision. Admit a delta only against that root's current generation and exact base. A recognized retry of the same transaction returns its prior outcome without replaying effects. Reject conflicting reuse, unknown old requests and gaps. Report the expected base, pause dependent deltas and request replay or a complete validated checkpoint. Bound retry history and outstanding bytes per root. Reserve capacity for recovery and terminal outcomes.
3. **Stage privately.** Decode within limits, apply in order against the candidate, validate parentage, anchors, cycles, references and resource permissions. Track old and new parents, sibling order, changed fields, ID index entries, listener lifetimes and Motion effects. Resolve detached subtrees at batch end so reattachment preserves identity. On failure discard all staged changes, including counters and effects. If the producer has advanced, rebuild from its authoritative state or retry from the acknowledged base. An empty batch creates no revision.
4. **Commit together.** Publish a single immutable value containing the logical revision, generation, consistent derived indexes, change coverage and the ordered effect boundary. Acknowledge logical acceptance separately from each mount's activation. Keep inspector formatting and retirement outside the publication lock. A recoverable missing image may use a declared placeholder. Missing required state keeps the previous valid mount active until recovery, cancellation or explicit failure.
5. **Activate on the UI owner.** Acquire once per mount at a safe GPUI update boundary. Reconcile from the *active* revision. If the change set covers only the last step, compose an unbroken range or perform full reconciliation against the new state. Preserve local input epochs for surviving owners. Bind callbacks and layout evidence to the selected revision and mount. Keep ordered effects through the corresponding boundary, tracking consumption per intended recipient. Single business outcomes have one owner even with two mounts.
6. **Retire independently.** On teardown revoke input and cancel pending work first. Exit visuals can retain read-only resources. Release CPU data after the last reader, UI objects on their owner, and backend resources according to GPUI's lifetime rules. Bound retained bytes, revisions and reader age. Expire optional inspector history first, then backpressure admission or cancel a stalled mount explicitly. Never reuse pinned memory. A proposed cross-root transition can select a ready tuple of revisions on one UI owner or abort as a group. Independent Windows have no assumed simultaneous display guarantee.

#### Publication choices

| Mechanism | Useful when | Risk |
|---|---|---|
| Short lock around one shared immutable handle | Simple control for measuring the cost of copying and contention separately. Clone the handle under lock and drop the displaced handle outside. | Final release may still be expensive on the last reader. One handle per callback still incurs ownership traffic. |
| [ArcSwap](https://docs.rs/arc-swap/latest/arc_swap/) or similar atomic replacement | Many native readers contend on handle acquisition. Load the whole revision once. | Separate loads can pair a tree with the wrong revision. Atomic exchange supplies neither ordered effect delivery nor a retention bound. |
| RCU-style reads with [epoch reclamation](https://docs.rs/crossbeam-epoch/latest/crossbeam_epoch/) | Short, predictable read sections with demonstrated reference-count pressure. | A suspended reader can defer reclamation. A callback surviving several frames needs durable ownership. Avoid carrying a read guard through asynchronous work. |
| Double or triple buffering | Predictable fixed-size data with explicit reader release. A third slot can absorb one more outstanding version. | A slow reader can occupy any slot. Reusing a stale buffer requires catching up its base or rebuilding. More slots increase memory and cannot guarantee progress. |
| Bounded command queue to a sole owner | Transferring changes cheaply across an isolation boundary such as Web. | Replay moves work to that owner. Dropping a dependency corrupts later edits. Backpressure or explicit resync is required. Avoid replaying unbounded work on the UI path. |

With synchronized publication and notification, the consumer can coalesce wakes by clearing the pending flag and rechecking the published revision before sleeping. A complete snapshot can supersede intermediate **state** only after accounting for deletions, ordered commands, acknowledgements and cancellation. A checkpoint needs a known effect cursor plus outstanding obligations or an explicit terminal reset. A tree alone cannot recover missed one-shot commands.

#### Counterexamples to check before choosing a representation

These traces predict outcomes from source inspection and specify future checks. They have not been executed.

| Trace | Expected result and reason |
|---|---|
| Remove x, reattach under y, submit Motion, then insert before a missing anchor | Reject the whole batch. Tree, diagnostics, operation count, revision, Motion sequence and Host state remain unchanged. Without the bad suffix, x survives as the same incarnation. Extend the existing [move](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-scene-mutation/src/lib.rs#L1106-L1135) and [rollback cases](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-scene-mutation/src/lib.rs#L1173-L1214). |
| Commit an image without src, then set only src | A full recomputation clears MissingImageSource. The [diagnostic trigger list](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-scene-mutation/src/lib.rs#L317-L351) omits src although [the check reads it](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-scene-mutation/src/lib.rs#L611-L654). The baseline can retain a stale diagnostic. Compare incremental results to full derivation, including both owners of a duplicate public ID. |
| Mount at 7, delete node 4 in 8, recreate 4 in 9, activate 9 directly | Reject an old click, clear old capture and never inherit focus solely by numeric equality (ABA). [JS listener replacement and dispatch](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/shared/scene.js#L320-L383) can change a callback without changing the enabled bit. Test listener replacement separately from node reuse, including reload with the same IDs. |
| Reader at Motion sequence 1000, writer reaches 4097 from an empty log | [Trimming](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-scene-mutation/src/lib.rs#L356-L365) leaves 2050–4097. [Filtering by cursor](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-scene-mutation/src/lib.rs#L685-L695) and the Host loop above can advance past missing 1001–2049. Detect the gap before applying the suffix. Recover or cancel explicitly, with no duplicate completion. |
| A accepts 7→8, loses its reply, then receives a retry and 9→10 while B continues | Return the prior result for the exact retry. Hold A at 8 until 8→9 or resync. B progresses independently. A lagging second mount must not label its painted 7 with logical 8. |

**Smallest decisive future comparison.** Start with a one-leaf edit and a subsequent unchanged frame. Replay identical edits and reads on the real Host, first with current copies, then shared handles throughout with the same map. Compare a persistent index under identical publication and validation only if candidate construction still matters. Vary N independently of visible count and C. Include a single text edit, clustered and scattered edits, wide reorder, deep move, subtree removal, full replacement and a reader held across commits. Check topology, diagnostics, delivery order and resource retirement before comparing timings. Record allocated and retained bytes, last-release time, lock wait/hold, validation, reconciliation and activation tails alongside §7 frame evidence (IR03, IR05, IR06, IR09, IR10, IR14, IR18).

Keep the shared-handle control if writer cost is small after removing repeated copies. Favor path copying only if sparse edits improve end-to-end tails within the memory budget. If dense scans dominate, compare an arena or typed projection. If sibling shifts dominate, study child ordering separately. If contention remains, isolate the exchange mechanism before adding reclamation complexity. Section 6.2 applies these lifetime and revision rules to input and Motion.

### 6.2 R6-C3 — High-frequency interaction, Motion, gestures and navigation

**Question.** Which responses can continue while an App is busy without losing the user's intent when a newer Scene arrives? Consider a user dragging a sheet above a scrolling list. The finger reverses, a stale App refresh arrives and the user opens a different page before the sheet settles. Three decisions have different owners. GPUI routes the interaction, the Host coordinates local feedback through Motion, and the authorized navigation owner decides which page survives.

| Candidate | Where it works | Failure under pressure |
|---|---|---|
| App decides each update | Custom semantics that require business state, explicit veto or a lossless trajectory | App stalls delay feedback. Replaying queued positions after release can move the control backwards. |
| Host completes the interaction locally | Focus, ordinary scrolling and bounded behavior with known limits | An arbitrary drop, purchase or route change can require permission or rejection. A visual endpoint cannot authorize it. |
| Host previews, owner resolves | A declared slider, drag or interactive transition with a reversible preview and a defined rejection path | Requires scoped acknowledgements, bounded pending state and interruption rules. Without those, prefer the App path for that action. |

**Working recommendation.** Choose per action. Reuse ordinary GPUI behavior first. Use cooperative preview only when the owner can describe valid local movement and how to recover. Keep arbitrary App code off the UI owner. Apply §6.1 identity and commit rules without assuming a wire format. The [Framework Host Contract](FRAMEWORK_HOST_CONTRACT.md), [Motion ownership and sessions](MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md#64-property-ownership-and-interruption) and [Motion design system](design-system/MOTION.md) remain authoritative.

#### Source audit and limits of existing evidence

| Pinned baseline | Observation | What a future test must distinguish |
|---|---|---|
| [Event dispatch](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-gpui-host-renderer/src/host_state.rs#L498-L555) and [listener replacement](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/shared/scene.js#L320-L383) | The Host increments a sequence per enabled recipient and writes `event_seq * 1_000` into the timestamp. JS can swap a handler while the enabled bit stays set. | One physical sample can produce several dispatch records. Sequence spacing cannot measure release velocity or input latency. Check the registration lifetime again before delivery. |
| [Key handling](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-gpui-host-renderer/src/renderer.rs#L1186-L1243) and [value synchronization](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-gpui-host-renderer/src/host_state.rs#L273-L283) | Key edits increment a local epoch. The displayed value can be replaced after a 50 ms quiet period, moving the cursor to the end. | A late refresh can pass that time check without acknowledging the edit. Character append/backspace does not demonstrate marked text, selection replacement or IME cancellation. |
| [Scroll elements](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-gpui-host-renderer/src/renderer.rs#L941-L943), [native replay](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-dev-host/src/lib.rs#L1637-L1684), [Web replay](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-gpui-web-host/src/lib.rs#L434-L487) | Ordinary elements use a GPUI ScrollHandle. Replay directly advances Motion's [drag and scroll state](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-motion/src/domain.rs#L249-L377) for a supplied owner. The arbitrator holds one owner and returns its last computed velocity on release. | Exercise actual routing, stationary holds before release and multi-pointer ownership separately. The [Host pointer-move injection](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-dev-host/src/lib.rs#L1865-L1898) supplies no pressed button. Verify capture during a real held drag. |
| [Android input](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-gpui-android-backend/src/android/platform.rs#L224-L285) and [Back handler](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-gpui-android-backend/src/android/window.rs#L348-L360) | Touch IDs, logical coordinates and cancellation reach GPUI's input entry point. The Back key path invokes a discrete callback. | Neither a synthetic pointer sequence nor the key callback establishes system progress delivery. Check each platform's actual gesture ownership and cancellation. |
| [Track interruption](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-motion/src/domain.rs#L840-L861), [H10 test](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-motion/src/lib.rs#L78-L158) and [session sampling](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-motion/src/domain.rs#L1369-L1405) | Same-track retargeting can inherit value and velocity. Shared bounds use a spring from the source with zero initial velocity. Progress before settling uses x/y displacement only. | A size-only change can have moving edges with zero reported progress. Check interactive progress and the derivative of the rendered bounds independently. |
| [Session creation](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-motion/src/domain.rs#L1086-L1145), [layout updates](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-motion/src/domain.rs#L658-L668), [active count](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-motion/src/domain.rs#L1493-L1503) and [frame requests](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-gpui-host-renderer/src/renderer.rs#L534-L542) | A supported session can start without a source snapshot. Later layout updates fill the target in existing sessions. Sampling skips a missing pair while the session can still count as active. | Trace stalled preparation and idle wakes. A late target can also start partway through elapsed spring time. Require an explicit readiness decision before starting the settling clock. |
| [Proxy drawing](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-gpui-host-renderer/src/renderer.rs#L598-L612), [reduced-motion submission](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-motion/src/domain.rs#L895-L907) and [tween sampling](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-motion/src/domain.rs#L1271-L1284) | The shown proxy draws a styled rectangle. Changing a spatial track to a short tween still interpolates its values. | Verify actual participant pixels and accessibility ownership. A short spatial tween alone does not establish the required opacity fallback or immediate finish. |

#### From a physical sample to a reliable outcome

- **Route once.** Use GPUI's target for the effective transform, clipping and modal scope at dispatch. Associate the sample with its Window, mount, root generation, node incarnation, listener lifetime and interaction. Preserve the routed revision and available frame evidence. A newer logical revision alone neither invalidates a surviving target nor authorizes a replacement. A public ID cannot rescue a stale callback.
- **Arbitrate before compressing.** Respect system reservations and text selection. Use declared axis, priority, failure and simultaneous-recognition rules among eligible participants. A provisional press may paint immediately. Admit simultaneous pan, zoom and rotation only for a declared group, with a shared pointer set and a stable local origin. Once an incompatible drag wins, cancel the press and suppress its click. Capture through supported GPUI mechanisms. On unexpected capture loss, focus loss, removal or OS cancellation, terminate the affected interaction once and clear pressed state. A normal capture release after up creates no second outcome.
- **Separate samples from obligations.** Recognize against timestamped actual samples in a consistent coordinate space. Use a bounded recent history for velocity, discount stale motion after a hold and mark timing unavailable when clocks are unsuitable. Prediction is reversible. After recognition, collapse replaceable absolute observations per interaction. Accumulate compatible relative deltas only when doing so preserves their meaning. A reversal at a boundary may change the owner even when the net delta is zero. Preserve ordered samples for path-dependent actions such as drawing.
- **Bound delivery.** Keep down, ownership changes, composition boundaries, final values, up/cancel and semantic outcomes ordered. Flush the last required sample or include it with the terminal record. Do not merge across owners, pointer sets or phases. Reserve terminal capacity at admission. If lossless delivery cannot continue, stop accepting new work for that stream and expose cancellation or resync. Never block GPUI waiting for JS. An accepted business operation retains its own resolution even if the preview disappears.
- **Reconcile by cause.** Track the newest local edit separately from the latest acknowledged edit and Scene revision. An older acknowledgement can retire covered work while preserving later local changes. An explicit override, rejection or programmatic scroll needs its own scope, precedence and cancellation behavior. If a rejection invalidates later edits, rebase only with a valid transformation, otherwise request authoritative state. Keep marked text and selection with the native input owner until commit or cancellation.

The [W3C Pointer Events specification](https://www.w3.org/TR/pointerevents3/) distinguishes capture loss, cancellation, coalesced samples and predictions. These concepts inform the traces below. Actual inputs available through GPUI remain target-specific.

#### Motion handoff and navigation

**Nested motion.** Account for each axis in order. Offer pre-scroll to eligible ancestors, apply the remainder to the child, then offer only the unconsumed part to the parent. Apply resistance once at the declared boundary. On release, allow pre-fling interception, then one owner of decay per axis. At a boundary transfer only the remaining velocity in the receiving coordinate space. When GPUI or the platform already supplies momentum, observe the resulting offset and avoid a second fling. If consumption cannot be observed reliably, keep ordinary scrolling and report custom chaining as unverified.

**One writer per channel.** During direct manipulation, feed the existing Signal/Interactive Driver from actual displacement or observed GPUI scroll position. Do not integrate a second offset for the same scroll. At release or interruption, sample the effective value and its velocity at the same instant, then transfer the channel through the [Property Mixer](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-motion/src/domain.rs#L1430-L1452). Preserve position and compatible velocity through retargeting. Explicitly resolve incompatible units, constraints, additive composition and accessibility overrides. A timeline and a drag cannot both replace the same channel merely because their callbacks arrive in that order.

For a horizontal transition of fixed positive width W, a signed displacement d from the starting edge gives progress `clamp(d / W, 0, 1)`. Inside that range the progress velocity is `v / W` per second. For example, 120 logical pixels into 300 at 600 pixels/s gives 0.4 and 2/s. On resize, rebase from current visible geometry and transform the velocity into the new space. At a hard limit discard outward velocity unless overscroll is explicitly allowed. Keep finger velocity separate from the opposite sign used by a scroll offset. These are illustrative conversions, not navigation thresholds.

**Who decides Back.** [UIKit interactive transitions](https://developer.apple.com/documentation/uikit/uipercentdriveninteractivetransition) separate updating progress from finishing or cancelling. [Android's system callback](https://developer.android.com/reference/android/window/OnBackAnimationCallback) distinguishes start, progress, cancellation and invocation. For an OS-owned sequence, respect its decision and avoid a competing recognizer or second pop. With discrete Back only, offer the discrete action. For an App-owned edge gesture, the owner may use projected displacement and velocity to select a proposed endpoint, subject to its route policy. Resolve vetoes before irreversible actions. Never infer acceptance from visual progress.

| Motion design phase | Candidate responsibility and exit |
|---|---|
| Created → prepared | Bind the route attempt, source focus, authorized participants and layout snapshots in one Window coordinate space. Include transforms, clips, scale and layout generation. If the target is late, keep a valid source or pending UI, wake on readiness and bound the wait. On expiry choose a declared fallback or fail. |
| Running | Drive the group with one progress value. Keep the source as semantic owner during reversible preview. Give the active gesture exclusive capture where supported. Inert exit visuals receive no callbacks or duplicate accessibility focus. A reversal changes direction within the same attempt. |
| Settling | Store the route decision separately from spring completion. For a pending App decision, keep feedback reversible. A new action may interrupt and inherit current presentation. After an authoritative commit, returning is a new route request. Late replies to superseded attempts cannot pop again. |
| Committed, cancelled or failed | On commit activate the ready destination or its declared pending view and transfer focus and accessibility once. On cancellation restore the live source and valid prior focus, otherwise use the current focus scope. A visual failure after route acceptance must keep that route and present its fallback. Resolve each attempt once and release capture, callbacks, pins and proxy resources according to §6.1. |

For shared elements, match a stable semantic key and explicit instance within the authorized domain. Cross-App composition requires bounded handles exported by each provider. Never search another App's private tree. Reject ambiguous matches. Select an available live, resource or snapshot proxy with explicit input policy. If the source is recycled, retain only an authorized independent visual or fall back. Cross-Window composition remains capability-dependent.

#### Theoretical traces and falsification

The following traces reuse the [existing Motion stress matrix](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/docs/MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md#L423-L448). They describe expected behavior for later checks. No scenario was run.

| Scenario | Sequence | What would falsify the candidate |
|---|---|---|
| IR01, IR02, IR06, IR13 | A drag starts while JS is busy. Moves 1–8 produce local feedback. An App refresh acknowledges only 3. Up carries 8, then the provider rejects the drop. | A jump to 3, a move delivered after up, duplicate business work, or a visual success left after rejection. Compare App-only and cooperative paths under the same stall. |
| IR06, IR08 | Edit 11 starts composition. Revision 42 covers edit 10 and arrives 80 ms later. Commit the marked text once, then replace the listener before a queued event arrives. | Lost selection, overwritten composition, duplicate committed text, or delivery to the replacement listener. Repeat with focus loss and native IME cancellation. |
| H06, H08 · IR02, IR12 | For +30 units in one normalized direction, the header consumes 6 before the list, the list reaches its boundary after 16 and the sheet consumes the remaining 8. Reverse before release. Repeat with a wheel and a trackpad momentum phase. | Signed input differs from consumption plus residual, two owners start a fling from the same velocity, or OS inertia gets a second simulation. Check each axis and boundary handoff separately. |
| H09 · IR08, IR13 | One finger starts a press. A second joins an allowed pan/pinch/rotate group. Lift one, rebase the survivor, then lose capture over a clipped target. | A phantom click, centroid jump, motion after cancellation, or routing through a clipped proxy. Unavailable multi-touch stays explicitly unsupported. |
| H04, H05, H18 · IR07, IR09 | Begin A→B, reverse halfway, receive system cancellation, then request C while B becomes ready. Repeat with Back invoked and a duplicate completion. | B steals focus after cancellation, a late completion pops C, or progress alone changes the stack. Verify the [modal focus restoration path](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-gpui-host-renderer/src/renderer.rs#L475-L530) separately from route ownership. |
| IR09, IR18 | Start with missing source geometry while a second Surface animates. Deliver only the target snapshot, let the preparation window expire, then deliver the obsolete source. | The blocked attempt drives an idle frame loop, starves the other Surface, or revives after fallback. Check frame requests again once the second Surface settles. |
| H01, H02, H03, H17 · IR09, IR14 | Two shared participants leave a provider Surface. One reaches its target, the other loses its virtualized source. Repeat with the provider revoked after route acceptance. | Partial visual completion commits the group, a recycled row receives input, private content survives revocation, or the accepted route is lost. Check [eviction behavior](https://github.com/tims-SP/Cavetto/blob/caa65ac486a665d41239f23844fe1918a46da97d/crates/cavetto-motion/src/domain.rs#L670-L709) and cleanup counts. |
| H07, H10, H11, H15, H16, H19 · IR11, IR12, IR13 | Reorder a text row during drag, reflow the label, resize the Window and retarget the spring while a state machine and timeline submit changes. Repeat with a stationary hold before release. | Position or compatible velocity jumps at handoff, stale velocity causes a fling, or an undeclared writer wins without a diagnostic. Compare samples on both sides of the same handoff time. |
| H12, H13, H14 · IR08, IR19 | A masked, transformed card passes under a blurred overlay. Probe visible and clipped points before and after layout changes. | Actual GPUI routing disagrees with effective presentation, or an unsupported effect silently changes the interaction surface. Check visual and input evidence independently. |
| H20 · IR07, IR20 | Enable reduced motion during a partially settled navigation, then repeat during cancellation. | Spatial motion continues instead of the documented opacity or immediate finish path, a second outcome occurs, or focus and accessibility diverge. |

**Decisive future check.** Compare the same gesture with a responsive and a stalled producer. Record sample time and origin, actual recipient, capture changes, consumed deltas, edit acknowledgements, resolved channels, route outcome, final focus and retained resources. Separate deterministic Motion replay, GPUI-dispatched input and physical-device evidence. If a preview changes business semantics, keep that action App-owned. If public GPUI APIs cannot expose a required signal, document the smallest failing case and viable fallbacks per target before proposing an extension.

R6-C4 takes up the preparation and eviction of destination content. R6-C5 covers delivery budgets under load. R6-C6 and R6-C7 cover frame timing and trace correlation. Gesture thresholds, per-platform support and measured responsiveness remain open.


## 7. Future validation plan (not executed)

Use identical application semantics and actual Host path. Compare before/after on representative hardware across supported targets. Record source revision, build/profile/engine, device/OS, resolution/refresh, workload size, cold/warm conditions, repetitions, distributions and resource pressure. Preserve failing evidence; use existing debug-first tools (mock, fake, fault, trace, scenario/replay, real Host input and frame capture) rather than a second test runtime. Separate real hardware input from Host-injected input and logical evidence from GPU/display evidence. Missing physical presentation evidence stays unavailable, not zero or inferred from commit.

| ID | Pressure / scenario | Future acceptance question |
|---|---|---|
| IR01 | JS busy 100 ms | Does immediate Host feedback remain timely? |
| IR02 | JS busy 500 ms | Does already-committed content scroll/animate while UI is runnable? |
| IR03 | 100,000-item list, rapid scroll | Coverage, bounded data/Scene memory, frame pacing |
| IR04 | Concurrent image decodes | No excessive interaction delay or memory spikes |
| IR05 | Multiple Apps committing at once | No cross-root interference, queue growth or starvation |
| IR06 | Stale App result during drag | No stale overwrite; correct final business state |
| IR07 | Reverse navigation mid-transition | Correct commit/cancel, focus and continuous visual feedback |
| IR08 | Click moving/transformed/clipped element | Real visible target and owner receive event |
| IR09 | Target Surface slow to prepare | Keep valid source or honest pending UI; no infinite activation wait |
| IR10 | App hangs/errors | Other apps and recovery path remain usable; actual execution/resource cleanup separately verified |
| IR11 | Repeated spring retarget | Position/velocity continuity, settle correctly |
| IR12 | Release gesture at different velocities | Motion inherits velocity when applicable |
| IR13 | New input during animation | Appropriate interaction not blocked by obsolete transition |
| IR14 | Cross-App shared element | Correct identity, lifecycle, no private object sharing |
| IR15 | Refresh rate changes | Consistent elapsed-time motion, stable pacing |
| IR16 | Many images enter view | Decode/upload stage cost, coverage, hitch duration |
| IR17 | Fast scroll reversal | Cancel/replace stale preparation, reuse valid cache |
| IR18 | Multiple animated Surfaces | Resource contention, scoped effects and frame pacing |
| IR19 | Blur, clip, blend and complex effects | Actual GPUI/GPU cost; correct rendered effect and hit test |
| IR20 | Reduced motion | Correct semantic result, accessibility, focus and cancellation |

Metrics: input-to-first-visible feedback and input-to-semantic result (separate); frame-time and presentation interval P50/P95/P99; missed deadlines/dropped frames; Hitch Time Ratio (total extra late-frame milliseconds divided by active interval seconds); JS queue wait/execute/GC, Scene validation/publish/lock, Host layout/paint, GPU submit/complete/present (as available); visible content coverage and blank area/time; continuity position/velocity error; activation latency; queue depths, RSS/heap/native/cache/GPU memory, CPU and idle power. A 60Hz period is 16.67 ms and 120Hz is 8.33 ms, not a budget available to every stage. No fabricated thresholds or speedup numbers; set hardware/workload targets before future tests. Apple hitch metric is a reference, not a universal platform acceptance threshold.

## 8. Open issues and stop boundary

- The proposed comparison in §6.1 leaves the storage choice, retention budgets and cross-root activation guarantees open.
- A bounded Host interaction path is not proof of independent rendering when GPUI's own UI owner stalls.
- SpiderMonkey execution topology and interruption/GC cost remain unverified; do not inherit Hermes results.
- GPUI capability exposure for independent visual updates, touch prediction, presentation timestamps and cache preparation differs by target; identify specific missing behavior before changing GPUI.
- Existing Motion specification and implementation may already cover many needs. Do not make a second Motion system or duplicate its hard-case matrix.
- All quantitative benefits remain hypotheses; no runtime or benchmark was executed for this PR.

Stop this research at a coherent R7 handoff once further investigation no longer changes an architecture decision. If actual feasibility cannot be settled from theory and source inspection, record the smallest decisive future experiment instead of assuming success or expanding scope. Promote only independent behaviors with owner, contract and acceptance criteria through the existing feature inbox/catalog process. Keep current catalog status and implementation roadmap unchanged until implementation is separately approved.
