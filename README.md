# Cavetto — Rune applications, runtime and DevTools

Cavetto runs Solid applications in SpiderMonkey and draws the resulting Scene with Rune. [AGENTS.md](AGENTS.md) explains the engineering workflow. [The product catalog](docs/product/catalog.json) records decisions, implementation and verification separately. See the [unified architecture overview (中文)](docs/ARCHITECTURE_MAP.zh-CN.md) for runtime diagrams, platform boundaries and review history.

[Cavetto Core](docs/specs/runtime-and-core.md) is tracked in [PR #53](https://github.com/tims-SP/Cavetto/pull/53). The default development command runs the [Foundation article workflow](docs/product/features/FTR-ECO-003-article-save.md) with SpiderMonkey. Run `npm ci && npm ci --prefix tools/node-compat && npm run test:core` to exercise independent JavaScript application instances without a window. The Foundation workspace hosts eight SolidJS applications through [Foundation Host](crates/cavetto-foundation-host/README.md); see [the workspace guide](#run-the-foundation-workspace).

## Use Node.js APIs in an application

After `npm ci`, install the pinned compatibility dependencies with `npm ci --prefix tools/node-compat`. Run `npm run dev -- --node-compat=feed-reader` to enable Node builtins for that application, or `npm run test:node:engine` to run the native compatibility tests. The default development profile grants private application files only. The [integration guide](docs/specs/node-compat.md) covers worker entry points, network permissions and Web limits. Check the [module ledger](docs/specs/node-api-ledger.md) for individual API restrictions.

## Install Cavetto on Linux

The [Linux guide](platforms/linux/README.txt) covers the Debian package, the per-user installer, rollback and removal. Open **Cavetto** from the applications menu. The desktop contains the workspace and welcome feed, runs without the checkout or Node, and starts no control server. Locally generated archives have checksums but no distribution signature. Other platform packages still require separate acceptance.

If a per-user menu entry, icon or launch command disappears, close Cavetto and run `~/.local/bin/cavetto-manage --repair`. If the manager is missing or too old, use `./install --repair` from a verified download. Repair checks the installed files, keeps the selected build and rollback choice, and refuses to replace unrelated files.

To build both formats on Linux, install the [native build prerequisites](docs/specs/devtools-and-ci-runbook.md), Python 3.11 or later, `binutils`, `desktop-file-utils` and `dpkg-dev`. Run these commands in the checkout. Omit `--deb` for the portable archive alone. Rune supports CPU rendering without Vulkan. The CPU path handles right-angle rotations and bounded blur effects. A working Vulkan driver enables a wider range of transforms and filters. See the [Linux window measurements](docs/evidence/rune-linux-2026-12-19/effects/README.md) for the tested cases.

```sh
npm ci
python3 tools/verify_rune_dependencies.py
python3 tools/build_media.py fetch
python3 tools/package_core.py linux --release --deb --out target/linux-desktop
(cd target/linux-desktop && sha256sum --check SHA256SUMS)
```

The dependency check verifies the pinned upstream commit across Cargo targets. The packaging command builds release JavaScript and the locked Rust desktop, checks the embedded scripts, manifests and welcome feed against those inputs, then starts the extracted binary in resource-check mode with an empty profile.

The [Linux installation check](.github/workflows/cavetto-linux-desktop.yml) uses private X11 and headless Wayland sessions. It installs both formats in disposable directories, opens the portable desktop entry and saves a story through Reader and Board. It checks Files after restart, verifies the saved bytes after each uninstall and exercises the signed app manager. Hardware graphics and system-wide desktop registration require separate testing.

For an independent upgrade check, set `PREVIOUS_DIR` and `CURRENT_DIR` to two trusted, extracted portable packages with distinct desktop binaries. Use a current installer that supports repair. The [upgrade test](tools/e2e/run-portable-upgrade.py) runs as an ordinary user with the X11 dependencies from the Linux workflow. It interrupts the first installation mid-copy, checks that no launcher or profile appeared, then retries and uninstalls. It installs the previous release, saves an article, rejects a truncated update and retries an interrupted upgrade. It then repairs the menu, opens the desktop again, rolls back and checks the saved file through removal and reinstallation. Use a fresh output directory each time.

```sh
python3 tools/e2e/run-portable-upgrade.py --previous "$PREVIOUS_DIR" \
  --current "$CURRENT_DIR" --out target/reports/portable-upgrade
```

## Read, collect and save an article

On the installed Linux desktop, follow the [Linux first steps](platforms/linux/README.txt). From Home, open Reader, select an article and choose **Add to board**. Open Board and choose **Save as…**; in Files, select **Documents** or **Archive**, then **Show receipt** to check the saved filename. Close and reopen Cavetto with the same user profile and find the copy in Files.

If collection or saving is unavailable, use the desktop's **Apps → App connections → Review access** and confirm the named connection. After restoring access, start **Save as…** again; the old destination choice has expired. The [article workflow](docs/product/features/FTR-ECO-003-article-save.md#confirmed-local-saves) describes permission changes, cancellation and recovery. For your own RSS or Atom file, follow [local sources and consent](docs/product/features/FTR-ECO-003-article-save.md#local-sources-and-consent).

## Use the standalone Web site

The standalone site is separate from the [Web Preview development bridge](#browser-development). To build it from source, first install the [source prerequisites](#run-cavetto-from-source) and [Web toolchain](#browser-development), run `npm ci`, and set `WASI_SDK_PATH`. Choose a new output directory:

```sh
python3 tools/package_web.py --out target/web-site
```

Host that directory at `/` on a dedicated HTTPS origin and apply its supplied `_headers`; a file URL or a server that ignores those headers is insufficient. Open the site and follow the Reader → Board → Files steps above. Keep the same browser profile and origin when reopening. Browser library entries are separate from Linux files; see [platform storage](docs/product/features/FTR-ECO-003-article-save.md#platform-storage-and-animation) for retention and storage limits. Optional remote saving has a separate [WebDAV opt-in and consent flow](docs/product/features/FTR-ECO-003-article-save.md#optional-webdav-destination-on-the-standalone-web-site).

These are operating instructions. Linux, standalone Web and Web Preview have separate [verification scopes and outstanding delivery checks](docs/product/feature-catalog.md#六端选型与验收); a Preview run does not establish standalone Web acceptance.

## Run Cavetto from source

Install Rust, Node, Python 3.11+ with tar extraction filters, GNU make and the [platform prerequisites](docs/specs/devtools-and-ci-runbook.md). The first native build compiles pinned FFmpeg libraries and the audio adapter. On Linux, use GCC, a POSIX shell and the ALSA runtime with a configured default device. Playback runs inside Cavetto. No external player is required.

Run the following from the project root. For offline media builds, run `python3 tools/build_media.py fetch` online first, preserve the cache (`CAVETTO_MEDIA_CACHE` or `$XDG_CACHE_HOME/cavetto/media`, defaulting to `~/.cache/cavetto/media`), then set `CAVETTO_MEDIA_OFFLINE=1`. Cargo, npm and the SpiderMonkey archive have separate caches.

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

Install `wasm-bindgen-cli 0.2.130` and WASI SDK 35, and use a cross-origin isolated local page. The preview command serves the required headers. The [video decoder](docs/product/features/FTR-ECO-002-foundation-workspace.md#embedded-video) also needs GNU make and Python. Build it with the same WASI SDK used for the preview. The browser runs Rune for drawing and eight independent SpiderMonkey WASI Workers for the Foundation application set.

```sh
rustup target add wasm32-unknown-unknown wasm32-wasip1
python3 tools/verify_rune_dependencies.py
export WASI_SDK_PATH=/path/to/wasi-sdk
python3 tools/build_media.py wasm --out pkg/cavetto_video.wasm
npm run dev:core:web -- --feed=/path/to/feed.xml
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

[Foundation workspace](docs/product/features/FTR-ECO-002-foundation-workspace.md) hosts Shell, Feed Reader, Staging Board, File Manager, Home, Images, Books and Video. Use the Shell navigation to switch applications; switching skins preserves provider generations and persisted state. Business state stays in each Provider sandbox, caches in app cache, and user exports in Cavetto Home. Physical audio, hardware decoding, optional WebDAV accounts and production signing remain platform verification items.

The smaller [Reading desk](docs/product/features/FTR-ECO-001-reading-desk.md) example remains a minimal Feed Reader → Staging Board → File Manager Rust workflow with three Scene roots. Both use [Core](crates/cavetto-core/README.md) with trusted bindings. The six-platform JavaScript matrix covers a separate runtime.

## JavaScript development and packaged baseline

- [SolidJS 2](apps/solid) uses the [Universal renderer](renderers/solid.js) and Cavetto UI Kit. [Scene](crates/cavetto-scene-mutation) applies mutation batches atomically. The [Rune Host Renderer](crates/cavetto-rune-host-renderer) owns layout, input and rendering.
- The [SpiderMonkey development Host](crates/cavetto-dev-host/src/sm_host.rs) uses the [native and WASI embedding](crates/cavetto-spidermonkey/src/lib.rs) and [Cavetto-hosted toolchains](tools/matrix_spec.json) (Android NDK 30 / WASI SDK 35). The [development checks](.github/workflows/cavetto-core-acceptance.yml) exercise application behavior. [Standalone engine probes](docs/evidence/SPIDERMONKEY_RUNTIME_PROBE.md) and the [runtime & core spec](docs/specs/runtime-and-core.md) track runtime convergence; historical Hermes (`d412d3bd8512` / HBC v99) artifacts remain preserved under `benchmarks/results/`.
- The [Rune integration contract](docs/specs/rune-backend.md) covers upstream pinning, public APIs and separate device checks. This migration branch is under verification. Track remaining work with `python3 tools/docs_catalog.py --queue`.
- The [target matrix](tools/matrix_spec.json) distinguishes supported package targets from unsupported targets (`windows-arm64`, `android-armeabi-v7a`). TV support and directional remote navigation remain [frozen candidates](docs/product/feature-inbox.md).

## Benchmark methodology, latency layers & G1–G5 acceptance gates

[Acceptance & DevTools runbook](docs/specs/devtools-and-ci-runbook.md) separates build, package verification, live execution, performance and backend integrity. The [standard runtime workflow](.github/workflows/cavetto-cross-platform-runtime.yml) covers Linux and Chromium on matching PRs and adds macOS, iOS Simulator, Windows and Android Emulator on matching main pushes or full dispatch. The [performance workflow](.github/workflows/cavetto-performance-suite.yml) records separate workload measurements. Device package creation does not establish a physical-device run.

The [R01–R11 record](docs/evidence/EXECUTION_STATUS.md) preserves the historical Svelte/Solid workloads, paired controls, timed and immediate bursts, and the original `120/120` callback evidence. [Historical Solid 2 migration archive](docs/archive/SINGLE_FRAMEWORK_SOLID_2_MIGRATION_PLAN.md) records the Solid selection. In the layered benchmark, T0 is bridge entry, T1 is Scene application and T2/T3 are Render entry and completion. GPU presentation and end-to-end display latency stay `null` without independent measurement. [Motion replay](tools/bench/run_motion_host.py) captures browser batches and replays them in a separate native Rune window. It measures neither cross-process transport nor physical presentation.

## Diagnostic workflows & artifacts

- **Revision-specific evidence**: [`benchmarks/results/live-hermes.json`](benchmarks/results/live-hermes.json) (`Run 46936065076`, historical R01–R11 baseline), [`benchmarks/results/standard-baseline.json`](benchmarks/results/standard-baseline.json) (`c87e8fc`), and [`benchmarks/results/perf-baseline.json`](benchmarks/results/perf-baseline.json) (`485e79e`). Early `latest.json` and `hermes-rust-apply.json` files in `benchmarks/results/` are retained historical snapshots only.
- The [retired Apple Metal probe](docs/evidence/T4_GPU_PRESENT_VALIDATION.md) records historical results. Current frame timing must come from the backend being tested.
- The [runtime matrix](.github/workflows/cavetto-cross-platform-runtime.yml) uses [the standard collector](tools/collect_standard_baseline.py). Report browser, desktop, mobile simulator and physical device results separately.
- **Interactive Runner SSH Debug**: [`.github/workflows/ssh-debug.yml`](.github/workflows/ssh-debug.yml) opens an ephemeral Tailscale + public-key-only native `sshd` session on `macos-15`, `ubuntu-24.04`, `ubuntu-24.04-arm`, or `windows-latest` using repository secret `TS_API_KEY` and optional dispatch `ssh_public_key` (`prep_mode`: `none` | `target_ready`, stop cleanly via `touch ~/STOP_DEBUG` to preserve Rust/Tailscale caches). See [DevTools & CI runbook](docs/specs/devtools-and-ci-runbook.md) for the step-by-step runbook (including rootless container connection).

See [DevTools & CI runbook](docs/specs/devtools-and-ci-runbook.md), [T4 GPU present validation](docs/evidence/T4_GPU_PRESENT_VALIDATION.md), [Execution status](docs/evidence/EXECUTION_STATUS.md), and [Rune backend spec](docs/specs/rune-backend.md) for detailed status, decisions, and evidence constraints.

## Cavetto DevTools & Dev Runtime

Cavetto DevTools extends Cavetto Runtime with project-owned inspection, debugging, Test Control and Scenario capabilities. Independent third-party tools are welcome for diagnosis, research, development and verification; their success does not establish native Dev-CLI acceptance. See [AGENTS.md](AGENTS.md).

- [DevTools & CI runbook](docs/specs/devtools-and-ci-runbook.md)
- [Dev Runtime control plane spec](docs/specs/dev-runtime-control-plane.md) — unified Agent control across application lifecycle, UI, inspection, debugging, Motion, Test Control, Scenario, and live development
- [Evidence, replay & testing spec](docs/specs/evidence-replay-and-testing.md) — Persistent Evidence Store, causal trace, deterministic replay, and debug-first testing
- [Built-in application ecosystem RFC](docs/rfcs/BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md) & [Application ecosystem architecture RFC](docs/rfcs/APPLICATION_ECOSYSTEM_ARCHITECTURE.md)
- [Capability & platform spec](docs/specs/capability-and-platform.md) — Capability Registry, dynamic permissions, Network Gateway, and OS boundaries
- [Scene & Host contract](docs/specs/scene-and-host.md) — Retained Scene, Mutation batches, and Rune Host mapping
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
