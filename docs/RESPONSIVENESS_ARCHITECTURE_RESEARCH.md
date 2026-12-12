# Cavetto Responsiveness Architecture Research

- **Status:** Research draft; R6-C1 findings consolidated, R6-C2–C7 open. Not an accepted implementation contract or active implementation milestone.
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

Keep the workstream in this PR; expand the research ledger with evidence, alternatives and remaining questions, not independent duplicate roadmaps. R6-C1 is the consolidated reference/source audit. The following stages remain theoretical until separately authorized. A stage is complete when it identifies a decision-relevant question, compares viable candidates, explains failure modes and defines later falsification. No arbitrary quota of tasks, frameworks or references.

| Stage | Question and candidates | Deliverable / exit |
|---|---|---|
| R6-C2 Scene data structure and commit | Compare current BTreeMap+Arc COW, persistent structures, arenas/SlotMap with generations, selective ECS/SoA, dirty tracking, immutable snapshot/ArcSwap or RCU-style publication, double/triple buffering, command buffers; separate storage, transaction and publication dimensions | Workload/complexity matrix including update locality, traversal, subtree moves, deletes, ABA, reclamation, resource lifetime, rollback, multi-root routing; select a candidate or identify the decisive unresolved assumption. No fixed schema yet. |
| R6-C3 Interaction and Motion | Direct manipulation, gesture arbitration, high-frequency vs reliable events, version coordination, scroll/IME, transition sessions, cancel/retarget/velocity, cross-Surface spatial continuity | State ownership and input/transition semantics tested by theoretical traces (including stale input, focus, nested scroll, partial completion); reuse existing Motion hard cases H01–H20. |
| R6-C4 Content preparation | Data vs Scene vs GPUI virtualization, bounded directional prefetch, cache tiers, decode/upload, resource reuse and memory pressure | Candidate data-window lifecycle, bounded preparation/cancellation rules; compare ordinary, large and variable-height lists, reversals, media and offline access. |
| R6-C5 Execution scheduling | SpiderMonkey owner affinity, App contexts vs threads/processes, GC, cancellation, priority, queue/backpressure, JS jobs, Rust services, hidden surfaces | Candidate topology and task/event classes with fault and resource boundaries. Cross-check #46 rather than repeat engine migration. |
| R6-C6 Frame pipeline | End-to-end input → local feedback or business → commit → activate → GPUI → GPU → display; VSync/variable refresh, deadline/invalidation, stale frame/queue handling | Frame/correlation model, bottleneck attribution and criteria for a GPUI gap. No independent rendering pipeline without evidence. |
| R6-C7 DevTools | Scope observations by App/instance/root/window/generation; correlate input/commit/layout/frame; replay, mock/fake/fault, pressure tests, evidence and debugger behavior | Required observations and future tests using real Host path, not a second driver or fake production proof. |
| R7 handoff | Review findings vs application and Shell/Skin architecture | Compact recommended boundaries, rejected alternatives, open risks, later validation gates. Do not declare runtime implementation completed. |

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

- Storage/publication representation, revision retention, and exact cross-root activation semantics remain undecided.
- A bounded Host interaction path is not proof of independent rendering when GPUI's own UI owner stalls.
- SpiderMonkey execution topology and interruption/GC cost remain unverified; do not inherit Hermes results.
- GPUI capability exposure for independent visual updates, touch prediction, presentation timestamps and cache preparation differs by target; identify specific missing behavior before changing GPUI.
- Existing Motion specification and implementation may already cover many needs. Do not make a second Motion system or duplicate its hard-case matrix.
- All quantitative benefits remain hypotheses; no runtime or benchmark was executed for this PR.

Stop this research at a coherent R7 handoff once further investigation no longer changes an architecture decision. If actual feasibility cannot be settled from theory and source inspection, record the smallest decisive future experiment instead of assuming success or expanding scope. Promote only independent behaviors with owner, contract and acceptance criteria through the existing feature inbox/catalog process. Keep current catalog status and implementation roadmap unchanged until implementation is separately approved.
