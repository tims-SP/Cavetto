# GUI Contract Protocol (GCP) — Design Specification

- **Status:** Supporting semantic contract; subordinate to [Agent-Native GUI Runtime Architecture](AGENT_GUI_RUNTIME_ARCHITECTURE.md)
- **Version:** 0.1
- **Scope:** Framework-neutral semantic UI representation and observation data model
- **Implementation status:** Proposed contract; not implemented as a complete Probe.

The GCP remains useful for the semantic projection exposed by the in-process Rust Agent GUI Runtime. It does not define platform Drivers, a separate GUI runtime, a test runner or a required transport. The canonical architecture and implementation decisions live in AGENT_GUI_RUNTIME_ARCHITECTURE.md.


## Boundary with Development Runtime

GCP remains the contract for the semantic UI projection and its observation snapshots/events. It does not define application object inspection, Hermes call-scope debugging, business-state providers, dependency Mock/Hook control, lifecycle fixtures or Scenario execution.

Those capabilities belong to the [GPUI Development Runtime](./DEVELOPMENT_RUNTIME_DESIGN.md). It consumes GCP UI elements and snapshots where relevant, but keeps its own versioned inspection and test-control payloads. Do not duplicate or repurpose the GCP 0.1 element, snapshot or event schemas for non-UI runtime data.
