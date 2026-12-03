# Feature Inbox

Staging area for candidate features, capability ideas, and gaps discovered during implementation or debugging before assigning permanent `FTR-*` IDs in [`catalog.json`](catalog.json).

## Promotion Criteria

Move an item from this inbox into [`catalog.json`](catalog.json) when:
1. Its owning `Domain` (`DOM-*`) and `Capability` grouping are clear.
2. It has a distinct behavioral boundary and independent acceptance criteria (not just an internal helper or config flag).
3. Its dependencies and governing contracts are identified.

## Open Candidates

- *Virtual Scrolling / List Windowing Contract Extension*: Evaluate whether virtualized list item recycling belongs in `DOM-SCN` as a separate `FTR-SCN-*` extension after P1 `FTR-SCN-002` baseline list rendering lands (referenced in [`FRAMEWORK_HOST_CONTRACT.md`](../FRAMEWORK_HOST_CONTRACT.md#L292)).
- *Android Official `crates/gpui_android` Port*: Track promotion from `FTR-PLT-003` bounded `gpui-mobile` once physical ARM64 Android QA enters scope (referenced in [`ANDROID_GPUI_PORTING.md`](../ANDROID_GPUI_PORTING.md)).
