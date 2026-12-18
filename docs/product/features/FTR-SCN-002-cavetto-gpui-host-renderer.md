# FTR-SCN-002 — Cavetto GPUI Host Renderer

- **Catalog Record (SSOT):** [`catalog.json`](../catalog.json) (`FTR-SCN-002`)
- **Domain:** [`Scene & Rendering`](../domains/scene-rendering.md)

> Do not duplicate status, dependency lists, component paths, or CI evidence tables in this file; [`catalog.json`](../catalog.json) is the sole source of truth for metadata.

## 1. Purpose

Replace the retired summary-only benchmark rendering (`platforms/native/bench_view.rs`) with a reusable, framework-neutral Rust [GPUI](../../specs/gpui-backend.md) Host Renderer (`cavetto-gpui-host-renderer`) that renders complete committed [`Scene`](../../../crates/cavetto-scene-mutation/src/lib.rs::Scene) revisions into real interactive GPUI elements and controls.

## 2. Actors & Scenarios

- **Live GPUI Application**: Subscribes to committed `Scene` revisions and paints the real UI hierarchy in a GPUI window.
- **Reverse Event Bridge ([`FTR-INP-001`](../feature-catalog.md#ftr-inp-001))**: Attaches GPUI element identity and event handlers to rendered host controls so user and Agent inputs route back to Hermes listeners.
- **Agent Runtime Observation ([`FTR-SCN-003`](../feature-catalog.md#ftr-scn-003), [`FTR-SCN-004`](../feature-catalog.md#ftr-scn-004))**: Reads revision-consistent layout bounds and semantic roles/states produced by the Host Renderer.

## 3. Preconditions

- [`FRAMEWORK_HOST_CONTRACT.md`](../../specs/scene-and-host.md) (`P0`) must freeze accepted element tags, typed layout/visual/control property schemas, public ID precedence (`id` > `testId`), and diagnostic codes.
- [`FTR-SCN-001`](FTR-SCN-001-scene-mutation-engine.md) must expose committed, monotonic `Scene` revisions so the renderer never consumes a half-applied mutation batch.

## 4. Behavior & Lifecycle

1. **Revision Consumption**: On each committed `Scene` revision `N`, the Host Renderer reads an immutable/committed `Scene` snapshot at revision `N` and triggers window invalidation without calling Hermes listeners during layout or paint.
2. **Recursive Node Mapping**: Recursively maps supported `Scene` nodes (`fragment`, `comment`, `container`/`panel`/`row`/`column`, `text`/`label`, `button`, `input`, `textarea`, `checkbox`, `switch`, `image`, `list`, `virtual_list`, `scroll`, `divider`, `spacer`, `overlay_scope`, `surface`/`custom_paint`) into real GPUI elements while preserving sibling order.
3. **Persistent `NodeHostState` & Typed Properties**: Maintains `FocusHandle`, `ScrollHandle`, text cursor/selection + input-revision guard, active `AnimationTrack`s, closing overlay exit snapshots, and native `Surface` bindings in a Rust `NodeHostState` table keyed by `Scene NodeId` so frame rebuilds never lose focus or scroll offsets. Applies validated layout/visual/recipe/state-map properties deterministically.
4. **Element Identity & Bounds Recording**: Attaches internal `Scene` node ID and resolved public ID (`id` / `testId`) to each GPUI element, registers GPUI event handlers (Target + Bubble + pointer capture), and captures actual layout bounds during GPUI layout/prepaint keyed by `(scene_revision, frame_id)`.
5. **Framework Neutrality**: Uses the framework-independent Host contract; framework choice belongs to DOM-FRM.

## 5. Inputs / Outputs

- **Inputs**: Committed `Scene` tree + monotonic `scene_revision` conforming to `FRAMEWORK_HOST_CONTRACT.md`.
- **Outputs**:
  - Rendered GPUI element tree in the active GPUI `Window`.
  - Revision-pinned node-to-bounds geometry map (in window-logical coordinates) and semantic control state.
  - Structured diagnostics (`code`, `severity`, `scene_node_id`, `public_id`, `property_or_element`, `explanation`) for unsupported elements, properties, or values.

## 6. Failure Semantics & Constraints

- **No Silent Semantic Fallbacks**: Unknown element names, unsupported properties, invalid lengths/colors, or missing image sources emit structured diagnostics without corrupting valid sibling/parent rendering or silently approximating CSS behavior.
- **No Browser CSS/DOM Assumptions**: Must not parse arbitrary HTML/CSS, create an unlinked shadow tree independent of `Scene`, or hardcode benchmark-specific fields.
- **Strict Separation from `BenchView`**: The retired R01–R11 `platforms/native/bench_view.rs` summary view measured G1–G5 benchmarks and could never be used as proof of `FTR-SCN-002` completion.

## 7. Acceptance Criteria

- Renders complete applications of the supported framework ([DOM-FRM](../domains/framework-runtime.md)) (nested containers, text, button/counter, text input, checkbox/switch, scrollable/virtualized list with keyed insert/move/remove, overlay dialogs) through one Rust Host Renderer crate (`cavetto-gpui-host-renderer`).
- Recorded layout bounds match actual GPUI-laid-out coordinates and are tagged with the exact committed `Scene` revision.
- Unsupported elements and invalid property values emit structured diagnostics without crashing or corrupting the `Scene`.
- Zero benchmark-specific hardcoded field extraction exists inside `cavetto-gpui-host-renderer`.
