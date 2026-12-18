# FTR-SCN-001 — Transactional Scene Mutation Engine

- **Catalog Record (SSOT):** [`catalog.json`](../catalog.json) (`FTR-SCN-001`)
- **Domain:** [`Scene & Rendering`](../domains/scene-rendering.md)

> Do not duplicate status, dependency lists, component paths, or CI evidence tables in this file; [`catalog.json`](../catalog.json) is the sole source of truth for metadata.

## 1. Purpose

Provide a framework-neutral, strongly-typed retained UI `Scene` graph and atomic mutation batch engine shared across JS adapters (`shared/scene.js`) and Rust host runtimes (`crates/cavetto-scene-mutation`). It decouples framework reactivity from [GPUI](../../specs/gpui-backend.md) rendering so malformed batches never leave a half-mutated UI tree visible.

## 2. Actors & Scenarios

- **Application Framework Renderer**: Translate framework node operations into compact positional JSON arrays (`["create", ...]`) or tagged objects (`{"op": "create", ...}`) via `shared/scene.js` `flush()`.
- **Native / Mobile / Web Host Runtimes**: Decode incoming batches into [`Mutation`](../../../crates/cavetto-scene-mutation/src/lib.rs#L9-L39) values and apply them transactionally to [`Scene`](../../../crates/cavetto-scene-mutation/src/lib.rs#L201-L205).
- **Benchmark Control Runners**: Build deterministic `matched_control_init()` and `matched_control_batch()` workloads directly in Rust.

## 3. Preconditions

- Every batch element must conform to either the positional array wire encoding or tagged object encoding defined in [`crates/cavetto-scene-mutation/src/lib.rs`](../../../crates/cavetto-scene-mutation/src/lib.rs).
- Node creation must specify one of the four retained kinds: `fragment`, `element`, `text`, or `comment`.

## 4. Behavior & Lifecycle

1. **Node Creation**: `Create` registers a unique numeric `id` with `kind`, `name`, and `text`. The first `fragment` created initializes `Scene::root`.
2. **Tree Insertion & Reordering**: `Insert` attaches `id` under `parent` before an optional `before` sibling anchor. If `id` already belongs to an old parent, it is detached first (cross-parent move). Inserting `id` before itself when already under `parent` is an idempotent no-op.
3. **Removal**: `Remove` detaches `id` from `parent` (or its current parent if `parent` is `None` in tagged-object form) while verifying parent match when `Some(parent)` is supplied.
4. **Content & Attribute Updates**: `Text` mutates `text` or `comment` node data; `Attribute` sets or removes (`null`) named attributes.
5. **Event Presence Metadata**: `Event` validates target node existence; actual JS callback closures stay inside the JS runtime ([SpiderMonkey](../../specs/runtime-and-core.md#1-spidermonkey-js-运行时单一现行引擎)) rather than crossing the JS-to-Rust boundary.
6. **Transactional Batch Commit**: `Scene::apply_mutations` clones the candidate `Scene` before applying any operation and swaps `*self = candidate` only if **every** mutation in the batch succeeds.
7. **Snapshot Projection**: `Scene::snapshot()` exports a normalized tree stripping `on*` event attributes for cross-framework parity verification.

## 5. Inputs / Outputs

- **Inputs**: JSON batch slice `&[Value]` via `Scene::[apply_batch](../../../crates/cavetto-scene-mutation/src/lib.rs::Scene::apply_batch)` or typed `&[Mutation]` via `Scene::apply_mutations`.
- **Supported Operations**:
  - `create`: `(id: u64, kind: str, name: str, text: str)`
  - `insert`: `(parent: u64, id: u64, before: Option<u64>)`
  - `remove`: `(parent: Option<u64>, id: u64)`
  - `text`: `(id: u64, value: str)`
  - `attr`: `(id: u64, key: str, value: Option<Value>)`
  - `event`: `(id: u64, event: str, enabled: bool)`
- **Outputs**: `Ok(())` on atomic commit (advancing `Scene::operations()`) or `Err(String)` with zero state mutation on failure; deterministic JSON tree from `Scene::snapshot()`.

## 6. Failure Semantics & Constraints

- **Atomic Rollback**: Any decode error or mid-batch invariant violation (duplicate ID, unsupported node kind, missing node, self-parenting, ancestor cycle, invalid `before` anchor, `remove` parent mismatch, `text` applied to non-`text`/`comment` node) aborts the entire batch and leaves `nodes`, `root`, and `operations()` unchanged.
- **Boundary Scope**: `Scene` only records boolean event-listener presence; full listener lifecycle identity, stable public ID projection, and monotonic `Scene` revision tracking for GPUI Host rendering extend on top of this engine under [`FTR-SCN-002`](FTR-SCN-002-cavetto-gpui-host-renderer.md) and [`FTR-INP-003`](../feature-catalog.md#ftr-inp-003).

## 7. Acceptance Criteria

- Both positional JSON array and tagged JSON object formats decode identically and produce identical `Scene` state and `operations()` counts.
- Mid-batch malformed inputs roll back cleanly with zero partial mutation or `operations()` drift.
- Cycle prevention, anchor validation, cross-parent moves, deep-tree stability, and cross-framework `snapshot()` parity pass automated Rust and Node protocol suites.
