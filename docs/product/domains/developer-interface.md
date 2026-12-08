# DOM-IFC — Developer Interface

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-IFC`)

## 1. Domain Boundary & Responsibilities

Owns the single versioned Cavetto Dev Runtime control protocol and all external entrypoints (`cavetto-dev` CLI, MCP local & Streamable HTTP remote transport, and Cavetto Test SDK client), plus existing cloud CI interactive runner SSH diagnostic tooling. The current CLI command baseline is implemented; planned `record`, `replay`, and `coverage` groups will expose the new Runtime services only after their shared operations and schemas are implemented.

## 2. Explicit Non-Goals

- Does **not** allow CLI, MCP, or Test SDK to implement separate GUI locator, input, inspection, or test-control engines.
- Does **not** expose unauthenticated network endpoints or SSH-based remote debugging protocol transport for target apps (remote Agent debugging uses authenticated MCP Streamable HTTP).

## 3. Capabilities

### Shared Control Protocol
- `FTR-IFC-001`: Authenticated loopback and versioned typed request/receipt protocol (`schemas/dev-runtime/0.2/operation-result.schema.json`).

### Agent & Developer Entrypoints
- `FTR-IFC-002`: `cavetto-dev` CLI for session discovery, attach, observe, inspect, act, wait, trace, test control and doctor. Future `record`, `replay` and `coverage` command groups are planned extensions over the same protocol, not current executable commands.
- `FTR-IFC-003`: MCP adapter and authenticated Streamable HTTP remote endpoint (`P7`, `RD3`).
- `FTR-IFC-004`: Test SDK client sharing identical validation, leases, and receipts (`P6`, `D7`).

### Cloud Diagnostics
- `FTR-IFC-005`: Ephemeral Tailscale + public-key-only `sshd` cloud runner debugging workflow (`.github/workflows/ssh-debug.yml`, runbook: [`SSH_DEBUG_GUIDE.md`](../../SSH_DEBUG_GUIDE.md)).

### Catalog & Traceability Tooling
- `FTR-IFC-006`: Single-source-of-truth feature catalog validation (`schemas/docs/0.1/catalog.schema.json`, DAG/symmetry/path/link checks), read-only Markdown index generation, and CI drift gate (`tools/docs_catalog.py`).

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

CLI and MCP expose live Development Session inspection and approved Runtime Interventions independently of Test Run. Planned `state`, `fixture`, `mock`, `intervention`, `app update` and `test` command families remain clients of the shared typed Runtime protocol, not separate engines. Test SDK is used by source-controlled native test suites and maps Test Run/Step operations to the same Runtime.

See [Live Development & Runtime Intervention](../../LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md) and [Debug-First Testing Standard](../../DEBUG_FIRST_TESTING_STANDARD.md).
