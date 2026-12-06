# Cavetto — Coding Agent Guide

Cavetto combines a six-platform Hermes + GPUI backend baseline with the Cavetto Runtime and Cavetto DevTools architecture. Follow this guide to retrieve context on demand and avoid conflating benchmark artifacts with unimplemented runtime features.

**Naming authority:** Follow [docs/PROJECT_NAMING_AND_REBRANDING_PLAN.md](docs/PROJECT_NAMING_AND_REBRANDING_PLAN.md) for all Cavetto-owned names. GPUI remains in identifiers only when it truthfully identifies an upstream crate, API, backend, or measurement; do not introduce new project-owned gpui-* names.

## 1. On-demand context retrieval order

Do **not** read every markdown file in `docs/` up front. Follow this trace chain:

1. **Query the single source of truth**: read [`docs/product/catalog.json`](docs/product/catalog.json) (or browse [`docs/product/feature-catalog.md`](docs/product/feature-catalog.md)) to locate the target `Feature` (`FTR-*`), its 3D status (`decision`, `development`, `verification`), `depends_on` / `enables` blast radius, `implemented_by` components, `contracts`, and `verified_by` tests.
2. **Read the Domain & Feature Spec**: open the domain file in [`docs/product/domains/`](docs/product/domains) and, if `spec_path` is set, the feature behavioral spec in [`docs/product/features/`](docs/product/features).
3. **Read authoritative contracts & schemas**: follow the feature's `contracts` to [`schemas/`](schemas) and the corresponding technical spec listed in [`docs/README.md`](docs/README.md).
4. **Inspect code & tests**: follow `implemented_by` (`source_paths`) and `verified_by` before editing.

## 2. Non-negotiable architectural invariants

- **Never confuse `BenchView` with the P1 Host Renderer**: [`platforms/native/bench_view.rs`](platforms/native/bench_view.rs) is a benchmark/summary view, not the general [`Cavetto GPUI Host Renderer`](docs/product/features/FTR-SCN-002-gpui-framework-host-renderer.md).
- **Never treat JS `dispatchEvent` as GPUI E2E**: [`shared/scene.js`](shared/scene.js) `dispatchEvent` and `click.js` invoke JS callbacks directly; they do not prove GPUI host input or hit testing.
- **Never fabricate `T4` display metrics**: `gpu_present_latency_ms`, `end_to_end_latency_ms`, and `t4_gpu_present_latency_ms` must remain strictly `null` in [`tools/collect_matrix.py`](tools/collect_matrix.py) acceptance outputs ([`docs/ACCEPTANCE.md`](docs/ACCEPTANCE.md)).
- **No third-party DevTools or browser automation**: Do not add Playwright, CDP, WebDriver, Selenium, Appium, or framework DevTools bridges ([`docs/AGENT_GUI_RUNTIME_ARCHITECTURE.md`](docs/AGENT_GUI_RUNTIME_ARCHITECTURE.md)).
- **Single source of truth for feature metadata**: Never edit [`docs/product/feature-catalog.md`](docs/product/feature-catalog.md) by hand, and never duplicate status/dependency/code-path tables inside `docs/product/features/FTR-*.md`.

- **Capability Registry & Dynamic Permission Center with Host-first semantics**: all application-facing JS/TS native capability calls and HTTP/HTTPS egress ([`docs/NETWORK_GATEWAY_DESIGN.md`](docs/NETWORK_GATEWAY_DESIGN.md)) must register in the Rust `Capability Registry` and pass through the `Dynamic Permission Engine` (default-deny scopes, permission state machine, persistent grant store, dynamic authorization prompt/policy, and audit logging). Preserve native platform API semantics, OS authorization flows, and honest `unsupported` capability reporting ([`docs/PLATFORM_NATIVE_API_DESIGN.md`](docs/PLATFORM_NATIVE_API_DESIGN.md)) instead of flattening heterogeneous OS services into lowest-common-denominator wrappers.
- **Internal Application Ecosystem boundary**: Applications A and B are logical applications inside one Cavetto Runtime Program. Application-to-application invocation uses Runtime-managed in-process contracts, not OS IPC (XPC, Binder/Intents, D-Bus, App Services, MessagePort, etc.). Keep Application Feature Registry/Broker separate from the Host Capability Registry. Read [`docs/APPLICATION_ECOSYSTEM_ARCHITECTURE.md`](docs/APPLICATION_ECOSYSTEM_ARCHITECTURE.md) and [`docs/BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md`](docs/BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md) before changing provider, Surface, Model, Resource, or composition boundaries.
- **Unified Runtime control lease & DB fencing separation**: Development Runtime external control uses one hierarchical lease (`Observer < Controller < Owner`, where `Controller` governs UI actions, Test Control, and Hermes Debug control without a competing `Debug Controller` lock), kept strictly separate from SQLite multi-process `fencing_token` serialization.
- **Preserve bounded subsystem boundaries**: Debug Providers, Framework Inspection Adapters, and Test Control providers remain distinct inspection/testing extension points; do not merge them with OS hardware capability providers.
- **Workspace & cross-platform baseline**: Keep `gpui-framework-host`, `gpui-agent-runtime`, and `Capability/Gateway` cores platform-independent on a unified Zed `v1.30.2` Cargo workspace; do not add compatibility shims for legacy Android `gpui-pre 0.3.6` (cross-platform Android support targets `crates/gpui_android` on `v1.30.2`).
- **Authoritative conflict precedence**: `AGENTS.md` and `AGENT_GUI_RUNTIME_ARCHITECTURE.md` / `GUI_TESTING_DEBUGGING_ITERATION_PLAN.md` take precedence over older draft specs or legacy `schemas/gcp/0.1/event.schema.json` `probe`/`driver` enums.

## 3. Definition of done for feature & documentation updates

Whenever you add, implement, modify, or verify a feature:

1. Update [`docs/product/catalog.json`](docs/product/catalog.json) (status dimensions, component paths, test paths, CI/run evidence) and any behavioral spec in [`docs/product/features/`](docs/product/features).
2. Regenerate the read-only catalog view:
   ```bash
   python3 tools/docs_catalog.py --generate
   ```
3. Validate schema, DAG acyclicity, status invariants, filesystem paths, and markdown links:
   ```bash
   python3 tools/docs_catalog.py --check
   ```
4. Run relevant verification suites (`python3 -m unittest discover -s tools/tests -v`, `npm run test:protocol`, `cargo test --manifest-path crates/ui-mutation/Cargo.toml`).
