# GUI Contract Protocol (GCP) — Design Specification

- **Status:** Supporting semantic contract; subordinate to [Agent-Native GUI Runtime Architecture](DEVTOOLS_ARCHITECTURE.md)
- **Version:** 0.1
- **Scope:** Framework-neutral semantic UI representation and observation data model
- **Implementation evidence:** See FTR-SCN-004 and related features in the product catalog.

The GCP remains useful for the semantic projection exposed by the in-process Rust Agent GUI Runtime. It does not define platform Drivers, a separate GUI runtime, a test runner or a required transport. The canonical architecture and implementation decisions live in DEVTOOLS_ARCHITECTURE.md.


## Boundary with Development Runtime

GCP remains the contract for the semantic UI projection and its observation snapshots/events. It does not define application object inspection, Hermes call-scope debugging, business-state providers, dependency Mock/Hook control, lifecycle fixtures or Scenario execution.

Those capabilities belong to the [Cavetto Dev Runtime](./DEV_RUNTIME_DESIGN.md). It consumes GCP UI elements and snapshots where relevant, but keeps its own versioned inspection and test-control payloads. Do not duplicate or repurpose the GCP 0.1 element, snapshot or event schemas for non-UI runtime data.

## Rendered observation and locator refinement (DT1)

GCP semantic projection remains a view over real Host/Scene state, not the entire Runtime protocol. A semantic/layout snapshot references the app generation, Window, rendered Scene revision, actual frame and observation identity. A newer committed logical Scene is reported separately. Semantic visible/enabled/action support, clipping, geometry availability and actual hit behavior are distinct. A stable public selector differs from a generation-scoped instance handle; ambiguity, staleness and unlaid-out items are explicit. Tree queries support bounded subtree/depth/filter/field selection and paging; deltas identify both base and target snapshot. Map Component/Scene/Layout/Semantic/Presentation views by identity without maintaining independent trees. Update existing schema and consumers together in DT0/DT1; a planned field is not a schema implementation claim. See [Dev Runtime Design](./DEV_RUNTIME_DESIGN.md) and [Host Contract](./FRAMEWORK_HOST_CONTRACT.md).
