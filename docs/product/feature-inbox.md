# Feature Inbox

Staging area for candidate features, capability ideas, and gaps discovered during implementation or debugging before assigning permanent `FTR-*` IDs in [`catalog.json`](catalog.json).

## Promotion Criteria

Move an item from this inbox into [`catalog.json`](catalog.json) when:
1. Its owning `Domain` (`DOM-*`) and `Capability` grouping are clear.
2. It has a distinct behavioral boundary and independent acceptance criteria (not just an internal helper or config flag).
3. Its dependencies and governing contracts are identified.

## Open Candidates

- *Android Official `crates/gpui_android` Port*: Track promotion from `FTR-PLT-003` bounded `gpui-mobile` into `P9` cross-platform unification on Zed `v1.30.2` (referenced in [`ANDROID_GPUI_PORTING.md`](../ANDROID_GPUI_PORTING.md)).

*(Promoted: `Virtual Scrolling / List Windowing` has been promoted into the extended Host Contract [`FRAMEWORK_HOST_CONTRACT.md`](../FRAMEWORK_HOST_CONTRACT.md#L291) and [`FTR-UIK-003`](features/FTR-UIK-003-native-primitives.md) / [`FTR-UIK-006`](features/FTR-UIK-006-data-content-components.md).)*
