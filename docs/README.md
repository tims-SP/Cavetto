# Cavetto — Documentation Map

Documentation in this repository is split into a **Product Feature Layer** (`docs/product/`) that links capabilities, status, contracts, code, and verification, above the **Technical Specification, Architecture, and Evidence Layer** (`docs/*.md`).

## Project Identity & Naming (Normative)

- [Cavetto Project Naming and Clean-Break Rename Plan](PROJECT_NAMING_AND_REBRANDING_PLAN.md) — canonical product vocabulary, Cavetto-owned identifier rules, crate/package/platform/CI/documentation rename map, upstream GPUI allowlist, and rename acceptance criteria. Read this before adding or renaming project-owned identifiers.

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
| [`DEVTOOLS_ARCHITECTURE.md`](DEVTOOLS_ARCHITECTURE.md) | Top-level architecture for the Solid 2.0 runtime and Agent-driven GUI development | Accepted design direction; implementation tracked separately |
| [`CAVETTO_RUNTIME_EVAL_DESIGN.md`](CAVETTO_RUNTIME_EVAL_DESIGN.md) | Frozen Cavetto Runtime `eval_source` + Full Hermes VM execution boundary across Native (`HermesBridge`) and Web (`hermes.wasm`), with isolated worker shims and resource limits | Frozen Runtime boundary; Native & Web WASM interfaces updated, CI Full-VM re-baselining pending |
| [`DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md`](DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md) | Unified DevTools control plane integrating target/application lifecycle, UI, inspection, debugging, Motion, Test Control, Scenario, Trace, Evidence, Recording/Replay and Coverage | Accepted integration architecture; implementation and verification remain tracked by product catalog |
| [`BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md`](BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md) | Product direction for first-party foundation applications, reusable implementations, provider-exposed capabilities, and internal application composition | Planning and architecture; implementation tracked separately |
| [`APPLICATION_ECOSYSTEM_ARCHITECTURE.md`](APPLICATION_ECOSYSTEM_ARCHITECTURE.md) | In-program application identity, dependencies, Feature/Model contracts, provider-owned Operations and Surfaces, resources, and composition | Architecture proposal; implementation not implied |
| [`APPLICATION_TASK_EVENT_DESIGN.md`](APPLICATION_TASK_EVENT_DESIGN.md) | Task state machine, cancellation, Domain Event delivery, race-free snapshot/cursor subscriptions, replay, and bounded backpressure | Design contract; implementation tracked separately |
| [`PLATFORM_INTEGRATION_ARCHITECTURE.md`](PLATFORM_INTEGRATION_ARCHITECTURE.md) | Cross-platform Provider composition, OS/API resolution, Environment snapshots, bounded delivery, and integration with the existing Capability/Permission boundary | Proposed architecture RFC; implementation not implied |
| [`PLATFORM_NATIVE_API_DESIGN.md`](PLATFORM_NATIVE_API_DESIGN.md) | Host-first Rust Capability Registry and Dynamic Permission Engine for OS, device, browser-host, and platform services | Accepted application-capability and authorization contract; implementation tracked separately |
| [`NETWORK_GATEWAY_DESIGN.md`](NETWORK_GATEWAY_DESIGN.md) | Application HTTP/HTTPS egress boundary, URL scope, redirects, streaming, and cancellation | Accepted architecture; implementation tracked separately |
| [`PLATFORM_CAPABILITY_INVENTORY.md`](PLATFORM_CAPABILITY_INVENTORY.md) | Platform capability target matrix registered under the Capability Registry | Accepted matrix; implementation tracked separately |
| [`FRAMEWORK_HOST_CONTRACT.md`](FRAMEWORK_HOST_CONTRACT.md) | Retained Scene element, property, layout, geometry, and event contract | Versioned contract |
| [`MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md`](MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md) | Application-source Motion API, build-integrated Motion IR/Program, Window Motion Domain, cross-component Transition Sessions, GPUI presentation, Agent test/debug/replay, and hard-case architecture constraints | Accepted architecture; implementation and verification tracked by product catalog |
| [`RENDERING_CAPABILITY_ROADMAP.md`](RENDERING_CAPABILITY_ROADMAP.md) | Candidate task roadmap for GPUI Host rendering primitives, compositor foundations, and visual effects | Candidate backlog; pinned-API audit required before implementation |
| [`GPUI_UPSTREAM_INTEGRATION_PLAN.md`](GPUI_UPSTREAM_INTEGRATION_PLAN.md) | Canonical Zed GPUI source pin, patch preparation policy, selective GPUI-CE/Sonora import rules, and compositor/transform/blur implementation sequence | Accepted planning baseline; G0/G1 tooling and audits not implemented |
| [`GUI_CONTRACT_SPEC.md`](GUI_CONTRACT_SPEC.md) | Semantic UI projection and boundary with Development Runtime | Proposed contract |
| [`DEV_RUNTIME_DESIGN.md`](DEV_RUNTIME_DESIGN.md) | Runtime services, Inspection, Debug Providers, Runtime Intervention, Application Update, Test Control, Test Run/Step, Trace, Scenario, Recording/Replay and Coverage | Accepted Runtime architecture; capability implementation tracked by product catalog |
| [`LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md`](LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md) | Live application debugging, Provider/Store editing, scoped Fixture/Mock/Fake/Fault interventions, Artifact reload, framework module HMR and update recovery | Accepted design; implementation and verification tracked by product catalog |
| [`DEBUG_FIRST_TESTING_STANDARD.md`](DEBUG_FIRST_TESTING_STANDARD.md) | Normative rule for source-controlled, inspectable, reproducible tests with Test Run/Step evidence and first-failure preservation | Accepted repository-wide test standard; Test Run/Step runtime support tracked separately |
| [`RUNTIME_EVIDENCE_EVENT_CATALOG.md`](RUNTIME_EVIDENCE_EVENT_CATALOG.md) | Typed Span/Event/Log/Observation catalog | Design contract |
| [`PERSISTENT_EVIDENCE_STORE_DESIGN.md`](PERSISTENT_EVIDENCE_STORE_DESIGN.md) | Local SQLite evidence store, content-addressed artifacts, and Recording segment/replay metadata persistence | Accepted storage contract |
| [`REMOTE_DEBUGGING_DESIGN.md`](REMOTE_DEBUGGING_DESIGN.md) | Interactive pause controller, unified Session lease and MCP Streamable HTTP transport | Proposed design |
| [`DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md`](DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md) | Determinism boundary, Recording journal, fresh-VM Replay, logical time-travel cursors, divergence and branch replay | Accepted design; implementation and verification tracked by product catalog |
| [`TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md`](TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md) | Coverage Ledger, first-party Redux Toolkit adapter, property/model testing, mutation and combinatorial testing, Agent-guided gap closure | Accepted design; implementation and verification tracked by product catalog |

## 3. Execution Plans, Iteration Guides & Acceptance Status

| Document | Role |
|---|---|
| [`EXECUTION_STATUS.md`](EXECUTION_STATUS.md) | Verified six-platform benchmark and packaging baseline |
| [`ACCEPTANCE.md`](ACCEPTANCE.md) | G1–G5 acceptance gates and verification boundaries |
| [`DEVTOOLS_IMPLEMENTATION_PLAN.md`](DEVTOOLS_IMPLEMENTATION_PLAN.md) | Single R0–R7 implementation roadmap, DT0–DT7 UI/input/visual convergence, research decisions, dependency/verification matrix and tiered execution gates |
| [Visual Regression Testing](product/features/FTR-TST-009-visual-regression-testing.md) | Frame capture, Golden profiles, image comparison, structural and animation assertions |
| [`SINGLE_FRAMEWORK_SOLID_2_MIGRATION_PLAN.md`](SINGLE_FRAMEWORK_SOLID_2_MIGRATION_PLAN.md) | Ordered plan for one first-party Solid framework, Solid 2.0 / Universal compatibility proof, UI Kit and DevTools migration, framework removal, and six-platform acceptance |
| [`GUI_TESTING_DEBUGGING_ITERATION_PLAN.md`](GUI_TESTING_DEBUGGING_ITERATION_PLAN.md) | Accepted testing, debugging, and iteration sequence |
| [`ITERATIVE_TESTING_AND_DEBUGGING.md`](ITERATIVE_TESTING_AND_DEBUGGING.md) | Developer/Agent CLI workflow for exploration, debugging, recording, replay, coverage gaps and regression |
| [`DEVTOOLS_CLI_ERGONOMICS_LOG.md`](DEVTOOLS_CLI_ERGONOMICS_LOG.md) | `cavetto-dev` CLI usability findings and resolved/open friction log |
| [`MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md`](MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md) | Motion Engine/DevTools implementation phases, architecture stress tests, and acceptance gates |
| [`HOST_CAPABILITY_AND_MOTION_AUDIT.md`](HOST_CAPABILITY_AND_MOTION_AUDIT.md) | Unified pinned Zed `v1.30.2` capability matrix (`Rendering P0.1/P0.6` + `Motion M0`) |
| [`D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md`](D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md) | Source/API feasibility report for Hermes scope debugging |
| [`HERMES_RUNTIME_MAINTENANCE_PLAN.md`](HERMES_RUNTIME_MAINTENANCE_PLAN.md) | Cavetto-owned Hermes Engine Sys, minimal Runtime, six-platform build/host boundaries, and staged migration plan | Accepted plan; P0 complete, P1–P5 not implemented |
| [`HERMES_RUNTIME_P0_BASELINE.md`](HERMES_RUNTIME_P0_BASELINE.md) | Source-pinned P0 audit of Hermes commits, Native/Web builds, artifacts, targets, Runtime behavior, and CI evidence | Audit complete; Native full-matrix verification remains unverified |
| [`D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md`](D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md) | Reproducible execution plan for Hermes scope-capture proof |

| [BROWSER_ENGINE_AND_EXTREME_BENCHMARK_PLAN.md](BROWSER_ENGINE_AND_EXTREME_BENCHMARK_PLAN.md) | Browser-native JS vs Hermes WASM differential tests and T5 extreme/limit testing, extending FTR-PLT-004 |

## 4. Platform Decisions, Runbooks & Benchmark Evidence Reports

| Document | Role |
|---|---|
| [`ARCHITECTURE_DECISION.md`](ARCHITECTURE_DECISION.md) | Framework, Hermes, GPUI, and platform architecture decisions |
| [`FRAMEWORK_COMPARISON_ANALYSIS.md`](FRAMEWORK_COMPARISON_ANALYSIS.md) | Empirical comparison of Svelte 5 and Solid |
| [`ANDROID_GPUI_PORTING.md`](ANDROID_GPUI_PORTING.md) | Android GPUI backend boundary and porting plan |
| [`TV_PLATFORM_SUPPORT_PLAN.md`](TV_PLATFORM_SUPPORT_PLAN.md) | Candidate Android TV and Apple TV/tvOS support plan |
| [`R07_MACOS_LATENCY_ROOT_CAUSE.md`](R07_MACOS_LATENCY_ROOT_CAUSE.md) | macOS display-link latency analysis |
| [`T4_GPU_PRESENT_VALIDATION.md`](T4_GPU_PRESENT_VALIDATION.md) | Metal GPU presentation validation |
| [`SSH_DEBUG_GUIDE.md`](SSH_DEBUG_GUIDE.md) | Tailscale and OpenSSH runner debugging guide |

## 5. Archived / Superseded Documents

Retained in [`archive/`](archive) for historical context only; do not implement these as the active architecture:

- [`archive/AGENT_DEVELOPMENT_INTERFACE.md`](archive/AGENT_DEVELOPMENT_INTERFACE.md) — Consolidated into `DEVTOOLS_ARCHITECTURE.md`
- [`archive/PLATFORM_TEST_RUNTIME_SPEC.md`](archive/PLATFORM_TEST_RUNTIME_SPEC.md) — Superseded per-platform driver hierarchy
- [`archive/JS_TS_UI_TESTING_SPEC.md`](archive/JS_TS_UI_TESTING_SPEC.md) — Rejected JS/TS widget test runner direction

## 6. Brand & Visual Identity

| Document | Role |
|---|---|
| [`brand/README.md`](brand/README.md) | Cavetto brand overview and asset index |
| [`brand/logo.md`](brand/logo.md) | Symbol, custom wordmark, lockups, geometry, spacing, and size guidance |
| [`brand/color-system.md`](brand/color-system.md) | Retained six-color brand palette |
| [`brand/brand-usage.md`](brand/brand-usage.md) | Brand use across platform products and independent applications |
| [`brand/apple-app-icons.md`](brand/apple-app-icons.md) | Apple app icon requirements and current Cavetto artwork handoff |
| [`../assets/brand/cavetto/`](../assets/brand/cavetto/) | Editable SVG masters and preview assets |

## 7. Cavetto Design System

- [Design System overview](design-system/README.md)
- [Design Philosophy and Product Scope (P0)](design-system/PHILOSOPHY.md)
- [Visual Language (P1)](design-system/VISUAL_LANGUAGE.md)
- [Semantic Tokens & Scales (P1)](design-system/TOKENS.md)
- [Interaction Model & Minimal Focus Contract (P2)](design-system/INTERACTION_MODEL.md)

The Design System defines Cavetto's product design philosophy and, in subsequent phases, its own visual language, platform interaction adaptation, motion rules, component guidelines, and cross-platform validation. It consumes the existing brand assets and governs the design direction implemented by the Cavetto UI Kit; it does not create a second UI runtime.

## 8. Cavetto UI Kit & shadcn Adaptation

- [Cavetto UI Kit architecture](ui-kit/README.md)
- [shadcn/ui upstream baseline and provenance](ui-kit/UPSTREAM_BASELINE.md)
- [Original-to-Cavetto component adaptation contract](ui-kit/ADAPTATION_CONTRACT.md)
- [Cavetto Native UI Primitive requirements](ui-kit/NATIVE_PRIMITIVES.md)
- [Component catalog and adaptation queue](ui-kit/COMPONENT_CATALOG.md)
- [Implementation plan and acceptance gates](ui-kit/IMPLEMENTATION_PLAN.md)
- Product domain: [Cavetto UI Kit & Components](product/domains/ui-kit.md)

The Cavetto UI Kit is a project-owned component system implemented against the GPUI backend. It uses shadcn/ui as a pinned design/API/behavior reference, not as a browser runtime dependency. Its implementation and verification status are tracked in `product/catalog.json`.
