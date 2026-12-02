# GPUI Development Runtime — Persistent Evidence Store Design

- **Status:** Accepted design direction; implementation not started
- **Version:** 0.1
- **Parent architecture:** [Agent-Native GPUI Runtime](./AGENT_GUI_RUNTIME_ARCHITECTURE.md)
- **Runtime design:** [Development Runtime Design](./DEVELOPMENT_RUNTIME_DESIGN.md)
- **Testing model:** [GUI Testing / Debugging Iteration Plan](./GUI_TESTING_DEBUGGING_ITERATION_PLAN.md)
- **Implementation plan:** [Agent GUI Runtime Plan](./AGENT_GUI_RUNTIME_PLAN.md)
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

**Decision:** SQLite is the single local structured persistence store for the GPUI Development Runtime. It is not merely a log sink. It is the durable evidence source for development history, execution inspection, test results and diagnostics.

This document defines a target design. It does not claim that SQLite storage, the Runtime, CLI, MCP, Test Control, Trace or Scenario capabilities are already implemented.

## 2. Product and ownership boundaries

### 2.1 Keep application data separate

The Development Runtime database is not the database of the application being developed.

| Store | Owns | Examples |
|---|---|---|
| Application storage | Application business data and user state | Settings, accounts, documents, playlists |
| Development Runtime evidence store | Development and test evidence | Logs, traces, invocation spans, receipts, assertions, test-control provenance, artifacts |

A test may inspect an application's storage through a declared Storage Provider. It must not silently use the Development Runtime database as a substitute for the application's persistence layer.

### 2.2 One local store, one Runtime owner

- The Rust Development Runtime owns the evidence-store lifecycle, schema, write path, query semantics and access control.
- Runtime producers in Rust, GPUI, C++, Hermes and framework adapters submit typed records to the same collection boundary.
- A single SQLite writer serializes database mutations.
- CLI, MCP and Test SDK are clients of the same Runtime query and control protocol. They do not open the database file independently.
- A remote Agent queries the target-side Runtime through the existing authenticated Runtime protocol and MCP Streamable HTTP over HTTPS. It does not mount or open the target's SQLite file.
- Application code does not receive unrestricted access to the evidence database.

This preserves one source of truth and prevents clients from implementing different filtering, authorization or receipt semantics.

### 2.3 Database scope and location

Use one local evidence database per Development Runtime workspace/target-host scope. It contains multiple Runtime instances where applicable, Sessions, app Generations and Scenario runs.

The database persists across Session and app-generation boundaries. An app restart increments the Generation; it does not create a new evidence database or erase prior evidence.

The default database belongs in the user's application-data area, under a stable workspace identity. Do not put a live evidence database in the source repository by default: it can contain sensitive runtime data, grow rapidly and produce irrelevant source-control changes. A project-local portable export is an explicit operation, not the default live store.

The precise platform-specific path and workspace identity algorithm are implementation details to freeze when the Runtime storage root is implemented.

## 3. Unified evidence model

### 3.1 Evidence families

The store must preserve the distinction between different kinds of evidence even when they share the same ingestion and storage infrastructure.

| Family | Answers | Primary representation |
|---|---|---|
| Logs | What happened, and what diagnostic message was emitted? | Typed event record with severity and source |
| Trace | What was the causal execution sequence? | Typed events, sequence and explicit causal links |
| Invocation / Span | Which function, task or dependency actually executed? | Structured span plus start/end events |
| Audit | Which actor or test intervention changed the development environment? | Durable, provenance-bearing audit record |
| Metrics | How often and how long did something happen? | Aggregates and measured samples; not a replacement for trace evidence |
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

## 4. Logical data model

The following is the initial logical schema, not a frozen SQL migration. The exact columns, constraints and indexes are finalized in DB0 after checking the repository's actual Rust workspace and protocol schemas.

### 4.1 Core lifecycle entities

| Table | Responsibility | Key fields |
|---|---|---|
| store_meta | Store identity and schema metadata | store ID, schema version, created time |
| workspaces | Stable project/workspace identity | workspace ID, canonical identity, display metadata |
| runtime_instances | Runtime process/installation identity | runtime instance ID, host/platform, build identity |
| app_generations | One app process/build generation | generation ID, runtime instance, build/bundle identity, start/end |
| sessions | Logical development and control sessions | session ID, workspace, target, owner/lease metadata, lifecycle |
| operations | User/Agent operations | operation ID, type, origin, status, start/end, generation |
| operation_stages | Stage-aware operation receipt details | operation ID, stage, status, timestamps, evidence references |

Session and Generation identities are separate. A logical Session may span application restarts, while handles tied to an old Generation must still become stale.

### 4.2 Event and execution evidence

| Table | Responsibility | Key fields |
|---|---|---|
| event_records | Logs, Trace events, Audit, diagnostics and state-change events | record ID, kind, event name, severity, sequence, timestamp/clock identity, origin, correlation IDs, typed payload |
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
| scenario_runs | One independent Scenario execution | run ID, scenario version, session/generation, status, start/end |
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

- workspace_id
- runtime_instance_id
- session_id
- generation_id
- operation_id
- trace_id
- span_id
- parent_record_id / parent_span_id
- producer_id and producer_sequence
- clock_id
- store-assigned sequence
- scene_revision
- frame_id
- target/semantic identity

A record may omit a field when the relationship genuinely does not exist. Do not fabricate IDs to make every row look fully correlated.

Preserve producer clock identity and sequence. The store-assigned sequence defines the order in which the collector accepted records; it does not rewrite the producer's event time. Correlation must be based on explicit IDs/links and declared sequence domains, not timestamp proximity.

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
                 SQLite Writer
                         |
                         v
                Persistent Store
~~~

- Producers emit typed records and never execute SQLite transactions on the GPUI UI thread or Hermes owner thread.
- The Rust Collector validates schema, normalizes common context, applies redaction and assigns store sequence numbers.
- A bounded queue separates runtime production from disk I/O.
- One dedicated writer owns mutations to the database file and performs short transactions, normally batching independent records.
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

The collector must expose queue depth, writer health, dropped/sampled counts, last committed sequence and storage-degraded state. A query must be able to distinguish “no event occurred” from “the event may have been dropped or was not captured.”

Do not let a database outage block the GPUI event loop or Hermes execution thread. Ordinary UI interaction may continue, but the Runtime must mark evidence as incomplete and set storage_degraded. It must not issue a complete test PASS when required evidence could not be persisted.

For a Test Control intervention, persist the configuration snapshot and an activation intent before applying the intervention. Record its activation result afterward. If the required critical write fails, reject the intervention rather than activating an untraceable configuration.

### 5.3 Commit acknowledgement and test result integrity

The write API distinguishes at least:

- accepted: validated and accepted by the Collector;
- queued: waiting for the writer;
- committed: transaction committed to SQLite;
- failed: persistence failed;
- dropped: explicitly discarded under a declared best-effort policy.

Only committed satisfies a durable evidence requirement.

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
- one Runtime-owned writer;
- separate read-only/read connections for query clients;
- short write transactions and bounded batch commits;
- foreign-key enforcement on every connection;
- a configured busy timeout and explicit handling of SQLITE_BUSY;
- checkpoint monitoring and controlled checkpointing;
- pagination for long-running history reads.

WAL allows readers and a writer to proceed concurrently, but it does not turn SQLite into a multi-writer database. A database file must not be placed on a network filesystem and opened by multiple machines. Remote access goes through the Runtime protocol.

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
gpui-lab history sessions

# One operation, including receipt, calls, trace and evidence references
gpui-lab execution show op-123

# Function or dependency invocation history
gpui-lab execution calls --function settings.save

# Operation-correlated logs and diagnostics
gpui-lab logs query --operation op-123

# Scenario and assertion report
gpui-lab test report --run run-123

# Compare evidence across app generations
gpui-lab history compare --generation gen-12 --against gen-11
~~~

These are target command examples, not implemented CLI commands.

Query contracts must provide:

- explicit workspace/session/generation/operation scope;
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
| Workspace, Runtime, Session and Generation identity | Preserve as long as referenced evidence is retained |
| Scenario definitions and versions | Long-lived |
| Failed/inconclusive runs and pinned diagnostics | Preserve preferentially |
| Successful detailed run evidence | Configurable time/size retention |
| High-volume optional DEBUG/TRACE | Shorter configurable retention or sampling |
| Audit and Test Control provenance | Separate strict retention policy; not silently removed by ordinary log cleanup |
| Explicitly pinned evidence/artifacts | Never auto-prune until unpinned under an authorized action |

Retention must preserve referential integrity. Deleting event rows must not leave assertion results or diagnostic bundles claiming evidence that no longer exists. Export/pinning must be explicit and verifiable.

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

| Target | Storage direction | Capability boundary |
|---|---|---|
| Linux / Windows / macOS | Native SQLite file in the user application-data area | WAL and native filesystem semantics, subject to actual filesystem capability |
| Android | SQLite in application-private storage | No shared external database path by default |
| iOS | SQLite in the application sandbox | Backup/exclusion and lifecycle behavior must follow platform policy |
| Web / WASM | SQLite WASM with OPFS-backed VFS in a Worker where supported | Browser security, Worker and OPFS capabilities must be detected; unsupported/volatile mode must be reported honestly |

For Web, do not assume Native filesystem APIs exist in the browser context. OPFS access is Worker-oriented and browser support/security requirements must be capability-checked. If durable browser storage is unavailable, report a reduced/volatile persistence capability; do not claim the same durability as Native SQLite.

For the Native Rust implementation, rusqlite is the preferred initial candidate because the Runtime owns one synchronous writer and does not need an async connection pool merely to wrap SQLite. This is a selection direction, not a claim that the crate is already integrated. Verify the current workspace, platform build constraints, bundled/system SQLite choice and mobile/Web integration before locking the dependency.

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
| DB0 — Store contract | Freeze workspace/store scope, record taxonomy, schema versioning, typed payload rules, privacy classes and persistence acknowledgements | Schema and lifecycle review passes; every record family has ownership and correlation rules |
| DB1 — SQLite core | Migrations, one writer, bounded queue, WAL, read connections, health and recovery | Process can write/read representative records; writer failure and interrupted commit are detected; UI/VM threads never wait on SQLite |
| DB2 — Operation evidence | Persist Operations, stage receipts, event records, spans, causal links and observations | One real operation can be queried after app restart, with missing evidence explicitly identified |
| DB3 — Test Control and assertions | Persist Fixture/provider configuration snapshots, intervention provenance, Scenario runs and assertion results | Mock/Fault/Hook activity and independent assertion evidence can be retrieved and checked |
| DB4 — Diagnostics and artifacts | Content-addressed artifacts, consistent snapshot export, bundle validation, retention and privacy controls | Exported bundle validates all selected evidence and artifact hashes |
| DB5 — Platform adapters | Native desktop/mobile and Web/WASM persistence adapters | Each target reports actual durability/storage capabilities and passes migration, recovery and lifecycle tests |

### 12.1 First vertical-slice acceptance

Use the existing GPUI Settings Demo and its two-stage test plan.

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
3. Runtime is the sole writer owner; producers use a typed Collector and bounded write queue.
4. CLI, MCP and Test SDK query through the same Runtime protocol.
5. Store history spans Sessions and app Generations.
6. Logs, Trace, Audit and event-shaped evidence share ingestion infrastructure but retain distinct types and policies.
7. Invocation is a Span kind; Execution Graph is a Trace/Span projection; Behavior Contract is Scenario assertions.
8. Large artifacts use content-addressed file storage indexed by SQLite.
9. Missing critical persistence evidence makes verification inconclusive, never passed.
10. Native WAL is local-file only; remote access is protocol-based.

### Deferred until implementation evidence exists

- Exact SQL column definitions, constraints and migration files.
- Exact Runtime database path and workspace identity algorithm.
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
