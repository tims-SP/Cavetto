# GPUI Runtime Lab — Documentation Map

Documentation in this repository is split into a **Product Feature Layer** (`docs/product/`) that links capabilities, status, contracts, code, and verification, above the **Technical Specification, Architecture, and Evidence Layer** (`docs/*.md`).

## 1. Product Feature Specification System

- **Single Structured Source of Truth:** [`product/catalog.json`](product/catalog.json) (schema: [`schemas/docs/0.1/catalog.schema.json`](../schemas/docs/0.1/catalog.schema.json))
- **Generated Feature Catalog (read-only):** [`product/feature-catalog.md`](product/feature-catalog.md)
- **Feature System Guide:** [`product/README.md`](product/README.md)
- **Feature Intake Backlog:** [`product/feature-inbox.md`](product/feature-inbox.md)
- **Domain Definitions:** [`product/domains/`](product/domains)
- **Behavioral Feature Specs:** [`product/features/`](product/features)

## 2. Core Architecture & Normative Contracts

| Document | Authority & Role | Implementation Status |
|---|---|---|
| [`AGENT_GUI_RUNTIME_ARCHITECTURE.md`](AGENT_GUI_RUNTIME_ARCHITECTURE.md) | Top-level target architecture and non-negotiable constraints | Design accepted; implementation pending |
| [`BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md`](BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md) | Product direction for first-party foundation applications, reusable implementations, provider-exposed capabilities, and internal application composition | Planning only; capability protocols and implementation pending |
| [`APPLICATION_ECOSYSTEM_ARCHITECTURE.md`](APPLICATION_ECOSYSTEM_ARCHITECTURE.md) | Proposed in-program application identity, dependency resolution, Feature/Model contracts, provider-owned Operations and Surfaces, resource exchange, and AI composition | Proposed architecture; documentation only; implementation not implied |
| [`APPLICATION_ECOSYSTEM_ARCHITECTURE.md`](APPLICATION_ECOSYSTEM_ARCHITECTURE.md) | Proposed in-runtime application identity, Feature/Operation contracts, provider-owned Surfaces, application data models, Resource exchange, and AI composition | Proposed architecture; implementation not implied |
| [`APPLICATION_TASK_EVENT_DESIGN.md`](APPLICATION_TASK_EVENT_DESIGN.md) | Task state machine, cancellation, Domain Event delivery, race-free snapshot/cursor subscriptions, replay, and bounded backpressure | Proposed application-ecosystem contract; implementation not implied |
| [`PLATFORM_NATIVE_API_DESIGN.md`](PLATFORM_NATIVE_API_DESIGN.md) | Normative Host-first rule, unified Rust `Capability Registry`, and `Dynamic Permission Engine` for application-facing OS, device, browser-host and platform-service APIs | Accepted architecture & design; implementation pending |
| [`NETWORK_GATEWAY_DESIGN.md`](NETWORK_GATEWAY_DESIGN.md) | Application HTTP/HTTPS egress boundary; native reqwest, browser Fetch, URL scope, redirect checks, streaming and cancellation | Accepted architecture direction; implementation pending |
| [`PLATFORM_CAPABILITY_INVENTORY.md`](PLATFORM_CAPABILITY_INVENTORY.md) | Platform capability target matrix registered under the Capability Registry & Dynamic Permission Center | Accepted matrix; implementation pending |
| [`FRAMEWORK_HOST_CONTRACT.md`](FRAMEWORK_HOST_CONTRACT.md) | Retained Scene element, property, layout, geometry, and event contract | Proposed v0.1 contract |
| [`GUI_CONTRACT_SPEC.md`](GUI_CONTRACT_SPEC.md) | Semantic UI projection (GCP 0.1) and boundary with Development Runtime | Proposed v0.1 contract |
| [`DEVELOPMENT_RUNTIME_DESIGN.md`](DEVELOPMENT_RUNTIME_DESIGN.md) | Inspection, Debug Providers, Test Control, Trace, Scenario IR, Protocol | Accepted design direction |
| [`RUNTIME_EVIDENCE_EVENT_CATALOG.md`](RUNTIME_EVIDENCE_EVENT_CATALOG.md) | Closed typed envelope, Span/Event/Log/Observation catalog (`schemas/evidence/0.1/`) | Design contract v0.1 |
| [`PERSISTENT_EVIDENCE_STORE_DESIGN.md`](PERSISTENT_EVIDENCE_STORE_DESIGN.md) | Local SQLite evidence store ownership, DB0–DB5 lifecycle, artifacts | Accepted design direction |
| [`REMOTE_DEBUGGING_DESIGN.md`](REMOTE_DEBUGGING_DESIGN.md) | Interactive pause controller, remote leases, MCP Streamable HTTP transport | Proposed v0.1 design |

## 3. Execution Plans, Iteration Guides & Acceptance Status

| Document | Role |
|---|---|
| [`EXECUTION_STATUS.md`](EXECUTION_STATUS.md) | Verified R01–R11 six-platform benchmark & packaging baseline (`Run 46936065076`) |
| [`ACCEPTANCE.md`](ACCEPTANCE.md) | G1–G5 acceptance gates and strict verification boundaries (`T4=null`) |
| [`AGENT_GUI_RUNTIME_PLAN.md`](AGENT_GUI_RUNTIME_PLAN.md) | Master P0–P9, D0–D8, DB0–DB5, RD0–RD5 phased plan and execution amendments |
| [`GUI_TESTING_DEBUGGING_ITERATION_PLAN.md`](GUI_TESTING_DEBUGGING_ITERATION_PLAN.md) | Accepted sequencing amendment and vertical-slice test/debug gates |
| [`ITERATIVE_TESTING_AND_DEBUGGING.md`](ITERATIVE_TESTING_AND_DEBUGGING.md) | Developer/Agent iterative test, debug, and regression promotion workflow |
| [`D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md`](D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md) | Source/API audit for pinned Hermes `DebuggerAPI` / `AsyncDebuggerAPI` |
| [`D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md`](D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md) | Reproducible execution plan for D0 synchronous scope-capture proof |

## 4. Platform Decisions, Runbooks & Benchmark Evidence Reports

| Document | Role |
|---|---|
| [`ARCHITECTURE_DECISION.md`](ARCHITECTURE_DECISION.md) | Post-convergence ADR (Solid primary vs Svelte compatibility, Hermes JSI, Zed `v1.30.2`, Android) |
| [`FRAMEWORK_COMPARISON_ANALYSIS.md`](FRAMEWORK_COMPARISON_ANALYSIS.md) | Cross-platform empirical comparison of Svelte 5 vs Solid (`Run 46936065076`) |
| [`ANDROID_GPUI_PORTING.md`](ANDROID_GPUI_PORTING.md) | Bounded `gpui-mobile` (`gpui-pre 0.3.6`) boundary and future `gpui_android` blueprint |
| [`TV_PLATFORM_SUPPORT_PLAN.md`](TV_PLATFORM_SUPPORT_PLAN.md) | Candidate post-P9 plan for Android TV and Apple TV/tvOS; no TV target is currently claimed as supported |
| [`R07_MACOS_LATENCY_ROOT_CAUSE.md`](R07_MACOS_LATENCY_ROOT_CAUSE.md) | Root cause & `CVDisplayLink` fallback for headless macOS `CAMetalDisplayLink` stalls |
| [`T4_GPU_PRESENT_VALIDATION.md`](T4_GPU_PRESENT_VALIDATION.md) | Empirical Metal `T4` probe findings on headless macOS VM and iOS Simulator |
| [`SSH_DEBUG_GUIDE.md`](SSH_DEBUG_GUIDE.md) | Reusable Tailscale + public-key-only OpenSSH runner debugging runbook |

## 5. Archived / Superseded Documents

Retained in [`archive/`](archive) for historical context only; do **not** implement these as the active architecture:

- [`archive/AGENT_DEVELOPMENT_INTERFACE.md`](archive/AGENT_DEVELOPMENT_INTERFACE.md) — Consolidated into `AGENT_GUI_RUNTIME_ARCHITECTURE.md`
- [`archive/PLATFORM_TEST_RUNTIME_SPEC.md`](archive/PLATFORM_TEST_RUNTIME_SPEC.md) — Superseded per-platform driver hierarchy
- [`archive/JS_TS_UI_TESTING_SPEC.md`](archive/JS_TS_UI_TESTING_SPEC.md) — Rejected JS/TS widget test runner direction
## 6. Brand & Visual Identity

| Document | Role |
|---|---|
| [brand/README.md](brand/README.md) | Cavetto brand overview and asset index |
| [brand/logo.md](brand/logo.md) | Symbol, custom wordmark, lockups, geometry, spacing, and size guidance |
| [brand/color-system.md](brand/color-system.md) | Retained six-color brand palette |
| [brand/brand-usage.md](brand/brand-usage.md) | Brand use across platform products and independent applications |
| [brand/apple-app-icons.md](brand/apple-app-icons.md) | Apple app icon requirements and current Cavetto artwork handoff |
| [../assets/brand/cavetto/](../assets/brand/cavetto/) | Editable SVG masters and preview assets |

## 7. GPUI UI Kit & shadcn Adaptation

- [GPUI UI Kit architecture](ui-kit/README.md)
- [shadcn/ui upstream baseline and provenance](ui-kit/UPSTREAM_BASELINE.md)
- [Original-to-GPUI component adaptation contract](ui-kit/ADAPTATION_CONTRACT.md)
- [GPUI Native UI Primitive requirements](ui-kit/NATIVE_PRIMITIVES.md)
- [Component catalog and adaptation queue](ui-kit/COMPONENT_CATALOG.md)
- [Implementation plan and acceptance gates](ui-kit/IMPLEMENTATION_PLAN.md)
- Product domain: [GPUI UI Kit & Components](product/domains/ui-kit.md)

The GPUI UI Kit is a planned, project-owned component system. It uses shadcn/ui as a pinned design/API/behavior reference, not as a browser runtime dependency. Its metadata and feature status are tracked in `product/catalog.json`.
