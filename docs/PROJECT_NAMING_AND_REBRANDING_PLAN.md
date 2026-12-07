# Cavetto Project Naming and Clean-Break Rename Plan

**Status:** Executed clean-break baseline (PR #17, commit `3e74619`, plus residual `cavetto_hermes_shim` cleanup); kept as normative naming reference  
**Repository:** https://github.com/tims-SP/Cavetto  
**Inventory snapshot:** Pre-rename inventory baseline `840f97bb718b10805304e43f3742c18747ffde00` (executed in `3e74619`)

This document is the normative source for Cavetto-owned product names, package identifiers, runtime/tooling names, platform application identities, and naming rules. Historical pre-rename path tables below are retained as the rename audit map from `3e74619`.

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

Rename the directory, Cargo package name, Rust library/import name, binaries, workspace member, dependency references, tests, examples, and build invocations together. The target Cargo package names match the target directory names; Rust crate library identifiers use underscores as Cargo requires.

| Current path | Current Cargo package | Target path | Target Cargo package | Target Rust lib / binaries | Responsibility |
|---|---|---|---|---|---|
| crates/ui-mutation | gpui-ui-mutation | crates/cavetto-scene-mutation | cavetto-scene-mutation | lib cavetto_scene_mutation; bin verify-trace | Typed Scene mutation protocol and transactional mutation handling |
| crates/hermes-gpui-spike | gpui-hermes-live-spike | crates/cavetto-hermes-bridge | cavetto-hermes-bridge | lib cavetto_hermes_bridge; bin compile-hbc | Hermes native/bridge integration; remove the obsolete “spike” identity and retired `src/main.rs` spike runner (`click.js`, `dynamic_step.js`, `matched_step.js`) |
| crates/gpui-evidence-store | gpui-evidence-store | crates/cavetto-evidence-store | cavetto-evidence-store | lib cavetto_evidence_store | Persistent trace, event, observation, and test evidence |
| crates/gpui-capability-gateway | gpui-capability-gateway | crates/cavetto-capability-gateway | cavetto-capability-gateway | lib cavetto_capability_gateway | Capability registry, permission checks, and native/network gateway |
| crates/gpui-agent-runtime | gpui-agent-runtime | crates/cavetto-dev-runtime | cavetto-dev-runtime | lib cavetto_dev_runtime | DevTools runtime service and external control |
| crates/gpui-mcp-server | gpui-mcp-server | crates/cavetto-dev-mcp | cavetto-dev-mcp | lib cavetto_dev_mcp | MCP transport/server for DevTools |
| crates/gpui-test-sdk | gpui-test-sdk | crates/cavetto-test-sdk | cavetto-test-sdk | lib cavetto_test_sdk | Rust test/control SDK |
| crates/gpui-dev-cli | gpui-dev-cli | crates/cavetto-dev-cli | cavetto-dev-cli | lib cavetto_dev_cli; bin cavetto-dev | DevTools command-line interface |
| crates/gpui-framework-host | gpui-framework-host | crates/cavetto-gpui-host-renderer | cavetto-gpui-host-renderer | lib cavetto_gpui_host_renderer | Cavetto-owned framework host renderer implemented on the GPUI backend |
| crates/gpui-dev-app | gpui-dev-app | crates/cavetto-dev-host | cavetto-dev-host | lib cavetto_dev_host; bins cavetto-dev-host, cavetto-dev-host-ios, cavetto-web-bridge | Desktop/iOS/Web-bridge developer/testing host; not the user-facing Cavetto application |
| crates/gpui-web-host | gpui-web-host | crates/cavetto-gpui-web-host | cavetto-gpui-web-host | lib cavetto_gpui_web_host | Cavetto-owned web host/bridge integration for the GPUI backend |
| crates/gpui_android | gpui_android | crates/cavetto-gpui-android-backend | cavetto-gpui-android-backend | lib cavetto_gpui_android_backend | Cavetto-maintained Android backend integration (`tools/patch_zed_android.py` updates its build-time patch target without modifying upstream `.zed-source` repository history) |
| crates/gpui-android-dev-app | gpui-android-dev-app | crates/cavetto-dev-host-android | cavetto-dev-host-android | lib cavetto_dev_host_android (cdylib + rlib) | Android developer/testing host |
| crates/gpui-bench-core | gpui-bench-core | crates/cavetto-bench-core | cavetto-bench-core | lib cavetto_bench_core | Shared benchmark contracts and measurement core |
| crates/gpui-bench-app | gpui-bench-app | crates/cavetto-bench-runner | cavetto-bench-runner | bin cavetto-bench-runner | Desktop/common benchmark runner |
| crates/gpui-android-bench-app | gpui-android-bench-app | crates/cavetto-bench-android | cavetto-bench-android | lib cavetto_bench_android (cdylib + rlib) | Android benchmark runner |
| crates/gpui-web-bench | gpui-web-bench | crates/cavetto-bench-web | cavetto-bench-web | lib cavetto_bench_web (cdylib + rlib) | Web benchmark runner |

Additional Rust binary, file, C FFI, and symbol changes:

| Current symbol / file / identity | Target |
|---|---|
| AgentRuntimeCore | DevRuntimeCore |
| GpuiTestClient | CavettoTestClient |
| crates/gpui-dev-app/src/bin/gpui-ios-dev-app.rs (bin gpui-ios-dev-app) | crates/cavetto-dev-host/src/bin/cavetto-dev-host-ios.rs (bin cavetto-dev-host-ios) |
| crates/gpui-dev-app/src/bin/gpui-web-bridge.rs (bin gpui-web-bridge) | crates/cavetto-dev-host/src/bin/cavetto-web-bridge.rs (bin cavetto-web-bridge) |
| crates/gpui_android/src/gpui_android.rs | crates/cavetto-gpui-android-backend/src/lib.rs |
| crates/hermes-gpui-spike/src/hermes_shim.cc C FFI functions gpui_hermes_* | cavetto_hermes_* (cavetto_hermes_create, cavetto_hermes_destroy, cavetto_hermes_eval_hbc, cavetto_hermes_debugger_*, etc.) |
| Hermes eval source URLs \<gpui-hbc\> and \<gpui-js\> | \<cavetto-hbc\> and \<cavetto-js\> |
| Internal host/session/backend/thread names: "gpui-lab", "gpui-dev-host", "gpui-web-host", "gpui-host-clipboard", "gpui-evidence-writer", "gpui-bench-hermes", "gpui-bench-driver", "gpui-android-worker-*", "gpui-android-timer" | "cavetto", "cavetto-dev-host", "cavetto-web-host", "cavetto-host-clipboard", "cavetto-evidence-writer", "cavetto-bench-hermes", "cavetto-bench-driver", "cavetto-android-worker-*", "cavetto-android-timer" |

Note on non-default `[lib] name` attributes: `crates/gpui-android-dev-app` currently sets `[lib] name = "gpui_dev_android"` and `crates/gpui-android-bench-app` sets `[lib] name = "gpui_android_bench"`. Replace both with the canonical crate names `cavetto_dev_host_android` and `cavetto_bench_android`, and update the matching `android.app.lib_name` metadata in Android manifests and `cargo-ndk` build scripts together.

The Cargo workspace root, all nested Cargo manifests and nested `Cargo.lock` files (currently inside `gpui-agent-runtime`, `gpui-capability-gateway`, `gpui-evidence-store`, and `hermes-gpui-spike`), build scripts, target-specific manifests, Rust module imports, feature declarations, package selectors, tests, examples, and CI Cargo package arguments must be updated as one change set. Upstream checkouts (`.zed-source`, `.ibex-source`, `.gpui-mobile`) are never modified in git; only repository-owned patch scripts (`tools/patch_zed_android.py`, `tools/patch_zed_macos.py`, `tools/patch_zed_apple_present.py`) are maintained here.

## 5. CLI, MCP, DevTools, and public SDK identities

| Surface | Current identity found | Target identity |
|---|---|---|
| CLI executable | gpui-dev (and obsolete doc/catalog label gpui-lab) | cavetto-dev |
| CLI package | gpui-dev-cli | cavetto-dev-cli |
| CLI description/help | GPUI Agent GUI Runtime CLI | Cavetto DevTools CLI |
| MCP serverInfo.name | gpui-runtime-mcp | cavetto-dev-mcp |
| Rust test client | GpuiTestClient | CavettoTestClient |
| TypeScript SDK client | GpuiTestSdkClient | CavettoTestSdkClient |
| TypeScript SDK directory | packages/gpui-test-sdk | packages/cavetto-test-sdk |
| npm SDK package | No package.json yet | `@cavetto/test-sdk` (`packages/cavetto-test-sdk/package.json` wired via root `workspaces: ["packages/*"]`) |
| Root private npm workspace | hermes-gpui-six-platform | cavetto-workspace (with `"workspaces": ["packages/*"]`) |
| In-repo UI Kit workspace dir | packages/ui-kit (no package.json) | Keep as in-repo build module (or private `@cavetto/ui-kit` if a workspace manifest is added later) |
| Demo & Showcase app UI titles | "GPUI Settings & Capability Console (...)" and "GPUI UI Kit 66-Component WebGL2 Showcase" in apps/settings-* and apps/uikit-showcase | "Cavetto Settings & Capability Console (...)" and "Cavetto UI Kit 66-Component WebGL2 Showcase" |

The root npm package remains private and is a workspace/build identity, not a publishable public SDK. The public SDK, if published, uses the @cavetto namespace.

### 5.1 Environment variables, runtime markers, and process-facing names

Replace project-owned variables, stdout/logcat readiness markers, and temp/data prefixes directly; do not retain legacy fallbacks.

| Category | Current | Target |
|---|---|---|
| DevTools CLI/Runtime env | GPUI_RUNTIME_ENDPOINT, GPUI_RUNTIME_TOKEN | CAVETTO_DEV_RUNTIME_ENDPOINT, CAVETTO_DEV_RUNTIME_TOKEN |
| Embedded HBC build env | GPUI_DEV_*_HBC (SOLID, SVELTE, VUE, REACT, UIKIT) | CAVETTO_DEV_*_HBC |
| iOS launcher/app env | GPUI_FRAMEWORK, GPUI_LISTEN, GPUI_TLS, GPUI_DATA_DIR (plus SIMCTL_CHILD_GPUI_*) | CAVETTO_FRAMEWORK, CAVETTO_LISTEN, CAVETTO_TLS, CAVETTO_DATA_DIR (plus SIMCTL_CHILD_CAVETTO_*) |
| Benchmark env | GPUI_BENCH_HBC, GPUI_BENCH_HOLD_MS (plus SIMCTL_CHILD_GPUI_BENCH_HOLD_MS) | CAVETTO_BENCH_HBC, CAVETTO_BENCH_HOLD_MS (plus SIMCTL_CHILD_CAVETTO_BENCH_HOLD_MS) |
| Web build-time env | GPUI_GIT_COMMIT_SHA, GPUI_HERMES_ENGINE_DIGEST, GPUI_RUNNER_TYPE | CAVETTO_GIT_COMMIT_SHA, CAVETTO_HERMES_ENGINE_DIGEST, CAVETTO_RUNNER_TYPE |
| CI helper env / AVDs | GPUI_ANDROID_PYTHON, gpui-android-user, gpui-xplat-avd, gpui-perf-avd | CAVETTO_ANDROID_PYTHON, cavetto-android-user, cavetto-xplat-avd, cavetto-perf-avd |
| Dev host readiness markers | GPUI_DEV_APP_READY:, GPUI_WEB_BRIDGE_READY:, GPUI_ANDROID_DEV_WINDOW_OPENED | CAVETTO_DEV_HOST_READY:, CAVETTO_WEB_BRIDGE_READY:, CAVETTO_ANDROID_DEV_WINDOW_OPENED |
| Benchmark & suite markers | GPUI_PERF_RESULT:, GPUI_PERF_CHUNK:, GPUI_PERF_DONE:, GPUI_PERF_READY_*, GPUI_SCENE_OK:, GPUI_FATAL: | CAVETTO_PERF_RESULT:, CAVETTO_PERF_CHUNK:, CAVETTO_PERF_DONE:, CAVETTO_PERF_READY_*, CAVETTO_SCENE_OK:, CAVETTO_FATAL: |
| Tooling verification markers | GPUI_MUTATION_PROTOCOL_OK, GPUI_WEB_CANVAS_TEXT_ROWS_VERIFIED:, GPUI_WEB_REALTIME_WASM_REPLAY_* | CAVETTO_MUTATION_PROTOCOL_OK, CAVETTO_WEB_CANVAS_TEXT_ROWS_VERIFIED:, CAVETTO_WEB_REALTIME_WASM_REPLAY_* |
| Process, window, temp, and data-dir prefixes | gpui-dev-app, gpui-dev-host, gpui-dev-ios-*, gpui-web-bridge-*, gpui-sdk-e2e-*, gpui-xvfb-*, gpui-web-wasm-*, gpui-web-bench-*, gpui-xplat-e2e-*, gpui-perf-gh-*, gpui-gh-baseline-*, gpui-macos-capture-*, gpui-hermes-test-* | cavetto-dev-host, cavetto-dev-host-ios-*, cavetto-web-bridge-*, cavetto-sdk-e2e-*, cavetto-xvfb-*, cavetto-web-wasm-*, cavetto-web-bench-*, cavetto-xplat-e2e-*, cavetto-perf-gh-*, cavetto-gh-baseline-*, cavetto-macos-capture-*, cavetto-hermes-test-* |

Keep genuine backend/upstream probe flags and markers (`GPUI_ANDROID_FORCE_GLES`, `GPUI_MACOS_DISABLE_METAL_DISPLAY_LINK`, `GPUI_APPLE_PROBE_PRESENT`, `GPUI_APPLE_PRESENT_PROBE:`, `GPUI_ANDROID_PATCH_OK`, `GPUI_MACOS_PATCH_OK`, `GPUI_APPLE_PRESENT_PATCH_OK`) classified under Section 10 because they toggle or instrument upstream GPUI platform/renderer behavior.

Apply the same policy to log prefixes, diagnostics, panic messages, temp directories, named pipes/sockets, local endpoints, command examples, and test fixtures.

## 6. Platform application identities

### 6.1 Android

The repository currently has two Cavetto-owned Android apps under `platforms/mobile/`:

| App | Current identity | Target identity |
|---|---|---|
| Developer host | directory `android-dev-app`; Gradle rootProject `gpui-android-dev-app`; namespace/applicationId `dev.gpui.devapp`; label `GPUI Dev App`; activity `GpuiDevActivity`; `android.app.lib_name` `gpui_dev_android` | directory `cavetto-dev-host`; Gradle rootProject `cavetto-dev-host-android`; namespace/applicationId `app.cavetto.devhost`; label `Cavetto Dev Host`; activity `CavettoDevActivity`; `android.app.lib_name` `cavetto_dev_host_android` |
| Benchmark app | directory `android-bench-app`; Gradle rootProject `gpui-android-bench-app`; namespace/applicationId `dev.gpui.bench` (and per-framework flavors `dev.gpui.bench.{fw}`); activity `GpuiBenchActivity`; `GPUI Bench {Framework}` labels; `android.app.lib_name` `gpui_android_bench`; logcat tag `gpui-bench-android` | directory `cavetto-bench`; Gradle rootProject `cavetto-bench-android`; namespace/applicationId `app.cavetto.bench` (and per-framework flavors `app.cavetto.bench.{fw}`); activity `CavettoBenchActivity`; `Cavetto Bench {Framework}` labels; `android.app.lib_name` `cavetto_bench_android`; logcat tag `cavetto-bench-android` |

The locked reverse-DNS application-ID root is `app.cavetto.*`. Apply it consistently across Android, iOS, manifests, Gradle, Java/Kotlin package paths, launch scripts, E2E tests, artifacts, and documentation. No `dev.gpui.*` identity should remain for a Cavetto-owned application.

### 6.2 iOS

Use the same locked Cavetto reverse-DNS namespace (`app.cavetto.*`) and apply an explicit clean-break mapping for both iOS binaries and Simulator app bundles:

| Surface | Current identity | Target identity |
|---|---|---|
| Developer host binary / source | `crates/gpui-dev-app/src/bin/gpui-ios-dev-app.rs` (bin `gpui-ios-dev-app`) | `crates/cavetto-dev-host/src/bin/cavetto-dev-host-ios.rs` (bin `cavetto-dev-host-ios`) |
| Developer host bundle | `CFBundleExecutable` `gpui_ios_dev_app`, `GpuiIosDevApp`, display name `GPUI Dev`, bundle ID `dev.gpui.ios-dev-app` | `CFBundleExecutable` `cavetto_dev_host_ios`, display name `Cavetto Dev Host`, bundle ID `app.cavetto.devhost` |
| Benchmark bundle (per framework) | `CFBundleExecutable` `gpui_bench_{fw}`, bundle ID `dev.gpui.bench.{fw}`, display name `GPUI Bench {Framework}` | `CFBundleExecutable` `cavetto_bench_{fw}`, bundle ID `app.cavetto.bench.{fw}`, display name `Cavetto Bench {Framework}` |

Update all `tools/e2e/run-ios-e2e.py`, `tools/bench/run-ios-bench.py`, scheme/target names, artifact names, and test expectations together. Keep genuine upstream GPUI iOS APIs and module names (`gpui_ios`, `gpui_platform`) unchanged.

## 7. Web host, JavaScript runtime bridge, and WASM exports

These active files, browser globals, JSI host functions, synthetic event types, and WASM wrapper exports are Cavetto-owned wrapper/bridge surfaces and must be renamed across `platforms/web/`, `shared/`, `apps/`, `benchmarks/shared/`, `crates/cavetto-hermes-bridge`, `crates/cavetto-gpui-web-host`, `crates/cavetto-bench-web`, `tests/`, and `tools/`:

| Category | Current | Target |
|---|---|---|
| Active web host files | platforms/web/gpui-web-runtime.html, gpui-web-runtime.js | platforms/web/cavetto-web-runtime.html, cavetto-web-runtime.js |
| Active web verification scripts | platforms/web/verify-gpui-canvas.py, verify-gpui-live.py | platforms/web/verify-cavetto-canvas.py, verify-cavetto-live.py |
| Web host hooks & fetch | window.__GPUI_RUNTIME_HOOKS__, gpuiWebFetch | window.__CAVETTO_RUNTIME_HOOKS__, cavettoWebFetch |
| Web host pending buffers & flags | window.__GPUI_PENDING_BATCHES__, window.__GPUI_PENDING_INSPECTOR__, globalThis.__GPUI_USE_BINARY__ | window.__CAVETTO_PENDING_BATCHES__, window.__CAVETTO_PENDING_INSPECTOR__, globalThis.__CAVETTO_USE_BINARY__ |
| JSI / Web bridge core functions | gpuiEmit, gpuiEmitBinary, __gpuiInspectorPublish, __gpuiCapabilityCall, __gpuiDispatchEvent, __gpuiTick, __gpuiDrive, __gpuiAppDrive | cavettoEmit, cavettoEmitBinary, __cavettoInspectorPublish, __cavettoCapabilityCall, __cavettoDispatchEvent, __cavettoTick, __cavettoDrive, __cavettoAppDrive |
| Workload, benchmark & framework helpers | __gpuiInteractiveClick, __gpuiInteractiveDynamic, __gpuiMatchedInit, __gpuiMatchedStep, __gpuiBenchStep, __gpuiBenchImpl, __gpuiExpectedClicks, __gpuiFaultMode, __gpuiReactFlushSync, __gpuiMeta | __cavettoInteractiveClick, __cavettoInteractiveDynamic, __cavettoMatchedInit, __cavettoMatchedStep, __cavettoBenchStep, __cavettoBenchImpl, __cavettoExpectedClicks, __cavettoFaultMode, __cavettoReactFlushSync, __cavettoMeta |
| Synthetic workload event names | __gpui_matched_init, __gpui_matched_step, __gpui_bench_step | __cavetto_matched_init, __cavetto_matched_step, __cavetto_bench_step |
| Web host callbacks & WASM exports | __gpuiWebHostOnEvents, __gpuiWebHostOnFrame, gpui_web_start, gpui_web_commit_batch, gpui_web_reset_scene, gpui_web_snapshot | __cavettoWebHostOnEvents, __cavettoWebHostOnFrame, cavetto_web_start, cavetto_web_commit_batch, cavetto_web_reset_scene, cavetto_web_snapshot |
| Web bench callbacks & WASM exports | __gpuiWebBenchOnEvents, __gpuiWebBenchOnFrame, gpui_web_bench_start, gpui_web_bench_commit_batch, gpui_web_bench_memory_kib | __cavettoWebBenchOnEvents, __cavettoWebBenchOnFrame, cavetto_web_bench_start, cavetto_web_bench_commit_batch, cavetto_web_bench_memory_kib |
| Generated WASM package imports | /pkg/gpui_web_host.js, ./gpui_web_bench.js, gpui_web_bench_bg.wasm | /pkg/cavetto_gpui_web_host.js, ./cavetto_bench_web.js, cavetto_bench_web_bg.wasm |
| IndexedDB namespace | gpui_runtime_db5 | cavetto_runtime_db |

Rename only Cavetto-owned wrapper exports and globals. Do not rename upstream GPUI WebAssembly exports, crates (`gpui_web`), imports, or APIs. The IndexedDB name change is a clean development reset; do not implement a migration from `gpui_runtime_db5`.

## 8. CI, scripts, artifacts, and retired R01–R11 cleanup

### 8.1 Active CI, scripts, and artifacts

| Current path / identity | Target |
|---|---|
| .github/workflows/gpui-cross-platform-runtime.yml | .github/workflows/cavetto-cross-platform-runtime.yml |
| .github/workflows/gpui-performance-suite.yml | .github/workflows/cavetto-performance-suite.yml |
| .github/workflows/ssh-debug.yml Cargo/crate references (`crates/hermes-gpui-spike`, `gpui-dev-cli`, `gpui-dev-app`) | `crates/cavetto-hermes-bridge`, `cavetto-dev-cli`, `cavetto-dev-host` |
| tools/build.mjs input/output paths for packages/gpui-test-sdk | packages/cavetto-test-sdk |
| Report headers in tools/collect_perf_baseline.py, collect_standard_baseline.py (`# GPUI Runtime Lab — ...`) | `# Cavetto — ...` |
| Cargo package selectors gpui-* | Cargo package selectors cavetto-* |
| gpui-dev CLI invocations in tools/e2e and runbooks | cavetto-dev |
| GPUI Dev Host app paths/markers in tools/e2e | Cavetto Dev Host paths/markers |
| GPUI-branded APK/AAB/IPA/artifact names (`gpui-dev-app-*.apk`, `gpui-bench-*.apk`, `gpui-standard-suite-*`, `gpui-perf-suite-*`, `gpui-interactive-packages-*`, `gpui-standard-acceptance-report`, `gpui-perf-baseline-report`) | Cavetto-branded artifact names (`cavetto-dev-host-*.apk`, `cavetto-bench-*.apk`, `cavetto-standard-suite-*`, `cavetto-perf-suite-*`, `cavetto-interactive-packages-*`, `cavetto-standard-acceptance-report`, `cavetto-perf-baseline-report`) |
| GPUI-branded workflow job names, cache keys (`gpui-xplat-*`, `gpui-perf-*`), runner venvs, summaries, and labels | Cavetto-branded names where they identify project-owned jobs/artifacts |

### 8.2 Retired R01–R11 `BenchView` and spike cleanup (Clean Break)

Keep only the active Cavetto runtime (`cavetto-hermes-bridge` library + `compile-hbc`, `cavetto-dev-host`, `cavetto-bench-*`, `collect_standard_baseline.py`, `collect_perf_baseline.py`) and the archived JSON/markdown historical evidence under `benchmarks/results/`. Remove the retired R01–R11 transition pipeline and obsolete spike entrypoints from the active source tree, `catalog.json`, and test suite instead of renaming dead code:

- `platforms/native/bench_view.rs`
- `platforms/mobile/live_hermes.rs`, `platforms/mobile/ios_official_live.rs`, and `platforms/mobile/prepare_live_hermes.py`
- `platforms/web/gpui-web-scene.html`, `platforms/web/gpui-web-scene.rs`, `platforms/web/gpui-web-live-driver.js`, and `platforms/web/host-polyfill.js`
- `crates/hermes-gpui-spike/src/main.rs`, `click.js`, `dynamic_step.js`, and `matched_step.js`
- `tools/collect-six-platform.py`, `tools/extract-gpui-replay.py`, `tools/extract-gpui-web.py`, and their corresponding unit tests (`test_collect_six_platform.py`, `test_extract_gpui_replay.py`, `test_extract_gpui_web.py`)
- Retired R01–R11 checks in `tools/collect_matrix.py`, `tools/verify_package.py`, and `tools/tests/test_verify_and_collect_matrix.py` (keep only active verifier tests such as `test_patch_zed_*`, `extract_apple_present.py`, and active matrix/baseline tests; update `AGENTS.md` and `docs/product/catalog.json` `FTR-PLT-*` accordingly)

Inspect all remaining workflow YAML, reusable workflow references, branch/path filters, CI job IDs, cache keys, upload/download artifact names, release packaging, scripts, and command examples. Do not rename a workflow or artifact merely because a step invokes the real GPUI backend; classify the identity it represents.

## 9. Documentation, schemas, and product catalog

### 9.1 Repository-wide identity documents

Update these first so the repo presents one consistent identity:

- README.md — current top-level heading still says “Hermes GPUI six-platform comparison”; make Cavetto the project identity while describing the Hermes/GPUI comparison as technical scope, and update workflow/crate/schema/doc links.
- AGENTS.md — title and agent guidance must use Cavetto, update renamed crate/doc paths (`crates/cavetto-scene-mutation`, `crates/cavetto-gpui-host-renderer`, `crates/cavetto-dev-runtime`, `docs/DEVTOOLS_ARCHITECTURE.md`, etc.), update the retired `BenchView` guardrail note to reflect its removal, and link to this naming standard.
- docs/README.md — title, document map, and UI Kit naming must use Cavetto and link to this standard.
- docs/EXECUTION_STATUS.md — replace the GPUI Runtime Lab project title and obsolete repository links; preserve historical run IDs and factual GPUI backend descriptions.
- docs/brand/brand-usage.md — update Section 2 (“Their final product names and sub-brand architecture have not been established here”) to align with the canonical product/subsystem vocabulary in Section 2 of this standard (`Cavetto`, `Cavetto Runtime`, `Cavetto DevTools`, `Cavetto Dev Host`, `Cavetto Bench`).

### 9.2 Architecture, DevTools, and diagnostic documents

Retitle and rewrite project-owned concepts in:

- docs/AGENT_GUI_RUNTIME_ARCHITECTURE.md — target filename docs/DEVTOOLS_ARCHITECTURE.md
- docs/AGENT_GUI_RUNTIME_PLAN.md — target filename docs/DEVTOOLS_IMPLEMENTATION_PLAN.md
- docs/DEVELOPMENT_RUNTIME_DESIGN.md — target filename docs/DEV_RUNTIME_DESIGN.md (also remove the obsolete frozen-0.1 compatibility rule in favor of Clean-Break `schemas/dev-runtime/0.2/operation-result.schema.json`)
- docs/REMOTE_DEBUGGING_DESIGN.md
- docs/PERSISTENT_EVIDENCE_STORE_DESIGN.md
- docs/RUNTIME_EVIDENCE_EVENT_CATALOG.md
- docs/GUI_TESTING_DEBUGGING_ITERATION_PLAN.md
- docs/ITERATIVE_TESTING_AND_DEBUGGING.md
- docs/GUI_CONTRACT_SPEC.md
- docs/ARCHITECTURE_DECISION.md
- docs/FRAMEWORK_HOST_CONTRACT.md
- docs/RENDERING_CAPABILITY_ROADMAP.md
- docs/APPLICATION_ECOSYSTEM_ARCHITECTURE.md
- docs/APPLICATION_TASK_EVENT_DESIGN.md
- docs/BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md
- docs/PLATFORM_NATIVE_API_DESIGN.md
- docs/NETWORK_GATEWAY_DESIGN.md
- docs/PLATFORM_CAPABILITY_INVENTORY.md
- docs/TV_PLATFORM_SUPPORT_PLAN.md
- docs/FRAMEWORK_COMPARISON_ANALYSIS.md (update obsolete `tims-SP/gpui-runtime-lab` run link and project framing; keep empirical facts)
- docs/T4_GPU_PRESENT_VALIDATION.md (update obsolete `tims-SP/gpui-runtime-lab` run links; keep Metal/GPU validation facts)

Use “Cavetto Runtime Program” for the in-process application host. Use “Cavetto DevTools” and “Cavetto Dev Runtime” for developer-facing execution, inspection, and control. When renaming `AGENT_GUI_RUNTIME_ARCHITECTURE.md`, `AGENT_GUI_RUNTIME_PLAN.md`, and `DEVELOPMENT_RUNTIME_DESIGN.md`, update every Markdown link across `AGENTS.md`, `README.md`, `docs/`, `docs/product/catalog.json`, `docs/product/domains/`, and `docs/archive/` in the same change set.

For `docs/archive/` (`AGENT_DEVELOPMENT_INTERFACE.md`, `PLATFORM_TEST_RUNTIME_SPEC.md`, `JS_TS_UI_TESTING_SPEC.md`), keep historical architecture context intact, fix any broken relative links caused by renamed active docs, and add a brief note if needed that `GPUI Runtime Lab` was the pre-Cavetto name.

### 9.3 Design System, UI Kit, product catalog, schemas, and generated docs

- **Design System**: `docs/design-system/README.md` (and `PHILOSOPHY.md` where applicable) must replace all `GPUI UI Kit` references with `Cavetto UI Kit`.
- **UI Kit docs**: `docs/ui-kit/README.md`, `ADAPTATION_CONTRACT.md`, `COMPONENT_CATALOG.md`, `IMPLEMENTATION_PLAN.md`, `NATIVE_PRIMITIVES.md`, and `UPSTREAM_BASELINE.md` must replace project-ownership terms (`GPUI UI Kit`, `the GPUI project`, `the GPUI application`) with `Cavetto UI Kit` / `Cavetto`; retain GPUI only when identifying a native backend primitive/API.
- **Product domains & features**: update all `docs/product/domains/*.md` (including `ui-kit.md`, `application-ecosystem.md`, `developer-interface.md`, `development-runtime.md`, `observability-evidence.md`, `platform-capabilities.md`, `test-control.md`, `input-events.md`, `framework-runtime.md`, `scene-rendering.md`, and `platform-benchmark.md`) and `docs/product/features/FTR-*.md` (update `GPUI UI Kit & Components` domain links, `gpui-lab` CLI references, and renamed crate/doc paths).
- **Product catalog**: `docs/product/catalog.json` — update project/component names (`gpui-lab CLI` -> `cavetto-dev CLI`, `GPUI UI Kit` -> `Cavetto UI Kit`, `gpui-agent-runtime` -> `cavetto-dev-runtime`, etc.), descriptions, `contracts`, and every `source_paths` / `verified_by` / `evidence` reference affected by renamed paths and retired R01–R11 removals. Preserve `DOM-*`, `FTR-*`, `CMP-*`, and `CTR-*` IDs (remove obsolete `CTR-AGENT-OP-0.1` alongside `schemas/agent/0.1`).
- **Feature spec file**: rename `docs/product/features/FTR-SCN-002-gpui-framework-host-renderer.md` to `docs/product/features/FTR-SCN-002-cavetto-gpui-host-renderer.md`; preserve `FTR-SCN-002` and update every catalog/link reference.
- **All JSON Schemas (`schemas/`)**: standardize every `$id` to `https://tims-sp.github.io/Cavetto/schemas/...` and update `title` across all active schema files:
  - `schemas/docs/0.1/catalog.schema.json`: `$id` becomes `https://tims-sp.github.io/Cavetto/schemas/docs/0.1/catalog.schema.json`; title becomes `Cavetto Documentation Catalog v0.1`; catalog discriminator becomes `cavetto-docs-catalog/0.1`.
  - Clean-Break migration of `schemas/agent/`: move `schemas/agent/0.2/operation-result.schema.json` to `schemas/dev-runtime/0.2/operation-result.schema.json` (updating `$id` to `https://tims-sp.github.io/Cavetto/schemas/dev-runtime/0.2/operation-result.schema.json` and `title` to `Cavetto Dev Runtime Operation Result`), delete the obsolete `0.1` schema and `schemas/agent/` directory, and update `operations.rs`, `catalog.json`, `developer-interface.md`, and `DEV_RUNTIME_DESIGN.md`.
  - `schemas/dev-runtime/0.1/evidence-status.schema.json` and `scenario-result.schema.json`: update `$id` to `https://tims-sp.github.io/Cavetto/schemas/dev-runtime/0.1/...` and titles to `Cavetto Dev Runtime ...`.
  - `schemas/evidence/0.1/event.schema.json`, `log.schema.json`, `observation.schema.json`, `record.schema.json`, and `span.schema.json`: update `$id` to `https://tims-sp.github.io/Cavetto/schemas/evidence/0.1/...` and titles to `Cavetto Runtime Evidence ...`.
  - `schemas/gcp/0.1/element.schema.json`, `event.schema.json`, and `snapshot.schema.json`: update `$id` to `https://tims-sp.github.io/Cavetto/schemas/gcp/0.1/...`.
- **Generated catalog & tooling**: update `tools/docs_catalog.py` and `tools/tests/test_docs_catalog.py` for the `cavetto-docs-catalog/0.1` discriminator and `"# Cavetto — Feature Catalog"` heading, then regenerate `docs/product/feature-catalog.md` (never edit it by hand).
- **JSON report `"schema"` discriminators**: update all active workflow generators, collectors, specs, and tests (`tests/ts/run-runtime-suite.ts`, `tests/ts/run-contract-and-parity.ts`, `crates/cavetto-bench-core`, `platforms/web/bench-index.html`, `tools/matrix_spec.json`, `tools/collect_standard_baseline.py`, `tools/collect_perf_baseline.py`, `tools/tests/test_collect_*.py`) to `cavetto-*` (`cavetto-standard-suite/v1`, `cavetto-standard-baseline/v1`, `cavetto-ts-contract-parity/v1`, `cavetto-perf-package/v1`, `cavetto-perf-baseline/v1`, `cavetto-runtime-matrix-spec/v1`). Preserve already-archived snapshots under `benchmarks/results/*.json` (`latest.json`, `hermes-rust-apply.json`, `live-hermes.json`, and the pre-rename `standard-baseline.json` / `perf-baseline.json`) as historical evidence until refreshed by post-rename Cavetto CI runs.

Keep the schema version at 0.1 (or 0.2 for `operation-result.schema.json`) if the schema structure is unchanged. Renaming the schema identity is not itself a structural schema-version change.

### 9.4 Benchmark history

Update project titles, repo links, workflow links, and tool names in `benchmarks/README.md`, `benchmarks/results/README.md`, `benchmarks/results/PERFORMANCE_REPORT.md`, and relevant acceptance/status docs. Preserve benchmark values, run IDs, dates, hardware descriptions, archived JSON snapshots (`benchmarks/results/latest.json`, `hermes-rust-apply.json`, `live-hermes.json`, and pre-rename `standard-baseline.json` / `perf-baseline.json` until post-rename CI runs refresh them), and truthful statements such as “GPUI Render callback” or “official Zed GPUI v1.30.2”. Do not rewrite a measured GPUI backend as a Cavetto implementation.

## 10. Names that must remain GPUI-branded

The following names identify genuine upstream code, backend APIs, vendor snapshots, or technical facts. Retain them unless the upstream project itself changes its name:

- Upstream Rust crates and modules such as `gpui`, `gpui_platform`, `gpui_ios`, `gpui_web`, `gpui_wgpu`, `gpui_macos`, `gpui_linux`, `gpui_windows`, `gpui_apple`, and `gpui_util`.
- Official Zed GPUI and its pinned version/reference (currently `v1.30.2`), including backend identifiers such as `zed-v1.30.2-gpui_*`, `official-zed-gpui_ios-v1.30.2`, and `official-zed-v1.30.2-gpui_android`.
- The independent Android backend lineage `gpui-mobile` and `gpui-pre 0.3.6`.
- The vendored upstream snapshot `platforms/mobile/vendor/gpui-pre-wgpu-0.3.6` and its upstream source/API names.
- Upstream source checkouts such as `.zed-source`, `.ibex-source`, and `.gpui-mobile` (never modified in git).
- Upstream GPUI patch/probe toggles and telemetry specifically instrumenting GPUI internals: `GPUI_ANDROID_FORCE_GLES`, `GPUI_MACOS_DISABLE_METAL_DISPLAY_LINK`, `GPUI_APPLE_PROBE_PRESENT`, `GPUI_APPLE_PRESENT_PROBE:`, `GPUI_ANDROID_PATCH_OK`, `GPUI_MACOS_PATCH_OK`, and `GPUI_APPLE_PRESENT_PATCH_OK`.
- GPUI host input evidence event/channel terms where they specifically denote the GPUI backend dispatch boundary (`gpui.input.dispatched` in `schemas/evidence/0.1/record.schema.json` and `gpui_ui` in `RUNTIME_EVIDENCE_EVENT_CATALOG.md`).
- Benchmark descriptions that actually measure or invoke GPUI.
- Technical documentation specifically evaluating, porting, or comparing GPUI itself, including `docs/ANDROID_GPUI_PORTING.md` and `docs/R07_MACOS_LATENCY_ROOT_CAUSE.md` where GPUI is the subject of the document.
- Historical GitHub Actions run IDs and archived JSON snapshots (update `tims-SP/gpui-runtime-lab` URLs to `tims-SP/Cavetto` only after confirming link resolution, or explicitly document historical repo URLs as archived evidence).

The acronym GCP means GUI Contract Protocol in this repository; it is not a GPUI brand alias and must not be changed as part of this rename.

## 11. Repository search inventory

The initial inventory found 17 GPUI-branded/local Rust workspace crate directories (including `crates/gpui-hermes-live-spike`, `crates/gpui-dev-app` binaries, and custom Android `[lib]` names), a GPUI-named TypeScript SDK, a GPUI-branded root npm package, two GPUI-named workflow files plus `ssh-debug.yml` references, Android and iOS developer/benchmark app identities, Web wrapper/bench files plus global JS/JSI/WASM bridge contracts, 13 schema files, retired R01–R11 spike/BenchView artifacts, and GPUI-branded docs/catalog/collector references.

The final implementation must search the complete repository, not only the paths listed above. Search and classify at least:

- Directory and file names, Cargo workspace members, package/lib/bin names, C FFI symbols, dependency keys, Rust module paths, `build.rs`, and root/nested lockfiles.
- CLI names, help text, commands, MCP server identity, public SDK names, JSON fields, `"schema"` discriminators, protocol labels, environment variables, stdout/logcat markers, logs, diagnostics, temp paths, sockets, and process/window/thread names.
- Android namespace/applicationId, `settings.gradle.kts`, `android.app.lib_name`, Java/Kotlin package declarations, class names, manifest labels, Gradle tasks, iOS targets/executables/schemes/bundle IDs/display names, and all E2E/bench launchers.
- JS/TS package names, import/export paths, build entry points, browser/JSI globals, synthetic event types, bridge callbacks, WASM wrapper exports, IndexedDB/local storage namespaces, demo app UI titles, and test fixtures.
- Workflow names, job/step IDs, artifact and cache names, AVD names, matrix labels, script filenames/invocations, release outputs, and status badges/links.
- Markdown titles/body/links, all active schema `$id`/titles/consts, product catalog fields, generated documentation, examples, and acceptance expectations.

Use repository-wide text search (for example, `git grep -i` or ripgrep with case-insensitive matching) for GPUI spellings (`gpui`, `dev.gpui`, `gpui-lab`, `gpui-runtime-lab`, `rust-gpui-demo`, `agent-runtime`, `AgentRuntime`). Every match must be explicitly classified as either a Cavetto-owned identity to rename, a retired R01–R11 file to remove, or a legitimate upstream/backend reference to retain.

## 12. Execution order

Perform the rename as one coordinated Clean-Break workstream. Keep the mapping above as the source of truth.

1. Remove retired R01–R11 `BenchView` / spike transition files (`bench_view.rs`, `live_hermes.rs`, `prepare_live_hermes.py`, `gpui-web-scene.*`, `collect-six-platform.py`, `extract-gpui-*.py`, `hermes-gpui-spike/src/main.rs`) while keeping archived `benchmarks/results/*.json` intact.
2. Rename Rust crate directories/packages/libraries/binaries/FFI symbols (`DevRuntimeCore`, `cavetto_hermes_*`, etc.); update the root workspace, all Cargo manifests/imports/features, build scripts, `tools/patch_zed_android.py`, tests, and lockfiles.
3. Rename CLI, MCP, SDK, public type names, environment variables, stdout/logcat markers, process/window/temp identities, and tool invocation examples; wire `packages/cavetto-test-sdk/package.json` (`@cavetto/test-sdk`) into root `package.json` workspaces.
4. Rename Android and iOS developer/benchmark app identities (`app.cavetto.*`) and all platform launch/E2E paths.
5. Rename active Web wrapper/bench files, owned JSI/JS globals/callbacks/WASM exports, synthetic event names, demo UI titles, and IndexedDB namespace.
6. Rename CI workflows, jobs, artifacts, cache keys, active collector scripts/schema discriminators (`cavetto-*`), and release outputs.
7. Update docs, brand-usage/design-system/UI Kit docs, `FTR-SCN-002-cavetto-gpui-host-renderer.md`, product catalog source paths, migrate `schemas/agent/0.2` to `schemas/dev-runtime/0.2` (deleting `0.1` and `schemas/agent/`), standardize all schema `$id` URLs to `https://tims-sp.github.io/Cavetto/schemas/...`, regenerate `feature-catalog.md`, and update root/project indexes.
8. Run the complete search inventory again; resolve every project-owned old identifier and document every retained upstream GPUI reference.

Do not treat the creation of this plan as completion of the rename. Track implementation and verification separately.

## 13. Acceptance criteria

The rename is complete only when all of the following are demonstrated:

- No Cavetto-owned crate, package, binary, FFI symbol, module, SDK, CLI, MCP server, application, platform bundle, workflow, artifact, storage namespace, or public-facing identifier retains the old GPUI Runtime Lab / `gpui-*` / `gpui-lab` / `dev.gpui.*` identity.
- Retired R01–R11 transition scripts/spike entrypoints are removed; archived `benchmarks/results/*.json` snapshots remain intact as historical evidence.
- All 17 Rust workspace components (and all binaries under `cavetto-dev-host`) use the agreed Cavetto names, `DevRuntimeCore` is used consistently, upstream checkouts (`.zed-source`, `.ibex-source`, `.gpui-mobile`) remain untouched in git, and Cargo workspace metadata resolves cleanly.
- Rust imports, `[lib]` names, C FFI symbols, package dependencies, tests, build scripts, and root/nested lockfiles are consistent.
- The CLI is invoked as `cavetto-dev`; `@cavetto/test-sdk` is wired via root `package.json` workspaces; project-owned environment variables, stdout/logcat markers, and browser/JSI bridge names use the `CAVETTO` / `cavetto` namespace.
- Android/iOS developer and benchmark apps use the locked `app.cavetto.*` namespace, display names, `android.app.lib_name`, classes, executables, and E2E/bench expectations.
- Active Web wrapper/bench paths, JSI/JS globals, bridge functions, generated WASM outputs, and storage namespace use Cavetto names; true GPUI upstream symbols remain intact.
- CI workflow triggers, jobs, caches, artifacts, `ssh-debug.yml`, badges, active collector scripts, and `cavetto-*` JSON report discriminators point to the renamed paths and identities.
- All active schemas (with `schemas/agent/` removed and `0.2` migrated to `schemas/dev-runtime/0.2/` under `https://tims-sp.github.io/Cavetto/schemas/...`), product catalog, and link validation pass; generated feature catalog is regenerated; all Markdown links and `source_paths` resolve.
- A complete old-identifier search has been reviewed; remaining GPUI references are demonstrably upstream/backend/measurement references.
- Relevant verification passes: `cargo metadata`/`check`/`test` for the workspace; `npm` build and protocol/TypeScript tests; `docs_catalog.py --check` and Python unit tests; Android/iOS/Web E2E and cross-platform CI where the required runners are available.

A successful text replacement or passing unit test alone is not sufficient. The final report must distinguish renamed, removed, build-verified, platform-verified, and still-unverified surfaces.
