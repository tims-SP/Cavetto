# DOM-OBS — Observability & Evidence

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-OBS`)

## 1. Domain Boundary & Responsibilities

Owns the single Runtime Evidence Collector boundary, closed typed event/span/log/observation catalog, function invocation & dependency call tracing, causal operation receipts, actual frame/screenshot observation capture, and the local SQLite Persistent [Evidence Store](../../specs/evidence-replay-and-testing.md) (`DB0–DB5`). Deterministic Recording reuses this Store for manifests, ordered segment indexes, replay results and content-addressed segment artifacts; it does not create a second evidence bus or database. Coverage is a query projection derived from committed evidence. The planned [Motion](../../specs/motion.md) evidence family adds correlated lifecycle events, bounded track samples, Host [Presentation](../../../crates/cavetto-core/src/presentation.rs::Presentation) Snapshots, frame references, and Motion Evaluation results to this same collector and store.

The current record envelope and recording format are version 2. Live sessions report the UI backend and execution mode separately. The [host dispatch contract](../../specs/evidence-replay-and-testing.md) distinguishes accepted input from a committed scene, a drawn frame and actual display presentation. Earlier stores stay in place and can be opened with their original host revision.

## 2. Explicit Non-Goals

- Does **not** create separate logging, tracing, or mocking event buses outside `RUNTIME_EVIDENCE_EVENT_CATALOG.md`.
- Does **not** allow evidence collection failure to alter business invocation results, or missing required evidence to produce a [Scenario](../../specs/evidence-replay-and-testing.md) `PASS`.
- Does **not** conflate the Development Runtime SQLite store with application business storage.

## 3. Capabilities

### Invocation & Log Recording
- [`FTR-OBS-001`](../feature-catalog.md#ftr-obs-001): Function invocation and dependency call tracing with parent/child spans, redaction, and hook/mock origin tags.
- [`FTR-OBS-002`](../feature-catalog.md#ftr-obs-002): Closed structured logging and audited intervention events (`schemas/evidence/0.2/`).

### Causal Correlation & Observations
- [`FTR-OBS-003`](../feature-catalog.md#ftr-obs-003): Cross-stage causal trace linking `host.input.dispatched` from the [UI backend](../../specs/rune-backend.md), SpiderMonkey flush, [Scene](../../../crates/cavetto-scene-mutation/src/lib.rs::Scene) revision, and stage-aware Operation Receipts.
- [`FTR-OBS-004`](../feature-catalog.md#ftr-obs-004): Revision-coherent rendered observation (Scene/semantic/layout/presentation/focus), bounded/paged queries and deltas, frame-bound capture and explicit render/window/screen provenance (DT1/DT3/DT4).

### Motion Trace & Presentation Evidence (candidate capability)
- Record lifecycle and retarget/interruption events with causal links to input, Scene revision, App [Generation](../../specs/runtime-and-core.md), and renderer frame.
- Persist selected Motion Snapshots and Presentation Snapshots with sampling/overflow metadata; do not persist every frame by default.
- Keep renderer stages distinct from actual GPU/display presentation latency. See [Cavetto Motion Architecture — Runtime & DevTools](../../specs/motion.md).

### Persistent Evidence Storage
- [`FTR-OBS-005`](../feature-catalog.md#ftr-obs-005): Runtime-owned SQLite Persistent Evidence Store (`DB0–DB5`) and content-addressed diagnostic artifact bundles.

## 4. Authoritative Contracts & References

- [`RUNTIME_EVIDENCE_EVENT_CATALOG.md`](../../specs/evidence-replay-and-testing.md)
- [`DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md`](../../specs/evidence-replay-and-testing.md)
- [`TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md`](../../specs/evidence-replay-and-testing.md)
- [Cavetto Motion Architecture — Runtime & DevTools](../../specs/motion.md)
- [`PERSISTENT_EVIDENCE_STORE_DESIGN.md`](../../specs/evidence-replay-and-testing.md)
- [`schemas/evidence/0.2/record.schema.json`](../../../schemas/evidence/0.2/record.schema.json)
- [`schemas/evidence/0.2/span.schema.json`](../../../schemas/evidence/0.2/span.schema.json)
- [`schemas/evidence/0.2/event.schema.json`](../../../schemas/evidence/0.2/event.schema.json)
- [`schemas/evidence/0.2/log.schema.json`](../../../schemas/evidence/0.2/log.schema.json)
- [`schemas/evidence/0.2/observation.schema.json`](../../../schemas/evidence/0.2/observation.schema.json)
- [`schemas/dev-runtime/0.1/evidence-status.schema.json`](../../../schemas/dev-runtime/0.1/evidence-status.schema.json)
