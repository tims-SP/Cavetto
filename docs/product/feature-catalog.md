<!-- GENERATED FROM docs/product/catalog.json BY tools/docs_catalog.py — DO NOT EDIT -->

# Cavetto — Feature Catalog

This file is a read-only human summary generated from [`docs/product/catalog.json`](./catalog.json) (`cavetto-docs-catalog/0.1`).
To add or update features, edit [`catalog.json`](./catalog.json) and run `python3 tools/docs_catalog.py --generate`.

## Summary

- **Domains:** 11
- **Components:** 31 (31 existing, 0 planned)
- **Contracts:** 43
- **Features:** 75 total — Development: `69` implemented, `3` in_progress, `3` not_started, `0` blocked | Verification: `67` verified, `5` partial, `3` not_verified, `0` regressed

## Domains & Features

### DOM-FRM — [Framework Runtime](domains/framework-runtime.md)

Selected SpiderMonkey target and migration; existing Full Hermes/HBC baseline, Solid 2.0 adapter, authorized evaluation and JS-to-Rust bridge.

| Feature ID | Title | Capability | Decision | Development | Verification | Spec | Depends On | Implemented By |
|---|---|---|---|---|---|---|---|---|
| `FTR-FRM-001` | Full Hermes VM Lifecycle & Eval Boundary | VM & Bytecode Execution | `accepted` | `implemented` | `verified` | [Spec](features/FTR-FRM-001-lean-hermes-vm-lifecycle.md) | — | `CMP-HERMES-SPIKE`, `CMP-PLATFORM-WEB`, `CMP-PLATFORM-MOBILE` |
| `FTR-FRM-002` | HBC v99 Bytecode Compilation | VM & Bytecode Execution | `accepted` | `implemented` | `verified` | — | — | `CMP-CI-TOOLS`, `CMP-HERMES-SPIKE` |
| `FTR-FRM-003` | Svelte 5 Custom Renderer (Deprecated) | Framework Adapters | `deprecated` | `not_started` | `not_verified` | — | — | — |
| `FTR-FRM-004` | SolidJS 2.0 Universal Renderer | Framework Adapters | `accepted` | `implemented` | `verified` | — | `FTR-FRM-002`, `FTR-FRM-007`, `FTR-SCN-001` | `CMP-SOLID-ADAPTER`, `CMP-SHARED-SCENE` |
| `FTR-FRM-005` | Vue Custom Renderer Adapter (Deprecated) | Framework Adapters | `deprecated` | `not_started` | `not_verified` | — | — | — |
| `FTR-FRM-006` | React Reconciler Adapter (Deprecated) | Framework Adapters | `deprecated` | `not_started` | `not_verified` | — | — | — |
| `FTR-FRM-007` | JSI Mutation Sink Bridge | JS-to-Rust Bridge | `accepted` | `implemented` | `verified` | — | `FTR-FRM-001`, `FTR-SCN-001` | `CMP-HERMES-SPIKE`, `CMP-PLATFORM-WEB` |
| `FTR-FRM-008` | Cavetto Hermes Engine Sys & Ibex Exit (P1) | Hermes Engine Sys & Artifact Verification | `accepted` | `implemented` | `verified` | — | `FTR-FRM-001` | `CMP-HERMES-SYS`, `CMP-HERMES-SPIKE`, `CMP-CI-TOOLS` |
| `FTR-FRM-009` | Hermes Six-Platform Runtime Convergence & Conformance (P2-P5) | Six-Platform Hermes Runtime Conformance | `accepted` | `implemented` | `verified` | [Spec](features/FTR-FRM-009-hermes-six-platform-conformance.md) | `FTR-FRM-008` | `CMP-HERMES-SYS`, `CMP-HERMES-SPIKE` |
| `FTR-FRM-010` | SpiderMonkey Six-Platform Runtime Migration | SpiderMonkey Runtime Migration | `accepted` | `in_progress` | `partial` | — | — | `CMP-CAVETTO-SPIDERMONKEY` |

### DOM-SCN — [Scene & Rendering](domains/scene-rendering.md)

Retained Scene graph, transactional mutation engine, Motion, actual UI Host rendering (GPUI today), geometry and semantic projection; owns the long-term UI backend reservation.

| Feature ID | Title | Capability | Decision | Development | Verification | Spec | Depends On | Implemented By |
|---|---|---|---|---|---|---|---|---|
| `FTR-SCN-001` | Transactional Scene Mutation Engine | Retained Scene & Mutations | `accepted` | `implemented` | `verified` | [Spec](features/FTR-SCN-001-scene-mutation-engine.md) | — | `CMP-UI-MUTATION`, `CMP-SHARED-SCENE` |
| `FTR-SCN-002` | Cavetto GPUI Host Renderer | GPUI Host Rendering | `accepted` | `implemented` | `verified` | [Spec](features/FTR-SCN-002-cavetto-gpui-host-renderer.md) | `FTR-SCN-001` | `CMP-HOST-RENDERER` |
| `FTR-SCN-003` | Layout & Geometry Bounds Projection | Geometry & Semantics | `accepted` | `implemented` | `verified` | — | `FTR-SCN-002` | `CMP-HOST-RENDERER`, `CMP-AGENT-RUNTIME` |
| `FTR-SCN-004` | UI Semantic Projection (GCP 0.1) | Geometry & Semantics | `accepted` | `implemented` | `verified` | — | `FTR-SCN-002` | `CMP-HOST-RENDERER`, `CMP-AGENT-RUNTIME` |
| `FTR-SCN-005` | Platform-Independent Motion Engine & Presentation Scene (M1–M2) | GPUI Host Rendering | `accepted` | `implemented` | `verified` | — | `FTR-SCN-002`, `FTR-SCN-003` | `CMP-MOTION-ENGINE`, `CMP-HOST-RENDERER`, `CMP-UI-MUTATION`, `CMP-SHARED-SCENE` |
| `FTR-SCN-006` | GPUI Compositor, 2D Subtree Transform & Content/Backdrop Blur (G1-G6) | GPUI Compositor & Visual Effects | `accepted` | `implemented` | `verified` | [Spec](features/FTR-SCN-006-gpui-compositor-transform-blur.md) | `FTR-PLT-006`, `FTR-SCN-002` | `CMP-HOST-RENDERER`, `CMP-UI-MUTATION`, `CMP-MOTION-ENGINE`, `CMP-AGENT-RUNTIME`, `CMP-CI-TOOLS` |

### DOM-INP — [Input & Event](domains/input-events.md)

Real Host input normalization and reverse Host-to-Hermes event bridge (GPUI today), owner-thread command queue, listener lifecycle, and flush barriers.

| Feature ID | Title | Capability | Decision | Development | Verification | Spec | Depends On | Implemented By |
|---|---|---|---|---|---|---|---|---|
| `FTR-INP-001` | Bidirectional Hermes Event Bridge | Host-to-Hermes Event Bridge | `accepted` | `implemented` | `verified` | — | `FTR-SCN-002`, `FTR-SCN-003`, `FTR-INP-002`, `FTR-INP-003` | `CMP-EVENT-BRIDGE` |
| `FTR-INP-002` | Hermes Owner-Thread Command Queue | Host-to-Hermes Event Bridge | `accepted` | `implemented` | `verified` | — | `FTR-FRM-001` | `CMP-EVENT-BRIDGE`, `CMP-HERMES-SPIKE` |
| `FTR-INP-003` | Event Listener Lifecycle | Listener & Commit Synchronization | `accepted` | `implemented` | `verified` | — | `FTR-SCN-001` | `CMP-EVENT-BRIDGE`, `CMP-UI-MUTATION`, `CMP-SHARED-SCENE` |
| `FTR-INP-004` | Framework Flush & Commit Barrier | Listener & Commit Synchronization | `accepted` | `implemented` | `verified` | — | `FTR-INP-001` | `CMP-EVENT-BRIDGE`, `CMP-AGENT-RUNTIME` |

### DOM-DEV — [Development Runtime](domains/development-runtime.md)

Shared live Development Runtime, authorized JavaScript execution and dynamic interventions, inspection/debugging, Artifact updates and Recording/Replay.

| Feature ID | Title | Capability | Decision | Development | Verification | Spec | Depends On | Implemented By |
|---|---|---|---|---|---|---|---|---|
| `FTR-DEV-001` | Runtime Session & App Generation Lease | Session & Lease Management | `accepted` | `implemented` | `verified` | — | — | `CMP-AGENT-RUNTIME` |
| `FTR-DEV-002` | Bounded Object Inspector | State & Object Inspection | `accepted` | `implemented` | `verified` | — | `FTR-DEV-001` | `CMP-AGENT-RUNTIME` |
| `FTR-DEV-003` | Solid 2.0 Framework Inspection Adapter | State & Object Inspection | `accepted` | `implemented` | `verified` | — | `FTR-DEV-002`, `FTR-FRM-004` | `CMP-AGENT-RUNTIME`, `CMP-SOLID-ADAPTER` |
| `FTR-DEV-004` | Application Debug Providers & Watch/Diff | State & Object Inspection | `accepted` | `implemented` | `verified` | — | `FTR-DEV-002` | `CMP-AGENT-RUNTIME` |
| `FTR-DEV-005` | Hermes Scope Debugger | Execution Scope Debugging | `accepted` | `implemented` | `verified` | — | `FTR-FRM-001`, `FTR-DEV-001` | `CMP-HERMES-SPIKE`, `CMP-AGENT-RUNTIME` |
| `FTR-DEV-006` | Motion Graph Inspection & MotionSpec Evaluator (M3/M5) | State & Object Inspection | `accepted` | `implemented` | `verified` | — | `FTR-DEV-001`, `FTR-SCN-005`, `FTR-OBS-006` | `CMP-AGENT-RUNTIME`, `CMP-MOTION-ENGINE` |
| `FTR-DEV-007` | Deterministic Recording & Time-Travel Replay | Deterministic Recording & Time Travel | `accepted` | `implemented` | `verified` | — | `FTR-DEV-001`, `FTR-FRM-001`, `FTR-OBS-003`, `FTR-OBS-005`, `FTR-TST-002` | `CMP-AGENT-RUNTIME`, `CMP-EVIDENCE-STORE` |
| `FTR-DEV-008` | First-Party Redux Toolkit State Adapter | First-Party Application State Adapter | `accepted` | `implemented` | `verified` | — | `FTR-DEV-004`, `FTR-OBS-001`, `FTR-OBS-003`, `FTR-OBS-005` | `CMP-REDUX-DEVTOOLS-ADAPTER`, `CMP-AGENT-RUNTIME` |
| `FTR-DEV-009` | Live Development & Runtime Intervention | Live Development & Runtime Intervention | `accepted` | `implemented` | `verified` | — | `FTR-DEV-001`, `FTR-DEV-002`, `FTR-DEV-004`, `FTR-TST-001`, `FTR-TST-002`, `FTR-OBS-003`, `FTR-OBS-005` | `CMP-AGENT-RUNTIME`, `CMP-CLI-MCP-SDK` |
| `FTR-DEV-010` | Application Update Protocol | Application Update Protocol | `accepted` | `implemented` | `verified` | — | `FTR-DEV-001`, `FTR-FRM-002`, `FTR-OBS-003`, `FTR-OBS-005` | `CMP-APP-UPDATE-MANAGER`, `CMP-AGENT-RUNTIME`, `CMP-CLI-MCP-SDK` |

### DOM-TST — [Test Control & Scenario](domains/test-control.md)

Fixtures, typed and dynamic dependencies and hooks, Scenario, Coverage, stress/soak/capacity and compound-failure exploration.

| Feature ID | Title | Capability | Decision | Development | Verification | Spec | Depends On | Implemented By |
|---|---|---|---|---|---|---|---|---|
| `FTR-TST-001` | Scoped Fixture Lifecycle | Fixtures & Dependency Overrides | `accepted` | `implemented` | `verified` | — | `FTR-DEV-001`, `FTR-OBS-005` | `CMP-AGENT-RUNTIME` |
| `FTR-TST-002` | Typed Dependency Overrides & Fault Injection | Fixtures & Dependency Overrides | `accepted` | `implemented` | `verified` | — | `FTR-DEV-001`, `FTR-INP-001`, `FTR-OBS-005` | `CMP-AGENT-RUNTIME` |
| `FTR-TST-003` | Registered Typed Hooks | Hooks & Navigation Control | `accepted` | `implemented` | `verified` | — | `FTR-DEV-001`, `FTR-OBS-005` | `CMP-AGENT-RUNTIME` |
| `FTR-TST-004` | Application Route Provider | Hooks & Navigation Control | `accepted` | `implemented` | `verified` | — | `FTR-DEV-001` | `CMP-AGENT-RUNTIME` |
| `FTR-TST-005` | Scenario IR & Independent Replay | Scenario Authoring & Replay | `accepted` | `implemented` | `verified` | — | `FTR-TST-001`, `FTR-TST-002`, `FTR-TST-003`, `FTR-OBS-003`, `FTR-OBS-005` | `CMP-AGENT-RUNTIME`, `CMP-EVIDENCE-STORE` |
| `FTR-TST-006` | Deterministic Motion Clock & Trajectory Input Replay (M4) | Scenario Authoring & Replay | `accepted` | `implemented` | `verified` | — | `FTR-TST-005`, `FTR-SCN-005`, `FTR-OBS-006` | `CMP-AGENT-RUNTIME` |
| `FTR-TST-007` | Coverage Ledger & Generative Testing | Behavior Coverage & Generative Testing | `accepted` | `implemented` | `verified` | — | `FTR-TST-001`, `FTR-TST-002`, `FTR-TST-005`, `FTR-OBS-003`, `FTR-OBS-005` | `CMP-AGENT-RUNTIME`, `CMP-EVIDENCE-STORE`, `CMP-CI-TOOLS`, `CMP-CLI-MCP-SDK` |
| `FTR-TST-008` | Debug-First Test Run & Durable Test Suites | Debug-First Test Run & Durable Test Suite | `accepted` | `implemented` | `verified` | — | `FTR-DEV-009`, `FTR-TST-005`, `FTR-OBS-003`, `FTR-OBS-005`, `FTR-IFC-004` | `CMP-AGENT-RUNTIME`, `CMP-CLI-MCP-SDK`, `CMP-CI-TOOLS` |
| `FTR-TST-009` | Frame-bound Golden & Visual Regression Testing | Visual Regression Testing | `accepted` | `implemented` | `verified` | [Spec](features/FTR-TST-009-visual-regression-testing.md) | `FTR-OBS-004`, `FTR-SCN-003`, `FTR-OBS-005`, `FTR-TST-008`, `FTR-SCN-005` | `CMP-AGENT-RUNTIME`, `CMP-HOST-RENDERER`, `CMP-CLI-MCP-SDK` |

### DOM-OBS — [Observability & Evidence](domains/observability-evidence.md)

Single Evidence Collector, function/dependency invocation spans, structured logs, causal traces, frame capture, and SQLite evidence store.

| Feature ID | Title | Capability | Decision | Development | Verification | Spec | Depends On | Implemented By |
|---|---|---|---|---|---|---|---|---|
| `FTR-OBS-001` | Function Invocation & Dependency Call Tracing | Invocation & Log Recording | `accepted` | `implemented` | `verified` | — | `FTR-OBS-005` | `CMP-AGENT-RUNTIME`, `CMP-EVIDENCE-STORE` |
| `FTR-OBS-002` | Structured Logging & Audit Events | Invocation & Log Recording | `accepted` | `implemented` | `verified` | — | `FTR-OBS-005` | `CMP-AGENT-RUNTIME`, `CMP-EVIDENCE-STORE` |
| `FTR-OBS-003` | Causal Trace & Stage-Aware Operation Receipts | Causal Correlation & Observations | `accepted` | `implemented` | `verified` | — | `FTR-INP-004`, `FTR-OBS-001`, `FTR-OBS-002`, `FTR-OBS-005` | `CMP-AGENT-RUNTIME`, `CMP-EVIDENCE-STORE` |
| `FTR-OBS-004` | Observation & Actual Frame Capture | Causal Correlation & Observations | `accepted` | `implemented` | `verified` | — | `FTR-SCN-003`, `FTR-SCN-004`, `FTR-OBS-005` | `CMP-AGENT-RUNTIME`, `CMP-HOST-RENDERER` |
| `FTR-OBS-005` | Persistent SQLite Evidence Store | Persistent Evidence Storage | `accepted` | `implemented` | `verified` | — | `FTR-DEV-001` | `CMP-EVIDENCE-STORE` |
| `FTR-OBS-006` | Correlated MotionTrace & PresentationSnapshot Evidence (M3/M5) | Causal Correlation & Observations | `accepted` | `implemented` | `verified` | — | `FTR-OBS-001`, `FTR-SCN-005` | `CMP-EVIDENCE-STORE`, `CMP-AGENT-RUNTIME` |

### DOM-IFC — [Developer Interface](domains/developer-interface.md)

Shared Runtime protocol, CLI/MCP/Test SDK, authorized development execution and configurable workload control; external diagnostic tools and CI SSH permitted.

| Feature ID | Title | Capability | Decision | Development | Verification | Spec | Depends On | Implemented By |
|---|---|---|---|---|---|---|---|---|
| `FTR-IFC-001` | Versioned Development Runtime Protocol | Shared Control Protocol | `accepted` | `implemented` | `verified` | — | `FTR-DEV-001`, `FTR-SCN-004` | `CMP-AGENT-RUNTIME` |
| `FTR-IFC-002` | cavetto-dev CLI | Agent & Developer Entrypoints | `accepted` | `implemented` | `verified` | — | `FTR-IFC-001` | `CMP-CLI-MCP-SDK` |
| `FTR-IFC-003` | MCP Adapter & Streamable HTTP Remote Endpoint | Agent & Developer Entrypoints | `accepted` | `implemented` | `verified` | — | `FTR-IFC-001` | `CMP-CLI-MCP-SDK` |
| `FTR-IFC-004` | Test SDK Client | Agent & Developer Entrypoints | `accepted` | `implemented` | `verified` | — | `FTR-IFC-001` | `CMP-CLI-MCP-SDK` |
| `FTR-IFC-005` | Interactive CI Runner SSH Diagnostics | Cloud Diagnostics | `accepted` | `implemented` | `verified` | — | — | `CMP-CI-TOOLS` |
| `FTR-IFC-006` | Feature Catalog & Traceability Validator | Catalog & Traceability Tooling | `accepted` | `implemented` | `verified` | — | — | `CMP-CI-TOOLS` |
| `FTR-IFC-007` | cavetto-dev motion CLI, MCP & Test SDK Surface (M6–M7) | Agent & Developer Entrypoints | `accepted` | `implemented` | `verified` | — | `FTR-IFC-002`, `FTR-DEV-006`, `FTR-TST-006` | `CMP-CLI-MCP-SDK` |

### DOM-PLT — [Platform & Benchmark](domains/platform-benchmark.md)

Six-platform Release packaging, Zed GPUI v1.30.2 vs bounded Android alignment, layered T0-T3 matrix gates (G1-G5), and Metal T4 probes.

| Feature ID | Title | Capability | Decision | Development | Verification | Spec | Depends On | Implemented By |
|---|---|---|---|---|---|---|---|---|
| `FTR-PLT-001` | Six-Platform Release Packaging & Binary Verification | Cross-Platform Packaging & Backends | `accepted` | `implemented` | `verified` | — | `FTR-FRM-002` | `CMP-CI-TOOLS`, `CMP-PLATFORM-NATIVE`, `CMP-PLATFORM-WEB`, `CMP-PLATFORM-MOBILE` |
| `FTR-PLT-002` | Official Zed GPUI v1.30.2 Target Alignment | Cross-Platform Packaging & Backends | `accepted` | `implemented` | `verified` | — | — | `CMP-PLATFORM-NATIVE`, `CMP-PLATFORM-WEB`, `CMP-PLATFORM-MOBILE`, `CMP-CI-TOOLS` |
| `FTR-PLT-003` | Bounded Android gpui-mobile Backend | Cross-Platform Packaging & Backends | `accepted` | `implemented` | `verified` | — | — | `CMP-PLATFORM-MOBILE`, `CMP-CI-TOOLS` |
| `FTR-PLT-004` | Layered T0-T3 Benchmark & G1-G5 Matrix Gate | Performance & Acceptance Gates | `accepted` | `implemented` | `verified` | [Spec](features/FTR-PLT-004-layered-benchmark-matrix-gate.md) | `FTR-FRM-001`, `FTR-FRM-004`, `FTR-FRM-007`, `FTR-PLT-001`, `FTR-PLT-002`, `FTR-PLT-003` | `CMP-SHARED-SCENE`, `CMP-PLATFORM-NATIVE`, `CMP-PLATFORM-WEB`, `CMP-PLATFORM-MOBILE`, `CMP-CI-TOOLS` |
| `FTR-PLT-005` | Apple Metal T4 Diagnostic Probe | Performance & Acceptance Gates | `accepted` | `implemented` | `verified` | — | `FTR-PLT-002` | `CMP-CI-TOOLS` |
| `FTR-PLT-006` | Canonical Zed GPUI Upstream Pin & Patch Governance (G0) | Canonical GPUI Upstream Source Governance | `accepted` | `implemented` | `verified` | — | `FTR-PLT-002` | `CMP-CI-TOOLS` |

### DOM-UIK — [Cavetto UI Kit & Components](domains/ui-kit.md)

In-repository GPUI-native component system adapted from shadcn/ui, including upstream provenance, design tokens, component contracts, native primitive requirements, framework implementations, tests and registry.

| Feature ID | Title | Capability | Decision | Development | Verification | Spec | Depends On | Implemented By |
|---|---|---|---|---|---|---|---|---|
| `FTR-UIK-001` | shadcn/ui Upstream Baseline & Adaptation | Upstream Reference & Adaptation | `accepted` | `implemented` | `verified` | — | — | `CMP-UIK-UPSTREAM` |
| `FTR-UIK-002` | Cavetto UI Kit Design System | Design System & Component Contracts | `accepted` | `implemented` | `verified` | — | `FTR-UIK-001` | `CMP-UIK-DESIGN` |
| `FTR-UIK-003` | GPUI Native UI Primitive Contract | Native Component Primitives | `accepted` | `implemented` | `verified` | [Spec](features/FTR-UIK-003-native-primitives.md) | `FTR-UIK-001` | `CMP-UIK-PRIMITIVES` |
| `FTR-UIK-004` | GPUI Base Components | Base and Composite Components | `accepted` | `implemented` | `verified` | — | `FTR-UIK-002`, `FTR-UIK-003`, `FTR-SCN-002`, `FTR-INP-001` | `CMP-UIK-COMPONENTS` |
| `FTR-UIK-005` | GPUI Overlay & Composite Interaction Components | Base and Composite Components | `accepted` | `implemented` | `verified` | [Spec](features/FTR-UIK-005-overlay-components.md) | `FTR-UIK-003`, `FTR-UIK-004`, `FTR-SCN-002`, `FTR-SCN-003`, `FTR-INP-001` | `CMP-UIK-COMPONENTS`, `CMP-UIK-PRIMITIVES` |
| `FTR-UIK-006` | GPUI Data, Date, Visualization & Content Components | Data, Date & Content Components | `accepted` | `implemented` | `verified` | [Spec](features/FTR-UIK-006-data-content-components.md) | `FTR-UIK-002`, `FTR-UIK-003`, `FTR-SCN-002`, `FTR-SCN-003`, `FTR-INP-001` | `CMP-UIK-COMPONENTS`, `CMP-UIK-PRIMITIVES` |
| `FTR-UIK-007` | Cavetto UI Kit Component Registry | Registry & Framework Conformance | `accepted` | `implemented` | `verified` | — | `FTR-UIK-004` | `CMP-UIK-REGISTRY` |
| `FTR-UIK-008` | Solid 2.0 UI Kit Conformance | Registry & Framework Conformance | `accepted` | `implemented` | `verified` | [Spec](features/FTR-UIK-008-framework-conformance.md) | `FTR-UIK-004`, `FTR-UIK-005`, `FTR-UIK-006`, `FTR-FRM-004` | `CMP-UIK-CONFORMANCE` |

### DOM-CAP — [Platform Capabilities, Permissions & Network Gateway](domains/platform-capabilities.md)

Unified Rust Capability Registry, Dynamic Permission Engine, Host-first native OS capability backends (storage, XDG pickers, credentials, notifications, honest Linux hardware probing), unified AppLifecyclePhase & OS revocation sync, and bounded HTTP/HTTPS Network Gateway.

| Feature ID | Title | Capability | Decision | Development | Verification | Spec | Depends On | Implemented By |
|---|---|---|---|---|---|---|---|---|
| `FTR-CAP-001` | Capability Registry & Dynamic Permission Engine | Capability Registry & Dynamic Permission Engine | `accepted` | `implemented` | `verified` | — | `FTR-DEV-001`, `FTR-OBS-002`, `FTR-OBS-005`, `FTR-SCN-002`, `FTR-INP-001` | `CMP-CAPABILITY-GATEWAY` |
| `FTR-CAP-002` | Cavetto Network Gateway & Scope Enforcement | Network Gateway & URL Scope Enforcement | `accepted` | `implemented` | `verified` | — | `FTR-CAP-001`, `FTR-OBS-002` | `CMP-CAPABILITY-GATEWAY` |
| `FTR-CAP-003` | Host-First Linux Native Capabilities & Honest Support Probing | Host-First OS & Device Capabilities | `accepted` | `implemented` | `verified` | — | `FTR-CAP-001`, `FTR-OBS-002` | `CMP-CAPABILITY-GATEWAY` |
| `FTR-CAP-004` | Platform Integration Core: Provider Registry, Environment Service & OS Permission Boundary | Extensible Platform Integration Core | `accepted` | `implemented` | `verified` | — | `FTR-CAP-001`, `FTR-CAP-003` | `CMP-PLATFORM-CORE`, `CMP-CAPABILITY-GATEWAY` |
| `FTR-CAP-005` | Cross-Platform Domain Providers & Multi-Platform Hardware/OS Verification | Multi-Platform Domain Providers & Verification | `accepted` | `implemented` | `verified` | [Spec](features/FTR-CAP-005-cross-platform-domain-providers.md) | `FTR-CAP-004` | `CMP-PLATFORM-CORE`, `CMP-CAPABILITY-GATEWAY`, `CMP-HOST-RENDERER`, `CMP-MOTION-ENGINE`, `CMP-AGENT-RUNTIME` |

### DOM-ECO — [In-Program Application Ecosystem](domains/application-ecosystem.md)

Logical Applications hosted by one Cavetto Runtime Program: package dependencies, Feature invocation, provider-owned Operations and Surfaces, semantic data models, resource exchange, and application composition.

| Feature ID | Title | Capability | Decision | Development | Verification | Spec | Depends On | Implemented By |
|---|---|---|---|---|---|---|---|---|
| `FTR-ECO-001` | Reading desk across three trusted applications | Provider-owned Surface & Composition | `proposed` | `implemented` | `partial` | [Spec](features/FTR-ECO-001-reading-desk.md) | `FTR-CAP-001`, `FTR-CAP-003`, `FTR-SCN-002` | `CMP-CAVETTO-CORE`, `CMP-FOUNDATION`, `CMP-CAPABILITY-GATEWAY`, `CMP-HOST-RENDERER` |
| `FTR-ECO-002` | Desktop workspace and six bundled applications | Provider-owned Surface & Composition | `proposed` | `implemented` | `partial` | [Spec](features/FTR-ECO-002-desktop-workspace.md) | `FTR-CAP-001`, `FTR-CAP-003` | `CMP-DESKTOP-WORKSPACE`, `CMP-CAVETTO-CORE`, `CMP-CAPABILITY-GATEWAY` |
| `FTR-ECO-003` | Read, collect and save a local feed article | Provider-owned Surface & Composition | `accepted` | `in_progress` | `partial` | [Spec](features/FTR-ECO-003-article-save.md) | `FTR-FRM-010` | `CMP-FOUNDATION-APPS`, `CMP-CAVETTO-SPIDERMONKEY` |
| `FTR-ECO-004` | Install and restore a signed Foundation release | Application Identity & Dependencies | `accepted` | `in_progress` | `partial` | [Spec](features/FTR-ECO-004-signed-install.md) | `FTR-ECO-003` | `CMP-CAVETTO-INSTALL`, `CMP-FOUNDATION-APPS` |

## Components

| Component ID | Name | Kind | Status | Owner | Source Paths |
|---|---|---|---|---|---|
| `CMP-UI-MUTATION` | cavetto-scene-mutation crate | `crate` | `existing` | `DOM-SCN` | `crates/cavetto-scene-mutation/Cargo.toml`, `crates/cavetto-scene-mutation/src/lib.rs`, `crates/cavetto-scene-mutation/src/contract.rs`, `crates/cavetto-scene-mutation/src/bin/verify-trace.rs` |
| `CMP-HERMES-SPIKE` | cavetto-hermes-bridge crate & C++ shim | `runtime` | `existing` | `DOM-FRM` | `crates/cavetto-hermes-bridge/Cargo.toml`, `crates/cavetto-hermes-bridge/build.rs`, `crates/cavetto-hermes-bridge/include/cavetto_hermes_common.hpp`, `crates/cavetto-hermes-bridge/src/lib.rs`, `crates/cavetto-hermes-bridge/src/hermes_shim.cc`, `platforms/web/hermes-wasm/hermes_wasm_bridge.cpp`, `tools/bench/build_hermes_wasm.py` |
| `CMP-SHARED-SCENE` | Shared JS Scene & Workload | `runtime` | `existing` | `DOM-FRM` | `shared/scene.js`, `shared/workload.js` |
| `CMP-SOLID-ADAPTER` | SolidJS 2.0 Universal Renderer & App | `adapter` | `existing` | `DOM-FRM` | `renderers/solid.js`, `apps/solid/solid-renderer.js`, `apps/solid/App.jsx`, `apps/solid/main.jsx` |
| `CMP-PLATFORM-NATIVE` | Native Cavetto Benchmark Runner | `platform` | `existing` | `DOM-PLT` | `platforms/native/verify-image.py`, `platforms/native/verify-macos-image.py`, `crates/cavetto-bench-core/Cargo.toml`, `crates/cavetto-bench-core/build.rs`, `crates/cavetto-bench-core/src/lib.rs`, `crates/cavetto-bench-runner/Cargo.toml`, `crates/cavetto-bench-runner/src/main.rs` |
| `CMP-PLATFORM-WEB` | Web/WASM Hermes & gpui_web Runner | `platform` | `existing` | `DOM-PLT` | `crates/cavetto-gpui-web-host/Cargo.toml`, `crates/cavetto-gpui-web-host/src/lib.rs`, `crates/cavetto-bench-web/Cargo.toml`, `crates/cavetto-bench-web/src/lib.rs`, `crates/cavetto-dev-host/src/bin/cavetto-web-bridge.rs`, `platforms/web/bench-index.html`, `platforms/web/browser-bench.html`, `platforms/web/hermes-wasm/hermes_wasm_bridge.cpp`, `platforms/web/bootstrap-web.js`, `platforms/web/cavetto-hermes-worker.js`, `platforms/web/cavetto-hermes-eval-worker.js`, `platforms/web/cavetto-web-runtime.html`, `platforms/web/cavetto-web-runtime.js`, `platforms/web/index.html`, `platforms/web/node-hbc.cjs`, `platforms/web/verify-browser.py`, `platforms/web/verify-cavetto-canvas.py`, `platforms/web/verify-cavetto-live.py` |
| `CMP-PLATFORM-MOBILE` | iOS Zed gpui_ios & Android gpui-mobile Runners | `platform` | `existing` | `DOM-PLT` | `platforms/mobile/android-emulator-aarch64-package.xml`, `platforms/mobile/vendor/gpui-pre-wgpu-0.3.6`, `crates/cavetto-gpui-android-backend/Cargo.toml`, `crates/cavetto-gpui-android-backend/src/lib.rs`, `crates/cavetto-gpui-android-backend/src/android/mod.rs`, `crates/cavetto-gpui-android-backend/src/android/dispatcher.rs`, `crates/cavetto-gpui-android-backend/src/android/display.rs`, `crates/cavetto-gpui-android-backend/src/android/platform.rs`, `crates/cavetto-gpui-android-backend/src/android/window.rs`, `crates/cavetto-dev-host-android/Cargo.toml`, `crates/cavetto-dev-host-android/src/lib.rs`, `crates/cavetto-bench-android/Cargo.toml`, `crates/cavetto-bench-android/src/lib.rs`, `platforms/mobile/cavetto-dev-host/app/build.gradle.kts`, `platforms/mobile/cavetto-dev-host/app/src/main/AndroidManifest.xml`, `platforms/mobile/cavetto-bench/app/build.gradle.kts`, `platforms/mobile/cavetto-bench/app/src/main/AndroidManifest.xml`, `crates/cavetto-dev-host/src/bin/cavetto-dev-host-ios.rs` |
| `CMP-CI-TOOLS` | Build, Packaging, Matrix & Docs Tools | `tooling` | `existing` | `DOM-PLT` | `tools/build.mjs`, `tools/build_bench.mjs`, `tools/matrix_spec.json`, `tools/verify_package.py`, `tools/collect_matrix.py`, `tools/docs_catalog.py`, `tools/extract_apple_present.py`, `tools/patch_zed_macos.py`, `tools/patch_zed_apple_present.py`, `tools/test-protocol.mjs`, `tools/verify-mobile-live-image.py`, `tools/verify-node.mjs`, `tools/bench/build_bench_hbc.py`, `tools/bench/run-desktop-bench.py`, `tools/bench/run-web-bench.py`, `tools/bench/run-ios-bench.py`, `tools/bench/run-android-bench.py`, `tools/e2e/run-xvfb-e2e.py`, `tools/e2e/run-sdk-and-replay.mjs`, `tools/verify-hermes-scope-debugger.py`, `tools/tests/test_uikit_parity.mjs`, `tools/e2e/run-web-chrome-e2e.py`, `tools/e2e/run-cross-platform-e2e.py`, `.github/workflows/cavetto-cross-platform-runtime.yml`, `.github/workflows/cavetto-performance-suite.yml`, `tools/patch_zed_android.py`, `tools/build_mobile_hbc.py`, `tools/e2e/run-ios-e2e.py`, `tools/e2e/run-android-e2e.py`, `tools/tests/test_patch_zed_android.py`, `tools/run-ts.mjs`, `tools/collect_standard_baseline.py`, `tools/tests/test_collect_standard_baseline.py`, `tools/collect_perf_baseline.py`, `tools/tests/test_collect_perf_baseline.py`, `tools/bench/build_hermes_wasm.py`, `tools/bench/build_browser_bench.py`, `tools/bench/run_browser_matrix.py`, `tools/collect_browser_benchmark.py`, `tools/tests/test_collect_browser_benchmark.py`, `.github/workflows/cavetto-browser-extreme-bench.yml`, `tests/ts/run-contract-and-parity.ts`, `tests/ts/run-runtime-suite.ts`, `tools/upstream/gpui.toml`, `tools/prepare_gpui_source.py`, `tools/patch_zed_compositor.py`, `tools/tests/test_prepare_gpui_source.py` |
| `CMP-HOST-RENDERER` | cavetto-gpui-host-renderer Renderer Crate | `crate` | `existing` | `DOM-SCN` | `crates/cavetto-gpui-host-renderer/Cargo.toml`, `crates/cavetto-gpui-host-renderer/src/lib.rs`, `crates/cavetto-gpui-host-renderer/src/host_state.rs`, `crates/cavetto-gpui-host-renderer/src/renderer.rs`, `crates/cavetto-dev-host/Cargo.toml`, `crates/cavetto-dev-host/src/main.rs`, `crates/cavetto-dev-host/src/lib.rs`, `crates/cavetto-dev-host/src/bin/cavetto-dev-host-ios.rs`, `crates/cavetto-dev-host-android/src/lib.rs`, `crates/cavetto-gpui-host-renderer/examples/core_desktop.rs`, `crates/cavetto-gpui-host-renderer/src/drag.rs`, `crates/cavetto-gpui-host-renderer/src/viewport.rs`, `crates/cavetto-dev-host/src/js_queue.rs` |
| `CMP-EVENT-BRIDGE` | Bidirectional GPUI-to-Hermes Event Bridge | `runtime` | `existing` | `DOM-INP` | `crates/cavetto-scene-mutation/src/contract.rs`, `crates/cavetto-gpui-host-renderer/src/host_state.rs`, `crates/cavetto-gpui-host-renderer/src/renderer.rs`, `crates/cavetto-hermes-bridge/src/lib.rs`, `crates/cavetto-hermes-bridge/src/hermes_shim.cc`, `shared/scene.js` |
| `CMP-AGENT-RUNTIME` | cavetto-dev-runtime Core Library | `crate` | `existing` | `DOM-DEV` | `crates/cavetto-dev-runtime/Cargo.toml`, `crates/cavetto-dev-runtime/src/lib.rs`, `crates/cavetto-dev-runtime/src/coverage.rs`, `crates/cavetto-dev-runtime/src/debugger.rs`, `crates/cavetto-dev-runtime/src/inspector.rs`, `crates/cavetto-dev-runtime/src/intervention.rs`, `crates/cavetto-dev-runtime/src/operations.rs`, `crates/cavetto-dev-runtime/src/protocol.rs`, `crates/cavetto-dev-runtime/src/recording.rs`, `crates/cavetto-dev-runtime/src/scenario.rs`, `crates/cavetto-dev-runtime/src/session.rs`, `crates/cavetto-dev-runtime/src/test_control.rs`, `crates/cavetto-dev-runtime/src/test_run.rs`, `crates/cavetto-dev-runtime/src/update.rs` |
| `CMP-EVIDENCE-STORE` | SQLite Persistent Evidence Store | `crate` | `existing` | `DOM-OBS` | `crates/cavetto-evidence-store/Cargo.toml`, `crates/cavetto-evidence-store/src/lib.rs`, `crates/cavetto-evidence-store/src/envelope.rs`, `crates/cavetto-evidence-store/src/store.rs` |
| `CMP-CLI-MCP-SDK` | cavetto-dev CLI, MCP Server & Test SDK | `tooling` | `existing` | `DOM-IFC` | `crates/cavetto-dev-cli/Cargo.toml`, `crates/cavetto-dev-cli/src/main.rs`, `crates/cavetto-dev-mcp/Cargo.toml`, `crates/cavetto-dev-mcp/src/lib.rs`, `crates/cavetto-test-sdk/Cargo.toml`, `crates/cavetto-test-sdk/src/lib.rs`, `packages/cavetto-test-sdk/index.mjs`, `packages/cavetto-test-sdk/src/index.ts`, `packages/cavetto-test-sdk/index.d.ts` |
| `CMP-UIK-UPSTREAM` | shadcn/ui Upstream Reference | `tooling` | `existing` | `DOM-UIK` | `docs/ui-kit/UPSTREAM_BASELINE.md`, `docs/ui-kit/baseline-pin.json` |
| `CMP-UIK-DESIGN` | Cavetto UI Kit Design System | `adapter` | `existing` | `DOM-UIK` | `packages/ui-kit/tokens.js`, `docs/ui-kit/README.md` |
| `CMP-UIK-PRIMITIVES` | GPUI Native UI Primitive Contracts | `runtime` | `existing` | `DOM-UIK` | `crates/cavetto-scene-mutation/src/contract.rs`, `crates/cavetto-gpui-host-renderer/src/renderer.rs`, `docs/ui-kit/NATIVE_PRIMITIVES.md` |
| `CMP-UIK-COMPONENTS` | Cavetto UI Kit Components | `adapter` | `existing` | `DOM-UIK` | `packages/ui-kit/solid/index.jsx`, `apps/settings-solid/App.jsx`, `apps/settings-redux/App.jsx`, `apps/uikit-showcase/App.jsx`, `apps/uikit-showcase/main.jsx` |
| `CMP-UIK-REGISTRY` | Cavetto UI Kit Registry | `tooling` | `existing` | `DOM-UIK` | `packages/ui-kit/registry.json`, `docs/ui-kit/COMPONENT_CATALOG.md` |
| `CMP-UIK-CONFORMANCE` | Cavetto UI Kit Conformance Suite | `tooling` | `existing` | `DOM-UIK` | `tools/tests/test_uikit_parity.mjs`, `tools/e2e/run-xvfb-e2e.py`, `tools/e2e/run-web-chrome-e2e.py`, `tools/e2e/run-sdk-and-replay.mjs` |
| `CMP-CAPABILITY-GATEWAY` | cavetto-capability-gateway crate | `crate` | `existing` | `DOM-CAP` | `crates/cavetto-capability-gateway/Cargo.toml`, `crates/cavetto-capability-gateway/src/lib.rs`, `crates/cavetto-capability-gateway/src/linux_host.rs`, `crates/cavetto-capability-gateway/src/network.rs`, `crates/cavetto-capability-gateway/src/permission.rs`, `crates/cavetto-capability-gateway/src/native_hosts.rs`, `crates/cavetto-capability-gateway/src/providers.rs`, `crates/cavetto-capability-gateway/src/app_gateway.rs`, `crates/cavetto-capability-gateway/src/persistence.rs` |
| `CMP-MOTION-ENGINE` | cavetto-motion Engine crate (M1) | `crate` | `existing` | `DOM-SCN` | `crates/cavetto-motion/Cargo.toml`, `crates/cavetto-motion/src/lib.rs`, `crates/cavetto-motion/src/tokens.rs`, `crates/cavetto-motion/src/value.rs`, `crates/cavetto-motion/src/solver.rs`, `crates/cavetto-motion/src/graph.rs`, `crates/cavetto-motion/src/clock.rs`, `crates/cavetto-motion/src/mixer.rs`, `crates/cavetto-motion/src/domain.rs`, `crates/cavetto-motion/src/inspector.rs` |
| `CMP-REDUX-DEVTOOLS-ADAPTER` | Cavetto First-Party Redux Toolkit DevTools Adapter | `adapter` | `existing` | `DOM-DEV` | `packages/cavetto-devtools-redux/package.json`, `packages/cavetto-devtools-redux/index.js`, `packages/cavetto-devtools-redux/index.d.ts`, `apps/settings-redux/store.js`, `apps/settings-redux/App.jsx`, `apps/settings-redux/main.jsx` |
| `CMP-APP-UPDATE-MANAGER` | Cavetto Application Update Manager | `runtime` | `existing` | `DOM-DEV` | `crates/cavetto-dev-runtime/src/update.rs`, `crates/cavetto-dev-runtime/src/lib.rs`, `shared/scene.js`, `tools/build.mjs` |
| `CMP-HERMES-SYS` | cavetto-hermes-sys crate & release workflow | `crate` | `existing` | `DOM-FRM` | `crates/cavetto-hermes-sys/Cargo.toml`, `crates/cavetto-hermes-sys/build.rs`, `crates/cavetto-hermes-sys/src/lib.rs`, `crates/cavetto-hermes-sys/src/spec.rs`, `.github/workflows/hermes-build-release.yml` |
| `CMP-PLATFORM-CORE` | cavetto-platform-core crate | `crate` | `existing` | `DOM-CAP` | `crates/cavetto-platform-core/Cargo.toml`, `crates/cavetto-platform-core/src/lib.rs`, `crates/cavetto-platform-core/src/state.rs`, `crates/cavetto-platform-core/src/provider.rs`, `crates/cavetto-platform-core/src/environment.rs`, `crates/cavetto-platform-core/src/permission.rs` |
| `CMP-CAVETTO-CORE` | cavetto-core | `crate` | `existing` | `DOM-ECO` | `crates/cavetto-core/Cargo.toml`, `crates/cavetto-core/src/exchange.rs`, `crates/cavetto-core/src/execution.rs`, `crates/cavetto-core/src/install.rs`, `crates/cavetto-core/src/lib.rs`, `crates/cavetto-core/src/migration.rs`, `crates/cavetto-core/src/package.rs`, `crates/cavetto-core/src/presentation.rs`, `crates/cavetto-core/src/tasks.rs` |
| `CMP-FOUNDATION` | Cavetto Reading desk applications | `app` | `existing` | `DOM-ECO` | `apps/foundation/Cargo.toml`, `apps/foundation/src/feed.rs`, `apps/foundation/src/lib.rs` |
| `CMP-DESKTOP-WORKSPACE` | Cavetto Desktop | `app` | `existing` | `DOM-ECO` | `apps/desktop/Cargo.toml`, `apps/desktop/src/board.rs`, `apps/desktop/src/books.rs`, `apps/desktop/src/books/parse.rs`, `apps/desktop/src/files.rs`, `apps/desktop/src/files/dav.rs`, `apps/desktop/src/files/local.rs`, `apps/desktop/src/files/tests.rs`, `apps/desktop/src/home.rs`, `apps/desktop/src/images.rs`, `apps/desktop/src/images/assets.rs`, `apps/desktop/src/input.rs`, `apps/desktop/src/inspect.rs`, `apps/desktop/src/library.rs`, `apps/desktop/src/main.rs`, `apps/desktop/src/news.rs`, `apps/desktop/src/remote.rs`, `apps/desktop/src/video.rs`, `apps/desktop/src/video/player.rs`, `apps/desktop/src/video/remote.rs`, `apps/desktop/src/widgets.rs`, `apps/desktop/src/video/cast.py` |
| `CMP-CAVETTO-SPIDERMONKEY` | SpiderMonkey embedding and Host integration | `runtime` | `existing` | `DOM-FRM` | `crates/cavetto-spidermonkey/Cargo.toml`, `crates/cavetto-spidermonkey/src/bootstrap.js`, `crates/cavetto-spidermonkey/src/devtools.js`, `crates/cavetto-spidermonkey/src/lib.rs`, `crates/cavetto-spidermonkey/src/native.rs`, `crates/cavetto-spidermonkey/src/spidermonkey/worker.rs`, `crates/cavetto-spidermonkey/src/spidermonkey.rs`, `crates/cavetto-dev-host/src/sm_host.rs`, `crates/cavetto-spidermonkey/examples/web.rs`, `platforms/web/cavetto-wasi.js`, `platforms/web/cavetto-spidermonkey-worker.js`, `platforms/web/cavetto-spidermonkey.js`, `tools/build-core-web.sh` |
| `CMP-FOUNDATION-APPS` | Bundled Shell, Reader, Board and Files | `runtime` | `existing` | `DOM-ECO` | `crates/cavetto-foundation/Cargo.toml`, `crates/cavetto-foundation/src/lib.rs`, `crates/cavetto-foundation/src/storage.rs`, `crates/cavetto-scene-mutation/src/surface.rs`, `platforms/web/cavetto-foundation.js`, `tools/dev-core.mjs`, `apps/foundation/app.jsx`, `apps/foundation/feed-reader.jsx`, `apps/foundation/file-manager.jsx`, `apps/foundation/shell.jsx`, `apps/foundation/staging-board.jsx`, `apps/foundation/welcome.xml` |
| `CMP-CAVETTO-INSTALL` | Signed Foundation installation registry | `runtime` | `existing` | `DOM-ECO` | `crates/cavetto-install/Cargo.toml`, `crates/cavetto-install/src/lib.rs`, `crates/cavetto-install/src/registry.rs`, `crates/cavetto-dev-cli/src/release.rs`, `crates/cavetto-dev-host/src/main.rs`, `crates/cavetto-dev-host/src/bin/cavetto-web-bridge.rs` |

## Contracts & Schemas

| Contract ID | Name | Kind | Status | Version | Owner | Direct dependencies | Path |
|---|---|---|---|---|---|---|---|
| `CTR-HOST-CONTRACT-0.1` | Cavetto Framework Host Contract — GPUI Implementation | `spec` | `accepted` | `0.1` | `DOM-SCN` | `CTR-UI-BACKEND-ARCH` | `docs/FRAMEWORK_HOST_CONTRACT.md` |
| `CTR-GCP-0.1` | GUI Contract Protocol (GCP) 0.1 | `spec` | `accepted` | `0.1` | `DOM-SCN` | `CTR-HOST-CONTRACT-0.1` | `docs/GUI_CONTRACT_SPEC.md` |
| `CTR-GCP-ELEMENT-0.1` | GCP Element Schema 0.1 | `schema` | `accepted` | `0.1` | `DOM-SCN` | `CTR-GCP-0.1` | `schemas/gcp/0.1/element.schema.json` |
| `CTR-GCP-EVENT-0.1` | GCP Event Schema 0.1 | `schema` | `accepted` | `0.1` | `DOM-INP` | `CTR-GCP-0.1` | `schemas/gcp/0.1/event.schema.json` |
| `CTR-GCP-SNAPSHOT-0.1` | GCP Snapshot Schema 0.1 | `schema` | `accepted` | `0.1` | `DOM-SCN` | `CTR-GCP-ELEMENT-0.1` | `schemas/gcp/0.1/snapshot.schema.json` |
| `CTR-AGENT-OP-0.2` | Dev Runtime Operation Result Schema 0.2 | `schema` | `accepted` | `0.2` | `DOM-DEV` | `CTR-DEV-RUNTIME-DESIGN` | `schemas/dev-runtime/0.2/operation-result.schema.json` |
| `CTR-DEV-RUNTIME-DESIGN` | Cavetto Dev Runtime Design | `spec` | `accepted` | `0.3` | `DOM-DEV` | `CTR-HOST-CONTRACT-0.1`, `CTR-RUNTIME-EVAL`, `CTR-UI-BACKEND-ARCH` | `docs/DEV_RUNTIME_DESIGN.md` |
| `CTR-DEV-SCENARIO-0.1` | Scenario Result Schema 0.1 | `schema` | `accepted` | `0.1` | `DOM-TST` | `CTR-DEV-RUNTIME-DESIGN` | `schemas/dev-runtime/0.1/scenario-result.schema.json` |
| `CTR-DEV-EVIDENCE-0.1` | Evidence Status Schema 0.1 | `schema` | `accepted` | `0.1` | `DOM-OBS` | `CTR-RUNTIME-EVENT-CATALOG` | `schemas/dev-runtime/0.1/evidence-status.schema.json` |
| `CTR-RUNTIME-EVENT-CATALOG` | Runtime Evidence Event Catalog | `spec` | `accepted` | `0.1` | `DOM-OBS` | — | `docs/RUNTIME_EVIDENCE_EVENT_CATALOG.md` |
| `CTR-EVIDENCE-RECORD-0.1` | Evidence Record Envelope Schema 0.1 | `schema` | `accepted` | `0.1` | `DOM-OBS` | — | `schemas/evidence/0.1/record.schema.json` |
| `CTR-EVIDENCE-SPAN-0.1` | Evidence Span Schema 0.1 | `schema` | `accepted` | `0.1` | `DOM-OBS` | — | `schemas/evidence/0.1/span.schema.json` |
| `CTR-EVIDENCE-EVENT-0.1` | Evidence Event Schema 0.1 | `schema` | `accepted` | `0.1` | `DOM-OBS` | — | `schemas/evidence/0.1/event.schema.json` |
| `CTR-EVIDENCE-LOG-0.1` | Evidence Log Schema 0.1 | `schema` | `accepted` | `0.1` | `DOM-OBS` | — | `schemas/evidence/0.1/log.schema.json` |
| `CTR-EVIDENCE-OBS-0.1` | Evidence Observation Schema 0.1 | `schema` | `accepted` | `0.1` | `DOM-OBS` | — | `schemas/evidence/0.1/observation.schema.json` |
| `CTR-EVIDENCE-STORE` | Persistent Evidence Store Design | `spec` | `accepted` | `0.2` | `DOM-OBS` | `CTR-RUNTIME-EVENT-CATALOG` | `docs/PERSISTENT_EVIDENCE_STORE_DESIGN.md` |
| `CTR-REMOTE-DEBUG` | Remote Debugging Design | `spec` | `accepted` | `0.1` | `DOM-DEV` | `CTR-DEV-RUNTIME-DESIGN`, `CTR-RUNTIME-EVAL` | `docs/REMOTE_DEBUGGING_DESIGN.md` |
| `CTR-MATRIX-SPEC-V1` | Six-Platform Matrix & Hermes Spec v1 | `protocol` | `active` | `1` | `DOM-PLT` | — | `tools/matrix_spec.json` |
| `CTR-BROWSER-BENCH-V1` | Browser Differential & Extreme Benchmark Schema v1 | `schema` | `active` | `1` | `DOM-PLT` | — | `schemas/bench/cavetto-browser-benchmark-v1.schema.json` |
| `CTR-DOCS-CATALOG-0.1` | Feature Catalog Schema 0.1 | `schema` | `active` | `0.1` | `DOM-IFC` | — | `schemas/docs/0.1/catalog.schema.json` |
| `CTR-UIK-ARCH-0.1` | Cavetto UI Kit Architecture | `spec` | `accepted` | `0.1` | `DOM-UIK` | `CTR-HOST-CONTRACT-0.1` | `docs/ui-kit/README.md` |
| `CTR-UIK-ADAPT-0.1` | Cavetto UI Kit Component Adaptation Contract | `spec` | `accepted` | `0.1` | `DOM-UIK` | `CTR-UIK-ARCH-0.1`, `CTR-UIK-PRIM-0.1` | `docs/ui-kit/ADAPTATION_CONTRACT.md` |
| `CTR-UIK-PRIM-0.1` | Cavetto UI Kit Native Primitive Requirements | `spec` | `accepted` | `0.1` | `DOM-UIK` | `CTR-HOST-CONTRACT-0.1`, `CTR-UI-BACKEND-ARCH` | `docs/ui-kit/NATIVE_PRIMITIVES.md` |
| `CTR-UIK-UPSTREAM-0.1` | shadcn/ui Upstream Baseline | `spec` | `accepted` | `0.1` | `DOM-UIK` | — | `docs/ui-kit/UPSTREAM_BASELINE.md` |
| `CTR-PLATFORM-NATIVE-API` | Platform Native API & Capability Permission Contract | `spec` | `accepted` | `0.1` | `DOM-CAP` | — | `docs/PLATFORM_NATIVE_API_DESIGN.md` |
| `CTR-NETWORK-GATEWAY` | Cavetto Network Gateway Boundary | `spec` | `accepted` | `0.1` | `DOM-CAP` | `CTR-PLATFORM-NATIVE-API` | `docs/NETWORK_GATEWAY_DESIGN.md` |
| `CTR-APP-ECOSYSTEM-ARCH` | In-Program Application Ecosystem Architecture | `spec` | `draft` | `0.1` | `DOM-ECO` | `CTR-UI-BACKEND-ARCH` | `docs/APPLICATION_ECOSYSTEM_ARCHITECTURE.md` |
| `CTR-MOTION-ARCH` | Cavetto Motion Runtime & DevTools Architecture | `spec` | `accepted` | `0.2` | `DOM-SCN` | `CTR-HOST-CONTRACT-0.1`, `CTR-UI-BACKEND-ARCH` | `docs/MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md` |
| `CTR-DS-MOTION-P3` | Cavetto Design System P3 Motion Specification | `spec` | `accepted` | `0.1` | `DOM-UIK` | — | `docs/design-system/MOTION.md` |
| `CTR-RUNTIME-EVAL` | Cavetto Runtime Dynamic Eval & Execution Boundary | `spec` | `accepted` | `0.1` | `DOM-FRM` | — | `docs/CAVETTO_RUNTIME_EVAL_DESIGN.md` |
| `CTR-REPLAY-0.1` | Deterministic Recording & Time-Travel Debugging | `spec` | `accepted` | `0.1` | `DOM-DEV` | `CTR-DEV-RUNTIME-DESIGN`, `CTR-EVIDENCE-STORE` | `docs/DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md` |
| `CTR-COVERAGE-0.1` | Test Coverage & Generative Testing | `spec` | `accepted` | `0.1` | `DOM-TST` | `CTR-DEBUG-FIRST-TEST-0.1`, `CTR-REPLAY-0.1` | `docs/TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md` |
| `CTR-LIVE-DEV-0.1` | Live Development Session Contract | `spec` | `accepted` | `0.1` | `DOM-DEV` | `CTR-DEV-RUNTIME-DESIGN`, `CTR-RUNTIME-EVAL` | `docs/LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md` |
| `CTR-INTERVENTION-0.1` | Runtime Intervention Contract | `spec` | `accepted` | `0.1` | `DOM-DEV` | `CTR-LIVE-DEV-0.1` | `docs/LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md` |
| `CTR-APP-UPDATE-0.1` | Application Update Protocol | `protocol` | `accepted` | `0.1` | `DOM-DEV` | `CTR-LIVE-DEV-0.1`, `CTR-UI-BACKEND-ARCH` | `docs/LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md` |
| `CTR-DEBUG-FIRST-TEST-0.1` | Debug-First Testing Standard | `spec` | `accepted` | `0.1` | `DOM-TST` | `CTR-DEV-RUNTIME-DESIGN` | `docs/DEBUG_FIRST_TESTING_STANDARD.md` |
| `CTR-TEST-RUN-0.1` | Test Run and Step Execution Contract | `protocol` | `accepted` | `0.1` | `DOM-TST` | `CTR-DEBUG-FIRST-TEST-0.1` | `docs/DEBUG_FIRST_TESTING_STANDARD.md` |
| `CTR-HERMES-MAINTENANCE-PLAN` | Cavetto Hermes Runtime Maintenance Plan | `spec` | `accepted` | `0.1` | `DOM-FRM` | — | `docs/HERMES_RUNTIME_MAINTENANCE_PLAN.md` |
| `CTR-GPUI-UPSTREAM-PLAN` | GPUI Upstream Integration & Renderer Extension Plan | `spec` | `accepted` | `0.1` | `DOM-SCN` | `CTR-UI-BACKEND-ARCH` | `docs/GPUI_UPSTREAM_INTEGRATION_PLAN.md` |
| `CTR-PLATFORM-INTEGRATION-ARCH` | Extensible Platform Integration Architecture | `spec` | `accepted` | `0.1` | `DOM-CAP` | `CTR-PLATFORM-NATIVE-API`, `CTR-UI-BACKEND-ARCH` | `docs/PLATFORM_INTEGRATION_ARCHITECTURE.md` |
| `CTR-VISUAL-TESTING-0.1` | Visual Regression Testing and Frame Capture | `spec` | `accepted` | `0.1` | `DOM-TST` | `CTR-HOST-CONTRACT-0.1`, `CTR-DEBUG-FIRST-TEST-0.1`, `CTR-GCP-SNAPSHOT-0.1` | `docs/product/features/FTR-TST-009-visual-regression-testing.md` |
| `CTR-SPIDERMONKEY-RUNTIME` | SpiderMonkey Runtime Target Architecture | `spec` | `accepted` | `0.1` | `DOM-FRM` | `CTR-RUNTIME-EVAL`, `CTR-HOST-CONTRACT-0.1`, `CTR-DEV-RUNTIME-DESIGN` | `docs/SPIDERMONKEY_RUNTIME_DESIGN.md` |
| `CTR-UI-BACKEND-ARCH` | Cavetto UI Backend Architecture Reservation | `spec` | `accepted` | `0.1` | `DOM-SCN` | — | `docs/UI_BACKEND_ARCHITECTURE.md` |
