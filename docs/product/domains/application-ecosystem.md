# DOM-ECO — In-Program Application Ecosystem

The broader architecture remains a proposal. The minimal Rust [Reading desk](../features/FTR-ECO-001-reading-desk.md) uses three provider Scenes, while the production [Foundation workspace](../features/FTR-ECO-002-foundation-workspace.md) hosts eight trusted SolidJS applications across desktop and Web. The [SpiderMonkey](../../specs/runtime-and-core.md#1-spidermonkey-js-运行时单一现行引擎) development Host runs [the Foundation article workflow](../features/FTR-ECO-003-article-save.md) and supports [signed release updates and recovery](../features/FTR-ECO-004-signed-install.md) on desktop and Web. Third-party distribution and hot-loading require separate execution isolation and capability contracts.

- **Catalog Entry:** [catalog.json](../catalog.json) (DOM-ECO)
- **Product direction:** [Built-in Foundation Applications & Open Application Ecosystem Plan](../../rfcs/BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md)
- **Technical architecture:** [Application Ecosystem Architecture](../../rfcs/APPLICATION_ECOSYSTEM_ARCHITECTURE.md)
- **Task/Event contract:** [Application Task & Event Delivery Design](../../rfcs/APPLICATION_TASK_EVENT_DESIGN.md)

## 1. Domain Boundary & Responsibilities

Owns the logical application ecosystem hosted inside one Cavetto Runtime Program ([GPUI](../../specs/gpui-backend.md) UI Host today). Application and Surface ownership are independent of the UI backend; future backend choice does not change the provider contract. See [UI Backend Architecture](../../specs/gpui-backend.md).

The [Shell and Skin proposal](../../rfcs/APPLICATION_SHELL_AND_SKIN_ARCHITECTURE.md) covers user selection of a home App, recovery and provider widget placement. Host grants remain in [DOM-CAP](platform-capabilities.md) and input routing remains in DOM-INP.

The domain covers:
- Application, Publisher, Package, Package Source, Package Release, Installation, and Application Instance identity;
- internal package dependency declaration, installation, and resolution;
- Feature publication, discovery, contract compatibility, and Application API Broker invocation;
- provider-owned Operations and Feature Invocation Sessions;
- semantic Application Data Model contracts, Entity identity, relationships, projections, collections, and mappings;
- Resource ownership and exchange, bounded streams, provider-owned Task lifecycle, Task results, application Domain Events, and result Artifacts;
- provider-owned Surfaces and Embeddable Components;
- composition of Applications and Features, including AI-assisted temporary and saved personal compositions.

Application A and Application B are logical applications hosted by the same Runtime Program. Their internal calls use Runtime-managed in-process dispatch and typed contracts. This domain does not depend on operating-system cross-process IPC.

## 2. Explicit Non-Goals

- Does not define OS-level IPC, external native application integration, external app installation, or platform-native application identity mapping.
- Does not replace the Host Capability Registry, Dynamic Permission Engine, or [Network Gateway](../../specs/capability-and-platform.md).
- Does not merge Application business data with the Development Runtime [Evidence Store](../../specs/evidence-replay-and-testing.md).
- Does not expose provider-private databases, credentials, secrets, internal objects, or component trees.
- Does not require every Application to publish Features, Models, Operations, or Surfaces.
- Does not make every Domain Model a Resource or every Operation a CRUD endpoint.
- Does not claim that in-process logical isolation is an OS process security boundary.
- Does not mark the proposed architecture as implemented or verified.

## 3. Capability Areas

[Reading desk](../features/FTR-ECO-001-reading-desk.md) defines a local three-application workflow and its acceptance criteria. [Foundation workspace](../features/FTR-ECO-002-foundation-workspace.md) adds independent activities, cross-application operations and Three-Space persistence. Broader capabilities require independent scope before promotion.

### Application Identity & Dependencies

- Application and Publisher identity.
- Package releases, trusted sources, provenance, and integrity.
- Application and Feature dependency manifests.
- Internal package installation and dependency resolution.

### Feature Discovery & Invocation

- Feature Contract and Operation discovery.
- Application API Broker.
- Feature Invocation Session.
- Application-to-application authorization, error handling, and lifecycle.

### Application Data Models

- Semantic Model Contracts, Entity identity, relationships, projections, Collections, Events, Drafts, Transactions, Context Bundles, and Model Mapping.

### Resource & Task Exchange

- Resource IDs, Handles, and Leases.
- Inline values, EntityRefs, ResourceRefs, bounded streams, Collections, Tasks, and Artifacts.
- Task state transitions, cancellation acknowledgement, lifetime, snapshot/watch, and recovery.
- Typed Domain Event streams, stream-scoped ordering/cursors, durable replay, transient updates, and bounded push delivery.
- Ownership, backpressure, quotas, and release.

### Provider-owned Surface & Composition

- Provider-owned Operations and interactive Surfaces.
- Embeddable Components and independent logical UI roots.
- Surface lifecycle and active Host composition (GPUI today).
- Composition Blueprint and AI-assisted temporary/saved compositions.

## 4. Authoritative References

- [Built-in Foundation Applications & Open Application Ecosystem Plan](../../rfcs/BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md)
- [Application Ecosystem Architecture](../../rfcs/APPLICATION_ECOSYSTEM_ARCHITECTURE.md)
- [Application Task & Event Delivery Design](../../rfcs/APPLICATION_TASK_EVENT_DESIGN.md)
- [Host-first Platform API & Capability Authorization](../../specs/capability-and-platform.md)
- [Cavetto Framework Host Contract](../../specs/scene-and-host.md)
- [Cavetto UI Kit Architecture](../../ui-kit/README.md)
- [Development Runtime Design](../../specs/dev-runtime-control-plane.md)

## 5. Promotion Rule

The architecture document is the current consolidated proposal. Do not create one Feature ID per vocabulary term. Promote independently implementable behavior into catalog Features only when its provider/caller contract, dependencies, failure semantics, and acceptance criteria are clear.
