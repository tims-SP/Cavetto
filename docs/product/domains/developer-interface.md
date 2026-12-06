# DOM-IFC — Developer Interface

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-IFC`)

## 1. Domain Boundary & Responsibilities

Owns the single versioned Development Runtime control protocol and all external entrypoints (`cavetto-dev` CLI, MCP local & Streamable HTTP remote transport, and Test SDK client), plus existing cloud CI interactive runner SSH diagnostic tooling.

## 2. Explicit Non-Goals

- Does **not** allow CLI, MCP, or Test SDK to implement separate GUI locator, input, inspection, or test-control engines.
- Does **not** expose unauthenticated network endpoints or SSH-based remote debugging protocol transport for target apps (remote Agent debugging uses authenticated MCP Streamable HTTP).

## 3. Capabilities

### Shared Control Protocol
- `FTR-IFC-001`: Authenticated loopback and versioned typed request/receipt protocol (`schemas/dev-runtime/0.2/operation-result.schema.json`).

### Agent & Developer Entrypoints
- `FTR-IFC-002`: `cavetto-dev` CLI for session discovery, attach, observe, inspect, act, wait, trace, and test control (`P6`).
- `FTR-IFC-003`: MCP adapter and authenticated Streamable HTTP remote endpoint (`P7`, `RD3`).
- `FTR-IFC-004`: Test SDK client sharing identical validation, leases, and receipts (`P6`, `D7`).

### Cloud Diagnostics
- `FTR-IFC-005`: Ephemeral Tailscale + public-key-only `sshd` cloud runner debugging workflow (`.github/workflows/ssh-debug.yml`, runbook: [`SSH_DEBUG_GUIDE.md`](../../SSH_DEBUG_GUIDE.md)).

### Catalog & Traceability Tooling
- `FTR-IFC-006`: Single-source-of-truth feature catalog validation (`schemas/docs/0.1/catalog.schema.json`, DAG/symmetry/path/link checks), read-only Markdown index generation, and CI drift gate (`tools/docs_catalog.py`).

## 4. Authoritative Contracts & References

- [`DEVTOOLS_ARCHITECTURE.md`](../../DEVTOOLS_ARCHITECTURE.md)
- [`REMOTE_DEBUGGING_DESIGN.md`](../../REMOTE_DEBUGGING_DESIGN.md)
- [`SSH_DEBUG_GUIDE.md`](../../SSH_DEBUG_GUIDE.md)
- [`schemas/dev-runtime/0.2/operation-result.schema.json`](../../../schemas/dev-runtime/0.2/operation-result.schema.json)
- [`DEVTOOLS_IMPLEMENTATION_PLAN.md`](../../DEVTOOLS_IMPLEMENTATION_PLAN.md) (`P6`, `P7`, `D7`, `RD2–RD3`)
