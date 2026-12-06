# Cavetto Project Naming and Clean-Break Rename Plan

**Status:** Naming baseline accepted; repository-wide rename execution is pending  
**Repository:** https://github.com/tims-SP/Cavetto  
**Inventory snapshot:** main at 840f97bb718b10805304e43f3742c18747ffde00 (2026-12-06 16:49 UTC)

This document is the normative source for Cavetto-owned product names, package identifiers, runtime/tooling names, platform application identities, and the remaining rename work. It records the decisions and the concrete repository inventory; it does not claim that the source tree has already been renamed.

## 1. Decision and scope

The repository is in active development and is not a production deployment. Apply a **Clean Break** rename.

- Replace project-owned GPUI-branded names directly with Cavetto-owned names.
- Do not add compatibility aliases, deprecated command shims, legacy environment-variable fallbacks, package aliases, database migrations, or IndexedDB migration code.
- Existing development-only local data may be discarded when a project-owned database/store name changes.
- Regenerate lockfiles and generated documentation from the renamed sources.
- Preserve historical benchmark results and technical facts. Change the project identity around those facts, not the facts themselves.
- Do not rename genuine upstream GPUI crates, APIs, source checkouts, or backend references merely because they contain the string GPUI.

The purpose is to make product ownership unambiguous: a reader should be able to tell which parts belong to Cavetto and which parts are supplied by the GPUI backend or another upstream project.

## 2. Canonical product and subsystem vocabulary

Use the following names consistently in documentation, UI labels, code, CLI help, package metadata, logs, examples, and release artifacts.

| Name | Meaning | Naming rule |
|---|---|---|
| **Cavetto** | The product and project brand | The user-facing main application display name is simply Cavetto |
| **Cavetto Runtime** | The application execution environment and host | Use for the runtime that loads and runs applications; do not call it GPUI Runtime |
| **Cavetto DevTools** | The developer and Agent-facing toolchain | Inspection, debugging, testing, trace/evidence, CLI, MCP integration, and SDKs; it is tooling, not an LLM or autonomous Agent |
| **Cavetto Dev Runtime** | The runtime service/core used by DevTools | Distinguish it from the application-facing Cavetto Runtime |
| **Cavetto UI Kit** | Cavetto-owned cross-framework/native component system | GPUI may be named as its rendering backend, not as the UI Kit owner |
| **Cavetto Design System** | Product philosophy, visual language, interaction, motion, and design tokens | Owns the design direction consumed by the UI Kit |
| **Cavetto App Ecosystem** | In-process application identity, composition, provider, feature, and resource model | Applications are hosted inside Cavetto Runtime |
| **Cavetto Test SDK** | Public testing/control SDK | Use Cavetto naming in Rust, TypeScript, npm, examples, and docs |
| **Cavetto Bench** | Benchmark runners, fixtures, and reporting tools | Keep benchmark/backend facts technically accurate |

### 2.1 User-facing application identity

- The main user-facing application is named **Cavetto**.
- Use “Cavetto application” as an ordinary descriptive phrase only when needed.
- Do not create parallel product names such as “Cavetto App”, “Cavetto Shell”, “Cavetto Application”, or “Cavetto Host” for the same user-facing product.
- The current GPUI development app is a developer/testing host, not the finished user-facing Cavetto application. Name it **Cavetto Dev Host**.
- Benchmark applications are identified as **Cavetto Bench** plus the platform/framework context.

### 2.2 Agent terminology

“Agent” describes an external actor that uses the development interfaces. It is not the name of the toolchain itself.

- Use **Cavetto DevTools** for the complete developer/Agent toolchain.
- Use **Cavetto Dev Runtime** for the toolchain's runtime service.
- Use **cavetto-dev** for the CLI entry point.
- Use **cavetto-dev-mcp** for the MCP server identity.
- Use **Cavetto Test SDK** for the testing SDK.
- Do not use “GPUI Agent Runtime” as the product or subsystem name.

## 3. Naming rules

1. **Cavetto owns its identifiers.** Project-owned crates, packages, binaries, modules, app IDs, bundle IDs, environment variables, process names, storage namespaces, JS globals, WebAssembly bridge exports, workflow names, artifacts, and documentation titles must use Cavetto terminology.
2. **GPUI is a backend name, not a project namespace.** Retain GPUI only where it accurately names the upstream library, dependency, API, renderer, or backend being integrated or measured.
3. **Owned adapters may say what they adapt.** Names such as cavetto-gpui-host-renderer and cavetto-gpui-android-backend are valid because Cavetto owns the adapter and GPUI identifies the backend. Generic project-owned names beginning gpui- are not valid.
4. **Use stable domain terms.** Prefer Runtime, DevTools, Dev Runtime, Host, Scene, UI Kit, Test SDK, and Bench. Avoid inventing overlapping synonyms for the same subsystem.
5. **Keep third-party framework names intact.** Solid, Svelte, Vue, React, Hermes, Zed, shadcn/ui, and other upstream technologies remain named as themselves.
6. **Do not change stable product entity IDs just to rebrand.** DOM-*, FTR-*, CMP-*, and CTR-* identifiers remain unchanged. Update their labels, descriptions, source paths, and references where necessary.
7. **Do not do blind global replacements.** Every GPUI occurrence must be classified as either a Cavetto-owned identifier or a truthful upstream/backend reference.

## 4. Rust workspace crate rename map

Rename the directory, Cargo package name, Rust library/import name, workspace member, dependency references, tests, examples, and build invocations together. The proposed Cargo package names match the target directory names; Rust crate identifiers use underscores as Cargo requires.

| Current path | Target path | Target Cargo package | Responsibility |
|---|---|---|---|
| crates/ui-mutation | crates/cavetto-scene-mutation | cavetto-scene-mutation | Typed Scene mutation protocol and transactional mutation handling |
| crates/hermes-gpui-spike | crates/cavetto-hermes-bridge | cavetto-hermes-bridge | Hermes native/bridge integration; remove the obsolete “spike” identity |
| crates/gpui-evidence-store | crates/cavetto-evidence-store | cavetto-evidence-store | Persistent trace, event, observation, and test evidence |
| crates/gpui-capability-gateway | crates/cavetto-capability-gateway | cavetto-capability-gateway | Capability registry, permission checks, and native/network gateway |
| crates/gpui-agent-runtime | crates/cavetto-dev-runtime | cavetto-dev-runtime | DevTools runtime service and external control |
| crates/gpui-mcp-server | crates/cavetto-dev-mcp | cavetto-dev-mcp | MCP transport/server for DevTools |
| crates/gpui-test-sdk | crates/cavetto-test-sdk | cavetto-test-sdk | Rust test/control SDK |
| crates/gpui-dev-cli | crates/cavetto-dev-cli | cavetto-dev-cli | DevTools command-line interface; binary name becomes cavetto-dev |
| crates/gpui-framework-host | crates/cavetto-gpui-host-renderer | cavetto-gpui-host-renderer | Cavetto-owned framework host renderer implemented on the GPUI backend |
| crates/gpui-dev-app | crates/cavetto-dev-host | cavetto-dev-host | Desktop developer/testing host; not the user-facing Cavetto application |
| crates/gpui-web-host | crates/cavetto-gpui-web-host | cavetto-gpui-web-host | Cavetto-owned web host/bridge integration for the GPUI backend |
| crates/gpui_android | crates/cavetto-gpui-android-backend | cavetto-gpui-android-backend | Cavetto-maintained Android backend integration |
| crates/gpui-android-dev-app | crates/cavetto-dev-host-android | cavetto-dev-host-android | Android developer/testing host |
| crates/gpui-bench-core | crates/cavetto-bench-core | cavetto-bench-core | Shared benchmark contracts and measurement core |
| crates/gpui-bench-app | crates/cavetto-bench-runner | cavetto-bench-runner | Desktop/common benchmark runner |
| crates/gpui-android-bench-app | crates/cavetto-bench-android | cavetto-bench-android | Android benchmark runner |
| crates/gpui-web-bench | crates/cavetto-bench-web | cavetto-bench-web | Web benchmark runner |

Additional Rust symbol changes:

| Current symbol/identity | Target |
|---|---|
| AgentRuntimeCore | DevRuntimeCore (or CavettoDevRuntimeCore at an explicitly cross-crate/public boundary) |
| GpuiTestClient | CavettoTestClient |
| gpui_agent_runtime | cavetto_dev_runtime |
| gpui_capability_gateway | cavetto_capability_gateway |
| gpui_evidence_store | cavetto_evidence_store |
| gpui_framework_host | cavetto_gpui_host_renderer |
| gpui_mcp_server | cavetto_dev_mcp |
| gpui_test_sdk | cavetto_test_sdk |
| gpui_ui_mutation | cavetto_scene_mutation |

The Cargo workspace root, all nested Cargo manifests/locks, build scripts, target-specific manifests, Rust module imports, feature declarations, package selectors, tests, examples, and CI Cargo package arguments must be updated as one change set.

## 5. CLI, MCP, DevTools, and public SDK identities

| Surface | Current identity found | Target identity |
|---|---|---|
| CLI executable | gpui-dev | cavetto-dev |
| CLI package | gpui-dev-cli | cavetto-dev-cli |
| CLI description/help | GPUI Agent GUI Runtime CLI | Cavetto DevTools CLI |
| MCP serverInfo.name | gpui-runtime-mcp | cavetto-dev-mcp |
| Rust test client | GpuiTestClient | CavettoTestClient |
| TypeScript SDK client | GpuiTestSdkClient | CavettoTestSdkClient |
| TypeScript SDK directory | packages/gpui-test-sdk | packages/cavetto-test-sdk |
| npm SDK package | GPUI-branded or unscoped package identity | @cavetto/test-sdk |
| Root private npm workspace | hermes-gpui-six-platform | cavetto-workspace |

The root npm package remains private and is a workspace/build identity, not a publishable public SDK. The public SDK, if published, uses the @cavetto namespace.

### 5.1 Environment variables and process-facing names

Replace project-owned variables directly; do not retain legacy fallbacks.

| Current | Target |
|---|---|
| GPUI_RUNTIME_ENDPOINT | CAVETTO_DEV_RUNTIME_ENDPOINT |
| GPUI_RUNTIME_TOKEN | CAVETTO_DEV_RUNTIME_TOKEN |
| GPUI_DEV_*_HBC | CAVETTO_DEV_*_HBC |
| GPUI_DEV_APP_READY | CAVETTO_DEV_HOST_READY |
| gpui-dev-app process/window/temp prefixes | cavetto-dev-host |
| gpui-dev-host temporary metadata namespace | cavetto-dev-host |

Apply the same policy to log prefixes, diagnostics, panic messages, temp directories, named pipes/sockets, local endpoints, command examples, and test fixtures.

## 6. Platform application identities

### 6.1 Android

The repository currently has two Cavetto-owned Android apps:

| App | Current identity | Target identity |
|---|---|---|
| Developer host | directory android-dev-app; namespace/applicationId dev.gpui.devapp; label GPUI Dev App; activity GpuiDevActivity | directory cavetto-dev-host; namespace/applicationId app.cavetto.devhost; label Cavetto Dev Host; activity CavettoDevActivity |
| Benchmark app | directory android-bench-app; namespace/applicationId dev.gpui.bench; activity GpuiBenchActivity; GPUI Bench labels | directory cavetto-bench; namespace/applicationId app.cavetto.bench; activity CavettoBenchActivity; Cavetto Bench labels |

These reverse-DNS IDs are the proposed default. Confirm the final Cavetto application-ID root once, then apply it consistently to Android, iOS, manifests, Gradle, Java/Kotlin package paths, launch scripts, E2E tests, artifacts, and documentation. No dev.gpui.* identity should remain for a Cavetto-owned application.

### 6.2 iOS

The iOS developer app currently uses GPUI-branded executable/test identities, including gpui_ios_dev_app, GpuiIosDevApp, the “GPUI Dev” display name, and bundle ID dev.gpui.ios-dev-app.

Rename these to Cavetto Dev Host identities, including the Rust/Swift target names, scheme, app display name, bundle identifier, E2E driver names, artifact names, and test expectations. Use the same agreed Cavetto reverse-DNS namespace as Android. Keep genuine upstream GPUI iOS APIs and module names unchanged.

## 7. Web host and JavaScript bridge

These files and symbols are Cavetto-owned wrapper/bridge surfaces and should be renamed:

| Current | Target |
|---|---|
| platforms/web/gpui-web-runtime.html | platforms/web/cavetto-web-runtime.html |
| platforms/web/gpui-web-runtime.js | platforms/web/cavetto-web-runtime.js |
| platforms/web/gpui-web-live-driver.js | platforms/web/cavetto-web-live-driver.js |
| platforms/web/gpui-web-scene.html | platforms/web/cavetto-web-scene.html |
| platforms/web/gpui-web-scene.rs | platforms/web/cavetto-web-scene.rs |
| window.__GPUI_RUNTIME_HOOKS__ | window.__CAVETTO_RUNTIME_HOOKS__ |
| gpuiWebFetch | cavettoWebFetch |
| __gpuiWebHostOnEvents | __cavettoWebHostOnEvents |
| __gpuiWebHostOnFrame | __cavettoWebHostOnFrame |
| gpui_web_start | cavetto_web_start |
| gpui_web_commit_batch | cavetto_web_commit_batch |
| gpui_web_reset_scene | cavetto_web_reset_scene |
| gpui_web_snapshot | cavetto_web_snapshot |
| gpui_runtime_db5 | cavetto_runtime_db |

Rename only Cavetto-owned wrapper exports and globals. Do not rename upstream GPUI WebAssembly exports, crates, imports, or APIs. The IndexedDB name change is a clean development reset; do not implement a migration from gpui_runtime_db5.

## 8. CI, scripts, artifacts, and build metadata

| Current path/identity | Target |
|---|---|
| .github/workflows/gpui-cross-platform-runtime.yml | .github/workflows/cavetto-cross-platform-runtime.yml |
| .github/workflows/gpui-performance-suite.yml | .github/workflows/cavetto-performance-suite.yml |
| tools/build.mjs input/output paths for packages/gpui-test-sdk | packages/cavetto-test-sdk |
| Cargo package selectors gpui-* | Cargo package selectors cavetto-* |
| gpui-dev CLI invocations in tools/e2e and runbooks | cavetto-dev |
| GPUI Dev Host app paths/markers in tools/e2e | Cavetto Dev Host paths/markers |
| GPUI-branded APK/AAB/IPA names and CI artifacts | Cavetto-branded artifact names |
| GPUI-branded workflow job names, cache keys, summaries, and labels | Cavetto-branded names where they identify project-owned jobs/artifacts |

Inspect all workflow YAML, reusable workflow references, branch/path filters, CI job IDs, cache keys, upload/download artifact names, release packaging, scripts, and command examples. Do not rename a workflow or artifact merely because a step invokes the real GPUI backend; classify the identity it represents.

## 9. Documentation, schemas, and product catalog

### 9.1 Repository-wide identity documents

Update these first so the repo presents one consistent identity:

- README.md — current top-level heading still says “Hermes GPUI six-platform comparison”; make Cavetto the project identity while describing the Hermes/GPUI comparison as technical scope.
- AGENTS.md — title and agent guidance must use Cavetto and link to this naming standard.
- docs/README.md — title, document map, and UI Kit naming must use Cavetto and link to this standard.
- docs/EXECUTION_STATUS.md — replace the GPUI Runtime Lab project title and obsolete repository links; preserve historical run IDs and factual GPUI backend descriptions.

### 9.2 Architecture and DevTools documents

Retitle and rewrite project-owned concepts in:

- docs/AGENT_GUI_RUNTIME_ARCHITECTURE.md — target filename docs/DEVTOOLS_ARCHITECTURE.md
- docs/AGENT_GUI_RUNTIME_PLAN.md — target filename docs/DEVTOOLS_IMPLEMENTATION_PLAN.md
- docs/DEVELOPMENT_RUNTIME_DESIGN.md — target filename docs/DEV_RUNTIME_DESIGN.md
- docs/REMOTE_DEBUGGING_DESIGN.md
- docs/PERSISTENT_EVIDENCE_STORE_DESIGN.md
- docs/GUI_TESTING_DEBUGGING_ITERATION_PLAN.md
- docs/ITERATIVE_TESTING_AND_DEBUGGING.md
- docs/GUI_CONTRACT_SPEC.md
- docs/ARCHITECTURE_DECISION.md
- docs/FRAMEWORK_HOST_CONTRACT.md
- docs/APPLICATION_ECOSYSTEM_ARCHITECTURE.md
- docs/APPLICATION_TASK_EVENT_DESIGN.md
- docs/BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md
- docs/PLATFORM_NATIVE_API_DESIGN.md
- docs/NETWORK_GATEWAY_DESIGN.md
- docs/PLATFORM_CAPABILITY_INVENTORY.md
- docs/TV_PLATFORM_SUPPORT_PLAN.md

Use “Cavetto Runtime Program” for the in-process application host. Use “Cavetto DevTools” and “Cavetto Dev Runtime” for developer-facing execution, inspection, and control. A document may still say GPUI when describing the backend implementation or an upstream API.

### 9.3 UI Kit, product catalog, schemas, and generated docs

- docs/ui-kit/README.md: title and product language become Cavetto UI Kit.
- docs/ui-kit/NATIVE_PRIMITIVES.md and other UI Kit documents: replace project ownership language “GPUI UI Kit” with “Cavetto UI Kit”; retain GPUI only when identifying a native backend primitive/API.
- docs/product/domains/ui-kit.md and related domain descriptions: use Cavetto UI Kit.
- docs/product/domains/framework-runtime.md, scene-rendering.md, developer-interface.md, and platform-benchmark.md: update owner names and source paths.
- docs/product/catalog.json: update project/component names, descriptions, and every source_paths/test/evidence reference affected by renamed paths. Preserve DOM/FTR/CMP/CTR IDs.
- docs/product/features/FTR-SCN-002-gpui-framework-host-renderer.md: consider renaming the filename to FTR-SCN-002-cavetto-gpui-host-renderer.md; preserve the FTR-SCN-002 ID and update every catalog/link reference.
- schemas/docs/0.1/catalog.schema.json: replace the old gpui-runtime-lab schema identity with a Cavetto canonical schema URL; title becomes “Cavetto Documentation Catalog v0.1”; catalog discriminator becomes cavetto-docs-catalog/0.1 if the structure remains the same.
- tools/docs_catalog.py and tools/tests/test_docs_catalog.py: update expected schema IDs, titles, and discriminator values.
- docs/product/feature-catalog.md: regenerate; never edit the generated file by hand.

Keep the schema version at 0.1 if the schema structure is unchanged. Renaming the schema identity is not itself a structural schema-version change.

### 9.4 Benchmark history

Update project titles, repo links, workflow links, and tool names in benchmarks/README.md, benchmarks/results/README.md, benchmarks/results/PERFORMANCE_REPORT.md, and relevant acceptance/status docs. Preserve benchmark values, run IDs, dates, hardware descriptions, and truthful statements such as “GPUI Render callback” or “official Zed GPUI v1.30.2”. Do not rewrite a measured GPUI backend as a Cavetto implementation.

## 10. Names that must remain GPUI-branded

The following names identify genuine upstream code, backend APIs, vendor snapshots, or technical facts. Retain them unless the upstream project itself changes its name:

- Upstream Rust crates and modules such as gpui, gpui_platform, gpui_ios, gpui_web, gpui_wgpu, and gpui_util.
- Official Zed GPUI and its pinned version/reference (currently v1.30.2).
- The independent Android backend lineage gpui-mobile and gpui-pre 0.3.6.
- The vendored upstream snapshot platforms/mobile/vendor/gpui-pre-wgpu-0.3.6 and its upstream source/API names.
- Upstream source checkouts such as .zed-source, .ibex-source, and .gpui-mobile.
- Benchmark descriptions that actually measure or invoke GPUI.
- Technical documentation specifically evaluating, porting, or comparing GPUI itself, including docs/ANDROID_GPUI_PORTING.md where GPUI is the subject of the document.

The acronym GCP means GUI Contract Protocol in this repository; it is not a GPUI brand alias and must not be changed as part of this rename.

## 11. Repository search inventory

The initial inventory found 17 GPUI-branded/local Rust workspace crate directories, a GPUI-named TypeScript SDK, a GPUI-branded root npm package, two GPUI-named workflow files, Android and iOS developer/benchmark app identities, five GPUI-named Web wrapper files, and GPUI-branded docs/schema/catalog references.

The final implementation must search the complete repository, not only the paths listed above. Search and classify at least:

- Directory and file names, Cargo workspace members, package/lib/bin names, dependency keys, Rust module paths, build.rs, and lockfiles.
- CLI names, help text, commands, MCP server identity, public SDK names, JSON fields, protocol labels, environment variables, logs, diagnostics, temp paths, sockets, and process/window names.
- Android namespace/applicationId, Java/Kotlin package declarations, class names, manifest labels, Gradle tasks, iOS targets/schemes/bundle IDs/display names, and all E2E launchers.
- JS/TS package names, import/export paths, build entry points, browser globals, bridge callbacks, WASM wrapper exports, IndexedDB/local storage namespaces, and test fixtures.
- Workflow names, job/step IDs, artifact and cache names, matrix labels, script invocations, release outputs, and status badges/links.
- Markdown titles/body/links, schema IDs/titles/consts, product catalog fields, generated documentation, examples, and acceptance expectations.

Use repository-wide text search (for example, ripgrep with case-insensitive matching) for GPUI spellings and for old repository slugs. Every match must be explicitly classified as either a Cavetto-owned identity to rename or a legitimate upstream/backend reference to retain.

## 12. Execution order

Perform the rename as one coordinated Clean-Break workstream. Keep the mapping above as the source of truth.

1. Freeze the naming vocabulary and the final reverse-DNS app identifier root.
2. Rename Rust crate directories/packages/libraries/binaries; update the root workspace, all Cargo manifests/imports/features, build scripts, tests, examples, and lockfiles.
3. Rename CLI, MCP, SDK, public type names, environment variables, process/window/temp identities, and tool invocation examples.
4. Rename Android and iOS developer/benchmark app identities and all platform launch/E2E paths.
5. Rename Web wrapper files, owned JS globals/callbacks/WASM exports, npm package paths, and IndexedDB namespace.
6. Rename CI workflows, jobs, artifacts, cache keys, scripts, and release outputs.
7. Update docs, product catalog source paths, schema identities, tests, generated catalog, historical repo links, and root/project indexes.
8. Run the complete search inventory again; resolve every project-owned old identifier and document every retained upstream GPUI reference.

Do not treat the creation of this plan as completion of the rename. Track implementation and verification separately.

## 13. Acceptance criteria

The rename is complete only when all of the following are demonstrated:

- No Cavetto-owned crate, package, binary, module, SDK, CLI, MCP server, application, platform bundle, workflow, artifact, storage namespace, or public-facing identifier retains the old GPUI Runtime Lab / gpui-* identity.
- All 17 Rust workspace components use the agreed Cavetto names, and Cargo workspace metadata resolves with no stale local package paths or package selectors.
- Rust imports, package dependencies, tests, build scripts, and lockfiles are consistent.
- The CLI is invoked as cavetto-dev; MCP and SDK identities use Cavetto; project-owned environment variables and browser bridge names use the CAVETTO namespace.
- Android/iOS developer and benchmark apps use the Cavetto package/bundle namespace, display names, classes, and E2E expectations.
- Web wrapper paths, globals, bridge functions, generated outputs, and storage namespace use Cavetto names; true GPUI upstream symbols remain intact.
- CI workflow triggers, jobs, caches, artifacts, badges, and E2E scripts point to the renamed paths and identities.
- Product catalog and schema validation pass; generated feature catalog is regenerated; all Markdown links and source_paths resolve.
- A complete old-identifier search has been reviewed; remaining GPUI references are demonstrably upstream/backend/measurement references.
- Relevant verification passes: cargo metadata/check/test for the workspace; npm build and protocol/TypeScript tests; docs catalog checks; Android/iOS/Web E2E and cross-platform CI where the required runners are available.

A successful text replacement or passing unit test alone is not sufficient. The final report must distinguish renamed, build-verified, platform-verified, and still-unverified surfaces.
