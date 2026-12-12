# Cavetto — Cross-Platform Runtime, GPUI & DevTools

Project direction and engineering entry point: [AGENTS.md](AGENTS.md). Current product decisions, implementation and verification: [product catalog](docs/product/catalog.json).

[Cavetto Core](docs/CAVETTO_CORE_ARCHITECTURE.md) development follows PR #48 with [SpiderMonkey](docs/SPIDERMONKEY_RUNTIME_DESIGN.md) as the target engine. See the [integration notes, runnable checks and remaining gates](docs/CORE_VERIFICATION.zh-CN.md). Run `npm ci && npm run test:core` to exercise two application instances without GPUI or Hermes.

The packaged baseline aligns official GPUI targets onto Zed `v1.30.2` with a SolidJS 2.0 single-framework UI runtime (`@solidjs/universal` + `@solidjs/babel-plugin`), runs native Hermes via `cavetto-hermes-sys` / `cavetto-hermes-bridge` and browser Hermes in WASM, uses typed `Mutation` enum with transactional batch rollback (`crates/cavetto-scene-mutation`), integrates official Zed `gpui_ios` and `crates/cavetto-gpui-android-backend`, builds Release OS × CPU architecture packages across all six platforms via unified CI workflows (`.github/workflows/cavetto-cross-platform-runtime.yml`, `.github/workflows/cavetto-performance-suite.yml`), and enforces acceptance gates (`tools/matrix_spec.json`, `tools/verify_package.py`, `tools/collect_standard_baseline.py`, `tools/collect_perf_baseline.py`).

[Cavetto 架构流程与迭代指南](docs/ARCHITECTURE_MAP.zh-CN.md) · Mermaid flows for the runtime, platform boundaries, proposals and PR review (中文).

## Run the SpiderMonkey development build

With Rust, Node and the [platform prerequisites](docs/DEVELOPMENT_WORKFLOWS.md) installed, run the following from the project root.

```sh
npm ci
npm run dev
# Or supply a local RSS or Atom document
npm run dev:core -- --feed /path/to/feed.xml
```

The desktop build opens Reader, Board and Files in a shared window. The sample feed lives in [apps/foundation/welcome.xml](apps/foundation/welcome.xml). Saved files are under `.cavetto/core/apps/foundation/{Documents,Archive}` by default. Use `--data-dir` to choose a different library. Use `target/debug/cavetto-dev --ready-file .cavetto/runtime-ready.json debug targets` to check the running engine. The [Web Worker, mobile build and acceptance guide](docs/CORE_VERIFICATION.zh-CN.md) lists the current coverage and prerequisites.

The local Dev CLI can also [sign, install and restore a coordinated release](docs/product/features/FTR-ECO-002-signed-install.md). Run `python3 tools/e2e/run-foundation-cli.py --signed` after building the SpiderMonkey Host and Dev CLI to exercise the update and recovery flow.

### Browser development

Prepare GPUI as above, install `wasm-bindgen-cli 0.2.130` and WASI SDK 35, and use a cross-origin isolated local page. The preview command serves the required headers. The browser runs GPUI for drawing and four independent SpiderMonkey WASI Workers for the application set.

```sh
rustup target add wasm32-unknown-unknown wasm32-wasip1
python3 tools/prepare_gpui_source.py --fetch --profile android
WASI_SDK_PATH=/path/to/wasi-sdk npm run dev:core:web -- --feed=/path/to/feed.xml
```

Omit the feed argument to open the bundled library. Keep the same browser profile and origin (`http://127.0.0.1:8788/`) to retain collected articles, layout and exports. Files identifies the active browser storage backend. For the animation lab, add `--target=uikit-showcase`. The [verification guide](docs/CORE_VERIFICATION.zh-CN.md) covers Dev CLI flows, mobile builds and outstanding release work.

## Packaged baseline

- **Framework**: SolidJS 2.0.5 universal renderer ([`apps/solid`](apps/solid), [`renderers/solid.js`](renderers/solid.js)) and the 81-component Solid Cavetto UI Kit, compiled to HBC (`v99`) from `HEAD` on every CI run (see [`docs/SINGLE_FRAMEWORK_SOLID_2_MIGRATION_PLAN.md`](docs/SINGLE_FRAMEWORK_SOLID_2_MIGRATION_PLAN.md); historical multi-framework benchmark evidence is preserved in `benchmarks/results/`).
- **Native & Web Hermes**: `expo/ibex` (`24cd0ae8cdd20106bed04cd3a4a2378d1dd81995` v5 + `hermes-vanilla-d412d3bd8512-v7` for Android `x86_64`, upstream Hermes `d412d3bd851278712c20cca25d094e32641a0465`) using `cavetto-hermes-sys` natively and Emscripten WASM in Chromium.
- **Mutation engine**: `crates/cavetto-scene-mutation` provides a typed `Mutation` enum (`Create`, `Insert`, `Remove`, `Text`, `Attribute`, `Event`) with positional JSON array + tagged object decoding, transactional batch rollback on failure, deep-tree/adversarial validation tests, and matched control batch helpers.
- **Official Zed GPUI (`v1.30.2`)**: Linux (`x86_64`, `aarch64`), Windows (`x86_64`), macOS (`arm64`, `x86_64` + Universal `lipo`), Web (`wasm32`, `gpui_web`), and iOS (`arm64-sim` live, `x86_64-sim` packaged, `arm64-device` unsigned `.ipa` via `crates/gpui_ios`), plus Cavetto's `crates/cavetto-gpui-android-backend` (`v1.30.2` alignment).
- **Historical Android `gpui-mobile` / `gpui-pre 0.3.6` baseline**: Retained in historical G5 evidence (`benchmarks/results/live-hermes.json` and [docs/ANDROID_GPUI_PORTING.md](docs/ANDROID_GPUI_PORTING.md)); active Android runtime and benchmark runners build `crates/cavetto-dev-host-android` and `crates/cavetto-bench-android` against `crates/cavetto-gpui-android-backend` on Zed `v1.30.2`.
- **Explicitly Unsupported targets**: `windows-arm64` (`aarch64-pc-windows-msvc`) and `android-armeabi-v7a` (`armv7-linux-androideabi`) are marked `unsupported` in `tools/matrix_spec.json` because `hermes-lean-sys` (`expo/ibex` v5/v7) provides no prebuilt archives for those targets.

## Benchmark methodology, latency layers & G1–G5 acceptance gates

- **G1 (Build & Target)** / **G2 (Package Verification via ELF/PE/Mach-O/APK/AAB/WASM inspectors)** / **G3 (Live Hermes → Render Execution)** / **G4 (Paired Statistics & Outlier-Preserving Timing)** / **G5 (Official Zed vs Bounded Android Backend Integrity)**.
- Every live runner executes five explicitly separated measurements:
  1. **Raw framework workload** (`120/120` synchronized HBC-triggered framework callback batches through JSI → Rust Scene → GPUI benchmark `Render` callbacks; this is not real GPUI host input; historical baseline recorded `53,215` Svelte vs `47,137` Solid operations) with outlier tracking (`outliers_gt_50ms`).
  2. **Dynamic GPUI window workload breakdown** (counter, dark/light theme, slide window, `1000`-row keyed reorder, collapse/expand).
  3. **Matched framework-renderer pipeline control** (`60 × 3 = 180` ops: Solid custom renderer + Hermes JSI → `Scene` → GPUI) alongside **matched Rust-side `cavetto-scene-mutation` control** (`60 × 4 = 240` ops).
  4. **Split stress benchmarks**: `timed_burst` (`60` timer-driven 2 ms bursts) vs `immediate_burst` (`120` zero-delay synchronous back-to-back batches measuring queue depth, coalescing rate, and `dropped_or_overwritten: 0`).
  5. **Layered latency breakdown**: `T0 -> T1` (Scene apply), `T0 -> T2` (JSI entry to GPUI `Render` entry), `T2 -> T3` (`Render` body duration), and `T0 -> T3` (JSI entry to `Render` completion). Physical GPU Present / E2E display latency (`T4` / `gpu_present_latency_ms` / `end_to_end_latency_ms`) remains `null`, and physical hardware devices remain excluded from CI acceptance scope.

## Diagnostic workflows & artifacts

- **Historical & active matrix baselines**: [`benchmarks/results/live-hermes.json`](benchmarks/results/live-hermes.json) (`Run 46936065076`, historical R01–R11 baseline), [`benchmarks/results/standard-baseline.json`](benchmarks/results/standard-baseline.json), and [`benchmarks/results/perf-baseline.json`](benchmarks/results/perf-baseline.json). Early `latest.json` and `hermes-rust-apply.json` files in `benchmarks/results/` are retained historical snapshots only.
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
- [Built-in foundation applications & open application ecosystem plan](docs/BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md) — planned product direction; capability protocols and implementation remain pending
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

These documents describe planned architecture. They do not imply that the Host Renderer, bidirectional event bridge or Development Runtime capabilities are already implemented.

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
