# Cavetto Core Implementation Plan — R9 proposal

- **Status:** Proposed implementation and acceptance sequence, research complete at the responsibility level. No authorization to start production development; no new tests performed here.
- **Design:** [Core architecture](CAVETTO_CORE_ARCHITECTURE.md). Baseline main `09101cb373805296a5c1703001e9eceed81394f0`.
- **Status authority:** [Product catalog](product/catalog.json). Existing DevTools implementation plan and independent PRs remain their owning workstreams. Do not reinterpret these phase labels as FTR IDs or new verification status.

## 1. Source-to-target map

Current main has 70 catalog features (67 marked implemented, 3 not started) and no DOM-ECO Feature records. These are catalog statuses, not re-run evidence. The native Dev Host currently loads one Bundle, starts one JS worker/SceneRuntime and publishes a single shared Scene; Android/iOS reuse that path. Web uses a dedicated JS Worker with UI Host in the browser. A single-app development path is not production multi-app Core. Previous Hermes multi-VM/Scene and browser prototype results are historical/limited, not SpiderMonkey or production validation.

| Existing component/path | Candidate treatment and rationale |
|---|---|
| cavetto-hermes-sys, cavetto-hermes-bridge, HBC toolchain / Web Hermes worker | Replace through #46 after its verification gates; preserve working baseline/evidence until replacement passes, then remove retired active paths. No permanent dual production engines. |
| renderers/solid.js, shared/scene.js, UI Kit | Keep useful Solid/component semantics; migrate bridge/Scene consumers as necessary; no legacy protocol adapters merely to minimize diff. |
| cavetto-scene-mutation | Retain atomic revision/ownership correctness; data structure and publication may be redesigned by #47. |
| cavetto-gpui-host-renderer, cavetto-motion | Retain useful actual Host/motion semantics, scope multi-root state and cleanly refactor Cavetto adapters. GPUI itself is used whole; #44/#47 define boundaries, no speculative upstream split. |
| cavetto-dev-host, cavetto-dev-host-android, cavetto-gpui-web-host, iOS entry | Extract/reorganize actual reusable production execution/presentation and platform composition; one actual path with optional dev controls. Remove obsolete single-app assumptions where they block product. |
| cavetto-platform-core, cavetto-capability-gateway | Reuse provider/capability principles; implement trusted per-App subject, invocation/lease and lifecycle boundaries; verify actual handle release and OS policy. |
| cavetto-dev-runtime, cavetto-dev-cli, cavetto-dev-mcp, test SDK, evidence store, Redux DevTools | Keep useful control/evidence semantics; update target addressing, engine debug, protocol and tests in one path. Evidence stays separate from business data. |
| bench runners, examples, CI/tools | Preserve useful historical evidence and existing verified baseline until replacement. Update real acceptance and direct consumers when interfaces change. |
| Application Ecosystem (DOM-ECO) | Production app identity/install/activation, typed Feature/Resource/Task/Event/Surface coordination missing as a complete product. Implement only necessary behavior for vertical slice. |

Do not preselect crate names or force a new service per row. Distinguish current code, proposed contract and later proof. Use AGENTS and docs_catalog context/impact on actual changed contracts. In-source permission map keyed by capability ID and single-Scene assumptions are known migration gaps; no claim that current single-app host leaks between already running production Apps.

## 2. Dependency sequence

Core stages C0–C6 below are local product planning labels, not the DevTools R0–R7 or responsiveness R6-C1–C7. They describe dependencies/exit evidence, not a waterfall requiring all optional tests before useful progress. Work can overlap when it does not assume an unresolved boundary. This sequence selects the Foundation Apps Phase E three-app slice; the broader five-application examples in Ecosystem section 16 are later stress cases, not mandatory first-slice dependencies.

| Stage | Problem and deliverable | Necessary exit evidence / why it matters |
|---|---|---|
| C0 — baseline & feasibility | Reconcile owning docs/PRs, select actual platform/test targets, complete decisive engine viability gates from #46, identify minimal Scene/Surface/permission contracts for slice. | Engine can execute the required app/Host bridge on selected target; unresolved platform constraints recorded. Do not design full product around an unproven target; can prepare independent Rust contracts in parallel. |
| C1 — production execution foundation | Boot composition, verified artifact/install identity, independent App Instance/Generation, authorized Host capability and execution ownership, basic task/resource cleanup; optional dev attachment. | Two real trusted applications activate independently, no shared private globals/grants, real Host calls scoped; one app closes/reloads without stale authority. Headless path works without unnecessary GUI. Otherwise multi-app product cannot be trusted. |
| C2 — presentation & Shell | Multi-root Scene identity, Surface mount/unmount, real Host hit/focus/input, default Skin and minimal contrasting Skin, trusted recovery; frame/interaction contract from #47 as needed. | Two provider roots actually render and receive intended input in one Host; switching Skin retains unrelated business state, handles failure. Otherwise default Skin locks Core to one UI. |
| C3 — real app collaboration | Independently usable Feed Reader, Staging Board and File Manager; one Article reference and save Operation, provider picker, bounded resource transfer, typed receipts/Task watch, declared grant/cancel/conflict behavior. | End-to-end use with real content and real local/remote storage on a supported target; no hidden provider credential or caller DB mutation, result verified at actual destination. Otherwise Core is only a launcher. |
| C4 — durable lifecycle and recovery | Safe install/update/rollback compatibility, persisted app/selection/task metadata where declared, cancellation and unknown-result recovery, permission revoke and uninstall data policy. | Repeatable crash/restart and failure traces with correct outcomes; no stale handles, grants or false success. Otherwise continuous use risks data and trust. |
| C5 — cross-platform productization | Actual build/run/render/input and product-flow acceptance on Windows/Linux/macOS/Android/iOS/Web; truthful capability and OS differences, performance envelope, real DevTools replay. | Target-specific evidence matrix, no promotion by precomputed rendering or simulator-only distribution assumption. Do not block useful early target development on unrelated platform tests, but do not claim six-platform product readiness early. |
| C6 — expand by evidence | Remaining approved foundation apps and wider distribution only once slice evidence identifies necessary gaps. | New scope has real product need, owner, contract and acceptance; untrusted distribution has a suitable verified threat model/isolation. Not automatically in v0.1. |

C0 gates depend on #46 SM plan; C1/C2/C3 require specific application and authorization contracts; C4 and C5 build on real slice, with recovery tests embedded from C1 onward. Use #45 for Shell and #47 for responsiveness; they need not implement all future features before the slice. #44 only reserves optional backend boundary. If a decisive gate fails, narrow/revise the responsible contract or test next viable solution; do not add speculative subsystem to keep a schedule moving.

## 3. First vertical product slice

Start from a bundled or trusted installed release. Open the Feed Reader, retrieve a real feed, read an article, collect a reference into Staging Board, invoke File Manager's save Operation, choose local or configured WebDAV destination through provider-owned Surface, observe a real Task where asynchronous, obtain a typed receipt and verify actual saved content. Switch Skin or close/reopen view while work proceeds only if declared provider/platform lifetime permits. Use real user resource/permission paths with isolated test accounts/fixtures; tests must not expose private secrets. A test feed or controlled test server is allowed as input, but precomputed output/fake successful upload cannot satisfy real business acceptance.

Each app is usable independently and has its own data authority. The slice is narrow; it need not implement all future app feature sets or a global resource index. Initial real data types can be Article EntityRef and a bounded text/file ResourceRef; do not require generic CRM/media/model schemas. Large streaming and image edit stress follow when needed. Keep a real provider picker rather than duplicating file selection in Feed Reader. Minimal second Skin differs in presentation organization rather than merely color; it may be a test/reference Skin using the actual App/Surface contract. Default Skin navigation and visual details remain candidates from R4/R5, not frozen by this plan.

## 4. Acceptance matrix

The following are future gates, not completed tests or automatic Feature IDs. Promote only independent behavior through the catalog. For each result retain baseline/head, engine/build/target, real test path, logs, actual frame/receipt or data verification where applicable; classify missing evidence explicitly.

| Gate | Behavior to demonstrate | Negative or recovery case |
|---|---|---|
| K01 | Boot to usable selected Skin; launch real App, reopen activity | broken/missing Skin restores known selection or trusted recovery |
| K02 | Install verified artifact, resolve Feature compatibility, activate correct release | corrupt/untrusted package not registered; missing optional provider only affects its capability |
| K03 | Independent App Instance, private state and generation; authorized real capability | A grant not inherited by B, stale request/handle rejected after reload |
| K04 | Two actual provider roots mount, layout, render, focus, route input | overlapping local node IDs, cross-root capture/unmount and invalid stale listeners |
| K05 | Call declared Feature and show provider-owned picker with scoped intent | denied invocation, invalid resource, confused deputy and canceled picker |
| K06 | Collect Article reference and save real content; read/transfer resource correctly | expired lease, source modified, conditional write conflict when supported |
| K07 | Real async Task progress/watch and typed receipt, cancellation delivery | race between snapshot/subscription, slow observer, disconnect, cancel vs complete, unknown remote outcome |
| K08 | Switch Skin while unrelated app/task retains permitted state | failed activation, no private-state access, revoke mount or actual grant independently |
| K09 | Release/revoke actual active resource handles, bound memory/queues | app exception, non-returning execution, OS revoke, safe stop or honest limitation |
| K10 | Update to verified revision with correct state migration policy | interruption before activation, incompatible data rollback, no silent irreversible rollback |
| K11 | Uninstall/restore compatible provider with explicit data policy | independent user files retained, broken refs do not resolve by name |
| K12 | Authorized Agent observes/acts on real app, changes source/artifact and validates result | stale debug revision, prod cannot inherit dev authority; preserve first failure evidence |
| K13 | Actual desktop/mobile/Web product behavior across declared supported targets | suspend/rotate/resize/different input; unavailable capability has truthful fallback |
| K14 | Responsiveness and resource budget under representative workload | JS stall, slow content, concurrent commits, stale input, motion reversal; use #47 IR gates and existing H01–H20 cases as applicable |

Minimum slice demonstrates K01–K08 with needed failure paths and K09 boundaries appropriate for trusted apps; durable lifecycle hardening K09–K11 and full target productization K12–K14 are required before corresponding release claims. K12 DevTools should be available during development, not deferred until C5. Test security boundaries even in trusted first-party scope. Untrusted third-party safety is separate and must not be claimed by passing these alone.

## 5. Evidence and engineering workflow

Use real DevTools, CLI/MCP, Host input, state inspection, screenshot, mocks/fakes/fault injection, scenario and recording/replay as specified by owning contracts. Test with real native/browser Host; semantic direct invocation is separate from actual input, and logical scene is separate from rendered/display evidence. Use interactive CI runner SSH when it shortens feedback; do not start clean CI for every small diagnostic. Clean independent CI remains final acceptance. Record failures before changing tests, freeze meaningful regressions in owning suite, update actual consumers when clean-breaking. Track target Build, Run, Render, Input and product flow separately; not all platform APIs/background capabilities are identical. Performance uses distributions, stage spans, resource measurements and representative tasks, not single-point averages or invented thresholds. Do not inherit former engine's data as SpiderMonkey results.

## 6. Deferred scope and decision gate

Not initial product dependencies: comprehensive app marketplace/untrusted hot-loading, all six Foundation Apps at once, full Node compatibility, universal Skin editor, global workspace/route manager, global business DB or fulltext index, full automation engine, remote distributed runtime/Thin Host, alternate UI backend, TV/MCU targets, serialized VM heap. Asset distribution/Resource Center may start with verified local package/assets; gateway, OTA and multi-device resource supply expand according to real demand. Do not interpret deferral as rejection.

Open risks: SpiderMonkey six-target viability (especially iOS JITless and Web WASM), real multi-root composition and recovery, per-App permission/lease scope, interruption/OOM and platform execution constraints, storage migration atomicity/remote outcome uncertainty, Scene/frame costs. #46/#47 remain independent. Freeze architectural responsibilities and dependencies after review; exact implementation, API schemas and target performance thresholds follow decisive experiments and actual slice consumers. Stop expanding broad research after R9; reopen specific questions when evidence or user direction changes. No production work or new catalog status was performed in this planning step.
