# Cavetto — GPUI applications, runtime and DevTools

Cavetto hosts applications in GPUI. [AGENTS.md](AGENTS.md) explains the engineering workflow. [The product catalog](docs/product/catalog.json) records decisions, implementation and verification separately. See the [unified architecture overview (中文)](docs/ARCHITECTURE_MAP.zh-CN.md) for runtime diagrams, platform boundaries and review history.

[Cavetto Core](docs/CAVETTO_CORE_ARCHITECTURE.md) uses the [architecture convergence plan and evidence](docs/CAVETTO_CORE_IMPLEMENTATION_PLAN.md#7-architecture-convergence--execution-handoff-s0s7) tracked in [PR #53](https://github.com/tims-SP/Cavetto/pull/53). The default development command runs the [Foundation article workflow](docs/product/features/FTR-ECO-003-article-save.md) with SpiderMonkey. Run `npm ci && npm run test:core` to exercise independent JavaScript application instances without a window. For the six trusted Rust applications, use [the Linux Desktop command](#run-the-linux-applications).

## Run the SpiderMonkey development build

With Rust, Node and the [platform prerequisites](docs/DEVELOPMENT_WORKFLOWS.md) installed, run the following from the project root.

```sh
npm ci
npm run dev
# Or supply a local RSS or Atom document
npm run dev:core -- --feed /path/to/feed.xml
```

The desktop build opens Reader, Board and Files in a shared window. The sample feed lives in [apps/foundation/welcome.xml](apps/foundation/welcome.xml). Saved files are under `.cavetto/core/apps/foundation/{Documents,Archive}` by default. Use `--data-dir` to choose a different library. Use `target/debug/cavetto-dev --ready-file .cavetto/runtime-ready.json debug targets` to check the running engine. See the [build instructions](docs/CORE_VERIFICATION.zh-CN.md) and [development packages and test results](docs/CORE_ACTIONS.zh-CN.md) for each target.

The local Dev CLI can also [sign, install and restore a coordinated release](docs/product/features/FTR-ECO-004-signed-install.md). Run `python3 tools/e2e/run-foundation-cli.py --signed` after building the SpiderMonkey Host and Dev CLI to exercise the update and recovery flow.

The desktop and Android Host crates select SpiderMonkey by default. The iOS and Android E2E runners default to the Foundation flow on a fresh test simulator. The [Hermes baseline workflow](.github/workflows/cavetto-cross-platform-runtime.yml) explicitly selects `--no-default-features --features hermes` on the Host and `--engine hermes` for mobile verification. Keep the HBC and JavaScript builds separate when comparing results.

### Browser development

Install `wasm-bindgen-cli 0.2.130` and WASI SDK 35, and use a cross-origin isolated local page. The preview command serves the required headers. The browser runs GPUI for drawing and four independent SpiderMonkey WASI Workers for the application set.

```sh
rustup target add wasm32-unknown-unknown wasm32-wasip1
python3 tools/prepare_gpui_source.py --fetch --profile android
WASI_SDK_PATH=/path/to/wasi-sdk npm run dev:core:web -- --feed=/path/to/feed.xml
```

The `npm run preview:web` shortcut also defaults to SpiderMonkey. Use `npm run preview:web -- --hermes` for the historical Worker. Omit the feed argument to open the bundled library. Keep the same browser profile and origin (`http://127.0.0.1:8788/`) to retain collected articles, layout and exports. Files identifies the active browser storage backend. For the animation lab, add `--target=uikit-showcase`. The [verification guide](docs/CORE_VERIFICATION.zh-CN.md) covers Dev CLI flows, mobile builds and outstanding release work.

For Chinese, Japanese or Korean articles, install fonts covering those characters on the machine displaying the window or browser. On Ubuntu, install `fonts-noto-cjk`. Web uses the browser's fonts for missing horizontal CJK glyphs.

## Run the Linux applications

Prepare the pinned GPUI checkout with the [Linux build dependencies](.github/workflows/cavetto-cross-platform-runtime.yml). The Android patch profile matches the workspace lockfile.

```sh
python3 tools/prepare_gpui_source.py --fetch --profile android
cargo run --locked -p cavetto-desktop
```

[Desktop](docs/product/features/FTR-ECO-002-desktop-workspace.md) starts with [Feed reader](apps/desktop/FEEDS.md) and can restore the last selected application. Use the sidebar or tabs to open Staging board, [File manager](apps/desktop/FILES.md), [Image library and Books](apps/desktop/LIBRARIES.md) or [Video player](apps/desktop/VIDEO.md). Choose [Home](apps/desktop/HOME.md) to edit a layout with RSS and recent-file panels. Select **Pin board** to keep collected items beside another application. Video playback requires mpv.

The defaults are `.cavetto/desktop` for private state and `.cavetto/library` for user files. To choose another location and starting application, append `-- private-state library files` to the Cargo command. Select separate, trusted directories. File manager can modify and delete files under the library. Use a disposable library for an initial trial. To clear a broken layout preference, close the previous process and start with `-- private-state library --recover` using the same two directories.

The smaller [Reading desk](docs/product/features/FTR-ECO-001-reading-desk.md) example runs Feed Reader → Staging Board → File Manager with three Scene roots. Its [Foundation logic](apps/foundation/src/lib.rs) also runs without a window. Both applications use [Core](crates/cavetto-core/README.md) with trusted Rust bindings. The six-platform JavaScript matrix covers a separate runtime.

## JavaScript development and packaged baseline

- [SolidJS 2](apps/solid) uses the [Universal renderer](renderers/solid.js) and Cavetto UI Kit. [Scene](crates/cavetto-scene-mutation) applies mutation batches atomically. The [GPUI Host Renderer](crates/cavetto-gpui-host-renderer) owns layout, input and rendering.
- The packaged Full Hermes baseline uses upstream revision `d412d3bd8512` and HBC v99. [Native builds](crates/cavetto-hermes-sys/build.rs) default to [Cavetto-hosted archives](tools/matrix_spec.json) with per-target SHA-256 checks. The legacy `release_tag` names a cache directory. Web runs Hermes WASM in a Worker. Ibex describes historical packaging.
- The [SpiderMonkey development Host](crates/cavetto-dev-host/src/sm_host.rs) uses the [native and WASI embedding](crates/cavetto-spidermonkey/src/lib.rs). The [development checks](.github/workflows/cavetto-core-acceptance.yml) exercise application behavior. [Standalone engine probes](docs/SPIDERMONKEY_RUNTIME_PROBE.md) cover engine feasibility. The [migration plan](docs/SPIDERMONKEY_RUNTIME_MIGRATION_PLAN.md) defines the remaining release gates.
- Zed `v1.30.2` supplies the GPUI baseline for Linux, Windows, macOS, iOS and Web. Android uses the [Cavetto Android backend](crates/cavetto-gpui-android-backend). [Earlier Android evidence](docs/ANDROID_GPUI_PORTING.md) used `gpui-mobile` and `gpui-pre 0.3.6`.
- The [target matrix](tools/matrix_spec.json) distinguishes supported package targets from live runs. Windows ARM64 and Android armeabi-v7a lack verified Full Hermes VM targets. TV support and directional remote navigation remain [frozen candidates](docs/product/feature-inbox.md).

## Benchmark methodology, latency layers & G1–G5 acceptance gates

[Acceptance](docs/ACCEPTANCE.md) separates build, package verification, live execution, performance and backend integrity. The [standard runtime workflow](.github/workflows/cavetto-cross-platform-runtime.yml) covers Linux and Chromium on matching PRs and adds macOS, iOS Simulator, Windows and Android Emulator on matching main pushes or full dispatch. The [performance workflow](.github/workflows/cavetto-performance-suite.yml) records separate workload measurements. Device package creation does not establish a physical-device run.

The [R01–R11 record](docs/EXECUTION_STATUS.md) preserves the historical Svelte/Solid workloads, paired controls, timed and immediate bursts, and the original `120/120` callback evidence. [Current framework policy](docs/SINGLE_FRAMEWORK_SOLID_2_MIGRATION_PLAN.md) selects Solid. In the layered benchmark, T0 is bridge entry, T1 is Scene application and T2/T3 are Render entry and completion. GPU presentation and end-to-end display latency stay `null` without independent measurement. [Motion replay](tools/bench/run_motion_host.py) captures browser batches and replays them in a separate native GPUI window. It measures neither cross-process transport nor physical presentation.

## Diagnostic workflows & artifacts

- **Revision-specific evidence**: [`benchmarks/results/live-hermes.json`](benchmarks/results/live-hermes.json) (`Run 46936065076`, historical R01–R11 baseline), [`benchmarks/results/standard-baseline.json`](benchmarks/results/standard-baseline.json) (`c87e8fc`), and [`benchmarks/results/perf-baseline.json`](benchmarks/results/perf-baseline.json) (`485e79e`). Early `latest.json` and `hermes-rust-apply.json` files in `benchmarks/results/` are retained historical snapshots only.
- **Targeted Apple Metal Present Probe**: retired `.github/workflows/t4-gpu-present-probe.yml` (tools [`tools/patch_zed_apple_present.py`](tools/patch_zed_apple_present.py) and [`tools/extract_apple_present.py`](tools/extract_apple_present.py)) separated CPU `Render` from Metal GPU completion, `addPresentedHandler:` compositor latency, and iOS Simulator `GPUStartTime`/`targetPresentationTimestamp` diagnostics.
- **Unified Six-Platform Solid 2.0 Standard CI**: [`.github/workflows/cavetto-cross-platform-runtime.yml`](.github/workflows/cavetto-cross-platform-runtime.yml) runs Gate 1 (`PR`/`push` Linux + Chrome WASM + TypeScript Solid 2.0/81-component UIKit contract) and Gate 2 (full 6-platform live execution across `gpui_linux`, `gpui_macos`, `gpui_windows`, `gpui_web`, `gpui_ios`, and `crates/cavetto-gpui-android-backend`, aggregated by [`tools/collect_standard_baseline.py`](tools/collect_standard_baseline.py)).
- **Interactive Runner SSH Debug**: [`.github/workflows/ssh-debug.yml`](.github/workflows/ssh-debug.yml) opens an ephemeral Tailscale + public-key-only native `sshd` session on `macos-15`, `ubuntu-24.04`, `ubuntu-24.04-arm`, or `windows-latest` using repository secret `TS_API_KEY` and optional dispatch `ssh_public_key` (`prep_mode`: `none` | `zed_hbc` | `target_ready`, stop cleanly via `touch ~/STOP_DEBUG` to preserve Rust/Tailscale caches). See [docs/SSH_DEBUG_GUIDE.md](docs/SSH_DEBUG_GUIDE.md) for the step-by-step runbook (including rootless container connection).

See [the iterative testing and debugging guide](docs/ITERATIVE_TESTING_AND_DEBUGGING.md), [docs/ARCHITECTURE_DECISION.md](docs/ARCHITECTURE_DECISION.md), [docs/FRAMEWORK_COMPARISON_ANALYSIS.md](docs/FRAMEWORK_COMPARISON_ANALYSIS.md), [docs/T4_GPU_PRESENT_VALIDATION.md](docs/T4_GPU_PRESENT_VALIDATION.md), [docs/EXECUTION_STATUS.md](docs/EXECUTION_STATUS.md), [docs/ANDROID_GPUI_PORTING.md](docs/ANDROID_GPUI_PORTING.md), [docs/SSH_DEBUG_GUIDE.md](docs/SSH_DEBUG_GUIDE.md), and [docs/ACCEPTANCE.md](docs/ACCEPTANCE.md) for detailed status, decisions, and evidence constraints.

## Cavetto DevTools & Dev Runtime

Cavetto DevTools extends Cavetto Runtime with project-owned inspection, debugging, Test Control and Scenario capabilities. Independent third-party tools are welcome for diagnosis, research, development and verification; their success does not establish native Dev-CLI acceptance. See [AGENTS.md](AGENTS.md).

- [Iterative testing and debugging guide](docs/ITERATIVE_TESTING_AND_DEBUGGING.md)
- [Accepted GUI testing, debugging and iteration plan](docs/GUI_TESTING_DEBUGGING_ITERATION_PLAN.md)
- [Remote debugging design](docs/REMOTE_DEBUGGING_DESIGN.md)
- [Cavetto DevTools architecture](docs/DEVTOOLS_ARCHITECTURE.md)
- [Cavetto DevTools control plane architecture](docs/DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md) — unified Agent control across application lifecycle, UI, inspection, debugging, Motion, Test Control, Scenario, Trace, and Evidence
- [Built-in foundation applications & open application ecosystem plan](docs/BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md) — broader product direction beyond the local Reading desk
- [Application ecosystem architecture](docs/APPLICATION_ECOSYSTEM_ARCHITECTURE.md) — proposed in-runtime contracts for provider-owned operations, surfaces, data models, resources, and composition
- [Host-first platform API design](docs/PLATFORM_NATIVE_API_DESIGN.md)
- [Network Gateway design](docs/NETWORK_GATEWAY_DESIGN.md)
- [Platform capability investigation inventory](docs/PLATFORM_CAPABILITY_INVENTORY.md)
- [Framework Host contract](docs/FRAMEWORK_HOST_CONTRACT.md)
- [Cavetto Dev Runtime design](docs/DEV_RUNTIME_DESIGN.md)
- [Persistent evidence store design](docs/PERSISTENT_EVIDENCE_STORE_DESIGN.md)
- [Dev Runtime Operation Result 0.2 schema](schemas/dev-runtime/0.2/operation-result.schema.json)
- [Development Runtime Scenario Result 0.1 schema](schemas/dev-runtime/0.1/scenario-result.schema.json)
- [Development Runtime Evidence Status 0.1 schema](schemas/dev-runtime/0.1/evidence-status.schema.json)
- [D0 Hermes scope-debugger feasibility report](docs/D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md)
- [D0 Hermes scope-debugger execution plan](docs/D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md)
- [Implementation plan and acceptance gates](docs/DEVTOOLS_IMPLEMENTATION_PLAN.md)

The linked designs include future work. Check the [feature catalog](docs/product/feature-catalog.md) and each feature’s evidence before claiming support on a specific target.

## Feature specification system & Agent navigation

- **Coding Agent guide**: [`AGENTS.md`](AGENTS.md)
- **Documentation map**: [`docs/README.md`](docs/README.md)
- **Feature catalog (generated view)**: [`docs/product/feature-catalog.md`](docs/product/feature-catalog.md) (single structured source of truth: [`docs/product/catalog.json`](docs/product/catalog.json))

## Brand identity

- [Cavetto brand overview](docs/brand/README.md)
- [Logo standards](docs/brand/logo.md)
- [Color system](docs/brand/color-system.md)
- [Brand usage](docs/brand/brand-usage.md)
- [Apple app icons](docs/brand/apple-app-icons.md)
- [Cavetto brand assets](assets/brand/cavetto/)
