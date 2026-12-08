# Feature Inbox

Staging area for candidate features, capability ideas, and gaps discovered during implementation or debugging before assigning permanent `FTR-*` IDs in [`catalog.json`](catalog.json).

## Promotion Criteria

Move an item from this inbox into [`catalog.json`](catalog.json) when:
1. Its owning `Domain` (`DOM-*`) and `Capability` grouping are clear.
2. It has a distinct behavioral boundary and independent acceptance criteria (not just an internal helper or config flag).
3. Its dependencies and governing contracts are identified.

## Open Candidates

### Priority Sequencing & Guardrails (Aligned)

1. **Web Preview & Control Plane Iteration (Implemented & Verified):** [`cavetto-web-bridge`](../../crates/cavetto-dev-host/src/bin/cavetto-web-bridge.rs) + `gpui_web` + `cavetto-dev` CLI (`RuntimeReadyDescriptor`, `npm run preview:web`, `app.status` / `app.reload`, `<canvas>` WebGL2 capture via `evidence.artifact.read`, Human Preview HUD, and [`DEVTOOLS_CLI_ERGONOMICS_LOG.md`](../DEVTOOLS_CLI_ERGONOMICS_LOG.md)); Native Hermes + GPUI Host verified alongside Web Chrome/Xvfb. Follow-on `app.update` / Build Artifact manifest tracked in `DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md`.
2. **Unified Host Capability & Presentation Audit (`Rendering P0.1/P0.6` + `Motion M0` — Implemented & Verified):** Fixed `HostStateTable::sync_with_scene` track-reset defect, documented Zed `v1.30.2` audit in [`HOST_CAPABILITY_AND_MOTION_AUDIT.md`](../HOST_CAPABILITY_AND_MOTION_AUDIT.md), and landed `LinearGradient`, `BoxShadow`, `PaintCommand::{Line, Text, Path}`, `TextRenderingMode`, `Tween` + velocity-preserving `Spring` sampling + `request_animation_frame()`. `Rendering P1–P3` heavy GPU effects remain frozen/on-demand under `Architectural Geometric + Flat`; `Motion M1–M7` (`cavetto-motion` shared-element/graph choreography) remain next-stage.
3. **Design System P1/P2 Clean-Break Alignment (Implemented & Verified):** Authored [`VISUAL_LANGUAGE.md`](../design-system/VISUAL_LANGUAGE.md), [`TOKENS.md`](../design-system/TOKENS.md), and [`INTERACTION_MODEL.md`](../design-system/INTERACTION_MODEL.md); clean-break replaced Slate/Blue defaults in [`packages/ui-kit/tokens.js`](../../packages/ui-kit/tokens.js) and [`renderer.rs`](../../crates/cavetto-gpui-host-renderer/src/renderer.rs); wired minimal `FocusScope`/`Focusable`/`Tab`/`Esc` restoration in [`contract.rs`](../../crates/cavetto-scene-mutation/src/contract.rs) and [`renderer.rs`](../../crates/cavetto-gpui-host-renderer/src/renderer.rs) with reserved directional-focus attribute slots.
4. **Frozen / Deferred Workstreams:** `DOM-ECO` (narrowed to first-party shared capabilities + bounded `Surface`/`Operation` contracts; third-party package manager/untrusted hot-loading removed/deferred to separate VM/process isolation; gated on freezing `DOM-CAP` filesystem/credential/background-task contracts) and `TV` (Android TV / tvOS).

### Cavetto Runtime — Dynamic Eval & Full Hermes VM Boundary (Frozen Runtime Scope)

See [Cavetto Runtime — Dynamic Eval & Execution Boundary Design](../CAVETTO_RUNTIME_EVAL_DESIGN.md).

This entry freezes **only the Cavetto Runtime (`DOM-FRM`) `eval` execution boundary** across Native (`crates/cavetto-hermes-bridge`) and Web (`platforms/web/hermes-wasm/hermes_wasm_bridge.cpp`, `tools/bench/build_hermes_wasm.py`, `platforms/web/cavetto-hermes-eval-worker.js`), using **Full Hermes VM** (`eval_hbc` + `eval_source`) across all six platforms.

- **Included in Runtime boundary:** `HermesRuntimeConfig` (`init_heap_mb`, `max_heap_mb`, `enable_eval` defaulting to `false`), decoupled non-UI base shims (`install_runtime_shims` / `isolated = 1`), `EvalRuntime` + `EvalWorker` (soft wall-clock timeout + worker detachment/replacement on Native; `worker.terminate()` on Web), and `max_source_bytes` enforcement.
- **Explicitly frozen out (upper layer / non-goals):** `Cavetto App` naming/shell, TypeScript 6 compiler bundling (`@typescript/typescript6`), in-memory `CompilerHost` / `lib.*.d.ts` packaging, optional-resource download/cache lifecycle, file-picker UI, `DOM-ECO` packages, and DevTools RPC exposure. Upper-layer TypeScript or scripting tools remain future consumers of this Runtime boundary and are not implemented here.

### GPUI Rendering & Visual Effects (DOM-SCN)

See [Cavetto Rendering Capability & Visual Effects Roadmap](../RENDERING_CAPABILITY_ROADMAP.md).

Implementation references are consolidated in the roadmap: [GPUI-CE](https://github.com/gpui-ce/gpui-ce) for Scene filter boundaries, offscreen subtree isolation and backdrop filtering; [Sonora GPUI](https://github.com/sonorahq/gpui) for blur strategies, neighboring-layer merging, paint-only transforms and offscreen resource reuse; and the pinned [Zed GPUI v1.30.2](https://github.com/zed-industries/zed/tree/v1.30.2/crates/gpui) as the compatibility baseline. The roadmap records source-level findings, per-task difficulty, feasibility, limitations and acceptance evidence. These are reference implementations, not dependencies approved for wholesale replacement. This is a candidate task group owned by `DOM-SCN`; `DOM-UIK` consumes the resulting Host capabilities. These are not yet permanent `FTR-*` entries, and the priority order does not imply that every effect must be implemented.

Priority order:

1. **P0 (Active — unified with Motion M0) — Audit and expose existing GPUI capabilities:** verify the pinned GPUI `v1.30.2` APIs and backend support; connect linear gradients, box shadows, and complete the bounded CustomPaint/Path command mapping where the pinned implementation supports them; expose existing text-rendering controls and audit the existing transform/animation execution path.
2. **P1 (Frozen / On-Demand) — Rendering foundations:** offscreen render targets; layer isolation and group compositing; multi-pass effect graph; texture/backdrop sampling; shader/material execution; blend modes; GPU resource lifecycle/cache; subtree transforms with transform-aware hit testing; path clipping and alpha masks.
3. **P2 (Frozen / On-Demand) — Common advanced effects:** Blur/Backdrop Blur; Saturation and Color Matrix; Gradient Mask; Bloom/true Glow; Dynamic Highlight; Displacement/Refraction.
4. **P3 (Frozen / On-Demand) — Refinement effects:** 3D Transform/Perspective; Continuous Corners/Squircle; Reflection; Noise/Grain; advanced shadow refinements; glyph effects; subpixel rendering controls.

Upper-layer work that should not block the Host roadmap: static noise overlays, static image reflection, gradient highlights, simple glow approximations, basic tint/opacity composition and animation of already-supported properties.

The first task is the evidence-based pinned-GPUI capability audit (merged with Motion M0). For every item, distinguish GPUI-native support, Host mapping gaps, and genuine backend/core gaps before implementation. See the roadmap for task-level scope, dependencies, acceptance criteria and verification strategy. Promote only independently testable capabilities into permanent catalog Features; do not create one Feature per filter or helper.

### Motion Engine & DevTools Motion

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

The first work is **M0 (unified with Rendering P0.1/P0.6)**: audit the declaration-to-frame path and pinned GPUI capabilities, resolve the `sync_with_scene` track-reset bug, produce the complete H01–H20 feasibility matrix, and freeze identity, transition/session/proxy lifecycle, layout/coordinate, Motion Graph/property ownership, input, renderer, clock, and evidence contracts before implementation. Keep this in the Feature Inbox until architecture contracts and independently testable feature boundaries are accepted; do not assign permanent FTR IDs merely to every model, CLI command, or helper.

### In-Program Application Ecosystem (DOM-ECO — Frozen / Narrowed)

See [Application Ecosystem Architecture](../APPLICATION_ECOSYSTEM_ARCHITECTURE.md). Status: **Frozen post-Host-convergence**, narrowed to first-party built-in application shared capabilities and bounded in-process `Surface`/`Operation` contracts; in-process third-party package management and untrusted code hot-loading are deferred/excluded pending separate VM/process sandboxing. Unfreezing is gated on freezing [`PLATFORM_CAPABILITY_INVENTORY.md`](../PLATFORM_CAPABILITY_INVENTORY.md) filesystem, credential, and background-task contracts. Candidate behaviors:

- *First-Party Feature Discovery & Bounded Invocation*: Feature Contract, Application API Broker, provider-owned Operations, Invocation Session, application-level authorization, and lifecycle.
- *Application Data Model Contracts*: semantic Models, EntityRef, relationships, projections, query/cursors, Events, Drafts/Transactions, Context Bundles, and explicit Model Mapping.
- *Resource & Task Exchange*: Resource ID/Handle/Lease, ownership, bounded streams, backpressure, cancellation, quotas, Task progress, and Artifact results.
- *Provider-owned Surface & Composition*: provider-owned interactive workflows, Surfaces/Embeddable Components, private backend ownership, independent UI roots, and bounded composition.

Do not promote every term into an independent Feature. Promote only behavior with a distinct owner, contract, dependency boundary, and acceptance criteria.

### Platform & Focus Candidates

- *(Promoted: `Android Official crates/cavetto-gpui-android-backend Port` implemented and verified on Zed `v1.30.2` KVM AVD in P9; physical mobile device QA remains outside CI scope.)*
- *TV Platform Support (Android TV + Apple TV/tvOS — Frozen post-P9)*: Candidate post-P9 platform expansion. Track remote-only operation, TV application packaging, lifecycle and physical-device acceptance separately from phone targets; see [TV Platform Support Plan](../TV_PLATFORM_SUPPORT_PLAN.md). Owning domains: DOM-PLT and DOM-INP. Do not promote to a permanent FTR until the focus/input contract, dependencies and independent acceptance criteria are frozen.
- *Directional Focus Navigation & Remote Input (Reserved / Pre-Frozen)*: Design System P2 + `contract.rs` delivers minimal `FocusScope` / `Focusable` / keyboard `Tab` / `Esc` restoration first and reserves extensible directional-focus attribute slots; full 4-way D-pad traversal and TV remote input remain frozen with TV. Owning domain: DOM-INP; depends on the Host Renderer and real GPUI input path.

*(Promoted: `Virtual Scrolling / List Windowing` has been promoted into the extended Host Contract [`FRAMEWORK_HOST_CONTRACT.md`](../FRAMEWORK_HOST_CONTRACT.md#L291) and [`FTR-UIK-003`](features/FTR-UIK-003-native-primitives.md) / [`FTR-UIK-006`](features/FTR-UIK-006-data-content-components.md).)*

### Browser Engine Differential & Extreme Stress Benchmark (DOM-PLT — Baseline Merged in PR #18)

See [Browser Engine Differential & Extreme Stress Benchmark Plan](../BROWSER_ENGINE_AND_EXTREME_BENCHMARK_PLAN.md) and [`FTR-PLT-004`](features/FTR-PLT-004-layered-benchmark-matrix-gate.md).

- Baseline P0–P6 implementation merged to `main` via PR #18 (`ea85e7c`).
- Follow-on alignment: `B4` (animation/interaction workloads) and `T5.6` (animation concurrency stress) currently exercise the pre-`cavetto-motion` JS/rAF harness and must be re-baselined once Motion `M2` lands on the authoritative Host presentation path.
- Keep the current six-platform benchmark and T0–T3 latency definitions (`t4_gpu_present_latency_ms = null` unless genuinely measured).
