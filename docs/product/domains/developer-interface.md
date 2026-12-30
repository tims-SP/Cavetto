# DOM-IFC — Developer Interface

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-IFC`)

## 1. Domain Boundary & Responsibilities

Owns the shared versioned Cavetto [Dev Runtime](../../specs/dev-runtime-control-plane.md) protocol, cavetto-dev CLI, local/remote MCP, Test SDK and CI SSH diagnostic tooling. Commands and capability status follow actual source/catalog. Independent external tools are permitted under AGENTS.md; native capability acceptance remains separate.

## 2. Explicit Non-Goals

- Does **not** allow CLI, MCP, or Test SDK to implement separate GUI locator, input, inspection, or test-control engines.
- Does **not** expose unauthenticated network endpoints or SSH-based remote debugging protocol transport for target apps (remote Agent debugging uses authenticated MCP Streamable HTTP).

## 3. Capabilities

### Shared Control Protocol
- [`FTR-IFC-001`](../feature-catalog.md#ftr-ifc-001): Authenticated JSON Runtime control protocol with typed request/receipt, method-specific MCP schemas, shared client/Scenario types and on-demand artifact retrieval (DT0/DT5).
  - Inspect the [discovery payload offline](../../../crates/cavetto-dev-mcp/README.md) and use the [query example](../../specs/dev-runtime-control-plane.md) against a live target. The [inventory test](../../../crates/cavetto-dev-mcp/src/schema/tests.rs::every_listed_tool_has_an_explicit_input_contract) distinguishes tools with no operation arguments from missing input descriptions. The [query test](../../../crates/cavetto-dev-mcp/src/lib.rs::listed_ui_query_fields_match_the_shared_runtime) checks both discovery and an actual read through the runtime.

### Agent & Developer Entrypoints
- [`FTR-IFC-002`](../feature-catalog.md#ftr-ifc-002): cavetto-dev CLI for session, observe, inspect, act, wait, trace, Test Control, recording/replay/coverage and doctor. Expanded live execution and configurable long jobs use the same Runtime; consult catalog status.
- [`FTR-IFC-003`](../feature-catalog.md#ftr-ifc-003): MCP adapter and authenticated Streamable HTTP remote endpoint (`P7`, `RD3`).
- [`FTR-IFC-004`](../feature-catalog.md#ftr-ifc-004): Test SDK client sharing identical validation, leases, and receipts (`P6`, `D7`).

### Cloud Diagnostics
- [`FTR-IFC-005`](../feature-catalog.md#ftr-ifc-005): Ephemeral Tailscale + public-key-only `sshd` cloud runner debugging workflow (`.github/workflows/ssh-debug.yml`, runbook: [`SSH_DEBUG_GUIDE.md`](../../specs/devtools-and-ci-runbook.md)).

### Catalog & Traceability Tooling
- [`FTR-IFC-006`](../feature-catalog.md#ftr-ifc-006): Single-source-of-truth feature catalog validation (`schemas/docs/0.1/catalog.schema.json`, DAG/symmetry/path/link checks), read-only Markdown index generation, contract ownership and direct dependencies, bounded context/impact queries, and CI drift gate (`tools/docs_catalog.py`).

### Motion Developer Interface (candidate capability)
- Add `cavetto-dev motion` as a command group over the existing Cavetto Dev Runtime protocol.
- MCP and Cavetto Test SDK expose the same typed operations and receipts; they must not implement separate motion control or evaluation logic.
- The command surface is planned in [Cavetto Motion Architecture — Runtime & DevTools](../../specs/motion.md).

## 4. Authoritative Contracts & References

- [`DEVTOOLS_ARCHITECTURE.md`](../../specs/dev-runtime-control-plane.md)
- [`DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md`](../../specs/dev-runtime-control-plane.md)
- [Cavetto Motion Architecture — Runtime & DevTools](../../specs/motion.md)
- [`REMOTE_DEBUGGING_DESIGN.md`](../../specs/dev-runtime-control-plane.md)
- [`SSH_DEBUG_GUIDE.md`](../../specs/devtools-and-ci-runbook.md)
- [`schemas/dev-runtime/0.2/operation-result.schema.json`](../../../schemas/dev-runtime/0.2/operation-result.schema.json)
- [`DEVTOOLS_IMPLEMENTATION_PLAN.md`](../../specs/dev-runtime-control-plane.md) (`P6`, `P7`, `D7`, `RD2–RD3`)

## Live Debugging and Debug-First Tests

CLI and MCP expose live Development Session inspection and interventions without requiring a Test Run. Test SDK and CLI/MCP share operation semantics, including authorized dynamic execution and task-budget/progress controls as implemented.

See [Live Development & Runtime Intervention](../../specs/dev-runtime-control-plane.md) and [Debug-First Testing Standard](../../specs/evidence-replay-and-testing.md).
