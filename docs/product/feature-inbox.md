# Feature Inbox

Staging area for candidate features, capability ideas, and gaps discovered during implementation or debugging before assigning permanent `FTR-*` IDs in [`catalog.json`](catalog.json).

See the [feature map](../FEATURE_MAP.zh-CN.md) for registered behaviors and the [task ledger](../ARCHITECTURE_CLEANUP_PLAN.zh-CN.md#feature-tasks) for follow-up work.

## Promotion Criteria

Move an item from this inbox into [`catalog.json`](catalog.json) when:
1. Its owning `Domain` (`DOM-*`) and `Capability` grouping are clear.
2. It has a distinct behavioral boundary and independent acceptance criteria (not just an internal helper or config flag).
3. Its dependencies and governing contracts are identified.

## Open Candidates

Upper-layer candidates outside the Runtime eval contract: TypeScript compiler/analysis tooling, resource download/cache and file picker, application packaging/distribution. Scope and acceptance belong to their respective domains, not the eval boundary.

### Responsiveness architecture and validation (cross-domain)

See [Cavetto Responsiveness Architecture Research](../research/RESPONSIVENESS_ARCHITECTURE_RESEARCH.md). R6-C1 through R6-C7 and the [R7 handoff](../research/RESPONSIVENESS_ARCHITECTURE_RESEARCH.md#8-r7-architecture-handoff) are complete. The research maps 13 findings to 20 scenarios. [Local implementation and evidence](../evidence/RESPONSIVENESS_IMPLEMENTATION.md) covers the scenarios. Subsequent engineering work includes [Scene publication](../../crates/cavetto-scene-mutation/examples/publication.rs), [Host interaction](../../crates/cavetto-dev-host/tests/renderer_responsiveness.rs), [worker isolation](../../crates/cavetto-dev-host/tests/responsiveness.rs) and [Motion workloads](../../benchmarks/results/motion-host/README.md). Keep physical display latency and engine migration separate from these local results.

### GPUI Rendering & Visual Effects (DOM-SCN)

See [Cavetto Rendering Capability & Visual Effects Roadmap](../specs/scene-and-host.md).

Implementation references are consolidated in the roadmap: [GPUI-CE](https://github.com/gpui-ce/gpui-ce) for Scene filter boundaries, offscreen subtree isolation and backdrop filtering; [Sonora GPUI](https://github.com/sonorahq/gpui) for blur strategies, neighboring-layer merging, paint-only transforms and offscreen resource reuse; and the pinned [Zed GPUI v1.30.2](https://github.com/zed-industries/zed/tree/v1.30.2/crates/gpui) as the compatibility baseline. The roadmap records source-level findings, per-task difficulty, feasibility, limitations and acceptance evidence. These are reference implementations, not dependencies approved for wholesale replacement. This is a candidate task group owned by `DOM-SCN`; `DOM-UIK` consumes the resulting Host capabilities. Already-promoted capabilities are tracked in the catalog; only distinct remaining gaps are candidates.

Remaining candidates and dependencies are maintained in the linked roadmap. The completed compositor/transform/blur work is tracked under FTR-SCN-006.

Upper-layer work that should not block the Host roadmap: static noise overlays, static image reflection, gradient highlights, simple glow approximations, basic tint/opacity composition and animation of already-supported properties.

The completed M0/G1 audit is historical evidence. Check FTR-SCN-006 and the roadmap before selecting any remaining candidate. For every item, distinguish GPUI-native support, Host mapping gaps, and genuine backend/core gaps before implementation. See the roadmap for task-level scope, dependencies, acceptance criteria and verification strategy. Promote only independently testable capabilities into permanent catalog Features; do not create one Feature per filter or helper.

### Motion Engine & DevTools Motion

See [Cavetto Motion Architecture — Runtime & DevTools](../specs/motion.md). This is a cross-domain candidate group, not a separate product or test runtime. Motion declarations live beside normal application source; the existing project Build Toolchain validates and compiles them into the same immutable Application Build Artifact as JS/HBC and resources. Runtime activation, App Generation, testing, Trace, Evidence, and source mapping all follow the existing application/DevTools lifecycle. There is no separate Motion workspace, compiler service, package activation lifecycle, or Motion-only test runner.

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

Current Motion features and verification are tracked under FTR-SCN-005, FTR-DEV-006, FTR-TST-006 and FTR-IFC-007. Only new independently testable gaps belong in this inbox.

### In-Program Application Ecosystem (DOM-ECO)

[Reading desk](features/FTR-ECO-001-reading-desk.md) covers a single local article transfer between trusted applications. [Foundation workspace](features/FTR-ECO-002-foundation-workspace.md) covers eight trusted applications with explicit exports, layout recovery and Three-Space persistence. The [SpiderMonkey article workflow](features/FTR-ECO-003-article-save.md) and [signed Foundation releases](features/FTR-ECO-004-signed-install.md) cover coordinated JavaScript bundles. The general contracts beyond these features remain candidates.

See [Application Ecosystem Architecture](../rfcs/APPLICATION_ECOSYSTEM_ARCHITECTURE.md). Current scope and prerequisites are governed by that proposal. First-party capability sharing is the initial scope; broader third-party distribution is deferred pending isolation and capability contracts, not rejected. Candidate behaviors:

- *First-Party Feature Discovery & Bounded Invocation*: Feature Contract, Application API Broker, provider-owned Operations, Invocation Session, application-level authorization, and lifecycle.
- *Application Data Model Contracts*: semantic Models, EntityRef, relationships, projections, query/cursors, Events, Drafts/Transactions, Context Bundles, and explicit Model Mapping.
- *Resource & Task Exchange*: Resource ID/Handle/Lease, ownership, bounded streams, backpressure, cancellation, quotas, Task progress, and Artifact results.
- *Provider-owned Surface & Composition*: provider-owned interactive workflows, Surfaces/Embeddable Components, private backend ownership, independent UI roots, and bounded composition.

- *Replaceable application shell*: select and restore a home App, launch and return, compose provider views and recover from a failed selection. Verify owner-scoped grants and multi-root routing before enabling shared hosting. See [Shell and Skin acceptance](../rfcs/APPLICATION_SHELL_AND_SKIN_ARCHITECTURE.md#7-delivery-and-acceptance).

Do not promote every term into an independent Feature. Promote only behavior with a distinct owner, contract, dependency boundary, and acceptance criteria.

### Platform & Focus Candidates

- *TV Platform Support (Android TV + Apple TV/tvOS — Frozen post-P9)*: Candidate post-P9 platform expansion. Track remote-only operation, TV application packaging, lifecycle and physical-device acceptance separately from phone targets; see [TV Platform Support Plan](../rfcs/TV_PLATFORM_SUPPORT_PLAN.md). Owning domains: DOM-PLT and DOM-INP. Do not promote to a permanent FTR until the focus/input contract, dependencies and independent acceptance criteria are frozen.
- *Directional Focus Navigation & Remote Input (Reserved / Pre-Frozen)*: Design System P2 + `contract.rs` delivers minimal `FocusScope` / `Focusable` / keyboard `Tab` / `Esc` restoration first and reserves extensible directional-focus attribute slots; full 4-way D-pad traversal and TV remote input remain frozen with TV. Owning domain: DOM-INP; depends on the Host Renderer and real GPUI input path.


### Browser Engine Differential & Extreme Stress Benchmark (DOM-PLT — Baseline Merged in PR #18)

See [Browser Engine Differential & Extreme Stress Benchmark Plan](../specs/devtools-and-ci-runbook.md) and [`FTR-PLT-004`](features/FTR-PLT-004-layered-benchmark-matrix-gate.md).

- Baseline P0–P6 implementation merged to `main` via PR #18 (`ea85e7c`).
- The [Motion Host baseline](../../benchmarks/results/motion-host/README.md) runs B4 and T5.6 workload sequences from Chromium through GPUI in separate measured stages. Preserve the JS/rAF samples for historical comparison. Paint intervals, trace eviction and command delivery are independent observations.
- Keep the current six-platform benchmark and T0–T3 latency definitions (`t4_gpu_present_latency_ms = null` unless genuinely measured).
