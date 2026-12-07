# Feature Inbox

Staging area for candidate features, capability ideas, and gaps discovered during implementation or debugging before assigning permanent `FTR-*` IDs in [`catalog.json`](catalog.json).

## Promotion Criteria

Move an item from this inbox into [`catalog.json`](catalog.json) when:
1. Its owning `Domain` (`DOM-*`) and `Capability` grouping are clear.
2. It has a distinct behavioral boundary and independent acceptance criteria (not just an internal helper or config flag).
3. Its dependencies and governing contracts are identified.

## Open Candidates

## GPUI Rendering & Visual Effects (DOM-SCN)

See [Cavetto Rendering Capability & Visual Effects Roadmap](../RENDERING_CAPABILITY_ROADMAP.md).

Implementation references are consolidated in the roadmap: [GPUI-CE](https://github.com/gpui-ce/gpui-ce) for Scene filter boundaries, offscreen subtree isolation and backdrop filtering; [Sonora GPUI](https://github.com/sonorahq/gpui) for blur strategies, neighboring-layer merging, paint-only transforms and offscreen resource reuse; and the pinned [Zed GPUI v1.30.2](https://github.com/zed-industries/zed/tree/v1.30.2/crates/gpui) as the compatibility baseline. The roadmap records source-level findings, per-task difficulty, feasibility, limitations and acceptance evidence. These are reference implementations, not dependencies approved for wholesale replacement. This is a candidate task group owned by `DOM-SCN`; `DOM-UIK` consumes the resulting Host capabilities. These are not yet permanent `FTR-*` entries, and the priority order does not imply that every effect must be implemented.

Priority order:

1. **P0 — Audit and expose existing GPUI capabilities:** verify the pinned GPUI `v1.30.2` APIs and backend support; connect linear gradients, box shadows, and complete the bounded CustomPaint/Path command mapping where the pinned implementation supports them; expose existing text-rendering controls and audit the existing transform/animation execution path.
2. **P1 — Rendering foundations:** offscreen render targets; layer isolation and group compositing; multi-pass effect graph; texture/backdrop sampling; shader/material execution; blend modes; GPU resource lifecycle/cache; subtree transforms with transform-aware hit testing; path clipping and alpha masks.
3. **P2 — Common advanced effects:** Blur/Backdrop Blur; Saturation and Color Matrix; Gradient Mask; Bloom/true Glow; Dynamic Highlight; Displacement/Refraction.
4. **P3 — Refinement effects:** 3D Transform/Perspective; Continuous Corners/Squircle; Reflection; Noise/Grain; advanced shadow refinements; glyph effects; subpixel rendering controls.

Upper-layer work that should not block the Host roadmap: static noise overlays, static image reflection, gradient highlights, simple glow approximations, basic tint/opacity composition and animation of already-supported properties.

The first task is the evidence-based pinned-GPUI capability audit. For every item, distinguish GPUI-native support, Host mapping gaps, and genuine backend/core gaps before implementation. See the roadmap for task-level scope, dependencies, acceptance criteria and verification strategy. Promote only independently testable capabilities into permanent catalog Features; do not create one Feature per filter or helper.
## Motion Engine & DevTools Motion

See [Cavetto Motion Architecture — Runtime & DevTools](../MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md). This is a cross-domain candidate group, not a separate product or test runtime. Motion declarations live beside normal application source; the existing project Build Toolchain validates and compiles them into the same immutable Application Build Artifact as JS/HBC and resources. Runtime activation, App Generation, testing, Trace, Evidence, and source mapping all follow the existing application/DevTools lifecycle. There is no separate Motion workspace, compiler service, package activation lifecycle, or Motion-only test runner.

Ownership boundaries:

- **DOM-SCN — Scene & Rendering:** platform-independent Motion Engine and effective presentation integration in the Cavetto GPUI Host Renderer.
- **DOM-INP — Input & Event:** normalized pointer/touch/scroll input and gesture ownership boundaries.
- **DOM-DEV — Development Runtime:** Motion Graph inspection, snapshots, Runtime control, and Motion Evaluator access through Cavetto Dev Runtime.
- **DOM-TST — Test Control & Scenario:** deterministic clock control, timestamped Host input replay, motion assertions, and independent replay.
- **DOM-OBS — Observability & Evidence:** lifecycle events, bounded samples, Presentation Snapshots, frame references, evaluations, and artifacts through the existing Evidence Collector.
- **DOM-IFC — Developer Interface:** the `cavetto-dev motion` command group and matching MCP/Test SDK protocol operations.
- **Cavetto Design System:** visual motion principles, reduced-motion behavior, semantic tokens, and component recipes remain in the separate P3 design specification.

Motion's model has four orthogonal axes: **Control**, **Evaluation**, **Target Binding**, and **Composition**. Control has three primary mechanisms—Timeline Controller, State Machine Controller, and Signal Drivers (including Interactive Drivers)—but these are not a complete taxonomy of animation phenomena. Keyframes are track/value data, not a fourth controller. Spring, decay, procedural animation, path/shape morph, FLIP/layout, constraints/IK, particles, skeletal animation, and asset playback belong to evaluator/solver or asset/render capabilities. Targets and typed property channels define what is affected; temporal composition and Property Mixer define how concurrent contributions combine. A Motion State Machine owns only motion/interaction state, not application business state. The normative definitions and extension rules live in section 6.3 of the Motion architecture document.

Architecture is designed against the complete H01–H20 hard-case matrix in the Motion architecture document, including cross-component and cross-page Shared Element, Shared Bounds/Container Transform, iOS interactive edge-back, Android Predictive Back, layout reflow/virtualization, nested scroll handoff, multi-touch arbitration, interrupt/retarget/velocity continuity, multi-object choreography/state machines, path/mask morphs, 2D/3D transforms, compositor effects, text/content transitions, adaptive/system transitions, and reduced motion. These cases are architecture constraints, not an implementation priority list. Do not freeze a simple Tween/Spring model and retrofit the missing capabilities later.

The first work is M0: audit the declaration-to-frame path and pinned GPUI capabilities, produce the complete H01–H20 feasibility matrix, and freeze identity, transition/session/proxy lifecycle, layout/coordinate, Motion Graph/property ownership, input, renderer, clock, and evidence contracts before implementation. Keep this in the Feature Inbox until architecture contracts and independently testable feature boundaries are accepted; do not assign permanent FTR IDs merely to every model, CLI command, or helper.

See [Application Ecosystem Architecture](../APPLICATION_ECOSYSTEM_ARCHITECTURE.md). These are candidate behaviors, not approved implementation tasks or permanent Feature IDs:

- *Application Identity & Dependency Resolution*: Publisher/Application/Package identity, trusted sources, Feature-level dependencies, internal package installation, version compatibility, and on-demand resolution.
- *Feature Discovery & Invocation*: Feature Contract, Application API Broker, provider-owned Operations, Invocation Session, application-level authorization, and lifecycle.
- *Application Data Model Contracts*: semantic Models, EntityRef, relationships, projections, query/cursors, Events, Drafts/Transactions, Context Bundles, and explicit Model Mapping.
- *Resource & Task Exchange*: Resource ID/Handle/Lease, ownership, bounded streams, backpressure, cancellation, quotas, Task progress, and Artifact results.
- *Provider-owned Surface & Composition*: provider-owned interactive workflows, Surfaces/Embeddable Components, private backend ownership, independent UI roots, Composition Blueprint, and AI-assisted saved compositions.

Do not promote every term into an independent Feature. Promote only behavior with a distinct owner, contract, dependency boundary, and acceptance criteria.


- *Android Official `crates/cavetto-gpui-android-backend` Port*: Track promotion from `FTR-PLT-003` bounded `gpui-mobile` into `P9` cross-platform unification on Zed `v1.30.2` (referenced in [`ANDROID_GPUI_PORTING.md`](../ANDROID_GPUI_PORTING.md)).
- *TV Platform Support (Android TV + Apple TV/tvOS)*: Candidate post-P9 platform expansion. Track remote-only operation, TV application packaging, lifecycle and physical-device acceptance separately from phone targets; see [TV Platform Support Plan](../TV_PLATFORM_SUPPORT_PLAN.md). Owning domains: DOM-PLT and DOM-INP. Do not promote to a permanent FTR until the focus/input contract, dependencies and independent acceptance criteria are frozen.
- *Directional Focus Navigation & Remote Input*: Candidate Host-level behavior required by TV and useful for other non-pointer environments. Define focusability, scopes, directional traversal, activation, back/cancel, focused presentation, restoration across Scene updates/virtualized lists, and the boundary with native accessibility focus. See [TV Platform Support Plan](../TV_PLATFORM_SUPPORT_PLAN.md). Owning domain: DOM-INP; depends on the Host Renderer and real GPUI input path.

*(Promoted: `Virtual Scrolling / List Windowing` has been promoted into the extended Host Contract [`FRAMEWORK_HOST_CONTRACT.md`](../FRAMEWORK_HOST_CONTRACT.md#L291) and [`FTR-UIK-003`](features/FTR-UIK-003-native-primitives.md) / [`FTR-UIK-006`](features/FTR-UIK-006-data-content-components.md).)*

## Browser Engine Differential & Extreme Stress Benchmark (DOM-PLT)

See [Browser Engine Differential & Extreme Stress Benchmark Plan](../BROWSER_ENGINE_AND_EXTREME_BENCHMARK_PLAN.md). This extends the existing FTR-PLT-004 benchmark system; it does not create a second benchmark project.

The task compares Chrome/V8, Firefox/SpiderMonkey, and real Safari/JavaScriptCore in two modes per browser: browser-native JavaScript and Hermes WASM + HBC v99. Native Hermes + HBC is an additional reference. It reuses the existing four-framework workloads, GPUI Web Host, benchmark runners, result collection, and CI infrastructure.

The first gate is execution-path evidence, not a performance chart: reconcile the repository's browser-Hermes-WASM documentation with the actual checked-in browser runner and prove that HBC executes inside Hermes WASM in each browser. A Node Hermes WASM smoke test or the GPUI Web Host WASM does not satisfy this gate.

The work adds B1 engine microbenchmarks, B2 framework workloads, B3 Host/Mutation/Scene/Render attribution, B4 animation/interaction tests, and T5 extreme stress tests. T5 covers VM execution, memory/GC, HBC/module limits, Host/JSI/Mutation throughput, Scene/renderer pressure, animation concurrency, scheduler/event-loop saturation, and soak/failure/recovery. Its Ramp, Burst, Soak, Adversarial, and Recovery profiles must produce stable-load and failure-boundary evidence under bounded resource limits.

Keep the current six-platform benchmark and T0–T3 latency definitions. Existing T4 physical GPU-present fields remain null unless actually measured. T5 is a separate stress suite, not a new latency stage. Promote this candidate to a permanent catalog Feature only when the execution contract, owner, and acceptance boundary are implemented and independently verifiable.
