# Application Data Model & Model Contract Design

- **Status:** Proposed technical design; implementation not implied
- **Version:** 0.1
- **Parent plan:** [Built-in Foundation Applications & Open Application Ecosystem Plan](./BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md)
- **Related contracts:** [Application Interoperability](./APPLICATION_INTEROPERABILITY_DESIGN.md), [Resource Exchange](./APPLICATION_RESOURCE_EXCHANGE_DESIGN.md), [Surface Composition](./APPLICATION_SURFACE_COMPOSITION_DESIGN.md)
- **Scope:** Semantic business data models published by Applications inside one GPUI Runtime Program

## 1. Purpose

Define how an Application describes the business data it owns and selectively makes available to other Applications.

The design must not reduce every kind of data to a file or opaque Resource. Applications exchange notes, photos, people, events, comments, tasks, conversations, locations, structured records, drafts, and relationships as well as binary content.

Three concerns are separate:

1. **Semantic Model:** what the data means and which Application owns its authoritative state.
2. **Model Representation:** which fields, references, or snapshot are returned for a particular request.
3. **Data Transport:** how that representation or its underlying content is delivered inside the Runtime.

A Note is a semantic model. A Note Summary is a projection. A NoteRef is an identity reference. A large attachment may be a Resource. They are related, but they are not interchangeable.

## 2. Model ownership

A provider Application owns the authoritative business meaning and state of its Models.

For example, a Notes Application may own:
- Note;
- Notebook;
- Tag;
- Attachment;
- NoteDraft;
- NoteVersion.

It may use SQLite, encrypted storage, its own indexing, synchronization, and internal tables. Those implementation details are not automatically its public Model Contract.

A Model Registry records published model metadata, contract versions, provider identity, and supported operations. It does not copy all provider records into a global database and does not replace provider storage.

Applications may consume a provider's public Model through its contract. They MUST NOT infer or depend on private table names, database paths, internal object layouts, or undocumented fields.

## 3. Data model categories

The following taxonomy is a coverage model, not a requirement to force all domains into one universal schema.

### 3.1 Primitive values

Examples: strings, booleans, integers, numbers, date/time values, durations, enums, money, quantities, colors, coordinates, and geometry.

Primitive values have no independent business identity. Units, currency, timezone, precision, and coordinate reference systems must be explicit where relevant.

### 3.2 Value Objects

Value Objects group meaningful values without owning an independent identity.

Examples:
- Rectangle or CropRegion;
- MoneyAmount;
- PlaybackPosition;
- Address;
- Color;
- Dimensions;
- FileName and MediaType.

A value object is normally copied as a bounded value rather than resolved through an Entity Registry.

### 3.3 Domain Entities

Entities have an identity and a lifecycle managed by a provider.

Examples by domain:

| Domain | Example Models |
|---|---|
| Notes and knowledge | Note, Notebook, Tag, Bookmark, Article |
| Files and storage | FileEntry, Directory, StorageAccount, StorageLocation |
| Images | Photo, Album, EditSession |
| Video | Video, Comment, Playlist, PlaybackSession |
| Audio | Track, Album, Artist, Queue |
| People | Person, Contact, Organization |
| Calendar | Calendar, Event, Schedule |
| Maps | Place, Route, Location, Track |
| Work management | Task, Project, Milestone |
| Commerce | Product, Order, Payment |
| AI | Conversation, Message, AgentSession, Citation |

These are illustrative domain-owned Models, not a global mandatory type catalog.

### 3.4 Documents and media

Documents and media are semantic content types whose actual content may be inline, snapshot-based, or backed by a Resource.

Examples: plain text, Markdown, rich documents, spreadsheets, presentations, code documents, images, audio, video, 3D assets, archives, and datasets.

A Photo Model may contain dimensions, capture time, album relationships, and edit state while referring to the original binary image through a Resource. A Note may own text content and reference image or video attachments.

### 3.5 Collections and query results

A Collection represents a queryable set of Models or references. It is not simply an instruction to load an unbounded array.

Examples: album contents, music library, note search results, video comments, contacts, product catalogs, and conversation history.

Collections may define filtering, sorting, field projection, pagination, stable cursors, counts, and change subscriptions. Query semantics belong to the owning provider.

### 3.6 Relationships

Relationships express semantic connections among Models:
- containment;
- membership;
- ownership;
- attachment;
- reference;
- parent/child;
- association;
- dependency.

Relationships should use explicit references and cardinality. Do not require callers to recursively load an entire object graph. Cycles and large relationship graphs must be navigable through references and bounded queries.

### 3.7 Events and activities

An Entity describes current or versioned state. An Event records that something happened. An Activity can describe an actor performing an action on an object.

Examples: note.created, note.updated, photo.edited, file.saved, upload.progress, playback.changed, task.completed, and account.expired.

Events are notifications or historical facts, not substitutes for fetching current authoritative state. Event delivery semantics, ordering, replay, and retention must be declared by the provider.

### 3.8 Drafts, edit sessions, and transactions

Not every meaningful data object is already a committed persistent Entity.

Examples:
- a NoteDraft that has not yet received a permanent Note ID;
- a Photo EditSession;
- an unsubmitted OrderDraft;
- a FormState;
- a multi-step WorkflowState;
- a Transaction containing proposed modifications.

The provider owns the draft/edit lifecycle and decides when a committed Entity is created or updated. A UI's local state is not automatically a public Domain Model.

### 3.9 Context bundles

A ContextBundle groups task-relevant information for handoff between applications or an Agent.

It may contain task intent, selected EntityRefs, ResourceRefs, source provenance, user choices, and limited snapshots. It should reference large content rather than copying it into one large context object.

ContextBundle is not the same thing as a Resource, Entity, or persistent application database.

## 4. Model Contract

A published Model Contract SHOULD specify:

| Contract area | Required meaning |
|---|---|
| Model identity | Namespaced Model ID and owning provider |
| Version | Schema/contract version and compatibility policy |
| Entity identity | Identity scope and stable key semantics |
| Properties | Types, constraints, nullability, cardinality, and sensitivity |
| Relationships | Target Model, relation semantics, and cardinality |
| Projections | Supported summary/detail/custom projections |
| Operations | Read, query, create, update, delete, or domain commands actually supported |
| Mutability | Read-only, provider-managed, or explicitly writable fields |
| Lifecycle | Creation, revision, deletion, expiration, and tombstone behavior |
| Events | Published change event types and delivery semantics |
| Representation | Inline, snapshot, reference, deferred field, or Resource-backed content |
| Permissions | Model/field/operation scopes and user-intent requirements |

A contract MAY omit capabilities it does not support. It MUST NOT imply universal CRUD merely because the model has fields.

### 4.1 Example Model Contract

~~~yaml
model:
  id: "org.example.notes.note"
  version: "1.0"

  identity:
    scope: "provider"
    key_type: "opaque"

  properties:
    title:
      type: "string"
      projection: ["summary", "detail"]

    content:
      type: "text/markdown"
      projection: ["detail"]
      deferred: true

    created_at:
      type: "date-time"
      projection: ["summary", "detail"]

    updated_at:
      type: "date-time"
      projection: ["summary", "detail"]

    attachments:
      type: "collection"
      item_model: "org.example.content.attachment"
      projection: ["detail"]

  mutability: "provider-managed"
~~~

The provider may store a Note in a very different internal schema. The public contract defines what callers can rely on.

## 5. Entity identity and references

Use an EntityRef to identify a provider-owned Entity without copying its entire state.

Conceptual shape:

~~~json
{
  "provider_application_id": "org.example.notes",
  "model_id": "org.example.notes.note",
  "entity_id": "note-123",
  "revision": 8
}
~~~

The identity is scoped to the provider and Model. revision is optional when the provider exposes versioned state. A reference does not itself grant access; the provider and Runtime still evaluate authorization when it is resolved.

Keep the following separate:

| Concept | Meaning |
|---|---|
| Model ID | Identity of a Model definition |
| Entity ID | Identity of one provider-owned instance |
| EntityRef | Reference to that instance |
| Snapshot | A bounded representation at a point in time or revision |
| ResourceRef | Reference to content-bearing data managed by the Resource layer |

One Entity can refer to several Resources. A Resource can be associated with one or more Entities where the provider's contract permits it.

## 6. Projection and lazy access

A caller should retrieve only what its current UI or operation needs.

Recommended projection levels:

- **Summary:** minimum fields needed for lists, search results, and compact cards.
- **Detail:** fields needed to inspect one Entity.
- **Full:** all fields the provider is willing and authorized to expose.
- **Custom:** an explicit field selection supported by the provider.

A list of 10,000 Notes must not require loading every full body, attachment, and revision history.

A projection is not a permission grant. Field visibility and access are still evaluated against the caller's scope.

The contract must distinguish absent, unknown, redacted, deferred, unavailable, and null values where these states have different meanings.

## 7. Query and Collection contract

A Model provider may expose the query capabilities it can implement:

- filter expressions over declared fields;
- stable sort keys and direction;
- field projection;
- page size and continuation cursor;
- total count when it can be computed reasonably;
- batch resolution of EntityRefs;
- change subscriptions or incremental updates.

Cursors are provider/runtime-issued opaque tokens, not database offsets that callers may manipulate. A cursor must be scoped to its query and relevant provider lifecycle. If a query cannot offer stable continuation, the provider must state that limitation.

Do not require one universal query language or assume every provider supports arbitrary filtering, sorting, or random access.

## 8. Operations are not universal CRUD

Model definitions describe data; provider Operations enforce business rules.

Examples:
- a payment provider exposes payment.confirm, not arbitrary mutation of a paid Boolean;
- a Notes provider exposes notes.capture and notes.save, not direct access to its database;
- a File Manager exposes files.save, not arbitrary mutation of its internal sync records;
- a Video provider exposes playback commands rather than allowing another Application to overwrite its private player state.

CRUD operations may be exposed where they are meaningful, but they are not mandatory.

## 9. Model mapping and transformation

Different Applications may have semantically different Models even when field names look similar.

Examples:
- Video.Comment to Notes.NoteDraft;
- E-book.Excerpt to StagingBoard.Item;
- Photo metadata to a catalog record;
- AI.Citation to a Note attachment.

A mapping must declare:
- source and target Model contracts;
- field and relationship mapping;
- required/defaulted/omitted fields;
- lossy transformations;
- Resource copy/reference behavior;
- provenance preservation;
- required user confirmation;
- failure behavior.

Compatibility classes:

1. **Compatible:** the contracts and semantics match sufficiently for direct connection.
2. **Transformable:** an explicit, versioned mapping is required.
3. **Incompatible:** no declared safe mapping exists; automatic connection is rejected.

AI-generated mapping proposals require validation against both Model Contracts and any required user consent. Similar field names alone do not establish semantic compatibility.

## 10. Versioning and evolution

Model contract versions are independent from Application Package versions and Feature Operation versions.

A provider may add optional fields without changing the meaning of existing fields. It must not silently change units, identity semantics, relationship meaning, nullability, or mutability in a backward-compatible release.

Breaking changes require a new incompatible major contract version or a separately identified Model. Consumers declare compatible ranges and must handle a provider reporting an unsupported contract.

Unknown fields should be ignored or retained as opaque extension data only where the contract explicitly allows it. Unknown required semantics must fail safely rather than being guessed.

## 11. Privacy and ownership

- Provider Applications remain authoritative owners of their Models.
- A caller receives only declared projections and authorized operations.
- Sensitive fields may be omitted, redacted, deferred, or separately authorized.
- Entity references are not bearer permissions.
- A consumer does not gain access to the provider's private database, credentials, encryption keys, or internal object graph.
- Persistent records and retention remain provider policy unless a separate export/ownership operation says otherwise.

## 12. Acceptance scenarios

The Model Contract should be tested against at least:
1. Note / Notebook / Tag with attachment relationships.
2. Photo with metadata, edit-session state, and an image Resource.
3. Video / Comment / PlaybackPosition.
4. Contact and Calendar Event.
5. Task with draft, status events, and cancellation.
6. Conversation / Message / Citation / ContextBundle.

For each model, verify identity, projection, query, permissions, relationship resolution, version handling, and mapping behavior. Tests must confirm that loading a summary does not load deferred large content.
