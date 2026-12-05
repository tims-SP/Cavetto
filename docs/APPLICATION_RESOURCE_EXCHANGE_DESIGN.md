# In-Program Application Resource & Data Exchange Design

- **Status:** Proposed technical design; implementation not implied
- **Version:** 0.1
- **Parent plan:** [Built-in Foundation Applications & Open Application Ecosystem Plan](./BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md)
- **Related contracts:** [Application Interoperability](./APPLICATION_INTEROPERABILITY_DESIGN.md), [Application Data Model](./APPLICATION_DATA_MODEL_DESIGN.md), [Surface Composition](./APPLICATION_SURFACE_COMPOSITION_DESIGN.md)
- **Scope:** Data representation, resource ownership, large-content exchange, streams, task results, and bounded in-program transfer between Applications

## 1. Purpose and boundary

Define how Applications exchange data inside one GPUI Runtime Program without confusing semantic business Models with the mechanics used to carry their content.

This is an in-program data exchange design. It does not define OS-level IPC, shared-memory APIs for external processes, network RPC, or a cross-platform transport adapter for application-to-application communication.

The existing Host Capability Registry and Network Gateway remain responsible for genuine host operations. If File Manager uploads to WebDAV, File Manager uses its authorized host network capability internally. Comic Reader calling File Manager does not use WebDAV or a platform transport directly.

## 2. Separate semantics from representation and transport

Three layers must remain distinct:

1. **Semantic Model:** Note, Photo, Video, Comment, Contact, Task, Conversation, and other domain-owned objects. See [Application Data Model Design](./APPLICATION_DATA_MODEL_DESIGN.md).
2. **Representation:** an inline value, EntityRef, bounded snapshot, collection page, ResourceRef, Stream, TaskRef, Event, or Artifact reference.
3. **Runtime transfer:** the in-program method used to pass or resolve that representation, including typed calls, opaque handles, bounded channels, or provider callbacks.

A single Model may have several representations. A single representation mechanism does not make different Models semantically equivalent.

## 3. Exchange forms

| Exchange form | Meaning | Typical use |
|---|---|---|
| Inline Value | Small bounded primitive/value-object payload | Names, options, coordinates, short text |
| EntityRef | Identity of a provider-owned business Entity | Note, Photo, Video, Contact |
| Snapshot | Bounded projection of an Entity at a declared revision | List card, preview, context summary |
| ResourceRef | Identity/reference for content-bearing data | Image bytes, audio content, document body |
| Resource Handle / Lease | Runtime-granted access to a Resource within a scope and lifetime | Read/write access during an invocation |
| Collection Page / Cursor | Bounded query result plus continuation | Search results, album items |
| Stream | Incremental content or event delivery with bounded buffering | Audio, video, large documents, exports |
| TaskRef | Reference to provider-owned asynchronous work | Upload, transcode, indexing |
| Event | A notification about a state transition or occurrence | Progress, completion, entity changed |
| ArtifactRef | Reference to an output produced by an Operation | Converted audio, exported document |

These forms are complementary. A Note may be passed as an EntityRef with a Summary Snapshot, while its body is loaded lazily and its attachments are separate ResourceRefs.

## 4. Resource identity, handle, and lease

A Resource is content-bearing data managed under a declared owner and lifecycle. It is not a generic container for every business Entity.

Keep three concepts separate:

- **Resource ID:** logical identity of the content;
- **Resource Handle:** an opaque Runtime-managed access object used by the current invocation;
- **Resource Lease:** the rights, scope, and lifetime under which the caller can use that handle.

Conceptual reference:

~~~json
{
  "resource_id": "resource:opaque-id",
  "content_type": "image/png",
  "size_bytes": 104857600,
  "revision": 3
}
~~~

The actual in-process handle MUST NOT expose raw pointers, native file descriptors, private paths, JS object references, closures, or unrestricted mutable buffers to another Application.

The Resource Manager validates the owner, caller, rights, revision, and lifetime whenever a handle is acquired or used. A logical ResourceRef may remain meaningful after an invocation ends, but an old invocation-bound handle or lease does not automatically remain valid.

## 5. Resource ownership and mutation

The exchange contract should support explicit modes rather than arbitrary shared mutable access.

| Mode | Meaning | Typical use |
|---|---|---|
| Read Lease | Caller may read within a bounded scope and lifetime | Preview an image or stream a subtitle |
| Copy | Create independently owned content | Edit a copy of a photo |
| Transfer | Explicitly transfer ownership where the provider supports the operation | Hand off a one-time generated output |
| Write Transaction | Apply staged changes and commit against an expected revision | Save edited document content |
| Shared Read | Multiple consumers read the same immutable/revision-pinned content | Concurrent previews |

Arbitrary shared writable memory is not a default mode.

A Write Transaction should declare:
- target Resource and expected revision;
- permitted mutation scope;
- staging/commit behavior;
- whether the result is a new Resource or a new revision;
- conflict detection and resolution;
- cancellation behavior;
- final receipt.

Copying, transferring, or sharing content does not silently transfer the provider's account credentials or business ownership.

## 6. Large data and streams

Large content MUST NOT be required to pass through one unbounded JSON/JS object or one complete in-memory byte array.

The Resource Manager should provide bounded incremental access. A logical flow is:

~~~text
ResourceRef
    |
Acquire authorized handle
    |
Open stream
    |
Read / write bounded chunks
    |
Consumer processes chunk
    |
Continue under backpressure
    |
End / cancel / error
    |
Release handle and temporary buffers
~~~

Stream contract responsibilities:
- chunk ordering and byte continuity;
- bounded in-flight data and buffer limits;
- consumer-driven demand or an equivalent credit/backpressure policy;
- end-of-stream, error, cancellation, and release as distinct terminal outcomes;
- explicit concurrent-reader semantics;
- upload and download cancellation;
- deadline/timeout handling;
- cleanup on invocation or Application Instance teardown.

A slow consumer MUST NOT cause unbounded producer queues. The provider and Runtime should expose enough metrics to diagnose queue depth, wait time, bytes transferred, cancellation, and resource release without recording content.

## 7. Collections and large structured datasets

A large Collection is queried through the Model provider, not eagerly materialized into one huge array.

Use:
- bounded pages and opaque cursors;
- explicit field projection;
- filtering and sorting only where declared;
- lazy resolution of EntityRefs;
- batch resolution where useful;
- incremental change notifications when supported.

Columnar formats such as Arrow may be considered for demonstrated analytical workloads, but are not mandatory for ordinary application Models or the initial protocol.

## 8. Tasks and artifacts

A Task represents provider-owned work that may continue after the initiating call returns.

A Task contract may expose:
- TaskRef;
- current state and progress;
- result availability;
- cancellation request;
- terminal status and structured failure;
- output ArtifactRefs or ResourceRefs.

The provider remains authoritative for business task execution and persistence. Runtime task tracking does not promise that a task survives provider teardown unless the provider explicitly declares durable recovery.

Cancellation means requesting work to stop; it does not imply rollback of a remote upload, payment, or other side effect that already happened.

An Artifact is a result of an Operation. It can later be exposed as a Resource or associated with a domain Entity, but it is not identical to every Resource.

## 9. Performance rules

- Keep control messages small and bounded.
- Do not Base64-encode large binary content into JSON.
- Do not copy entire Model graphs when EntityRefs and projections suffice.
- Do not eagerly resolve deferred fields or attachments.
- Do not transfer binary frames through Scene Mutation.
- Use bounded buffers and backpressure for streams.
- Use explicit pagination for large Collections.
- Permit internal in-process buffer reuse or zero-copy optimization where safe, but do not make zero-copy a public cross-platform guarantee.
- Apply per-Application and per-invocation memory, concurrency, buffer, and resource quotas.
- Keep expensive decoding, compression, indexing, encryption, and network work off the GPUI UI thread and Hermes owner thread unless the operation is proven bounded and safe there.

Inline byte thresholds, chunk sizes, queue capacities, quotas, and cache budgets are not fixed in this proposal. They must be measured with representative workloads and chosen per Runtime policy rather than guessed.

## 10. Internal implementation model

The Resource Manager is a logical Runtime responsibility. It does not require an independent process or a network transport.

Possible internal implementations include:
- typed Rust-owned resource entries;
- immutable shared buffers;
- invocation-scoped opaque handles;
- bounded channels for streams;
- temporary storage owned by the relevant Application;
- provider callbacks for data that must remain behind a private backend.

The Runtime may optimize same-process access while preserving ownership and authorization checks. It must not expose a raw Rust pointer or mutable object reference as the public application contract.

The contract should describe observable semantics, not force one implementation strategy.

## 11. Security and lifecycle

- Resource access is default-deny unless authorized by the provider and Runtime policy.
- EntityRef or ResourceRef is not itself a permission grant.
- Provider credentials, encryption keys, and private database handles remain inside the owning Application.
- Handles are scoped to an invocation, Application Instance, or other explicitly declared lifetime.
- Stale, revoked, expired, or wrong-owner handles fail with typed errors.
- Temporary buffers and files are released on completion, cancellation, revocation, or owner teardown.
- Resource contents are not copied into ordinary logs or traces by default.
- Integrity checks are required where the Operation or content type requires them; they should not force hashing every transient value.

## 12. Relationship to Host Capabilities

Application-to-Application exchange is an internal Runtime operation.

When a provider needs a real external capability, it separately uses the Host Capability Registry:
- local file or directory access;
- network requests and remote storage;
- secure credential storage;
- device or OS facilities.

For example, File Manager may use the Network Gateway and secure storage to implement WebDAV. The consumer Application only invokes File Manager's files.save Operation and exchanges a ResourceRef/TaskRef through the internal Runtime.

Do not merge Application Resource Manager with the Development Runtime Evidence Store. The latter stores development/test evidence and large diagnostic Artifacts; it is not a production application data bus.

## 13. Acceptance scenarios

1. Pass short text and structured values inline without creating unnecessary Resource objects.
2. Pass a Photo EntityRef separately from the underlying image ResourceRef.
3. Read a large image or audio resource incrementally with bounded memory.
4. Run a slow consumer and prove producer buffers remain bounded.
5. Cancel an upload and verify local stream termination and resource release without claiming remote rollback.
6. Query a large Model Collection using projection and cursor without loading full entities.
7. Edit a copy and commit a new Resource; separately test revision conflict for a write transaction.
8. Tear down an Application Instance and prove its invocation-scoped handles become stale and temporary allocations are released.
