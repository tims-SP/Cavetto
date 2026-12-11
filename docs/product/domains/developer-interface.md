# DOM-IFC — Developer Interface

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-IFC`)

## 1. Domain Boundary & Responsibilities

Owns the shared versioned Cavetto Dev Runtime protocol, cavetto-dev CLI, local/remote MCP, Test SDK and CI SSH diagnostic tooling. Commands and capability status follow actual source/catalog. Independent external tools are permitted under AGENTS.md; native capability acceptance remains separate.

## 2. Explicit Non-Goals

- Does **not** allow CLI, MCP, or Test SDK to implement separate GUI locator, input, inspection, or test-control engines.
- Does **not** expose unauthenticated network endpoints or SSH-based remote debugging protocol transport for target apps (remote Agent debugging uses authenticated MCP Streamable HTTP).

## 3. Capabilities

### Shared Control Protocol
- `FTR-IFC-001`: Authenticated JSON Runtime control protocol with typed request/receipt, method-specific MCP schemas, shared client/Scenario types and on-demand artifact retrieval (DT0/DT5).

### Agent & Developer Entrypoints
- `FTR-IFC-002`: cavetto-dev CLI for session, observe, inspect, act, wait, trace, Test Control, recording/replay/coverage and doctor. Expanded live execution and configurable long jobs use the same Runtime; consult catalog status.
- `FTR-IFC-003`: MCP adapter and authenticated Streamable HTTP remote endpoint (`P7`, `RD3`).
- `FTR-IFC-004`: Test SDK client sharing identical validation, leases, and receipts (`P6`, `D7`).

### Cloud Diagnostics
- `FTR-IFC-005`: Ephemeral Tailscale + public-key-only `sshd` cloud runner debugging workflow (`.github/workflows/ssh-debug.yml`, runbook: [`SSH_DEBUG_GUIDE.md`](../../SSH_DEBUG_GUIDE.md)).

### Catalog & Traceability Tooling
- `FTR-IFC-006`: Single-source-of-truth feature catalog validation (`schemas/docs/0.1/catalog.schema.json`, DAG/symmetry/path/link checks), read-only Markdown index generation, contract ownership and direct dependencies, bounded context/impact queries, and CI drift gate (`tools/docs_catalog.py`).

### Motion Developer Interface (candidate capability)
- Add `cavetto-dev motion` as a command group over the existing Cavetto Dev Runtime protocol.
- MCP and Cavetto Test SDK expose the same typed operations and receipts; they must not implement separate motion control or evaluation logic.
- The command surface is planned in [Cavetto Motion Architecture — Runtime & DevTools](../../MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md).

## 4. Authoritative Contracts & References

- [`DEVTOOLS_ARCHITECTURE.md`](../../DEVTOOLS_ARCHITECTURE.md)
- [`DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md`](../../DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md)
- [Cavetto Motion Architecture — Runtime & DevTools](../../MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md)
- [`REMOTE_DEBUGGING_DESIGN.md`](../../REMOTE_DEBUGGING_DESIGN.md)
- [`SSH_DEBUG_GUIDE.md`](../../SSH_DEBUG_GUIDE.md)
- [`schemas/dev-runtime/0.2/operation-result.schema.json`](../../../schemas/dev-runtime/0.2/operation-result.schema.json)
- [`DEVTOOLS_IMPLEMENTATION_PLAN.md`](../../DEVTOOLS_IMPLEMENTATION_PLAN.md) (`P6`, `P7`, `D7`, `RD2–RD3`)

## Live Debugging and Debug-First Tests

CLI and MCP expose live Development Session inspection and interventions without requiring a Test Run. Test SDK and CLI/MCP share operation semantics, including authorized dynamic execution and task-budget/progress controls as implemented.

See [Live Development & Runtime Intervention](../../LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md) and [Debug-First Testing Standard](../../DEBUG_FIRST_TESTING_STANDARD.md).
