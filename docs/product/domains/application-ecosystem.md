# DOM-ECO — In-Program Application Ecosystem

- **Catalog Entry:** [catalog.json](../catalog.json) (DOM-ECO)
- **Parent plan:** [Built-in Foundation Applications & Open Application Ecosystem Plan](../../BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md)

## 1. Domain Boundary & Responsibilities

Owns the logical application ecosystem hosted inside one GPUI Runtime Program.

The domain covers:
- Application, Publisher, Package, Installation, and Application Instance identity;
- internal package dependency declaration and resolution;
- Feature publication, discovery, contract compatibility, and Application API Broker invocation;
- provider-owned Operations and Feature Invocation Sessions;
- public Application Data Model contracts, Entity references, queries, projections, and model mappings;
- Resource ownership and exchange, bounded streams, collections, task references, and result artifacts;
- provider-owned Surfaces and Embeddable Components;
- composition of Application Features and Surfaces, including AI-assisted personal compositions.

The Application Ecosystem is an in-program logical system. It does not use operating-system cross-process application APIs as its common integration model.

## 2. Explicit Non-Goals

- Does not define OS-level IPC, cross-process native application integration, external app installation, or native app identity mapping.
- Does not replace the Host Capability Registry, Dynamic Permission Engine, or Network Gateway.
- Does not merge application business data with the Development Runtime Evidence Store.
- Does not expose provider-private databases, credentials, secrets, internal objects, or component trees.
- Does not require every Application to publish Features, Models, Operations, or Surfaces.
- Does not make every domain model a Resource or every Operation a CRUD endpoint.
- Does not claim that in-process logical isolation is an OS process security boundary.
- Does not mark the proposed protocols as implemented or verified.

## 3. Capabilities

The domain tracks these design areas; feature IDs will be assigned after behavioral boundaries and acceptance criteria are independently frozen.

### Application Identity & Dependencies

- Application and Publisher identity.
- Package releases, sources, and integrity.
- Application and Feature dependency manifests.
- Internal package installation and dependency resolution.

### Feature Discovery & Invocation

- Feature Contract and Model/Operation discovery.
- Application API Broker.
- Feature Invocation Session.
- Application-to-application authorization and lifecycle.

### Application Data Models

- Semantic Model Contracts, Entity identity, relationships, projections, Collections, Events, Drafts, and Model Mapping.

### Resource & Task Exchange

- Resource IDs, Handles and Leases.
- Inline values, Resource references, bounded streams, collections, Tasks, and Artifacts.
- Ownership, backpressure, cancellation, quotas, and release.

### Provider-owned Surface & Composition

- Provider-owned Operations and interactive Surfaces.
- Embeddable Components and independent UI roots.
- Surface Host and Composition Blueprint.
- Temporary, saved, and later publishable personal compositions.

## 4. Authoritative Contracts & References

- [Built-in Foundation Applications & Open Application Ecosystem Plan](../../BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md)
- [Application Interoperability & Dependency Design](../../APPLICATION_INTEROPERABILITY_DESIGN.md)
- [Application Data Model & Model Contract Design](../../APPLICATION_DATA_MODEL_DESIGN.md)
- [Application Resource & Data Exchange Design](../../APPLICATION_RESOURCE_EXCHANGE_DESIGN.md)
- [Provider-owned Surface & Application Composition Design](../../APPLICATION_SURFACE_COMPOSITION_DESIGN.md)
- [Host-first Platform API & Capability Authorization](../../PLATFORM_NATIVE_API_DESIGN.md)
- [GPUI Framework Host Contract](../../FRAMEWORK_HOST_CONTRACT.md)
- [GPUI UI Kit Architecture](../../ui-kit/README.md)
