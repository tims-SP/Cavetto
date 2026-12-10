# Runtime Evidence Event Catalog

- **Status:** Design contract v0.1 (schema draft; implementation pending)
- **Scope:** Runtime evidence records, event semantics, trace context, capture/persistence and conformance.
- **Related:** [Persistent Evidence Store](./PERSISTENT_EVIDENCE_STORE_DESIGN.md), [Development Runtime](./DEV_RUNTIME_DESIGN.md), [Agent Runtime Plan](./DEVTOOLS_IMPLEMENTATION_PLAN.md)
- **Normative language:** MUST, MUST NOT, SHOULD and MAY describe contract requirements.

This document defines the shared typed evidence contract used by the Rust Runtime, GPUI, Hermes, framework adapters, application providers and Test Control. It does not introduce a separate event bus, tracing engine, logging service or mocking engine.

## 1. Architecture and record semantics

The Collector is the single ingestion boundary. Producers submit typed records; the Collector validates the envelope and payload, resolves context, applies capture/redaction policy, enforces size limits and submits accepted records to the Evidence Store.

There are four record kinds:

| Kind | Meaning | Durable representation |
|---|---|---|
| `span` | A bounded execution process with start and terminal facts | Append-only lifecycle records in `event_records`; rebuildable `spans` projection |
| `event` | An instantaneous occurrence or state transition | `event_records` |
| `log` | A diagnostic message or structured error | `event_records` |
| `observation` | A bounded point-in-time state observation | `observations` plus optional Artifact |

Audit is an Event with explicit actor, target, intervention and outcome; it is not a fifth record kind. Trace is a query view over Trace IDs, Spans and causal links, not an independent source of truth.

### 1.1 Store authority

- `event_records` is the append-only source of truth for Span lifecycle facts, Events and Logs.
- `spans` is a materialized query projection. It MUST be rebuildable from lifecycle records and MUST NOT be treated as an independent authority.
- `causal_links` is a query projection of explicit causal-link records.
- Observation metadata is stored in `observations`; large content is stored as content-addressed Artifacts.
- Operation and Scenario tables are projections/results with their own existing contracts. They do not replace the underlying evidence records.

A Span start/end/interruption record and its projection update MUST commit atomically in one SQLite transaction. A terminal transition MUST be idempotent by record identity and unique by Span identity.

## 2. Common Record Envelope

Every record MUST carry the common envelope. Payloads are closed, versioned structures selected by `record_kind`, `event_name` and `payload_version`. Unknown event names or unsupported payload versions MUST be rejected or retained only through an explicitly declared opaque-compatibility path; they MUST NOT be interpreted as a known event.

### 2.1 Envelope fields

| Field | Type | Requirement |
|---|---|---|
| `envelope_version` | integer | Required; v0.1 contract uses `1` |
| `record_id` | string | Required; globally unique within the Store |
| `record_kind` | enum | Required: `span`, `event`, `log`, `observation` |
| `event_name` | string | Required; registered Catalog name |
| `payload_version` | positive integer | Required; version of this event's payload |
| `occurred_at` | object | Required; producer event time and clock domain |
| `observed_at_utc` | RFC3339 timestamp | Optional; Collector observation time |
| `producer` | object | Required; component that emitted the record |
| `origin` | object | Required; actor and entry channel |
| `context` | object | Required; applicable Runtime/Session/Operation/Trace identities |
| `intervention` | object | Optional; Test Control intervention reference |
| `capture` | object | Required; capture-policy identity and level |
| `persistence_class` | enum | Required: `best_effort`, `durable`, `critical` |
| `payload` | object | Required; event-specific closed schema |

`store_sequence` is assigned by SQLite inside the commit transaction. It is Store metadata, not producer-supplied Envelope data.

### 2.2 Time

```json
{
  "occurred_at": {
    "wall_time_utc": "2026-12-03T10:00:00Z",
    "monotonic_ns": "123456789012345",
    "clock_id": "runtime-clock-01"
  },
  "observed_at_utc": "2026-12-03T10:00:00.001Z"
}
```

- `wall_time_utc` is for display and cross-system reference.
- `monotonic_ns` is a decimal string to avoid JSON number precision loss.
- Monotonic values are comparable only within the same `clock_id`.
- `observed_at_utc` is when the Collector observed the record; it does not replace event time.
- Timestamp proximity MUST NOT be used to infer causality.
- Span duration is computed only when start/end monotonic values share a clock domain. Otherwise duration is unavailable.

### 2.3 Producer, origin and intervention

These are distinct dimensions and MUST NOT be merged.

```json
{
  "producer": {
    "producer_id": "runtime.test_control",
    "instance_id": "producer-instance-01",
    "kind": "test_control",
    "scope": "dependency_override",
    "sequence": 128
  },
  "origin": {
    "actor": "agent",
    "channel": "mcp"
  },
  "intervention": {
    "kind": "dependency_override",
    "id": "override-payment-01"
  }
}
```

- Producer identifies the component that emitted the record.
- Origin identifies who initiated the behavior and through which channel.
- Intervention identifies the test/debug intervention associated with the behavior.
- Producer sequence is local to its producer/instance/clock domain. It is not Store order.

Initial Producer kinds: `runtime`, `gpui`, `hermes`, `framework`, `application_provider`, `test_control`, `platform`, `debugger`.

Initial Origin actors: `user`, `agent`, `application`, `runtime`, `test_runner`, `platform`.

Initial Origin channels: `gpui_ui`, `cli`, `mcp`, `test_sdk`, `deep_link`, `framework_internal`, `runtime_internal`, `platform_callback`.

Initial intervention kinds: `fixture`, `dependency_override`, `fault`, `hook`, `route_test_entry`, `debugger_edit`.

### 2.4 Context

Context may contain:

- `runtime_process_instance_id`
- `session_id`
- `generation_id`
- `operation_id`
- `scenario_run_id`
- `trace.trace_id`
- `trace.span_id`

Only applicable identities are included; producers MUST NOT fabricate IDs to fill optional relationships. When Trace context is present, `trace_id` and current `span_id` are supplied together. Project and Target Environment identify the Store scope and are not redundantly serialized into every record.

## 3. Trace Context and asynchronous propagation

The Rust Runtime owns the canonical internal Execution Context:

```rust
struct ExecutionContext {
    session_id: SessionId,
    generation_id: GenerationId,
    operation_id: Option<OperationId>,
    scenario_run_id: Option<ScenarioRunId>,
    trace_id: TraceId,
    current_span_id: Option<SpanId>,
}
```

The implementation may add validated propagation metadata but MUST preserve these identity semantics.

Rules:

1. A synchronous child execution inherits the current Trace and uses the current Span as parent.
2. A Runtime-managed async task receives an explicit context copy at task creation/scheduling; context MUST be restored for each poll/execution segment.
3. Hermes owner-thread commands carry context in the queued command envelope.
4. Framework callbacks receive context from the Host Dispatch boundary.
5. Dependency calls and Hook invocations receive context explicitly.
6. A detached background task may start a new Trace and MUST create an explicit causal link to its triggering Span.
7. Cross-process/trust-boundary propagation is explicit and validated; thread-local state is not a transport protocol.
8. Two interleaved Futures MUST NOT share mutable current-span state.

Do not hold a thread-local Span enter guard across Rust `.await`. Bind context to the Future/task so it is entered and exited for each poll. This contract does not promise automatic tracing of every arbitrary JavaScript Promise or every uninstrumented function. The first implementation covers explicit Runtime-managed boundaries: GPUI Host Dispatch, Hermes framework callbacks, Runtime-managed tasks, registered Dependency Ports, Hooks and declared application execution points. Unsupported/uninstrumented paths are reported honestly.

## 4. Span contract

### 4.1 Span kinds

Initial kinds:

- `operation`
- `function`
- `async_task`
- `dependency_call`
- `framework_callback`
- `fixture_setup`
- `fixture_cleanup`
- `hook_invocation`
- `route_transition`
- `debugger_operation` (capability-gated)

A Span has one `span_id`, one optional `parent_span_id`, a name, kind, start fact and at most one terminal fact. The start and terminal records have distinct `record_id` values but share the same `span_id`, Trace and applicable context.

### 4.2 Lifecycle

- Start: `record_kind=span`, `event_name=span.started`.
- Normal terminal: `record_kind=span`, `event_name=span.ended`, with status `ok`, `error`, `cancelled` or `timed_out`.
- Recovery terminal: `record_kind=span`, `event_name=span.interrupted`, generated by recovery, never fabricated by the dead producer.

A Span may transition only from `open` to one terminal state. A second conflicting terminal is an integrity error. A retry with the same record_id and identical content is idempotent. A retry with the same record_id but different content is an integrity conflict.

If a process terminates after a committed start without a terminal, recovery appends `span.interrupted` and updates the projection in one transaction. The interruption records both the original and recovery Runtime Process Instance IDs and the start record reference. It does not claim to know the exact instruction where execution stopped.

A crash before a start record commits leaves no Span fact. Recovery MUST separately mark affected unfinished Operation/Scenario evidence incomplete; absence of a committed start is not proof that the operation did not begin.

Parent-child relationships represent causal execution, not wall-clock containment. An async child may finish after its parent. This is valid and does not change its parent identity.

### 4.3 Causal links

Parent expresses the primary execution tree. Additional many-to-many relationships use explicit causal links, recorded as `causal_link.created` and projected into `causal_links`.

Initial relations: `scheduled`, `triggered`, `caused`, `awaited`, `derived_from`, `observed_after`. `observed_after` expresses observation order only, not business causation.

A causal link identifies source and target record/span references and MUST NOT be inferred from timestamps.

## 5. Event Catalog

Event names are stable dotted identifiers. Payload versions are independent of envelope and SQLite schema versions. The list below defines first-version semantics; optional capabilities may be unsupported, but unsupported events MUST NOT be synthesized.

### 5.1 Runtime lifecycle

| Event | Required payload |
|---|---|
| `runtime.process.started` | `runtime_build_id`, `target_descriptor`, `capabilities` |
| `runtime.process.stopped` | `shutdown_reason`, `final_store_sequence` |
| `runtime.process.recovered` | `previous_process_instance_id`, `recovery_result` |
| `runtime.session.attached` | `session_id`, `generation_id`, `role` (`observer`/`controller`/`owner`) |
| `runtime.session.detached` | `session_id`, `detach_reason` |
| `runtime.lease.acquired` | `lease_epoch`, `holder_instance_id`, `expires_at_utc`, optional `role`/`principal_id` |
| `runtime.lease.renewed` | `lease_epoch`, `expires_at_utc` |
| `runtime.lease.released` | `lease_epoch`, `release_reason` |
| `runtime.lease.fenced` | `rejected_epoch`, `current_epoch`, `rejection_reason` |
| `runtime.capture_policy.changed` | `policy_id`, `scope`, `previous_policy_id`, `new_policy_id` |
| `runtime.capture.loss_reported` | `producer_instance_id`, `window_start`, `window_end`, `counts_by_reason` |
| `capability.permission.evaluated` | `capability_id`, `decision`, `permission_state`, optional `scope_summary`, `reason` |
| `network.gateway.request` | `capability_id`, `method`, `url_redacted`, `decision`, `outcome`, optional `status_code` |

A dead process cannot emit its own stopped event. A later process records the observed recovery.

### 5.2 Operation and stages

`operation.accepted` records external acceptance. An Operation Span (`span_kind=operation`) records execution and terminal state. Operation status is a projection, not a second independent lifecycle fact.

| Event | Required payload |
|---|---|
| `operation.accepted` | `operation_kind`, `request_id`, optional `deadline_utc` |
| `operation.stage.completed` | `stage`, optional `stage_reference`, `scene_revision`, `frame_id` |
| `operation.stage.failed` | `stage`, `failure_class`, `error_code` |
| `operation.stage.timed_out` | `stage`, `deadline_utc`, `timeout_ms` |
| `operation.stage.unsupported` | `stage`, `capability_id`, `reason` |

Stages reuse the existing receipt contract: InputAccepted, HostDispatchComplete, FrameworkFlushComplete, SceneCommitComplete, LayoutComplete, FrameComplete and optional DomainComplete. A stage timeout does not by itself determine the overall Operation terminal result.

### 5.3 GPUI and framework

| Event | Required payload |
|---|---|
| `gpui.input.dispatched` | `host_event_id`, `input_kind`, optional `target_element_id`, `scene_revision` |
| `scene.committed` | `scene_revision`, `previous_revision`, `mutation_count` |
| `frame.completed` | `frame_id`, `scene_revision`, `render_generation`, `frame_result` |
| `framework.flush.completed` | `framework_id`, `flush_id`, `scene_revision` |

Framework callback execution is a `framework_callback` Span. GPUI input dispatch does not prove callback delivery, Scene commit or frame completion; each boundary requires its own evidence.

### 5.4 Route

A route change is a `route_transition` Span. A successful state change additionally emits `route.changed` with `previous_route_id`, `current_route_id`, `entry_mode` and `transition_id`.

Entry mode is exactly `user_navigation`, `deep_link` or `test_entry`. Test Entry MUST NOT be reported as User Navigation.

### 5.5 Scenario and assertions

| Event | Required payload |
|---|---|
| `scenario.run.started` | `scenario_id`, `scenario_version`, `run_id` |
| `scenario.run.terminal` | `run_id`, `outcome`, `evidence_status`, `required_evidence_committed` |
| `scenario.assertion.recorded` | `assertion_id`, `run_id`, `status`, `evidence_refs` |

Scenario outcomes reuse `passed`, `failed`, `inconclusive`, `unsupported`, `timed_out`, `infrastructure_failed`. PASS requires all required assertions to pass and all evidence declared necessary for PASS to be committed. Operation Status, Scenario Outcome and Evidence Status remain independent dimensions.

## 6. Test Control and Dependency Call Catalog

### 6.1 Dependency Call

One dependency invocation produces exactly one `dependency_call` Span, regardless of whether the provider is real or substituted. Do not emit duplicate `mock.invoked` and `dependency.called` records for the same invocation.

Required attributes:

- `dependency_port_id`
- `provider_id`
- `provider_kind`: `real`, `mock`, `stub`, `fake`
- optional `override_id`
- `spy_ids` (possibly empty)
- `call_index` within the declared configuration scope
- `outcome`: `returned`, `threw`, `cancelled`, `timed_out`
- optional `fault_trigger_id`

Spy is an observation wrapper, not a provider kind. Fault Injection is a rule applied to a call, not a provider kind. Call count and order are derived from Dependency Call Spans.

### 6.2 Intervention configuration lifecycle

The common Event family is:

- `test_control.intervention.activation_requested`
- `test_control.intervention.activated`
- `test_control.intervention.activation_failed`
- `test_control.intervention.deactivation_requested`
- `test_control.intervention.deactivated`
- `test_control.intervention.deactivation_failed`

Payload includes `intervention_kind`, `intervention_id`, `profile_id`, scope, configuration hash and result. Envelope `intervention.kind` and event `intervention_kind` share the canonical kinds: `fixture`, `dependency_override`, `fault_profile`, `hook`, `route_test_entry`, `debugger_edit`. Full sensitive configuration is referenced by version/hash rather than copied into every event.

For critical activation: commit activation intent first, apply intervention second, then record activated/activation_failed. If the critical intent cannot commit, reject activation. Deactivation failures remain explicit and must not be represented as successful cleanup.

Fixture preparation and cleanup are additionally represented by `fixture_setup` and `fixture_cleanup` Spans.

### 6.3 Fault

`test_control.fault.triggered` is emitted only when a configured fault rule actually matches a Dependency Call. Payload identifies fault/profile/rule IDs, dependency_call span and applied effect. Profile activation alone is not evidence that a fault occurred.

### 6.4 Hook

Configuration events:

- `test_control.hook.registered`
- `test_control.hook.enabled`
- `test_control.hook.disabled`
- `test_control.hook.unregistered`

Actual execution is a hook_invocation Span with hook identity/version, parameter summary, result and effect references. Registered and authorized dynamic hooks share this evidence boundary, including source/configuration digest and actual outcome.

## 7. Logs and Observations

### 7.1 Logs

Logs use `record_kind=log`, `event_name=log.recorded`, payload version 1. Payload includes severity (`trace/debug/info/warn/error/fatal`), bounded body, structured scalar attributes and optional structured exception metadata. Error Logs SHOULD carry current Trace/Span context.

Exception metadata includes type, bounded message and optional stack Artifact reference. Do not serialize arbitrary exception objects or emit duplicate exception lifecycle events for the same failure.

### 7.2 Observations

Observations use `record_kind=observation`, `event_name=observation.captured`. Payload includes observation ID/kind, source, snapshot schema ID/version, applicable Scene/frame revisions, Artifact references and availability.

Initial kinds: `ui_state`, `framework_state`, `application_state`, `debugger_scope`, `route_state`, `test_control_state`, `frame_state`.

Small bounded values may be stored inline. Screenshots, recordings, memory dumps and large snapshots use Artifact storage. Unsupported or uncaptured values must be represented honestly as unavailable/not_captured, not as empty successful snapshots.

## 8. Capture, persistence and privacy

### 8.1 Capture levels

Capture Policy may be set to `off` for a category, in which case no record is emitted for that category. Records that are emitted carry one of these levels:

- `lifecycle`: Runtime/Operation and essential execution boundaries.
- `selected`: additionally capture selected functions, modules and dependency ports.
- `verbose`: capture more detail within an explicitly bounded selected scope.

The Envelope's `capture.level` therefore excludes `off`; a record cannot claim to have been captured under an off policy.

Every record references policy_id and level. Span capture decisions are made at start; do not persist only one side of sampled spans. Structured filters are default; authorized custom diagnostic predicates/regex may run with scope, configurable budget and provenance. Report filter failures and drops; read-only inspection must not execute code implicitly.

### 8.2 Persistence classes

Reuse the Evidence Store classes without redefining them:

- `best_effort`: high-volume optional detail may be sampled/dropped with explicit loss accounting.
- `durable`: once accepted, must commit or report explicit failure.
- `critical`: reserved/confirmed persistence for audit, Test Control intervention and PASS-required evidence.

Queued is not committed. Accepted durable/critical records cannot be silently dropped. Failure to persist PASS-required evidence prevents PASS. A normal UI action need not be rolled back because diagnostics failed; the Operation must report storage degradation independently.

### 8.3 Loss states

Queries distinguish `not_captured`, `sampled_out`, `queue_dropped`, `write_failed` and `committed`. Loss reporting includes producer, time window and counts by reason. Absence of a record is not proof of absence of behavior when capture/storage was incomplete.

### 8.4 Payload safety

- Function arguments/results default to type/count/shape summaries, not raw object serialization.
- Scalar values require an explicit field allowlist.
- Object/array traversal is bounded by bytes, field count, item count, depth and time.
- Promise/Future internals are not recursively serialized.
- Getter, Proxy traps, `toJSON()` and functions MUST NOT be invoked by collection.
- Sensitive fields are redacted before enqueueing/persistence.
- Exception messages and stack content are bounded and classified.
- Large binary content is an Artifact, not an unbounded event payload.

Exact byte limits are performance-calibrated implementation parameters, but hard finite limits are mandatory in each producer/Collector contract.

## 9. Schema versioning and storage mapping

Envelope version, per-event payload version, wire protocol version and SQLite schema version are independent. Payload changes that alter meaning or validation require a new payload version. Unknown future versions MUST NOT be silently reinterpreted.

Proposed schema files:

```text
schemas/evidence/0.1/
  record.schema.json
  span.schema.json
  event.schema.json
  log.schema.json
  observation.schema.json
```

The root record schema validates the envelope and dispatches the payload to the schema selected by record_kind/event_name/payload_version. Each payload schema is closed with `additionalProperties: false`. Rust typed enums and runtime validators enforce the same contract; JSON Schema is not the only validation boundary.

| Evidence | Authoritative records | Query projection |
|---|---|---|
| Span lifecycle | `event_records` | `spans` |
| Event / Log | `event_records` | filtered query views |
| Causal links | causal-link records | `causal_links` |
| Observation | observation record | `observations` |
| Large binary | content-addressed Artifact | `artifacts` |
| Operation | accepted event + Operation Span/stages | `operations`, `operation_stages` |
| Test Control | intervention Events + snapshots | `test_control_snapshots` |
| Scenario | Scenario events/results | `scenario_runs`, `assertion_results` |

Retention MUST preserve tombstones for removed evidence identities so old references are not mistaken for available content.

## 10. Conformance requirements

The first conformance suite MUST test:

1. Valid/invalid Envelope and closed payload schemas.
2. Unknown event names and unsupported payload versions.
3. Normal return, exception, cancellation and timeout Span terminals.
4. Exactly one terminal per Span; idempotent same-record retry and conflicting-record rejection.
5. Crash recovery to interrupted, never synthetic success.
6. Parent relationships surviving parent/child time overlap and async completion.
7. Interleaved Futures preserving independent contexts.
8. Explicit causal links; no timestamp-based causal inference.
9. Real/Mock/Stub/Fake Provider identity and Spy wrapper identity.
10. Fault activation without trigger versus actual fault trigger.
11. Hook configuration versus invocation.
12. Route entry mode separation.
13. Log/Exception redaction and bounds.
14. Getter/Proxy/`toJSON` are not invoked.
15. Backpressure/loss accounting and critical persistence failure.
16. Scenario PASS blocked by missing required committed evidence.
17. Artifact file/hash/metadata consistency across crash points.

Documentation/schema validation is not Runtime implementation acceptance. Implementation gates change only after executable evidence exists.
