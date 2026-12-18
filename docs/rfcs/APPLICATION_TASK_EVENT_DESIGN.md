# Application Task & Event Delivery Design

- **Status:** Current proposal / deferred implementation scope: first-party reusable capabilities and bounded Surface/Operation contracts first; untrusted third-party distribution and hot-loading require appropriate VM/process isolation and filesystem, credential, and background-task capability contracts. Deferral is not a rejection of the broader application ecosystem.
- **Scope:** Provider-owned long-running Operations, Task lifecycle, application Domain Events, push subscriptions, replay/resynchronization, and bounded delivery
- **Parent architecture:** [Application Ecosystem Architecture](./APPLICATION_ECOSYSTEM_ARCHITECTURE.md)
- **Product direction:** [Built-in Foundation Applications & Open Application Ecosystem Plan](./BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md)
- **Domain:** [DOM-ECO — In-Program Application Ecosystem](../product/domains/application-ecosystem.md)

## 1. Goal and non-negotiable principles

A consumer must be able to invoke a provider-owned Operation, receive either a completed result or a Task reference, and observe later changes without repeatedly querying the provider.

The design has to support short operations, long-running work, cancellation, CLI/Agent consumers, and GUI consumers without turning the Runtime into a polling coordinator or allowing slow subscribers to stall application work.

The following principles are normative for this proposal:

1. **The provider owns the work.** The provider owns the Operation's business rules, execution, Task state, result, and any durable business history.
2. **The Runtime delivers; it does not become the business owner.** It coordinates invocation, typed lifecycle validation, subscription registration, routing, bounded buffers, and cancellation delivery. It does not invent a successful result or take over provider persistence.
3. **Task and Event are different concepts.** A Task describes work and its lifecycle. An Event reports a fact that occurred. Task lifecycle notifications and application Domain Events use separate semantic channels.
4. **Push is the normal observation path.** A subscriber receives an initial snapshot/replay boundary and then pushed updates. Periodic polling is not the default protocol.
5. **Snapshots are authoritative for current state.** Events communicate changes; they are not a substitute for a current Task or Entity snapshot.
6. **Delivery is bounded.** Subscriber queues and payloads have limits. A slow consumer must not block a provider, the GPUI UI thread, or a Runtime event loop.
7. **Durability is explicit.** The Feature Contract declares whether a Task or Event stream is transient or recoverable. The system does not promise infinite history or exactly-once delivery.
8. **No global event order is implied.** Ordering is defined within a Task stream or a declared provider Event stream.
9. **The Development Runtime evidence system remains separate.** Production Task state and application Domain Events are not stored in the Development Runtime Evidence Store and do not reuse its evidence catalog as their business schema.

This document defines a design contract, not a committed wire format, Rust API, database schema, or implementation claim.

## 2. Operation result and Task creation

An Operation should complete synchronously when its work is short and naturally bounded. A Task is not required merely because an Operation is exposed through an API.

The invocation result is conceptually one of:

- **Completed:** a typed result/receipt is available now.
- **Accepted:** the provider accepted the request and returns a `TaskRef`; the final result will be available through the Task contract.

A provider must not return a Task merely to hide an operation that could complete immediately. Conversely, a caller must not be forced to hold an invocation open while an export, upload, indexing job, media conversion, or other long-running operation runs.

A Task is created by the provider as part of accepting the Operation. The provider assigns its stable Task ID and records the association to the originating Application, Feature, Operation, and Invocation Session. The Runtime returns the TaskRef to the caller and makes the declared Task interface discoverable.

A TaskRef is an opaque typed reference. It is not a database key that consumers may use to read provider-private storage directly.

## 3. Task ownership and observable state

### 3.1 Ownership

The Task provider is the canonical owner of:

- Task identity and the Operation that created it;
- current status and visible progress;
- cancellation handling and safe cancellation points;
- final result, output references, and failure information;
- Task retention and recovery policy;
- Task-specific lifecycle notifications.

The Runtime owns the shared mechanics around a Task:

- routing an invocation to the declared provider Operation;
- validating common lifecycle invariants;
- assigning/maintaining invocation and causation context;
- registering, routing, and closing subscriptions;
- bounded transient delivery buffers and subscriber flow control;
- delivering cancellation requests to the provider;
- exposing common Task inspection/watch operations to clients.

The Runtime must not take over provider business persistence or translate a provider failure into success. The provider remains the authority for whether its work actually completed.

### 3.2 Task snapshot

A Task exposes a bounded, typed snapshot. The initial logical fields are:

| Field | Meaning |
|---|---|
| `task_id` | Stable Task identity |
| `provider` | Owning Application/Feature identity |
| `operation_id` | Operation that created the Task |
| `status` | Current lifecycle status |
| `revision` | Monotonic version of the externally visible Task snapshot |
| `progress` | Optional current progress value |
| `result` | Typed final result or result references; present only when terminal and successful |
| `error` | Typed failure information; present only for a failed Task |
| `created_at`, `updated_at` | Descriptive timestamps |

Progress is a current value, not an append-only history. A provider may expose a phase, completed amount, total amount, unit, and short status detail. A percentage is meaningful only when the provider declares a valid total. Consumers must tolerate unknown totals and indeterminate progress.

The Task revision and the event stream cursor are different values. Revision identifies a Task snapshot version. A cursor identifies a position in a particular delivery stream. They must not be conflated.

A Task snapshot must not contain unbounded logs, frame histories, large binary output, or arbitrary provider object graphs. Large outputs use the existing ResourceRef/ArtifactRef and bounded stream contracts.

### 3.3 Lifecycle state machine

The common lifecycle vocabulary is:

- `accepted`: the provider accepted the Operation and allocated a Task.
- `queued`: the Task is waiting for execution capacity or a scheduled start.
- `running`: work is executing.
- `cancellation_requested`: the provider accepted a cancellation request; work has not yet reached a confirmed cancelled terminal state.
- `succeeded`: terminal; the provider confirms successful completion and exposes its result.
- `failed`: terminal; the provider confirms failure and exposes a typed error.
- `cancelled`: terminal; the provider confirms that work stopped due to cancellation.

Allowed transitions:

| Current state | Allowed next state |
|---|---|
| `accepted` | `queued`, `running`, `failed`, `cancelled` |
| `queued` | `running`, `cancellation_requested`, `failed`, `cancelled` |
| `running` | `cancellation_requested`, `succeeded`, `failed` |
| `cancellation_requested` | `succeeded`, `failed`, `cancelled` |

The provider may move directly from `accepted` to `running` when no queue is involved. A queued Task can become cancelled without entering `running`. A Task has exactly one terminal outcome. Terminal states are immutable; repeated delivery of the same terminal update is idempotent, while a conflicting terminal update is a provider contract violation.

Cancellation is a request, not proof that work has stopped:

- The caller requests cancellation through the provider's declared Task contract.
- The provider decides whether cancellation is supported and when it is safe to stop.
- A rejected/unsupported request leaves the current Task status unchanged and returns a typed cancellation receipt.
- An accepted request moves a non-terminal Task to `cancellation_requested` unless the provider can confirm immediate cancellation.
- The provider may still finish as `succeeded` or `failed` if completion/failure wins the race with cancellation.
- Only the provider can publish `cancelled` after it has actually stopped the work.

Do not report a Task as cancelled merely because the caller disconnected, the CLI stopped watching, or a cancellation request was sent.

### 3.4 Concurrency and idempotency

A Task's observable revision increases monotonically whenever its externally visible snapshot changes. Concurrent updates are serialized by the provider's Task owner. A stale update must not overwrite a newer revision.

Operation idempotency is declared by the Operation contract. Task creation must not silently duplicate side effects after a retried invocation. Where retries can create duplicate Tasks, the provider must define an idempotency key scope and the receipt behavior for a repeated request.

The Task contract also declares whether multiple active Tasks for the same logical resource are allowed and what conflict behavior applies. The Runtime does not invent application-specific concurrency policy.

## 4. Task lifetime and caller disconnection

Under the [Shell and Skin proposal](APPLICATION_SHELL_AND_SKIN_ARCHITECTURE.md), removing a placement ends its view subscriptions. Apply the declared Task lifetime independently when the shell switches or the provider view disappears.

Task execution lifetime and subscription lifetime are separate.

A subscriber disconnecting means only that it stopped receiving notifications. It does not implicitly cancel the Task. Cancellation requires an explicit cancellation request or an explicit provider-declared policy.

The Feature Contract may declare one of these lifecycle classes:

| Class | Meaning |
|---|---|
| `ephemeral` | Task state is process/runtime-local and is not promised to survive host termination. |
| `persistent` | Task state and terminal result are durably retained and can be inspected after application/runtime restart. Whether unfinished work resumes is separately declared. |
| `detached` | The Task may continue after its original Invocation Session or caller disconnects. The provider declares the execution owner, shutdown behavior, persistence, and recovery policy. |

These classes are not interchangeable. `persistent` describes state/result recovery; it does not by itself promise that computation continues while the host is stopped. `detached` describes execution independence from the original caller; it does not mean an arbitrary process can survive operating-system termination.

A provider must declare the policy for host shutdown, application deactivation, and last-subscriber disconnection. Do not add a universal background daemon solely to support detached Tasks. The first implementation may support only ephemeral and persistent Tasks; detached execution can be enabled only where a real provider/runtime lifecycle can honor the contract.

## 5. Event semantics

### 5.1 Three different things

Keep these categories distinct:

| Category | Meaning | Examples |
|---|---|---|
| Task state | The provider's current work state | running, current progress, final result |
| Task lifecycle notification | A typed notification that Task state changed | task.accepted, task.queued, task.started, task.progress, task.succeeded, task.failed, task.cancelled |
| Domain Event | A business fact that occurred in the application domain | file.saved, image.edited, playback.changed |

Task lifecycle notifications are associated with a Task and follow its Task contract. Domain Events are defined and versioned by the publishing Feature. A Domain Event may be caused by a Task, but it remains a business fact rather than another representation of Task status.

Examples:

- `task.progress` says how far a particular export has progressed. It is not a durable business fact that every subscriber must retain.
- `task.succeeded`, `task.failed`, and `task.cancelled` are distinct, mutually exclusive terminal notifications. Avoid an ambiguous generic `task.completed` event.
- `file.saved` says the File Manager committed a save operation. A consumer may need to process that fact even when it was not watching the original Task.

The standard Task lifecycle notification names are `task.accepted`, `task.queued`, `task.started`, `task.cancellation_requested`, `task.succeeded`, `task.failed`, and `task.cancelled`. `task.progress` is a separate transient update, not a durable lifecycle milestone.

The provider's current Entity/Task state answers what is true now. Events answer what happened. Event payloads should carry typed identity references and bounded change information, not duplicate complete entities or large Resources.

### 5.2 Event envelope

Task lifecycle notifications and Domain Events may share low-level envelope and transport helpers, but retain separate event namespaces, schemas, ownership, and retention policies.

The proposed common envelope contains:

| Field | Meaning |
|---|---|
| `event_id` | Stable event identity, unchanged across redelivery |
| `event_type` | Stable namespaced event name |
| `schema_version` | Version of this event payload contract |
| `provider` | Publishing Application/Feature identity |
| `stream_id` | The ordering and cursor scope |
| `sequence` | Monotonic sequence within that stream |
| `subject` | Typed TaskRef, EntityRef, or other declared subject |
| `causation` | Optional Invocation ID, Task ID, and/or parent event reference |
| `occurred_at` | Producer-reported event time; descriptive, not an ordering key |
| `delivery` | Declared `durable` or `transient` delivery class |
| `payload` | Bounded, versioned, event-specific typed payload |

Unknown event types or unsupported schema versions must not be silently interpreted as a known event. Large binary content is referenced through ResourceRef/ArtifactRef and bounded reads, not embedded in the event envelope.

### 5.3 Ordering, identity, and deduplication

Ordering is guaranteed only within a declared stream:

- Task lifecycle sequence is scoped to one Task.
- Domain Event sequence is scoped to one provider-declared Event stream.
- There is no global sequence or total ordering across Applications, Features, Tasks, or Event streams.

The sequence is the ordering authority. Timestamps are not. Close timestamps do not prove causality; causal relationships use explicit Invocation, Task, and parent-event references.

A redelivered event keeps the same `event_id` and sequence. Consumers deduplicate by event identity and apply events idempotently. The contract offers at-least-once delivery for durable events; it does not promise exactly-once processing of consumer side effects.

A consumer may observe sequence gaps when transient progress updates were coalesced or dropped; that is expected and the current Task snapshot is authoritative for progress. A durable event missing inside the provider's valid replay window is not an ordinary gap: the provider must replay it or return `RESYNC_REQUIRED`.

## 6. Delivery guarantees and provider persistence

### 6.1 Durable and transient delivery

Every Task and Event stream declares its delivery class and retention/replay behavior.

| Delivery class | Intended data | Guarantee |
|---|---|---|
| `durable` | Task acceptance and terminal lifecycle facts for recoverable Tasks; Domain Events consumers must be able to replay | Persisted by the provider, replayable within declared retention, at-least-once, ordered within its stream |
| `transient` | High-frequency progress and non-critical live notifications | Best effort, bounded, may be coalesced or dropped, not replayable |

Not every Domain Event must be durable. The Feature author decides based on whether consumers need to recover the fact after disconnection or restart. That choice is part of the public contract, not a hidden Runtime optimization.

For a persistent Task, accepted/queued/running/terminal state and the terminal receipt must be recoverable according to its declared persistence policy. Progress history does not need to be durable: persist the latest progress snapshot when useful, and deliver intermediate progress transiently.

Transient progress updates may be coalesced to the latest value for a Task/phase. A consumer that reconnects obtains current progress from the Task snapshot rather than replaying every intermediate percentage.

### 6.2 Atomic state and event publication

When a provider promises durable Task or Domain Event delivery, updating canonical business state and recording the corresponding durable event must be atomic from the provider's point of view.

Use a transactional outbox or an equivalent provider-owned mechanism:

1. The provider applies the business/Task state transition.
2. In the same durable transaction, it appends the corresponding event/outbox record and assigns its stream sequence.
3. After commit, the Runtime Dispatcher may deliver the event to active subscribers.
4. If delivery fails or the process stops, the provider can replay the committed event from the durable source.

The dispatcher must not announce a durable event before the provider's commit succeeds. A provider without transactional persistence may expose weaker delivery, but it must declare those semantics rather than claim durable replay.

This is a provider storage contract, not a requirement to use SQLite or the Development Runtime Evidence Store.

### 6.3 Retention and cursor validity

Durable history is retained according to the provider's declared policy. Cursors are valid only within their stream and retention window. A cursor is not a wall-clock timestamp and must not be compared across streams.

When a requested cursor has expired, the provider cannot silently skip the missing range and pretend the consumer is current. It returns an explicit `RESYNC_REQUIRED` outcome and, where supported, a fresh snapshot plus a new cursor.

## 7. Race-free subscription and recovery

### 7.1 The subscribe race

A naive implementation can lose an event between reading a snapshot and registering a listener:

1. The consumer reads Task status as `running`.
2. The Task completes.
3. The consumer subscribes after the completion event was published.
4. The consumer waits forever for a completion event that has already passed.

Registering the listener first and then reading the snapshot without a consistent boundary can create duplicate or contradictory observations. The protocol therefore needs a snapshot and cursor boundary, not merely an event callback.

### 7.2 Snapshot + cursor + live stream

For Task watch and stateful Domain Event subscriptions, the provider/Runtime must offer a race-free handshake:

1. Establish the subscription and a committed high-water cursor `H` atomically with respect to publication.
2. Produce a snapshot that represents provider state at that same boundary `H`.
3. Return the snapshot and cursor to the subscriber.
4. Deliver subsequent events after `H` as a live push stream.

On reconnect with a valid cursor `C`, replay durable events after `C` in stream order, then continue live delivery. The implementation may use an in-memory channel, a durable outbox, or another provider-owned mechanism; the observable semantics must be the same.

For a Task watch with no prior cursor, the first response includes the current Task snapshot and its cursor. If the Task already finished before the client began watching, the snapshot is terminal and the client does not wait for a notification that will never arrive.

A Domain Event stream that is a sequence of facts rather than a projection of current state must declare how a new subscriber starts: from now, from a retained cursor, or through a provider-defined initial snapshot. Do not pretend that an arbitrary Entity snapshot can reconstruct every historical business fact.

### 7.3 Subscribe modes

The conceptual subscription modes are:

- **Resume:** continue after a supplied stream cursor; durable events are replayed before live events.
- **Snapshot then live:** obtain a consistent current snapshot and cursor, then receive newer events. This is the default for Task watch and stateful change streams.
- **From now:** receive only events published after the subscription boundary. This is an explicit opt-in when prior history is intentionally irrelevant.

A subscription is cancellable and releases its bounded delivery resources when closed. The cursor belongs to the consumer/subscription context; it is not a global Runtime offset.

## 8. Backpressure and subscriber isolation

Backpressure is a correctness requirement, not merely a performance optimization. The design must prevent a slow CLI, Agent, or GUI consumer from applying pressure to the producer or GPUI frame loop.

Required behavior:

- Each subscriber has a bounded delivery queue with a declared capacity/policy.
- Publishing must not wait for a slow subscriber to drain its queue.
- High-frequency transient progress updates may be coalesced by Task/phase; only the latest state needs to remain queued.
- Durable events remain in the provider's replayable source until acknowledged/expired by policy. A full live queue must not silently delete the durable record.
- When a subscriber falls behind beyond the in-memory delivery window, stop buffering without bound and require replay/resynchronization from its cursor.
- If the consumer cannot keep up, the Runtime may signal a gap and close/pause that subscription. It must not stall the provider's worker, the UI thread, or unrelated subscribers.
- Large payloads are transferred separately through bounded Resource streams with cancellation and backpressure. Event delivery carries references, not the payload bytes.

A subscriber's queue and a provider's durable outbox solve different problems: the queue is a bounded live-delivery buffer; the outbox is the provider's recoverable event source. Do not turn either into an unbounded in-memory event history.

## 9. Runtime and transport boundary

### 9.1 Runtime dispatcher

The Runtime provides a shared Event Dispatcher for the application ecosystem. Its responsibilities are limited to:

- subscription registration and lifecycle;
- routing by provider, stream, Task, or declared event filter;
- ordering and cursor handling within the declared stream;
- bounded transient queues and progress coalescing;
- replay coordination with the provider's durable event source;
- disconnect, gap, and resynchronization signaling.

The dispatcher is not the canonical database for provider business events. The provider remains responsible for durable Task state and durable Domain Event history.

A provider can publish events through the Runtime's typed internal interface. Consumers subscribe through their declared Feature contract. Applications do not reach into one another's private event implementation or storage.

### 9.2 In-process first

Applications inside one Cavetto Runtime Program use Runtime-managed in-process contracts. In the initial architecture:

- When the CLI launches a headless Cavetto invocation, the process initializes the shared Application Core and uses in-process Rust channels/dispatcher for Task and Event delivery.
- The CLI entry does not initialize GPUI Window, Renderer, or GUI Surfaces unless the invoked Operation explicitly requires a Surface.
- A CLI process that exits also ends its own headless Runtime. A persistent/detached Task needs a real provider-owned execution lifecycle; it cannot be made persistent merely by leaving a CLI watcher open.
- Connecting a CLI process to an already-running GUI process is a separate cross-process access case. If required later, add a local push transport (for example, platform local sockets/pipes) with the same cursor and replay semantics. Do not replace it with polling and do not add a daemon before a real use case requires it.

The desktop GUI and CLI are two entry modes of the Cavetto application, not separate application products. Both invoke the same provider-owned Operations and Task/Event contracts.

### 9.3 CLI is a consumer, not a policy owner

The product CLI is a generic adapter over the Application Feature API. Its responsibilities are command parsing, input/output formatting, invocation, streaming, and cancellation requests.

It does not own or redefine authorization, permission grants, permission prompts, OS permission interactions, or provider policy. Those remain in the existing application/runtime/host authorization boundaries. The CLI must not create its own permission model or add permission-management commands merely to expose a capability.

The existing `cavetto-dev` / `cavetto-dev-cli` Development Runtime tooling and its protocol remain a separate development interface. This document does not reclassify that CLI as the Cavetto product CLI.

## 10. Client-facing command shape

The CLI exposes generic Task/Event commands; it does not hardcode commands for each built-in application.

Illustrative commands:

```bash
# Invoke a declared provider Operation; print the TaskRef/result.
cavetto invoke media.transcode.convert --input request.json

# Stream the initial snapshot and subsequent Task updates.
cavetto task watch <task-id>

# Request cancellation through the Task provider.
cavetto task cancel <task-id>

# Read one current snapshot; this is not a polling loop.
cavetto task inspect <task-id>

# Subscribe to a declared application Domain Event stream.
cavetto event subscribe --app file-manager --type file.saved
```

A long-running invocation may offer a convenience follow mode, but it is only a subscription to the returned Task; it does not change Task ownership or cancellation semantics.

For streaming output, JSON Lines (JSONL) is a suitable default: one typed snapshot/event per line. Standard output is the machine-readable protocol stream; diagnostics and human-oriented errors go to standard error. Stream termination does not mean Task cancellation.

The same Task/Event contracts are available to GUI consumers and Agents. The CLI is not a second implementation of provider behavior.

## 11. Relationship to existing Runtime systems

Do not merge the following systems:

| System | Owns | Must not be used as |
|---|---|---|
| Application Task | Provider-owned production work and result lifecycle | Development operation/span |
| Application Domain Event | Provider-owned business fact and its delivery contract | Diagnostic log or generic evidence record |
| Runtime Event Dispatcher | In-program subscription routing and bounded live delivery | Canonical business event database |
| Development Runtime Evidence Catalog/Store | Development, test, trace, diagnostic and evidence records | Production application Task store or Domain Event broker |
| Host Capability Registry / Dynamic Permission Engine | OS, device, filesystem, network and other host capabilities under existing Host-first rules | Application Feature Registry or Task/Event ownership |

The Runtime Evidence Event Catalog and Persistent Evidence Store remain authoritative for Development Runtime evidence only. They may inspire common implementation techniques such as typed envelopes, causal IDs, bounded queues, or append-oriented persistence, but their event names, schemas, SQLite tables, and retention semantics are not the production application Task/Event contract.

Likewise, Application Feature Registry/Broker and Host Capability Registry remain separate. A provider's underlying filesystem or network work continues to use the existing Host Capability path. Application-to-application Task/Event exchange remains an in-program contract.

## 12. Initial acceptance criteria

A first implementation should prove the end-to-end contract with one provider-owned long-running Operation, not build a general workflow engine.

1. A caller invokes an Operation and receives either a completed typed result or a TaskRef.
2. The provider owns Task state and publishes valid lifecycle transitions.
3. A Task can report indeterminate progress and determinate progress without requiring a progress-history log.
4. A caller can watch from a snapshot and receive later updates without polling.
5. A Task that finishes before watch begins is observed as terminal in the initial snapshot.
6. A cancellation request is distinguishable from confirmed cancellation; success/failure races resolve to exactly one terminal state.
7. A slow subscriber cannot block the provider or UI thread; progress can be coalesced.
8. A durable Task/Event can replay after subscriber disconnection according to declared retention; an expired cursor returns `RESYNC_REQUIRED`.
9. Duplicate durable delivery keeps the same event identity and is safe to deduplicate.
10. A Domain Event can be consumed independently of the Task that caused it.
11. A CLI watch emits bounded JSONL updates; closing the watch does not implicitly cancel the Task.
12. Application business Task/Event storage is not written into the Development Runtime Evidence Store.
13. The CLI uses the same Operation/Task contracts as the GUI and does not implement permission policy.

Do not claim acceptance based only on unit tests of an in-memory channel. At least one test must force the race between Task completion and subscription registration; another must disconnect/reconnect across a durable event; another must apply a slow consumer and verify that producer/UI progress is unaffected.

## 13. Deferred decisions

The following remain open until the first vertical slice provides evidence:

- exact Rust trait and async channel types;
- exact wire/JSON field casing and schema registry;
- persistent outbox storage format and provider-specific transaction implementation;
- retention duration, replay window, and cursor encoding;
- subscriber queue capacity, batching, coalescing policy, and throughput targets;
- support for detached execution across host shutdown;
- cross-process local push transport for CLI access to a live GUI Runtime;
- whether any Event stream needs filtering/indexing beyond provider and declared event type.

Do not decide these by introducing a generic broker, separate background daemon, global event database, or application-specific CLI commands before a concrete vertical slice requires them.
