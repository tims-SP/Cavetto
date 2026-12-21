# DOM-CAP — Platform Capabilities & Network Gateway

- **Catalog Entry:** [`catalog.json`](../catalog.json) (`DOM-CAP`)

## 1. Domain Boundary & Responsibilities

Owns the application-facing **Rust Capability Registry**, **Dynamic Permission Framework** (default-deny admission, permission state machine, persistent grant store, dynamic authorization prompts/policies, and Evidence Catalog audit events), the **Cavetto [Network Gateway](../../specs/capability-and-platform.md)** (`reqwest` native / `Fetch` Web, URL scopes, redirect re-authorization, SSRF isolation, and bounded streaming), and Host-First native OS/system capability integrations.

## 2. Explicit Non-Goals

- Does **not** flatten distinct OS hardware/system semantics into lowest-common-denominator wrappers or replace OS-level permissions (macOS TCC, Android runtime permissions, browser CORS/CSP).
- Does **not** allow untrusted application JS/TS to self-grant permissions, expand scopes, or bypass the Network Gateway.
- Does **not** fabricate hardware capabilities when absent on a target (e.g. Camera/BLE/NFC on headless Linux VMs); absent capabilities must explicitly report `unsupported`.
- Does **not** merge OS capabilities with Development Runtime Inspection Providers ([`DOM-DEV`](development-runtime.md)) or Test Control Dependency Ports ([`DOM-TST`](test-control.md)).

## 3. Capabilities

### Capability Registry & Dynamic Permissions
- [`FTR-CAP-001`](../feature-catalog.md#ftr-cap-001): Unified Rust Capability Registry, permission state machine (`not_requested` / `prompt_required` / `granted` / `denied` / `revoked` / `unsupported`), persistent grant store, host-mediated prompts through [Rune](../../specs/rune-backend.md) with Rust policy checks, and `capability.permission.evaluated` audit logging.

### Controlled Network Egress
- [`FTR-CAP-002`](../feature-catalog.md#ftr-cap-002): Cavetto Network Gateway (`reqwest` native + browser `Fetch`, default-deny URL scopes, per-redirect re-authorization, loopback/private-network isolation, bounded body streaming/cancellation, and `network.gateway.request` audit events).

### Host-First Native Capabilities
- [`FTR-CAP-003`](../feature-catalog.md#ftr-cap-003): Native OS/host capability bindings behind the Capability Registry (app/file storage, secure credentials, clipboard, notifications, OS integration, environment/platform health on supported hosts, and explicit `unsupported` descriptors for absent hardware).

## 4. Authoritative Contracts & References

- [`PLATFORM_NATIVE_API_DESIGN.md`](../../specs/capability-and-platform.md)
- [`NETWORK_GATEWAY_DESIGN.md`](../../specs/capability-and-platform.md)
- [`PLATFORM_CAPABILITY_INVENTORY.md`](../../specs/capability-and-platform.md)
- [`RUNTIME_EVIDENCE_EVENT_CATALOG.md`](../../specs/evidence-replay-and-testing.md)
- [`DEVTOOLS_IMPLEMENTATION_PLAN.md`](../../specs/dev-runtime-control-plane.md) (`CAP0–CAP2`, `P9`)
