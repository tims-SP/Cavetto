# Cavetto — Coding Agent Guide

Cavetto combines a six-platform Hermes + GPUI backend baseline with the Cavetto Runtime and Cavetto DevTools architecture. Follow this guide to retrieve context on demand and avoid conflating benchmark artifacts with unimplemented runtime features.

**Naming authority:** Follow [docs/PROJECT_NAMING_AND_REBRANDING_PLAN.md](docs/PROJECT_NAMING_AND_REBRANDING_PLAN.md) for all Cavetto-owned names. GPUI remains in identifiers only when it truthfully identifies an upstream crate, API, backend, or measurement; do not introduce new project-owned gpui-* names.

## 0. Development-stage breaking changes and zero legacy burden

**This is a repository-wide rule for every task and every Coding Agent.**

Cavetto is in active development and is not yet a production deployment. Unless the user explicitly requires otherwise, do not preserve backward compatibility for historical internal implementations, APIs, data, configuration, or development environments.

**Prefer one correct current implementation over maintaining old behavior.** A design being previously implemented is not, by itself, a reason to keep it.

### 0.1 Clean-break default

Breaking changes are allowed and are the default when replacing an internal design. Directly update the authoritative implementation and all of its consumers. Do not add compatibility layers merely to reduce the size of a change or avoid updating callers.

Do not introduce or retain the following solely for historical compatibility:

- Old API aliases, deprecated methods/types, forwarding modules, or compatibility wrappers.
- Legacy CLI commands, argument aliases, or fallback command paths.
- Old environment-variable names or fallback lookup chains.
- Dual configuration formats, dual protocol fields, or old/new event variants.
- Database migrations, old-schema readers, dual-read/dual-write paths, or data conversion code for obsolete development data.
- IndexedDB/LocalStorage migration or legacy cache restoration.
- Compatibility adapters, version negotiation, protocol shims, or fallback branches for consumers that are part of this repository.
- Obsolete modules, fixtures, mocks, examples, scripts, or generated artifacts retained only because they existed before.

Do not add `deprecated`, `legacy`, or `compat` mechanisms as a way to postpone removal when there is no explicit current requirement to support them.

### 0.2 Replacement must be complete

When replacing an internal API, architecture, data model, module, package, or identifier:

1. Make the new design the sole authoritative implementation.
2. Update every internal caller, dependency, consumer, test, fixture, mock, example, and script.
3. Remove the replaced implementation and obsolete code paths.
4. Remove old fields, types, configuration keys, environment variables, and storage structures that no longer belong to the current design.
5. Update schemas, product catalog entries, documentation, build scripts, CI workflows, and lockfiles as applicable.
6. Search the repository for old names and old behavior; classify every remaining match.
7. Verify clean initialization, build, and relevant tests using the current design.

Do not stop after the main code compiles while internal consumers still use an old interface. A concept should have one current internal contract and one authoritative implementation unless the current architecture explicitly requires multiple implementations.

### 0.3 Development data can be reset

Historical development data is not a compatibility contract. SQLite schemas, local files, serialized state, IndexedDB, LocalStorage, caches, snapshots, checkpoints, Task/Event/Trace/Evidence records, and local configuration may be changed, recreated, or discarded when the current design requires it.

Use the current data model as the sole format. Do not build migration frameworks or old-format readers for obsolete development data. When a storage namespace or schema is replaced, initialize the new format directly; old development data may be discarded.

This does not authorize deleting user-provided source material, valuable benchmark evidence, or research records that the task does not intend to remove. Preserve historical evidence as evidence, not as a runtime compatibility obligation.

### 0.4 Do not preserve complexity for hypothetical futures

Do not add version negotiation, dual writes, fallback chains, compatibility interfaces, migration frameworks, redundant configuration options, or abstraction layers only because a future version might need them.

Base implementation decisions on current accepted product requirements and architecture. Do not keep an obsolete mechanism just because deleting it creates a larger diff or requires coordinated updates.

### 0.5 External contracts remain valid boundaries

This rule concerns Cavetto-owned internal compatibility. It does not authorize breaking contracts that Cavetto does not control or that the user explicitly requires:

- Operating-system and platform APIs.
- Third-party frameworks, libraries, and upstream dependencies.
- Published standards and external wire protocols.
- External services and consumers that are actually in scope for the current task.
- User data or interfaces the user explicitly requires to preserve.

Adapt at the external boundary when necessary, but keep Cavetto's internal model and APIs unified. Do not turn a genuine external compatibility requirement into a project-wide obligation to preserve obsolete internal implementations.

### 0.6 Agent decision and reporting requirements

When changing an existing subsystem, proactively check whether old implementations, aliases, fallbacks, schemas, data structures, tests, fixtures, docs, scripts, or generated files have become obsolete. Remove obsolete internal paths as part of the replacement when they are within the task boundary; do not merely report them for later cleanup.

At completion, distinguish clearly between:

- Replaced: the new implementation is authoritative.
- Removed: obsolete internal implementations and compatibility paths are deleted.
- Verified: current clean initialization/build/tests passed.
- Retained external boundary: a specific external contract requires it, with the consumer and reason stated.
- Unverified: work that could not be tested in the available environment.

A successful text replacement or one passing test does not prove that the replacement is complete.

**Decision priority:** current explicit user requirements → current accepted product/architecture decisions → the current authoritative implementation → historical code and data. Historical implementation alone is never a reason to preserve compatibility.

**Final rule: maintain the current correct design, not obsolete history. Breaking changes are acceptable during development; unnecessary internal legacy burden is not.**

## 1. On-demand context retrieval order

Do **not** read every markdown file in `docs/` up front. Follow this trace chain:

1. **Query the single source of truth**: read [`docs/product/catalog.json`](docs/product/catalog.json) (or browse [`docs/product/feature-catalog.md`](docs/product/feature-catalog.md)) to locate the target `Feature` (`FTR-*`), its 3D status (`decision`, `development`, `verification`), `depends_on` / `enables` blast radius, `implemented_by` components, `contracts`, and `verified_by` tests.
2. **Read the Domain & Feature Spec**: open the domain file in [`docs/product/domains/`](docs/product/domains) and, if `spec_path` is set, the feature behavioral spec in [`docs/product/features/`](docs/product/features).
3. **Read authoritative contracts & schemas**: follow the feature's `contracts` to [`schemas/`](schemas) and the corresponding technical spec listed in [`docs/README.md`](docs/README.md).
4. **Inspect code & tests**: follow `implemented_by` (`source_paths`) and `verified_by` before editing.

## 2. Non-negotiable architectural invariants

- **Never confuse benchmark-only runners with the P1 Host Renderer**: retired `BenchView` and standalone [`cavetto-bench-runner`](crates/cavetto-bench-runner/Cargo.toml) are benchmark views/runners, not the interactive [`Cavetto GPUI Host Renderer`](docs/product/features/FTR-SCN-002-cavetto-gpui-host-renderer.md).
- **Never treat JS `dispatchEvent` as GPUI E2E**: [`shared/scene.js`](shared/scene.js) `dispatchEvent` invokes JS callbacks directly; it does not prove GPUI host input or hit testing.
- **Never fabricate `T4` display metrics**: `gpu_present_latency_ms`, `end_to_end_latency_ms`, and `t4_gpu_present_latency_ms` must remain strictly `null` in [`tools/collect_standard_baseline.py`](tools/collect_standard_baseline.py), [`tools/collect_perf_baseline.py`](tools/collect_perf_baseline.py), and [`tools/collect_matrix.py`](tools/collect_matrix.py) acceptance outputs ([`docs/ACCEPTANCE.md`](docs/ACCEPTANCE.md)).
- **No third-party DevTools or browser automation**: Do not add Playwright, CDP, WebDriver, Selenium, Appium, or framework DevTools bridges ([`docs/DEVTOOLS_ARCHITECTURE.md`](docs/DEVTOOLS_ARCHITECTURE.md)).
- **Single source of truth for feature metadata**: Never edit [`docs/product/feature-catalog.md`](docs/product/feature-catalog.md) by hand, and never duplicate status/dependency/code-path tables inside `docs/product/features/FTR-*.md`.

- **Capability Registry & Dynamic Permission Center with Host-first semantics**: all application-facing JS/TS native capability calls and HTTP/HTTPS egress ([`docs/NETWORK_GATEWAY_DESIGN.md`](docs/NETWORK_GATEWAY_DESIGN.md)) must register in the Rust `Capability Registry` and pass through the `Dynamic Permission Engine` (default-deny scopes, permission state machine, persistent grant store, dynamic authorization prompt/policy, and audit logging). Preserve native platform API semantics, OS authorization flows, and honest `unsupported` capability reporting ([`docs/PLATFORM_NATIVE_API_DESIGN.md`](docs/PLATFORM_NATIVE_API_DESIGN.md)) instead of flattening heterogeneous OS services into lowest-common-denominator wrappers.
- **Internal Application Ecosystem boundary**: Applications A and B are logical applications inside one Cavetto Runtime Program. Application-to-application invocation uses Runtime-managed in-process contracts, not OS IPC (XPC, Binder/Intents, D-Bus, App Services, MessagePort, etc.). Keep Application Feature Registry/Broker separate from the Host Capability Registry. Read [`docs/APPLICATION_ECOSYSTEM_ARCHITECTURE.md`](docs/APPLICATION_ECOSYSTEM_ARCHITECTURE.md) and [`docs/BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md`](docs/BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md) before changing provider, Surface, Model, Resource, or composition boundaries.
- **Unified Runtime control lease & DB fencing separation**: Development Runtime external control uses one hierarchical lease (`Observer < Controller < Owner`, where `Controller` governs UI actions, Test Control, and Hermes Debug control without a competing `Debug Controller` lock), kept strictly separate from SQLite multi-process `fencing_token` serialization.
- **Preserve bounded subsystem boundaries**: Debug Providers, Framework Inspection Adapters, and Test Control providers remain distinct inspection/testing extension points; do not merge them with OS hardware capability providers.
- **Workspace & cross-platform baseline**: Keep `cavetto-gpui-host-renderer`, `cavetto-dev-runtime`, and `Capability/Gateway` cores platform-independent on a unified Zed `v1.30.2` Cargo workspace; do not add compatibility shims for legacy Android `gpui-pre 0.3.6` (cross-platform Android support targets `crates/cavetto-gpui-android-backend` on `v1.30.2`).
- **Authoritative conflict precedence**: `AGENTS.md` and `DEVTOOLS_ARCHITECTURE.md` / `GUI_TESTING_DEBUGGING_ITERATION_PLAN.md` take precedence over older draft specs or legacy `schemas/gcp/0.1/event.schema.json` `probe`/`driver` enums.

## 2.1 Debug-first testing and live-development rules (normative)

Before creating or modifying tests, read [`docs/DEBUG_FIRST_TESTING_STANDARD.md`](docs/DEBUG_FIRST_TESTING_STANDARD.md). Before changing live inspection, debugging, state editing, dependency intervention, or application update behavior, read [`docs/LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md`](docs/LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md).

The following rules apply to every Coding Agent and every repository-owned test:

1. **Debug first.** A test must expose meaningful execution boundaries and enough run/step evidence to diagnose its first failure. A long GUI script must not be an opaque sequence that reports only a final PASS/FAIL.
2. **Tests are durable repository code.** Store meaningful tests and regression reproductions in the owning source-controlled test suite. Do not leave the only copy in a chat, temporary script, local-only fixture, or generated artifact directory.
3. **Use the shared Runtime.** Test SDK, CLI and MCP are clients of the same Rust Development Runtime. Never introduce a test-only GUI driver, duplicate locator/debugger/mock engine, or second Evidence Store.
4. **Preserve failure evidence before retry.** On failure, retain the attempt ID, failing step, receipts, Trace, active interventions and available application state. Do not automatically rerun a long or non-idempotent flow before capturing its failure evidence.
5. **No guessed synchronization.** Use explicit Runtime barriers, events, predicates and operation receipts. Fixed sleeps are allowed only when timing itself is what the test measures.
6. **Distinguish real input from intervention.** GUI E2E claims must use the real GPUI Host input path. Fixtures, Store Action dispatch, Provider edits, Mock/Fake and fault injection must carry intervention provenance and must not be reported as ordinary user behavior.
7. **Make retry explicit.** Every retry is a separate attempt with its own evidence. Never hide a failing first attempt behind a passing retry or blindly retry an operation whose completion is uncertain.
8. **Promote regressions.** When an exploratory run discovers a reproducible product defect, add a minimal, independently asserted, source-controlled regression test unless a concrete technical reason prevents it.
9. **Do not overclaim runtime capabilities.** Test Run/Step controls, state editing, variable writes, module HMR and replay are implemented only when their source paths and executable tests exist. A documented API or sample snippet is not implementation evidence.
10. **Development execution is intentionally open.** An explicitly enabled, authenticated Development Session grants its authorized Controller/Owner full target-application JavaScript execution (including host eval_source and paused-frame evaluation), variable/state mutation, temporary function/code changes, and diagnostic experiments supported by the actual engine. Do not require every experiment to be pre-registered or typed at the application level. Keep the transport, target/session authorization, owner-thread execution, resource accounting, provenance and honest results explicit. This is a trusted development-only capability, not a production application API, not an Observer capability, and not authorization for another app or unrelated OS resources. Ordinary application execution remains HBC-first; the isolated EvalWorker remains isolated.

11. **Stress and diagnose together.** **Test Control is also a load/stress/soak and fault-combination facility.** Reuse Fixture, Stub, Mock, Fake, Spy, Fault Injection, Clock/Scheduler Control, real Host input, Scenario and Test SDK to generate high-volume data and operations, concurrent requests, bursts, sustained load, resource pressure and complex interleaved failures/recovery. Drive the actual system under test; keep dependency substitutions explicit and separately measure workload-generator overhead. Increase load until a declared capacity/latency/resource/error/recovery limit is observed, not merely until a fixed script passes. Preserve seeds, workload profile, actual offered and completed throughput, concurrency, latency distributions, frame/jank metrics, memory/resource trends, queue/backpressure, dropped evidence and first-failure Trace/Recording/artifacts. Correlate the first failure with the real operation/task/state/frame and retain a minimized durable regression when possible. Report synthetic-dependency and real-service measurements separately; never claim a fake dependency measures real service or physical display performance. Use configurable budgets, cancellation and isolated test data; no uncontrolled load on external services.

The full acceptance standard is [Debug-First Testing Standard](docs/DEBUG_FIRST_TESTING_STANDARD.md); implementation ownership and status remain in `docs/product/catalog.json`.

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
4. Run relevant verification suites (`python3 -m unittest discover -s tools/tests -v`, `npm run test:protocol`, `cargo test --manifest-path crates/cavetto-scene-mutation/Cargo.toml`).
