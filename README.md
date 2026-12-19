# Cavetto — GPUI applications, runtime and DevTools

Cavetto hosts applications in GPUI. [AGENTS.md](AGENTS.md) explains the engineering workflow. [The product catalog](docs/product/catalog.json) records decisions, implementation and verification separately. See the [unified architecture overview (中文)](docs/ARCHITECTURE_MAP.zh-CN.md) for runtime diagrams, platform boundaries and review history.

[Cavetto Core](docs/specs/runtime-and-core.md) is tracked in [PR #53](https://github.com/tims-SP/Cavetto/pull/53). The default development command runs the [Foundation article workflow](docs/product/features/FTR-ECO-003-article-save.md) with SpiderMonkey. Run `npm ci && npm run test:core` to exercise independent JavaScript application instances without a window. The Foundation workspace hosts eight SolidJS applications through [Foundation Host](crates/cavetto-foundation-host/README.md); see [the workspace guide](#run-the-foundation-workspace).

## Install Cavetto on Linux

The [Linux guide](platforms/linux/README.txt) covers the Debian package, the per-user installer, rollback and removal. Open **Cavetto** from the applications menu. The desktop contains the workspace and welcome feed, runs without the checkout or Node, and starts no control server. Locally generated archives have checksums but no distribution signature. Other platform packages still require separate acceptance.

To build both formats on Linux, install the [native build prerequisites](docs/specs/devtools-and-ci-runbook.md), Python 3.11 or later, `desktop-file-utils`, `dpkg-dev` and a working Vulkan driver. Run these commands in the checkout. Omit `--deb` for the portable archive alone.

```sh
npm ci
python3 tools/prepare_gpui_source.py --fetch --profile android
python3 tools/package_core.py linux --release --deb --out target/linux-desktop
(cd target/linux-desktop && sha256sum --check SHA256SUMS)
```

The GPUI preparation profile includes the desktop source and shared workspace paths. The packaging command builds release JavaScript, validates the embedded inputs, builds the locked Rust desktop and checks the extracted binary with an empty profile.

## Run Cavetto from source

With Rust, Node and the [platform prerequisites](docs/specs/devtools-and-ci-runbook.md) installed, run the following from the project root.

```sh
npm ci
npm start      # Launch the application without a control listener
npm run dev    # Launch the same application with local RPC and MCP
# Or supply a local RSS or Atom document
npm run dev:core -- --feed /path/to/feed.xml
```

The Foundation workspace opens Shell with Feed Reader, Staging Board, File Manager, Home, Images, Books and Video in a shared window. The sample feed lives in [apps/foundation/welcome.xml](apps/foundation/welcome.xml). Saved files are under `.cavetto/core/apps/foundation/{Documents,Archive}` by default. Use `--data-dir` to choose a different library. After `npm run dev`, use `target/debug/cavetto-dev --ready-file .cavetto/runtime-ready.json debug targets` to check the running engine. See the [build instructions](docs/evidence/CORE_VERIFICATION.zh-CN.md) and [development packages and test results](docs/evidence/CORE_ACTIONS.zh-CN.md) for each target.

The local Dev CLI can also [sign, install and restore a coordinated release](docs/product/features/FTR-ECO-004-signed-install.md). Run `python3 tools/e2e/run-foundation-cli.py --signed` after building the SpiderMonkey Host and Dev CLI to exercise the update and recovery flow.

The desktop, Web and mobile Host crates use SpiderMonkey exclusively (active Hermes flags, HBC compilation and worker paths were retired in SM7). The iOS and Android E2E runners default to the Foundation flow on a fresh test simulator.

### Browser development

Install `wasm-bindgen-cli 0.2.130` and WASI SDK 35, and use a cross-origin isolated local page. The preview command serves the required headers. The browser runs GPUI for drawing and eight independent SpiderMonkey WASI Workers for the Foundation application set.

```sh
rustup target add wasm32-unknown-unknown wasm32-wasip1
python3 tools/prepare_gpui_source.py --fetch --profile android
WASI_SDK_PATH=/path/to/wasi-sdk npm run dev:core:web -- --feed=/path/to/feed.xml
```

The `npm run preview:web` shortcut runs the SpiderMonkey WASI Workers directly. Omit the feed argument to open the bundled library. Keep the same browser profile and origin (`http://127.0.0.1:8788/`) to retain collected articles, layout and exports. Files identifies the active browser storage backend. For the animation lab, add `--target=uikit-showcase`. The [verification guide](docs/evidence/CORE_VERIFICATION.zh-CN.md) covers Dev CLI flows, mobile builds and outstanding release work.

Run `target/debug/cavetto-dev targets` to list native and browser sessions with their RPC and MCP URLs. Use `target/debug/cavetto-dev --target http://127.0.0.1:8788/ debug targets` for the default Foundation preview. Replace `debug targets` with `mcp-stdio` to connect an MCP client to that same session. You can also select a specific session by its `session_id`.

For Chinese, Japanese or Korean articles, install fonts covering those characters on the machine displaying the window or browser. On Ubuntu, install `fonts-noto-cjk`. Web uses the browser's fonts for missing horizontal CJK glyphs.

## Run the Foundation workspace

Build the bundled SolidJS bundles, then start the native development window or the Web bridge:

```sh
npm ci
npm run build
npm run dev
# or, for the browser bridge:
npm run preview:web
```

[Foundation workspace](docs/product/features/FTR-ECO-002-foundation-workspace.md) hosts Shell, Feed Reader, Staging Board, File Manager, Home, Images, Books and Video. Use the Shell navigation to switch applications; switching skins preserves provider generations and persisted state. Business state stays in each Provider sandbox, caches in app cache, and user exports in Cavetto Home. Real hardware playback (mpv/GPU), optional WebDAV accounts and production signing remain platform verification items.

The smaller [Reading desk](docs/product/features/FTR-ECO-001-reading-desk.md) example remains a minimal Feed Reader → Staging Board → File Manager Rust workflow with three Scene roots. Both use [Core](crates/cavetto-core/README.md) with trusted bindings. The six-platform JavaScript matrix covers a separate runtime.

## JavaScript development and packaged baseline

- [SolidJS 2](apps/solid) uses the [Universal renderer](renderers/solid.js) and Cavetto UI Kit. [Scene](crates/cavetto-scene-mutation) applies mutation batches atomically. The [GPUI Host Renderer](crates/cavetto-gpui-host-renderer) owns layout, input and rendering.
- The [SpiderMonkey development Host](crates/cavetto-dev-host/src/sm_host.rs) uses the [native and WASI embedding](crates/cavetto-spidermonkey/src/lib.rs) and [Cavetto-hosted toolchains](tools/matrix_spec.json) (Android NDK 30 / WASI SDK 35). The [development checks](.github/workflows/cavetto-core-acceptance.yml) exercise application behavior. [Standalone engine probes](docs/evidence/SPIDERMONKEY_RUNTIME_PROBE.md) and the [runtime & core spec](docs/specs/runtime-and-core.md) track runtime convergence; historical Hermes (`d412d3bd8512` / HBC v99) artifacts remain preserved under `benchmarks/results/`.
- Zed `v1.30.2` supplies the GPUI baseline for Linux, Windows, macOS, iOS and Web. Android uses the [Cavetto Android backend](crates/cavetto-gpui-android-backend). See [GPUI backend spec](docs/specs/gpui-backend.md) for current backend & Android details.
- The [target matrix](tools/matrix_spec.json) distinguishes supported package targets from unsupported targets (`windows-arm64`, `android-armeabi-v7a`). TV support and directional remote navigation remain [frozen candidates](docs/product/feature-inbox.md).

## Benchmark methodology, latency layers & G1–G5 acceptance gates

[Acceptance & DevTools runbook](docs/specs/devtools-and-ci-runbook.md) separates build, package verification, live execution, performance and backend integrity. The [standard runtime workflow](.github/workflows/cavetto-cross-platform-runtime.yml) covers Linux and Chromium on matching PRs and adds macOS, iOS Simulator, Windows and Android Emulator on matching main pushes or full dispatch. The [performance workflow](.github/workflows/cavetto-performance-suite.yml) records separate workload measurements. Device package creation does not establish a physical-device run.

The [R01–R11 record](docs/evidence/EXECUTION_STATUS.md) preserves the historical Svelte/Solid workloads, paired controls, timed and immediate bursts, and the original `120/120` callback evidence. [Historical Solid 2 migration archive](docs/archive/SINGLE_FRAMEWORK_SOLID_2_MIGRATION_PLAN.md) records the Solid selection. In the layered benchmark, T0 is bridge entry, T1 is Scene application and T2/T3 are Render entry and completion. GPU presentation and end-to-end display latency stay `null` without independent measurement. [Motion replay](tools/bench/run_motion_host.py) captures browser batches and replays them in a separate native GPUI window. It measures neither cross-process transport nor physical presentation.

## Diagnostic workflows & artifacts

- **Revision-specific evidence**: [`benchmarks/results/live-hermes.json`](benchmarks/results/live-hermes.json) (`Run 46936065076`, historical R01–R11 baseline), [`benchmarks/results/standard-baseline.json`](benchmarks/results/standard-baseline.json) (`c87e8fc`), and [`benchmarks/results/perf-baseline.json`](benchmarks/results/perf-baseline.json) (`485e79e`). Early `latest.json` and `hermes-rust-apply.json` files in `benchmarks/results/` are retained historical snapshots only.
- **Targeted Apple Metal Present Probe**: retired `.github/workflows/t4-gpu-present-probe.yml` (tools [`tools/patch_zed_apple_present.py`](tools/patch_zed_apple_present.py) and [`tools/extract_apple_present.py`](tools/extract_apple_present.py)) separated CPU `Render` from Metal GPU completion, `addPresentedHandler:` compositor latency, and iOS Simulator `GPUStartTime`/`targetPresentationTimestamp` diagnostics.
- **Unified Six-Platform Solid 2.0 Standard CI**: [`.github/workflows/cavetto-cross-platform-runtime.yml`](.github/workflows/cavetto-cross-platform-runtime.yml) runs Gate 1 (`PR`/`push` Linux + Chrome WASM + TypeScript Solid 2.0/81-component UIKit contract) and Gate 2 (full 6-platform live execution across `gpui_linux`, `gpui_macos`, `gpui_windows`, `gpui_web`, `gpui_ios`, and `crates/cavetto-gpui-android-backend`, aggregated by [`tools/collect_standard_baseline.py`](tools/collect_standard_baseline.py)).
- **Interactive Runner SSH Debug**: [`.github/workflows/ssh-debug.yml`](.github/workflows/ssh-debug.yml) opens an ephemeral Tailscale + public-key-only native `sshd` session on `macos-15`, `ubuntu-24.04`, `ubuntu-24.04-arm`, or `windows-latest` using repository secret `TS_API_KEY` and optional dispatch `ssh_public_key` (`prep_mode`: `none` | `target_ready`, stop cleanly via `touch ~/STOP_DEBUG` to preserve Rust/Tailscale caches). See [DevTools & CI runbook](docs/specs/devtools-and-ci-runbook.md) for the step-by-step runbook (including rootless container connection).

See [DevTools & CI runbook](docs/specs/devtools-and-ci-runbook.md), [T4 GPU present validation](docs/evidence/T4_GPU_PRESENT_VALIDATION.md), [Execution status](docs/evidence/EXECUTION_STATUS.md), and [GPUI backend spec](docs/specs/gpui-backend.md) for detailed status, decisions, and evidence constraints.

## Cavetto DevTools & Dev Runtime

Cavetto DevTools extends Cavetto Runtime with project-owned inspection, debugging, Test Control and Scenario capabilities. Independent third-party tools are welcome for diagnosis, research, development and verification; their success does not establish native Dev-CLI acceptance. See [AGENTS.md](AGENTS.md).

- [DevTools & CI runbook](docs/specs/devtools-and-ci-runbook.md)
- [Dev Runtime control plane spec](docs/specs/dev-runtime-control-plane.md) — unified Agent control across application lifecycle, UI, inspection, debugging, Motion, Test Control, Scenario, and live development
- [Evidence, replay & testing spec](docs/specs/evidence-replay-and-testing.md) — Persistent Evidence Store, causal trace, deterministic replay, and debug-first testing
- [Built-in application ecosystem RFC](docs/rfcs/BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md) & [Application ecosystem architecture RFC](docs/rfcs/APPLICATION_ECOSYSTEM_ARCHITECTURE.md)
- [Capability & platform spec](docs/specs/capability-and-platform.md) — Capability Registry, dynamic permissions, Network Gateway, and OS boundaries
- [Scene & Host contract](docs/specs/scene-and-host.md) — Retained Scene, Mutation batches, and GPUI Host mapping
- [Motion runtime spec](docs/specs/motion.md) — Platform-independent Motion engine and PresentationProxy
- [Dev Runtime Operation Result 0.2 schema](schemas/dev-runtime/0.2/operation-result.schema.json)
- [Development Runtime Scenario Result 0.1 schema](schemas/dev-runtime/0.1/scenario-result.schema.json)
- [Development Runtime Evidence Status 0.1 schema](schemas/dev-runtime/0.1/evidence-status.schema.json)
- Historical Hermes debugger archive: [feasibility](docs/archive/D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md) & [execution plan](docs/archive/D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md)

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
