# Hermes GPUI six-platform comparison (Svelte 5 versus Solid)

`main` aligns official GPUI targets onto Zed `v1.30.2`, runs native Hermes in Lean VM (`link-lean`) and browser Hermes in WASM, uses typed `Mutation` enum with transactional batch rollback (`crates/ui-mutation`), integrates official Zed `gpui_ios`, builds Release OS × CPU architecture packages across all six platforms via a single same-SHA matrix workflow (`.github/workflows/six-platform-matrix.yml`), and enforces G1–G5 acceptance gates (`tools/matrix_spec.json`, `tools/verify_package.py`, `tools/collect_matrix.py`).

## Current implemented scope

- **Frameworks**: Svelte 5.59 experimental custom renderer ([`apps/svelte`](apps/svelte), [`renderers/svelte.js`](renderers/svelte.js)) and SolidJS 1.9.15 universal renderer ([`apps/solid`](apps/solid), [`renderers/solid.js`](renderers/solid.js)), compiled to HBC (`v99`) from `HEAD` on every CI run.
- **Native & Web Hermes**: `expo/ibex` (`24cd0ae8cdd20106bed04cd3a4a2378d1dd81995` v5 + `hermes-vanilla-d412d3bd8512-v7` for Android `x86_64`, upstream Hermes `d412d3bd851278712c20cca25d094e32641a0465`) using `hermes-lean-sys` with `features = ["link-lean"]` natively and Emscripten WASM in Chromium.
- **Mutation engine**: `crates/ui-mutation` provides a typed `Mutation` enum (`Create`, `Insert`, `Remove`, `Text`, `Attribute`, `Event`) with positional JSON array + tagged object decoding, transactional batch rollback on failure, deep-tree/adversarial validation tests, and matched control batch helpers.
- **Official Zed GPUI (`v1.30.2`)**: Linux (`x86_64`, `aarch64`), Windows (`x86_64`), macOS (`arm64`, `x86_64` + Universal `lipo`), Web (`wasm32`, `gpui_web`), and iOS (`arm64-sim` live, `x86_64-sim` packaged, `arm64-device` unsigned `.ipa` via `crates/gpui_ios`).
- **Android independent backend (`gpui-mobile` / `gpui-pre 0.3.6`)**: Zed `v1.30.2` does not ship `gpui_android`; Android builds signed Release APKs (`arm64-v8a` + native `x86_64`) and multi-ABI Release `.aab` packages verified via `aapt2`/`apksigner`/`jarsigner`, and executes both ABIs in KVM Android 35 emulator CI (see [docs/ANDROID_GPUI_PORTING.md](docs/ANDROID_GPUI_PORTING.md)).
- **Explicitly Unsupported targets**: `windows-arm64` (`aarch64-pc-windows-msvc`) and `android-armeabi-v7a` (`armv7-linux-androideabi`) are marked `unsupported` in `tools/matrix_spec.json` because `hermes-lean-sys` (`expo/ibex` v5/v7) provides no prebuilt archives for those targets.

## Benchmark methodology, latency layers & G1–G5 acceptance gates

- **G1 (Build & Target)** / **G2 (Package Verification via ELF/PE/Mach-O/APK/AAB/WASM inspectors)** / **G3 (Live Hermes → Render Execution)** / **G4 (Paired Statistics & Outlier-Preserving Timing)** / **G5 (Official Zed vs Bounded Android Backend Integrity)**.
- Every live runner executes five explicitly separated measurements:
  1. **Raw framework workload** (`120/120` synchronized HBC-triggered framework callback batches through JSI → Rust Scene → GPUI benchmark `Render` callbacks; this is not real GPUI host input; preserves each framework's natural mutation count: `53,215` Svelte vs `47,137` Solid operations) with outlier tracking (`outliers_gt_50ms`).
  2. **Dynamic GPUI window workload breakdown** (counter, dark/light theme, slide window, `1000`-row keyed reorder, collapse/expand via `dynamic_step.hbc`).
  3. **Matched framework-renderer pipeline control** (`60 × 3 = 180` ops via `matched_step.hbc`: real Svelte vs Solid custom renderers + Hermes JSI → `Scene` → GPUI) alongside **matched Rust-side `ui-mutation` control** (`60 × 4 = 240` ops).
  4. **Split stress benchmarks**: `timed_burst` (`60` timer-driven 2 ms bursts) vs `immediate_burst` (`120` zero-delay synchronous back-to-back batches measuring queue depth, coalescing rate, and `dropped_or_overwritten: 0`).
  5. **Layered latency breakdown**: `T0 -> T1` (Scene apply), `T0 -> T2` (JSI entry to GPUI `Render` entry), `T2 -> T3` (`Render` body duration), and `T0 -> T3` (JSI entry to `Render` completion). Physical GPU Present / E2E display latency (`T4` / `gpu_present_latency_ms` / `end_to_end_latency_ms`) remains `null`, and physical hardware devices remain excluded from CI acceptance scope.

## Diagnostic workflows & artifacts

- **Authoritative matrix baseline**: [`benchmarks/results/live-hermes.json`](benchmarks/results/live-hermes.json) (`Run 46936065076`, strictly validated by `tools/collect_matrix.py`). Early `latest.json` and `hermes-rust-apply.json` files in `benchmarks/results/` are retained historical snapshots only.
- **Targeted Apple Metal Present Probe**: retired `.github/workflows/t4-gpu-present-probe.yml` (tools [`tools/patch_zed_apple_present.py`](tools/patch_zed_apple_present.py) and [`tools/extract_apple_present.py`](tools/extract_apple_present.py)) separated CPU `Render` from Metal GPU completion, `addPresentedHandler:` compositor latency, and iOS Simulator `GPUStartTime`/`targetPresentationTimestamp` diagnostics.
- **Unified Six-Platform × Four-Framework Standard CI**: [`.github/workflows/gpui-cross-platform-runtime.yml`](.github/workflows/gpui-cross-platform-runtime.yml) runs Gate 1 (`PR`/`push` Linux + Chrome WASM + TypeScript 4-framework/66-component UIKit contract & parity) and Gate 2 (full 6-platform live execution across `gpui_linux`, `gpui_macos`, `gpui_windows`, `gpui_web`, `gpui_ios`, and `crates/gpui_android`, aggregated by [`tools/collect_standard_baseline.py`](tools/collect_standard_baseline.py)).
- **Interactive Runner SSH Debug**: [`.github/workflows/ssh-debug.yml`](.github/workflows/ssh-debug.yml) opens an ephemeral Tailscale + public-key-only native `sshd` session on `macos-15`, `ubuntu-24.04`, `ubuntu-24.04-arm`, or `windows-latest` using repository secret `TS_API_KEY` and optional dispatch `ssh_public_key` (`prep_mode`: `none` | `zed_hbc` | `target_ready`, stop cleanly via `touch ~/STOP_DEBUG` to preserve Rust/Tailscale caches). See [docs/SSH_DEBUG_GUIDE.md](docs/SSH_DEBUG_GUIDE.md) for the step-by-step runbook (including rootless container connection).

See [the iterative testing and debugging guide](docs/ITERATIVE_TESTING_AND_DEBUGGING.md), [docs/ARCHITECTURE_DECISION.md](docs/ARCHITECTURE_DECISION.md), [docs/FRAMEWORK_COMPARISON_ANALYSIS.md](docs/FRAMEWORK_COMPARISON_ANALYSIS.md), [docs/T4_GPU_PRESENT_VALIDATION.md](docs/T4_GPU_PRESENT_VALIDATION.md), [docs/EXECUTION_STATUS.md](docs/EXECUTION_STATUS.md), [docs/ANDROID_GPUI_PORTING.md](docs/ANDROID_GPUI_PORTING.md), [docs/SSH_DEBUG_GUIDE.md](docs/SSH_DEBUG_GUIDE.md), and [docs/ACCEPTANCE.md](docs/ACCEPTANCE.md) for detailed status, decisions, and evidence constraints.

## GPUI Agent GUI development runtime

The target development architecture extends the same GPUI/Hermes runtime with self-owned inspection, debugging, Test Control and Scenario capabilities. It does not depend on third-party DevTools, CDP or browser automation products.

- [Iterative testing and debugging guide](docs/ITERATIVE_TESTING_AND_DEBUGGING.md)
- [Accepted GUI testing, debugging and iteration plan](docs/GUI_TESTING_DEBUGGING_ITERATION_PLAN.md)
- [Remote debugging for Agent](docs/REMOTE_DEBUGGING_DESIGN.md)
- [Agent GUI runtime architecture](docs/AGENT_GUI_RUNTIME_ARCHITECTURE.md)
- [Built-in foundation applications & open application ecosystem plan](docs/BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md) — planned product direction; capability protocols and implementation remain pending
- [Application ecosystem architecture](docs/APPLICATION_ECOSYSTEM_ARCHITECTURE.md) — proposed in-runtime contracts for provider-owned operations, surfaces, data models, resources, and composition
- [Host-first platform API design](docs/PLATFORM_NATIVE_API_DESIGN.md)
- [Network Gateway design](docs/NETWORK_GATEWAY_DESIGN.md)
- [Platform capability investigation inventory](docs/PLATFORM_CAPABILITY_INVENTORY.md)
- [Framework Host contract](docs/FRAMEWORK_HOST_CONTRACT.md)
- [Development Runtime design](docs/DEVELOPMENT_RUNTIME_DESIGN.md)
- [Persistent evidence store design](docs/PERSISTENT_EVIDENCE_STORE_DESIGN.md)
- [Agent Operation Result 0.2 schema](schemas/agent/0.2/operation-result.schema.json)
- [Development Runtime Scenario Result 0.1 schema](schemas/dev-runtime/0.1/scenario-result.schema.json)
- [Development Runtime Evidence Status 0.1 schema](schemas/dev-runtime/0.1/evidence-status.schema.json)
- [D0 Hermes scope-debugger feasibility report](docs/D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md)
- [D0 Hermes scope-debugger execution plan](docs/D0_HERMES_SCOPE_DEBUGGER_EXECUTION_PLAN.md)
- [Implementation plan and acceptance gates](docs/AGENT_GUI_RUNTIME_PLAN.md)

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
