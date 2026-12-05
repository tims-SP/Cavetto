# Feature Inbox

Staging area for candidate features, capability ideas, and gaps discovered during implementation or debugging before assigning permanent `FTR-*` IDs in [`catalog.json`](catalog.json).

## Promotion Criteria

Move an item from this inbox into [`catalog.json`](catalog.json) when:
1. Its owning `Domain` (`DOM-*`) and `Capability` grouping are clear.
2. It has a distinct behavioral boundary and independent acceptance criteria (not just an internal helper or config flag).
3. Its dependencies and governing contracts are identified.

## Open Candidates
## Application Ecosystem (DOM-ECO)

See [Application Ecosystem Architecture](../APPLICATION_ECOSYSTEM_ARCHITECTURE.md). These are candidate behaviors, not approved implementation tasks or permanent Feature IDs:

- *Application Identity & Dependency Resolution*: Publisher/Application/Package identity, trusted sources, Feature-level dependencies, internal package installation, version compatibility, and on-demand resolution.
- *Feature Discovery & Invocation*: Feature Contract, Application API Broker, provider-owned Operations, Invocation Session, application-level authorization, and lifecycle.
- *Application Data Model Contracts*: semantic Models, EntityRef, relationships, projections, query/cursors, Events, Drafts/Transactions, Context Bundles, and explicit Model Mapping.
- *Resource & Task Exchange*: Resource ID/Handle/Lease, ownership, bounded streams, backpressure, cancellation, quotas, Task progress, and Artifact results.
- *Provider-owned Surface & Composition*: provider-owned interactive workflows, Surfaces/Embeddable Components, private backend ownership, independent UI roots, Composition Blueprint, and AI-assisted saved compositions.

Do not promote every term into an independent Feature. Promote only behavior with a distinct owner, contract, dependency boundary, and acceptance criteria.


- *Android Official `crates/gpui_android` Port*: Track promotion from `FTR-PLT-003` bounded `gpui-mobile` into `P9` cross-platform unification on Zed `v1.30.2` (referenced in [`ANDROID_GPUI_PORTING.md`](../ANDROID_GPUI_PORTING.md)).
- *TV Platform Support (Android TV + Apple TV/tvOS)*: Candidate post-P9 platform expansion. Track remote-only operation, TV application packaging, lifecycle and physical-device acceptance separately from phone targets; see [TV Platform Support Plan](../TV_PLATFORM_SUPPORT_PLAN.md). Owning domains: DOM-PLT and DOM-INP. Do not promote to a permanent FTR until the focus/input contract, dependencies and independent acceptance criteria are frozen.
- *Directional Focus Navigation & Remote Input*: Candidate Host-level behavior required by TV and useful for other non-pointer environments. Define focusability, scopes, directional traversal, activation, back/cancel, focused presentation, restoration across Scene updates/virtualized lists, and the boundary with native accessibility focus. See [TV Platform Support Plan](../TV_PLATFORM_SUPPORT_PLAN.md). Owning domain: DOM-INP; depends on the Host Renderer and real GPUI input path.

*(Promoted: `Virtual Scrolling / List Windowing` has been promoted into the extended Host Contract [`FRAMEWORK_HOST_CONTRACT.md`](../FRAMEWORK_HOST_CONTRACT.md#L291) and [`FTR-UIK-003`](features/FTR-UIK-003-native-primitives.md) / [`FTR-UIK-006`](features/FTR-UIK-006-data-content-components.md).)*
