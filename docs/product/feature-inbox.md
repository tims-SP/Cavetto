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
## Application Ecosystem (DOM-ECO)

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
