# Cavetto Dev Runtime — Persistent Evidence Store Design

- **Status:** Accepted storage contract; current implementation and verification status are tracked in docs/product/catalog.json
- **Version:** 0.3
- **Parent architecture:** [Agent-Native GPUI Runtime](./DEVTOOLS_ARCHITECTURE.md)
- **Runtime design:** [Development Runtime Design](./DEV_RUNTIME_DESIGN.md)
- **Testing model:** [GUI Testing / Debugging Iteration Plan](./GUI_TESTING_DEBUGGING_ITERATION_PLAN.md)
- **Implementation plan:** [Agent GUI Runtime Plan](./DEVTOOLS_IMPLEMENTATION_PLAN.md)
- **Authority:** Defines local persistence, evidence lifecycle and query boundaries for the Development Runtime. It does not replace the GCP UI contract, Agent operation-result envelope or Development Runtime wire schemas.

## 1. Goal

Persist the structured evidence produced during development, iteration, debugging and testing so a developer or Agent can retrieve it after an operation ends, an application restarts or a new build generation starts.

The store must make it possible to answer questions such as:

- Was the intended GPUI host event delivered to the original framework listener?
- Which application functions and asynchronous tasks actually ran for this operation?
- Which dependency provider, Mock, Fake, Spy, Hook or Fault Injection participated?
- Which state changes, Scene revisions and frames followed the action?
- Did the business operation complete, and what independent evidence proves that outcome?
- Why did a Scenario fail, and can its exact evidence be retrieved after restart?
- What changed between two app generations?

**Decision:** SQLite is the single local structured persistence store for the Cavetto Dev Runtime. It is not merely a log sink. It is the durable evidence source for development history, execution inspection, test results and diagnostics.

This document defines a target design. It does not claim that SQLite storage, the Runtime, CLI, MCP, Test Control, Trace or Scenario capabilities are already implemented.

## 2. Product and ownership boundaries

### 2.1 Keep application data separate

The Development Runtime database is not the database of the application being developed.

| Store | Owns | Examples |
|---|---|---|
| Application storage | Application business data and user state | Settings, accounts, documents, playlists |
| Development Runtime evidence store | Development and test evidence | Logs, traces, invocation spans, receipts, assertions, test-control provenance, artifacts |

A test may inspect an application's storage through a declared Storage Provider. It must not silently use the Development Runtime database as a substitute for the application's persistence layer.

### 2.2 One local store, Runtime-owned access

- The Rust Development Runtime owns the evidence-store lifecycle, schema, write path, query semantics and access control.
- Runtime producers in Rust, GPUI, C++, Hermes and framework adapters submit typed records to the same collection boundary.
- Each Runtime Process Instance owns one dedicated SQLite writer thread and bounded write queue. The writer never runs on the GPUI UI thread or Hermes owner thread.
- Multiple Runtime Process Instances may open the same local database. SQLite serializes write transactions across their connections; the application-level writer thread is per process, not globally singular.
- CLI, MCP and Test SDK are clients of the same Runtime query and control protocol. They do not open the database file independently.
- A remote Agent queries the target-side Runtime through the existing authenticated Runtime protocol and MCP Streamable HTTP over HTTPS. It does not mount or open the target's SQLite file.
- Application code does not receive unrestricted access to the evidence database.

This preserves one source of truth without introducing a separate Store daemon. Database-level write serialization, busy handling and sequence allocation are explicit responsibilities of the SQLite adapter.

### 2.3 Identity and database scope

Use one local evidence database per **Project + Target Environment** scope. The database may contain multiple Runtime Process Instances, Development Sessions, App Generations and Scenario runs.

| Identity | Definition | Lifecycle |
|---|---|---|
| Project | A logical source project and its selected working tree | Stable across runs; a distinct worktree may have a distinct canonical project identity |
| Target Environment | The execution environment for the app, such as macOS, an Android device, an iOS Simulator or a browser profile | Stable for the selected target identity; includes platform/device/browser identity needed to avoid mixing unrelated targets |
| Runtime Process Instance | One actual Development Runtime process lifetime | Created at process start and closed at process exit/recovery |
| App Generation | One loaded application build/incarnation within a Runtime Process Instance | Changes when the app is rebuilt/reloaded/restarted; old-generation handles become stale |
| Development Session | A logical development, debugging or testing activity | May span App Generations and Runtime Process Instances; process recovery restores history, not an old control lease |

The lifecycle rules are normative:

1. Hot reload changes App Generation but does not by itself create a new Runtime Process Instance.
2. A full Runtime process restart creates a new Runtime Process Instance. The restored application creates a new App Generation.
3. A Development Session may continue across these boundaries when explicitly resumed.
4. Session history may be resumed after process restart, but `Observer`/`Controller`/`Owner` leases and process-bound handles are not implicitly restored. Control ownership must be reacquired. On hot reload within the same Runtime Process Instance (new `App Generation`), the logical Session and active `Controller` lease persist while old `pause_id`s, object handles, and UI element references become stale.
5. Keep **process-level SQLite fencing** (`fencing_token` serializing competing Runtime Process Instances writing to the same local store) strictly separate from **client-level Session Control Leases** (`Observer < Controller < Owner` arbitrating external CLI/MCP/Test SDK clients). Both use atomic Store transactions and monotonically increasing epochs, and stale epochs are rejected.
6. A Runtime Process Instance ID is never reused. A store-assigned sequence is allocated transactionally and is independent of process-local counters.

The database persists across Session, Runtime Process Instance and App Generation boundaries. Restarting the app does not create a new evidence database or erase previous evidence.

The default database belongs in the user's application-data area, under a stable Project + Target Environment identity. Do not put a live evidence database in the source repository by default: it can contain sensitive runtime data, grow rapidly and produce irrelevant source-control changes. A project-local portable export is an explicit operation, not the default live store.

The exact platform-specific path and canonical identity encoding are implementation details to freeze in DB0, but the identity dimensions and lifecycle rules above are fixed by this design.

## 3. Unified evidence model

### 3.1 Evidence families

The store must preserve the distinction between different kinds of evidence even when they share the same ingestion and storage infrastructure.

| Family | Answers | Primary representation |
|---|---|---|
| Logs | What happened, and what diagnostic message was emitted? | Typed event record with severity and source |
| Trace | What was the causal execution sequence? | Typed events, sequence and explicit causal links |
| Invocation / Span | Which function, task or dependency actually executed? | Structured span plus start/end events |
| Audit | Which actor or test intervention changed the development environment? | Durable, provenance-bearing audit record |
| Derived metrics | How often and how long did something happen? | Aggregates derived from Span/event records; materialize only after a demonstrated query or performance need |
| Observation | What UI, application or provider state was observed? | Versioned snapshot or artifact reference |
| Receipt | Which operation stages completed, failed or timed out? | Operation and stage records |
| Test Control | Which fixture/provider/mock/fault/hook configuration was active? | Versioned configuration snapshot and provenance events |
| Scenario / Assertion | What was expected, what was observed and what evidence supports the result? | Scenario definition, run and assertion results |
| Diagnostics | What evidence belongs to one failure investigation? | Queryable references and an exportable bundle |
| Artifact | Which screenshot, frame, dump or other binary evidence was captured? | Content-addressed file plus SQLite metadata |

Logs, Trace, Audit and state-change events may use one typed event-record table. Their semantics, schemas, filtering and retention policies remain distinct. They must not be flattened into untyped text.

### 3.2 Reuse existing runtime concepts

Do not create parallel engines or duplicate models:

- **Operation** remains the outer unit of a user or Agent action.
- **Receipt** remains the stage-aware completion report for that Operation.
- **Trace** remains the correlated event history.
- **Invocation** is a typed Span kind for a selected function call; asynchronous work and dependency calls are other Span kinds.
- **Execution Graph** is a query/projection over Operations, Spans, event records and explicit causal links. It is not a second event store or execution engine.
- **Behavior Contract** is expressed as Scenario preconditions, expected outcomes and evidence-backed assertions. It is not a separate test engine.
- **Scenario** remains the independently initialized, replayable test definition and its run history.
- **Test Control** remains the source of fixtures and dependency-provider interventions, with its provenance retained in the same evidence store.

The database may materialize query-friendly summaries, but those summaries must be reconstructible from authoritative records or explicitly declared source records.

### 3.3 Function execution evidence

The store should support function-level evidence without requiring every function in the application to be instrumented permanently.

Use progressive instrumentation:

1. **Runtime automatic evidence:** host input, listener delivery, queue stages, framework flush, Scene commit, layout/frame, operation lifecycle and declared provider calls.
2. **Explicit execution points:** selected business functions and dependency boundaries emit typed invocation/span records.
3. **On-demand probes:** temporarily enable additional function-level probes for a scoped Session, Generation or Operation.
4. **Debugger evidence:** paused stack/frame/scope snapshots are attached to the relevant debugger event and Operation when supported by the pinned Hermes build.

A function invocation must distinguish entry, return, throw, Promise/task creation, fulfillment, rejection and cancellation where the runtime can observe them. Returning a Promise does not prove that the asynchronous work completed. Causal links must be explicit; close timestamps are not proof of a call relationship.

### 3.4 Independent result dimensions

The persistent model must not conflate the execution of an Operation, the verdict of a Scenario and the durability of its evidence. Persist/query these dimensions independently:

| Dimension | Meaning | Initial values |
|---|---|---|
| Operation Status | Lifecycle of the requested action | `accepted`, `running`, `completed`, `failed`, `cancelled` |
| Scenario Outcome | Whether the declared behavior was verified | `passed`, `failed`, `inconclusive`, `unsupported`, `timed_out`, `infrastructure_failed` |
| Evidence Status | Whether the required evidence reached the Store | `pending`, `committed`, `incomplete`, `failed` |

An Operation may be `completed` while its Scenario is `inconclusive` because required evidence could not be committed. A Scenario may be `failed` while the Operation is `completed` and evidence is `committed`: the behavior ran and was observed, but an expected assertion failed. These are valid distinct outcomes, not contradictory states.

The Agent Operation Result envelope remains the outer operation response. Its `ok` and `status` must not be overloaded to represent Scenario Outcome. A versioned result contract carries optional Scenario result and Evidence Status fields; see the Agent operation-result 0.2 and Development Runtime result schemas. The existing 0.1 schema remains unchanged for compatibility.

## 4. Logical data model

The following is the initial logical schema, not a frozen SQL migration. The exact columns, constraints and indexes are finalized in DB0 after checking the repository's actual Rust workspace and protocol schemas.

### 4.1 Core lifecycle entities

| Table | Responsibility | Key fields |
|---|---|---|
| store_meta | Store identity and schema metadata | store ID, schema version, created time |
| evidence_tombstones | Queryable record of evidence removed by authorized retention | original record/artifact ID, evidence kind, reason, retention policy, removal time |
| projects | Stable source-project identity | project ID, canonical working-tree identity, display metadata |
| target_environments | Stable execution target identity | target environment ID, platform/device/browser identity, capability metadata |
| runtime_process_instances | One Runtime process lifetime | process-instance ID, target environment, Runtime build identity, start/end |
| app_generations | One loaded app build/incarnation | generation ID, Runtime process instance, build/bundle identity, start/end |
| sessions | Logical development and control sessions | session ID, project, target environment, owner Runtime Process Instance, lease epoch/fencing token, lease expiry, lifecycle |
| operations | User/Agent operations | operation ID, type, origin, operation_status, start/end, generation |
| operation_stages | Stage-aware operation receipt details | operation ID, stage, status, timestamps, evidence references |

Development Session, Runtime Process Instance and App Generation are separate identities. A logical Session may span process restarts and app reloads, while process-bound handles, debugger pauses, window IDs and old-generation element references must become stale.

### 4.2 Event and execution evidence

| Table | Responsibility | Key fields |
|---|---|---|
| event_records | Logs, Trace events, Audit, diagnostics and state-change events | record ID, kind, event name, severity, producer sequence, store sequence, timestamp/clock identity, origin, correlation IDs, typed payload |
| spans | Function invocations, async tasks, dependency calls and other bounded execution spans | span ID, parent span, kind, logical function/port ID, status, start/end, duration, input/output summaries |
| causal_links | Explicit non-tree relationships between evidence records | source record/span, target record/span, relation type, provenance |
| observations | Point-in-time UI/application/provider observations | observation ID, schema version, revision, snapshot or artifact reference |

event_records is append-oriented during normal operation. It must not accept arbitrary unbounded JSON as its schema. Each event kind has a versioned typed payload validated before persistence.

spans stores query-friendly execution summaries. The related start/end and diagnostic events remain in event_records so a query can reconstruct the detailed sequence.

causal_links records relationships that cannot be represented by one parent ID, such as an asynchronous task scheduled by one callback and completed after the parent callback returns. Timestamps alone must never create these links.

### 4.3 Test and result evidence

| Table | Responsibility | Key fields |
|---|---|---|
| test_control_snapshots | Versioned active Test Control manifest | snapshot ID, scope, content hash, activation interval |
| scenarios | Scenario definition and version | scenario ID, definition version, requirements, lifecycle policy |
| scenario_runs | One independent Scenario execution | run ID, scenario version, session/generation, scenario_outcome, evidence_status, start/end |
| assertion_results | Outcome and supporting evidence | assertion ID, run ID, status, expected/actual summaries, evidence references |

Test-control calls, configuration changes and intervention provenance are also written as typed events. A configuration snapshot alone is not enough to prove which configuration was active at a particular point; activation and teardown must be recorded.

Assertion results must preserve the declared evidence source. For example, a UI success message cannot prove that a Storage Provider persisted the value.

### 4.4 Artifact metadata

The artifacts table indexes externally stored large content:

- artifact ID and content SHA-256;
- artifact kind, MIME type and byte size;
- relative content-addressed storage key;
- capture time and source;
- Session, Generation, Operation, Scenario run and Frame references where applicable;
- redaction/classification metadata;
- retention and pin state.

Small, bounded payloads may be stored directly in SQLite. Large screenshots, frame sequences, recordings, memory dumps and diagnostic bundles should normally live in content-addressed files. SQLite remains the authoritative index and relationship store.

### 4.5 Common correlation fields

Where applicable, records carry or reference:

- project_id
- target_environment_id
- runtime_process_instance_id
- session_id
- generation_id
- operation_id
- trace_id
- span_id
- parent_record_id / parent_span_id
- producer_id and producer_sequence
- clock_id
- store_sequence (allocated transactionally by SQLite)
- scene_revision
- frame_id
- target/semantic identity

A record may omit a field when the relationship genuinely does not exist. Do not fabricate IDs to make every row look fully correlated.

### 4.6 GCP 0.1 event mapping

The Persistent Evidence Store is an index and durable history for GCP events; it does not redefine the GCP 0.1 envelope. Preserve the original GCP payload/schema version and map fields explicitly:

| GCP 0.1 field | Store field | Rule |
|---|---|---|
| `streamId` | `stream_id` | Preserve stream identity |
| `producerInstanceId` | `producer_id` | Preserve producer identity |
| `clockDomainId` | `clock_id` | Preserve clock-domain identity |
| `sequence` | `producer_sequence` | Preserve producer sequence; never overwrite it with store order |
| `timestampMonotonicNs` | `timestamp_monotonic_ns` | Preserve monotonic value and its clock domain |
| `type` | `event_type` | Preserve the declared event type |
| `source` | `producer_source` | Do not reinterpret as Operation `origin` |
| `applicationInstanceId` | `application_instance_id` | Preserve as supplied; map to App Generation only through an explicit lifecycle association |
| `windowInstanceId` | `window_id` | Preserve window identity |
| `revision` | `scene_revision` | Preserve Scene revision |
| `correlationId` | `correlation_id` | Preserve correlation identity; do not assume it is an Operation ID |
| `elementId` | `element_id` | Preserve semantic element identity |

The Store also assigns its own `store_sequence` inside the SQLite write transaction. Producer sequence, clock and timestamp fields remain available for source ordering and causal interpretation. The two sequence domains must never be conflated.

Preserve producer clock identity and sequence. The store-assigned `store_sequence` defines the order in which records were committed by the database; it does not rewrite producer event time or source sequence. Correlation must be based on explicit IDs/links and declared sequence domains, not timestamp proximity.

## 5. Persistence architecture

### 5.1 Write path

~~~text
Rust / GPUI / C++ / Hermes / Framework / Test Control
                         |
                         v
              Typed Record Adapters
                         |
                         v
              Unified Record Collector
                         |
                         v
               Bounded Write Queue
                         |
                         v
       SQLite Writer lane (per Runtime Process Instance)
                         |
                         v
                Persistent Store
~~~

- Producers emit typed records and never execute SQLite transactions on the GPUI UI thread or Hermes owner thread.
- The Rust Collector validates schema, normalizes common context and applies redaction. SQLite allocates `store_sequence` inside the write transaction that commits each record batch.
- A bounded queue separates runtime production from disk I/O.
- Each Runtime Process Instance has one dedicated writer thread/connection that performs short transactions, normally batching independent records. SQLite serializes write transactions when multiple Runtime Process Instances connect to the same local database.
- Read connections are separate from the writer and use bounded, paginated queries.
- The batch size, queue capacity and commit cadence are performance parameters to measure, not hard-coded product guarantees.

### 5.2 Backpressure and record loss

A bounded queue must not turn into silent data loss.

Every record declares a persistence class:

| Class | Typical records | Contract |
|---|---|---|
| best_effort | High-volume optional TRACE detail and explicitly sampled diagnostics | May be sampled or dropped under pressure; counters and sequence gaps must expose loss |
| durable | Normal logs, spans, trace events, operation stages and observations required by a query | A record is reported as persisted only after the writer confirms its commit |
| critical | Audit records, Test Control activation/intervention, Scenario terminal results and evidence required for a PASS result | Reserved capacity and commit confirmation; failure to persist makes the affected verification inconclusive |

Sampling is allowed only before a best_effort record has been accepted by the Collector. Once a durable or critical record is accepted, it must either be committed or report an explicit persistence failure; it must not be silently removed from the queue. A best_effort record that was accepted and later discarded must also produce explicit loss accounting and a sequence/gap marker.

The collector must expose per-process queue depth, SQLite writer health, dropped/sampled counts by producer and class, last committed store_sequence and storage-degraded state. A query must distinguish “no event occurred” from “the event may have been sampled, dropped or not captured.”

Do not let a database outage block the GPUI event loop or Hermes execution thread. Ordinary UI interaction may continue, but the Runtime must mark evidence as incomplete and set storage_degraded. It must not issue a complete test PASS when required evidence could not be persisted.

For a Test Control intervention, persist the configuration snapshot and an activation intent before applying the intervention. Record its activation result afterward. If the required critical write fails, reject the intervention rather than activating an untraceable configuration.

### 5.3 Commit acknowledgement and test result integrity

The write API distinguishes at least:

- rejected: not accepted by the Collector; no persistence promise was made;
- accepted: validated and accepted by the Collector;
- queued: waiting for a SQLite write transaction;
- committed: the transaction committed to SQLite;
- failed: persistence failed and the failure is observable;
- dropped: an accepted best_effort record was explicitly discarded under its declared policy, with loss accounting.

Only committed satisfies a durable or critical evidence requirement. `queued` is not a durable acknowledgement. GPUI/Hermes owner threads submit asynchronously and never wait for the database; callers that require confirmation await a separate acknowledgement on an appropriate control path.

A Scenario assertion may pass only when:
1. its expected outcome is satisfied;
2. its declared evidence sources are available and independent enough for that claim;
3. all required evidence records and the assertion result itself have reached the required persistence acknowledgement.

If a required evidence write fails, the result is inconclusive (or an explicit infrastructure/storage failure), never passed.

A normal application action need not be rolled back because diagnostic persistence failed. The Operation receipt must report the storage degradation separately from application behavior.

## 6. SQLite operating profile

### 6.1 Concurrency and journaling

The initial Native profile uses:

- SQLite WAL journaling for local file-backed stores;
- one dedicated writer thread and connection per Runtime Process Instance;
- separate read connections for query clients;
- short write transactions and bounded batch commits;
- foreign-key enforcement on every connection;
- a configured busy timeout and bounded retry policy with explicit handling of SQLITE_BUSY;
- checkpoint monitoring and controlled checkpointing;
- pagination for long-running history reads.

Multiple Runtime Process Instances on the same machine may connect to the same Project + Target Environment database. SQLite permits only one active write transaction at a time and serializes competing writers; it does not provide parallel write transactions. Therefore “one writer” means one writer lane per Runtime Process Instance, not one process-global writer for the database file. The SQLite adapter must handle contention, surface exhausted retries and never convert an unresolved write into a committed acknowledgement.

Allocate `store_sequence` inside the same SQLite transaction that inserts the corresponding records. It represents committed store order. Preserve each producer's original sequence and clock domain separately; do not allocate store order from a process-local counter.

A database file must not be placed on a network filesystem and opened by multiple machines. Remote access goes through the Runtime protocol.

### 6.2 Durability policy

Use WAL + synchronous=FULL as the initial correctness/durability baseline. Benchmark NORMAL as an explicit performance alternative only after documenting its weaker power-loss durability semantics. The effective setting and storage capability should be visible in Runtime diagnostics.

Do not claim that “committed” means protection from every hardware/filesystem failure. Document the actual SQLite synchronous setting, filesystem assumptions and platform capability.

### 6.3 Checkpointing, backup and recovery

- Monitor WAL size, checkpoint progress and long-lived readers.
- Keep read transactions short; a CLI follow/query loop must not hold a snapshot transaction indefinitely.
- Use SQLite's Online Backup API or an equivalent SQLite-supported consistent snapshot for live backup/export. Do not copy only the main database file while WAL mode is active.
- Run migrations transactionally and preserve a restorable backup before destructive migrations.
- On startup, perform the documented SQLite open/recovery path and report corruption or recovery failures instead of silently creating an empty replacement database.
- Test process termination during queued writes, transaction commit, checkpoint and artifact registration.

### 6.4 Schema and migration

- The SQLite schema has its own version, managed by ordered migrations and SQLite user_version or an equivalent authoritative migration table.
- Runtime wire/record payload schemas are separately versioned. A protocol schema version is not the database schema version.
- Typed Rust models validate records before writing; JSON payload columns are for versioned extension data, not an excuse for untyped event categories.
- Commonly filtered fields are first-class SQL columns. Avoid placing all correlation IDs and query keys only inside JSON.
- Migrations must be testable from every supported prior schema version. Unknown future record versions must fail safely or be retained as explicitly opaque data without being misinterpreted.

### 6.5 Initial indexes and query shape

Index only fields that serve real query patterns. Initial candidates include:

- (session_id, sequence)
- (generation_id, sequence)
- (operation_id, sequence)
- (trace_id, sequence)
- span_id and parent_span_id
- (event_name, occurred_at)
- (record_kind, severity, occurred_at)
- Scenario run and assertion foreign-key paths

The actual index set must be validated against representative query plans and write throughput. Full-text search for human-readable log messages is a later opt-in extension using FTS5; it is not a prerequisite for structured evidence queries.

## 7. Artifact storage and export

### 7.1 Keep large binary content outside the hot event tables

Use SQLite for structured records, small bounded values and all artifact metadata. Use content-addressed files for large binaries.

A write sequence should avoid dangling references:

1. Write content to a temporary file under the store's artifact root.
2. Verify its size and SHA-256.
3. Atomically move it to its content-addressed final key.
4. Commit the artifact metadata and evidence references in a SQLite transaction.
5. Remove unreferenced temporary/orphan content during a safe maintenance pass.

If the process crashes between file creation and metadata commit, the file is an orphan eligible for cleanup; a committed artifact row must never point to a file that was not made durable first.

Small BLOB storage remains allowed when measured size and access patterns justify it. Do not store unbounded video/frame sequences as rows in the main event table.

### 7.2 Diagnostic bundle

The Runtime should export a self-contained bundle containing a consistent SQLite snapshot and all referenced artifacts selected for the bundle:

~~~text
failure-bundle/
  evidence.sqlite
  artifacts/
    <content-sha256>
    <content-sha256>
  manifest.json
~~~

The manifest records schema versions, selected Session/Generation/Operation/Scenario IDs, artifact hashes, export time and redaction profile. Bundle validation checks that every referenced artifact exists and matches its hash.

## 8. Query and client contract

All clients use the same Runtime query semantics. They do not run arbitrary SQL against the live database.

Initial query capabilities:

~~~bash
# Development session history
cavetto-dev history sessions

# One operation, including receipt, calls, trace and evidence references
cavetto-dev execution show op-123

# Function or dependency invocation history
cavetto-dev execution calls --function settings.save

# Operation-correlated logs and diagnostics
cavetto-dev logs query --operation op-123

# Scenario and assertion report
cavetto-dev test report --run run-123

# Compare evidence across app generations
cavetto-dev history compare --generation gen-12 --against gen-11
~~~

These are target command examples, not implemented CLI commands.

Query contracts must provide:

- explicit project/target-environment/session/generation/operation scope;
- stable ordering and cursor-based pagination;
- bounded result count and payload expansion;
- filters by time, severity, event kind, origin, function/port and Scenario;
- references for large artifacts rather than embedding large binaries in normal responses;
- explicit missing, redacted, unsupported, truncated and storage-gap states.

MCP exposes the same bounded query operations. It does not expose arbitrary SQL, unrestricted filesystem access or raw database paths.

The execution-show response should be a projection over Operations, Receipts, Spans, Trace records, causal links and related assertions. It must not maintain a second execution-history database.

## 9. Retention, privacy and security

### 9.1 Retention classes

Retention is policy-driven; this document does not freeze fixed day counts.

| Data | Default policy direction |
|---|---|
| Project, Target Environment, Runtime Process Instance, Session and Generation identity | Preserve as long as referenced evidence is retained |
| Scenario definitions and versions | Long-lived |
| Failed/inconclusive runs and pinned diagnostics | Preserve preferentially |
| Successful detailed run evidence | Configurable time/size retention |
| High-volume optional DEBUG/TRACE | Shorter configurable retention or sampling |
| Audit and Test Control provenance | Separate strict retention policy; not silently removed by ordinary log cleanup |
| Explicitly pinned evidence/artifacts | Never auto-prune until unpinned under an authorized action |

Evidence is immutable while retained: normal operation may append records but must not rewrite historical event payloads or silently change their provenance. Retention is a separate, authorized maintenance operation with an audit record. Physical removal must not mutate the original evidence or leave dangling foreign keys: write an `evidence_tombstones` record in the same retention transaction, retain dependent IDs/references as unavailable, and make queries resolve them as expired or deleted. Assertions, reports and diagnostic bundles must not claim removed evidence is still available. Queries distinguish retained, expired, redacted and explicitly deleted evidence. Export/pinning must be explicit and verifiable.

### 9.2 Data protection

- Classify sensitive fields at the producer/provider boundary and redact before persistence.
- Never persist access tokens, passwords, private keys or session secrets in raw form.
- Preserve a redaction marker and field path so the reader can distinguish redacted content from absent content.
- Restrict database and artifact filesystem permissions to the Runtime user/application.
- Apply the same Session Lease and read permissions to CLI, MCP and Test SDK queries.
- Audit configuration changes, data exports, retention actions and privileged interventions.
- Release builds have Development Runtime disabled by default, consistent with the parent runtime design.

## 10. Platform strategy

The logical record model, query semantics and migration definitions should be shared. The physical persistence adapter is platform-specific.

DB1 establishes the Native SQLite correctness baseline; it does not assert that Android, iOS or Web already share identical filesystem, WAL or durability behavior. DB5 owns platform-specific persistence adapters and their capability evidence. Native WAL and `synchronous=FULL` assumptions must not be copied to browser OPFS/VFS without a separately verified capability and failure model.

| Target | Storage direction | Capability boundary |
|---|---|---|
| Linux / Windows / macOS | Native SQLite file in the user application-data area | WAL and native filesystem semantics, subject to actual filesystem capability |
| Android | SQLite in application-private storage | No shared external database path by default |
| iOS | SQLite in the application sandbox | Backup/exclusion and lifecycle behavior must follow platform policy |
| Web / WASM | SQLite WASM with OPFS-backed VFS in a Worker where supported | Browser security, Worker and OPFS capabilities must be detected; unsupported/volatile mode must be reported honestly |

For Web, do not assume Native filesystem APIs exist in the browser context. OPFS access is Worker-oriented and browser support/security requirements must be capability-checked. If durable browser storage is unavailable, report a reduced/volatile persistence capability; do not claim the same durability as Native SQLite.

For the Native Rust implementation, rusqlite is the preferred initial candidate because each Runtime Process Instance owns one synchronous writer lane and does not need an async connection pool merely to wrap SQLite. This is a selection direction, not a claim that the crate is already integrated. Verify the current workspace, platform build constraints, bundled/system SQLite choice and mobile/Web integration before locking the dependency.

## 11. Performance and observability requirements

The storage subsystem must expose its own health and overhead so the evidence system does not become an invisible source of UI latency.

Measure at least:

- producer-to-Collector latency;
- queue depth and high-water duration;
- write batch size and commit latency distribution;
- durable acknowledgement latency;
- dropped/sampled records and sequence gaps by producer/class;
- writer errors and busy retries;
- WAL size and checkpoint duration;
- database size and artifact size growth;
- query latency and rows/payload bytes returned;
- storage overhead during Dev, Debug and Test profiles;
- impact on GPUI frame timing and Hermes callback latency.

No numeric throughput or latency target is fixed by this design. Establish representative workloads and baselines before choosing queue capacities, batch sizes, retention limits or indexes.

Large arrays, object graphs and history are paginated or summarized. Inspection remains read-only by default. The Runtime must not continuously serialize the entire heap or Scene merely because persistent storage exists.

## 12. Implementation sequence and acceptance

These DB milestones are implementation slices within the existing Development Runtime. They do not create a separate data platform or replace P0–P9, D0–D8.

| Milestone | Scope | Acceptance |
|---|---|---|
| DB0 — Store contract (P6 prerequisite) | Freeze Project + Target Environment scope, identity lifecycle, multi-process writer and Session Lease/fencing model, record taxonomy, schema versioning, GCP field mapping and persistence acknowledgements | Identity and lifecycle review passes; multi-process writer semantics and every record family's ownership/correlation rules are explicit |
| DB1 — Native SQLite core (P6) | Migrations, per-process writer lane, bounded queue, WAL, read connections, transaction-level store sequence, health and recovery | One or more Runtime Process Instances can safely read/write one local store; contention, writer failure and interrupted commits are detected; UI/VM threads never wait on SQLite |
| DB2 — Operation evidence (D5) | Persist Operations, stage receipts, event records, spans, causal links and observations | One real operation can be queried after app restart, with missing evidence explicitly identified |
| DB3a — Test Control provenance (D4) | Persist Fixture/provider snapshots, Mock/Fault/Hook activation intent, result and teardown provenance | An intervention cannot become active without required critical provenance being committed |
| DB3b — Scenario outcomes (D6) | Persist Scenario runs, independent assertion results, Scenario Outcome and required evidence references | Operation completion, Scenario Outcome and Evidence Status remain independently queryable; required evidence failure cannot produce PASS |
| DB4 — Diagnostics and artifacts (P8 integration) | Content-addressed artifacts, consistent snapshot export, bundle validation, retention and privacy controls | Exported bundle validates selected evidence/artifact hashes and reports missing or expired evidence |
| DB5 — Platform adapters (P9) | Android/iOS and Web/WASM persistence adapters; Native platform hardening as needed | Each target reports actual durability/storage capabilities and passes migration, recovery, lifecycle and capability tests |

### 12.1 First vertical-slice acceptance

Create and use the **Settings / Retry / Capability Demo** (current `apps/settings-solid` / `apps/settings-redux` as appropriate) and its two-stage test plan.

1. Start a Development Runtime Session and record its app Generation.
2. Load a declared Settings Fixture and activate a controllable Storage Provider.
3. Click Save through the actual GPUI Host input path.
4. Persist host input, listener delivery, selected function invocations, dependency calls and stage receipts.
5. Inject a first-attempt storage failure; persist the Fault configuration and intervention provenance.
6. Verify error handling and the resulting UI/Scene state.
7. Click Save again and verify the successful storage result independently from the UI message.
8. Persist the assertion results and required evidence, then report PASS only after critical evidence commits.
9. Restart the application, producing a new Generation while retaining the logical Session/store history.
10. Query the original Operation and Scenario run through CLI; retrieve its execution sequence, logs, spans, Test Control provenance, assertions and artifact references.
11. Export and validate a failure/success evidence bundle.

Acceptance is not satisfied by a successful in-process query. The restart-and-read step proves that the evidence is actually durable.

### 12.2 Required failure tests

- Kill the Runtime with records queued but not committed.
- Interrupt a write transaction and verify SQLite recovery behavior.
- Force writer failure and confirm storage_degraded plus explicit sequence gaps.
- Verify that required evidence persistence failure cannot produce Scenario PASS.
- Run concurrent paginated readers while the writer appends records.
- Hold a reader open and verify WAL/checkpoint diagnostics detect the condition.
- Crash during artifact write/rename/metadata commit and verify orphan cleanup without dangling committed references.
- Migrate a copy of each supported prior schema version and verify data integrity.
- Verify redaction applies before values reach SQLite and exported bundles.
- Verify retention does not silently remove evidence referenced by pinned reports or audit records.

## 13. Decisions and deferred choices

### Accepted design decisions

1. SQLite is the single local structured persistence store for Development Runtime evidence.
2. Application business storage remains separate.
3. One Runtime Process Instance owns one writer lane; SQLite serializes write transactions across processes that share one local database.
4. CLI, MCP and Test SDK query through the same Runtime protocol.
5. Store history spans Development Sessions, Runtime Process Instances and App Generations.
6. Logs, Trace, Audit and event-shaped evidence share ingestion infrastructure but retain distinct types and policies.
7. Operation Status, Scenario Outcome and Evidence Status are independent dimensions.
8. Invocation is a Span kind; Execution Graph is a Trace/Span projection; Behavior Contract is Scenario assertions.
9. Large artifacts use content-addressed file storage indexed by SQLite.
10. Missing critical persistence evidence makes verification inconclusive, never passed.
11. Native WAL is local-file only; remote access is protocol-based.

### Deferred until implementation evidence exists

- Exact SQL column definitions, constraints and migration files.
- Exact Runtime database path and canonical Project + Target Environment identity encoding.
- Queue capacity, batch size, flush cadence and hard performance targets.
- Exact retention periods and maximum store size.
- FULL versus NORMAL after measured platform-specific durability/performance evaluation.
- Final SQLite crate/build mode and mobile linking strategy.
- Browser OPFS VFS selection and fallback behavior.
- Whether FTS5 is needed after structured query patterns are measured.
- Whether any small, high-frequency payload should use a compact binary encoding instead of JSON.

## 14. References

- [SQLite Write-Ahead Logging](https://sqlite.org/wal.html)
- [SQLite PRAGMA synchronous](https://sqlite.org/pragma.html#pragma_synchronous)
- [SQLite Online Backup API](https://sqlite.org/backup.html)
- [SQLite FTS5](https://sqlite.org/fts5.html)
- [SQLite WASM persistence and OPFS](https://sqlite.org/wasm/doc/trunk/persistence.md)
- [rusqlite documentation](https://docs.rs/rusqlite/latest/rusqlite/)
- [SQLx SQLite documentation](https://docs.rs/sqlx/latest/sqlx/sqlite/index.html)


## 15. Runtime Evidence Event Catalog integration

The normative record semantics, Common Envelope, Event Catalog, Span lifecycle, async Trace Context, Test Control provenance, Log/Observation payload rules and conformance requirements are defined in [Runtime Evidence Event Catalog](./RUNTIME_EVIDENCE_EVENT_CATALOG.md). That document and `schemas/evidence/0.1/` are the authority for Runtime evidence records. This section records their storage-specific integration.

### 15.1 Authoritative records and projections

- `event_records` stores append-only Span lifecycle facts (`span.started`, `span.ended`, `span.interrupted`), Events and Logs.
- `spans` is a rebuildable materialized projection, not a second source of truth.
- `causal_links` is a projection of explicit causal-link records.
- Span lifecycle record insertion and projection update occur in the same SQLite transaction.
- A Span has at most one terminal state. Conflicting terminal writes are integrity failures; identical record-ID retries are idempotent.
- Recovery appends `span.interrupted` for committed starts without a terminal. It never fabricates a successful end. Unfinished Operation/Scenario evidence is marked incomplete independently.

### 15.2 Artifact capability sequencing

Split the former DB4 work into two increments:

- **DB4a (P6/D5 prerequisite):** content-addressed artifact write, hash verification, metadata registration, bounded read and reference validation. This is required for frame/screenshot/debugger observation references used by Trace and Scenario.
- **DB4b (P8):** consistent evidence snapshot, diagnostic bundle export, manifest generation, bundle validation and retention orchestration.

DB4a does not imply completion of the P8 export/bundle capability.

### 15.3 Schema version separation

Envelope version, per-event payload version, Runtime wire protocol version and SQLite schema version are independent. The JSON Schema files under `schemas/evidence/0.1/` validate record envelopes and payload families; Rust typed models/validators enforce the same contract at runtime. SQLite migrations remain independently versioned.

## 16. Recording and Replay persistence

The detailed runtime semantics are defined by [Deterministic Recording & Time-Travel Debugging](./DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md). This section defines how those records reuse the existing Evidence Store.

### 16.1 Storage ownership

Recording metadata and Replay Run results belong in the existing Project + Target Environment Evidence Store. Do not add a second database, Recording daemon, or a Recording-specific event bus.

The Store is responsible for durable metadata, indexes, relationships, integrity results and content-addressed artifacts. The Replay Coordinator and Recording Collector remain services in the existing Development Runtime.

### 16.2 Logical storage model

The storage design may add the following logical records/projections after the Recording contract is validated:

| Record/projection | Responsibility |
|---|---|
| `recordings` | Recording identity, manifest reference, first/last Recording sequence, completeness and finalization state |
| `recording_segments` | Immutable segment metadata, sequence range, event count, checksum and content-addressed artifact reference |
| `replay_runs` | Replay Target identity, parent Recording, Replay outcome, last matched sequence and first divergence |
| `replay_overrides` | Explicit Branch Replay parent cursor, replacement inputs and intervention provenance |
| `recording_capabilities` | Capability Replay Policies and per-target support/unsupported reasons |

These are candidate logical names, not a frozen SQL schema. Follow DB0-style review of exact indexes/constraints only after capture/replay payloads are stable. Do not add migration/compatibility machinery for obsolete development-only data.

### 16.3 Ordering and integrity

Recording sequence is a separate monotonically increasing order scoped to one Recording. It is not producer-local sequence, monotonic timestamp, Evidence Store `store_sequence`, or Operation/Span sequence.

The SQLite Store indexes Recording sequence ranges and segment metadata. The Recording journal preserves the exact ordered inputs. Causal links remain explicit and are never inferred from timestamp proximity.

Every finalized segment includes content digest, schema/format version, first/last sequence and count. Replay verifies every required segment before claiming an identical/complete result. A missing segment, checksum mismatch, sequence gap, failed append, or process interruption before finalization marks the Recording incomplete.

### 16.4 High-volume payloads

Do not put every high-frequency input sample, timer event or replay input in a synchronous SQLite transaction or a general-purpose `event_records` row. Use the recorder-owned bounded journal and immutable content-addressed segment artifacts. SQLite stores the indexes and lifecycle events.

Recording-critical events cannot be silently sampled. If the recorder cannot preserve an event before application consumption, the Runtime must apply the declared backpressure/stop-and-mark-incomplete policy. Any sampling used for optional diagnostic observations must be declared separately and cannot change the required replay input sequence.

### 16.5 Coverage projection

Coverage Ledger data is derived from Feature/Behavior declarations, Scenario assertions, Recording/Replay results and committed evidence. It must not be a manually editable parallel status database.

Initially query the existing Evidence Store and external test report artifacts. Materialize a projection only after measured query patterns justify it. The projection must be rebuildable from authoritative source evidence and must mark deleted/expired evidence unavailable instead of retaining a false verified state.

## 17. Coherent UI observation and visual artifact provenance

Reuse the same Observation, Operation, Test Step, Trace and Artifact records. An observation identifies logical versus rendered Scene revision, App Generation/code revision, Window/frame, clock domain and sequence. A frame artifact identifies capture class (render target, selected window, screen), source backend, target/window, actual frame/revision when verifiable, timestamp, logical/pixel dimensions and scale/transform, crop, media type, digest and capture profile. Unsupported/unverifiable fields stay explicit; do not bind a system screenshot to an unproven frame. Store images/content-addressed payloads outside hot SQLite rows; JSON returns references and paged or binary access. Deltas identify immutable base and target; evicted base is explicit. Expected Golden images are reviewed repository assets, not mutable run artifacts. Actual/Diff and comparison report are run evidence with baseline digest/profile and independent result; required evidence must commit before PASS. Annotated images are separate derivatives. Use configurable budgets, sampling, loss accounting and low-cost flight recorder; owner threads never wait on database or transfer. See [Visual Regression Testing](./product/features/FTR-TST-009-visual-regression-testing.md).
