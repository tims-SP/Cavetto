# Cavetto Hermes Runtime: Self-Maintenance and Six-Platform Plan

> **Scope after engine selection:** this document applies only to the existing Hermes implementation and historical evidence. The accepted target is [SpiderMonkey](SPIDERMONKEY_RUNTIME_DESIGN.md); new engine work follows the [migration plan](SPIDERMONKEY_RUNTIME_MIGRATION_PLAN.md). Do not pursue a second long-term Hermes roadmap. Necessary maintenance of the current implementation remains valid until replacement is verified.

- **Status:** Transitional maintenance of the existing Hermes implementation only; historical P0–P5 sequencing retained. Current implementation and verification belong to FTR-FRM-008/009.
- **Date:** 2026-12-09
- **Authority:** [AGENTS.md](../AGENTS.md), [Cavetto Runtime Eval Design](CAVETTO_RUNTIME_EVAL_DESIGN.md), [Architecture Decision](ARCHITECTURE_DECISION.md)
- **P0 evidence:** [Hermes Runtime P0 Baseline Audit](HERMES_RUNTIME_P0_BASELINE.md)

## 1. Decision

Cavetto will not adopt Expo Ibex as its long-term Runtime dependency. It will selectively absorb Ibex's proven Hermes build, platform artifact, receipt, linking, and integration techniques. Meta Hermes is the engine source upstream. Cavetto owns its Engine Sys, Runtime API, Host Adapters, six-platform build, tests, and releases.

| Project | Sole responsibility |
|---|---|
| [facebook/hermes](https://github.com/facebook/hermes) | Hermes engine source, JSI, GC, Hermes Compiler, HBC, Debugger API |
| [expo/ibex](https://github.com/expo/ibex) | Reference for build/link/receipt/platform integration; selectively absorbed |
| **Cavetto** | Cavetto-owned Engine Sys, C++/JSI integration, Runtime API, platform Host Adapters, build, tests, and releases |

Accepted rules:

1. Meta Hermes is the only engine source upstream. Native and Web builds use the same pinned Hermes source commit and HBC version.
2. Expo Ibex is a reference upstream, not a long-term Cavetto Runtime dependency.
3. Add one minimal crate, `cavetto-hermes-sys`, to own engine version identity, target mapping, builds, installation, linking, receipts, and verification.
4. Keep the existing `cavetto-hermes-bridge` as the Runtime API foundation. Do not port `ibex2-runtime` as a whole.
5. Native and Web share Hermes source identity and Runtime behavior contracts. Platform binaries, toolchains, and Host Adapters may differ.
6. Production Runtime uses the Full Hermes VM because the accepted Runtime boundary requires `eval_source` on all six platforms. Do not switch to Lean VM merely to reduce size.
7. Continue using `tools/matrix_spec.json` as the single platform-matrix and engine-version configuration authority. Do not add a second Hermes lock file.
8. Application networking and system capabilities remain under Cavetto Capability Registry, Dynamic Permission Engine, and Network Gateway. Do not introduce a second Ibex Host permission/network system.

## 2. Target architecture

~~~text
facebook/hermes (pinned source commit; no routine source patch stack)
             |
             v
      cavetto-hermes-sys
      - source/build identity
      - six-platform target map
      - Native / Emscripten build
      - artifact installation and link closure
      - Receipt / SHA-256 / HBC checks
             |
             v
    Cavetto Hermes Integration
      - shared C++ lifecycle where semantics are identical
      - Native host shim
      - Emscripten host shim
      - JSI host bindings
             |
             v
    cavetto-hermes-bridge
      - HermesBridge
      - SceneRuntime
      - EvalRuntime
      - EvalWorker
             |
             v
    Cavetto Host / Scene / Capability Gateway / Dev Runtime
~~~

### 2.1 Layer boundaries

| Layer | Owns | Does not own |
|---|---|---|
| Hermes Engine | VM, JSI, GC, HBC, Debugger, language built-ins | Application permissions, network authorization, app filesystem, UI |
| cavetto-hermes-sys | Source/build identity, target mapping, artifacts, link closure, receipts, verification | Runtime lifecycle policy, application Host API, Scene |
| C++ Integration | Hermes create/destroy, JSI registration, execution, exceptions, GC, bridge memory ownership | Network permission decisions, app storage policy |
| Rust Runtime Core | Owner-thread lifecycle, execution entry points, Scene/Eval isolation, resource limits | GPUI drawing and OS authorization UI |
| Platform Host Adapter | Platform timers, Worker/thread integration, event callbacks, platform linking | A second JavaScript standard library |
| Cavetto Capability Gateway | Capability registration, authorization, default-deny, HTTP/HTTPS egress, audit | Hermes VM implementation |

Unify the externally observable Runtime contract, error semantics, lifecycle, and conformance tests. Do not force platform internals into one implementation. Native threads and Web Workers may differ behind Host Adapters.

### 2.2 Native and Web build boundary

- Linux, macOS, Windows, iOS, and Android build Hermes static libraries and Cavetto C++/Rust integration with their respective Native toolchains.
- GPUI Web Host/Rust WASM continues to use `wasm32-unknown-unknown`.
- Web Hermes Engine is separately built with Emscripten as `hermes.js + hermes.wasm` and loaded by a dedicated Web Worker.
- Native and Web artifacts are not interchangeable, but share Hermes source commit, HBC version, public Runtime semantics, and conformance tests.
- `wasm32-unknown-unknown` is the GPUI Web Host Rust target; it is not the current Hermes WASM compilation target.

## 3. Module migration decisions

### 3.1 Meta Hermes

| Source | Decision | Treatment |
|---|---|---|
| Hermes VM / GC | Reuse directly | Do not implement a VM or collector |
| JSI | Reuse directly | Keep paired with the Hermes source commit |
| Hermes Compiler / hermesc | Reuse directly | Record compiler identity paired with each engine build |
| HBC format/version | Reuse directly | Verify compiler and Runtime compatibility |
| Debugger API | Reuse directly | Enable through a separate optional Debug build profile |
| ICU / Unicode | Platform configuration | Record actual capabilities and data packages |
| Hermes Native build | Adapt | Reproducible Cavetto-owned recipes and receipts |
| Hermes Emscripten build | Adapt | Keep the proven Full VM path under unified version/toolchain control |
| Hermes source patches | Avoid by default | Allow only a necessary, reproducible, minimal patch with regression coverage |

### 3.2 Expo Ibex

This is a selective migration boundary, not a claim that files have already been copied.

| Ibex module | Decision | Reason |
|---|---|---|
| `hermes-lean-sys` | **Selectively migrate** | Reference target resolution, Receipt verification, static-library selection, link closure, and caching; remove assumptions about the Ibex workspace |
| `hermes-lean-sys-installer` | **Selectively reference** | Reuse validated download/unpack/integrity mechanisms only; first assess whether scripts are sufficient |
| `ibex2::bindings` | **Reference only** | Cavetto already has the JSI bridge surface it needs |
| `ibex2::host` | **Reference only** | Learn provider injection; do not copy a second Host/Grant/Permission system |
| `ibex2::boundary` / grant model | **Do not port** | Cavetto already owns Capability Registry and Dynamic Permission Engine |
| `ibex2::task` / `pool` | **Reference only** | Absorb a bounded mechanism only if an observed scheduling gap appears |
| `ibex2::stdlib` | **Do not port wholesale** | Implement only globals and Host bindings Cavetto currently needs |
| `ibex2::transport` | **Do not port** | Application egress remains under Cavetto Network Gateway |
| `ibex2::kv` / `secrets` | **Do not port** | Storage and secrets belong to Cavetto Host capability providers |
| `ibex2-sqlite` | **Not required** | Not part of Hermes Engine or minimal Runtime |
| `ibex2-runtime` | **Do not port wholesale** | Cavetto already owns Runtime lifecycle, Scene/Eval isolation, and debugging boundaries |
| OXC Loader / TypeScript Loader | **Not required** | Do not embed a general compiler/module-resolution toolchain in Runtime |
| Ibex CLI / Server | **Not required** | Cavetto DevTools owns developer entry points |

### 3.3 Current Cavetto code

| Current path | Decision | Target |
|---|---|---|
| `crates/cavetto-hermes-bridge/Cargo.toml` | Replace dependency | Remove Expo Ibex Git crate dependency; use Cavetto Sys |
| `crates/cavetto-hermes-bridge/build.rs` | Refactor responsibility | Engine resolution/linking move to Sys; Bridge builds its own C++ shim |
| `crates/cavetto-hermes-bridge/src/lib.rs` | Keep and refine | Preserve Rust Runtime APIs and tests; no duplicate Runtime ownership |
| `crates/cavetto-hermes-bridge/src/hermes_shim.cc` | Keep and refine | Native integration; split genuinely shared logic from platform Host behavior |
| `platforms/web/hermes-wasm/hermes_wasm_bridge.cpp` | Keep and refine | Emscripten Host integration; align observable behavior with Native |
| `platforms/web/cavetto-hermes-worker.js` | Keep | Scene/UI Worker lifecycle |
| `platforms/web/cavetto-hermes-eval-worker.js` | Keep | Isolated Eval Worker lifecycle |
| `tools/bench/build_hermes_wasm.py` | Fold into unified build ownership | Keep proven Emscripten recipe; remove hardcoded version and unpinned toolchain discovery |
| `tools/matrix_spec.json` | Keep as configuration authority | Extend with engine identity, target, build-toolchain, and release-artifact metadata |
| `crates/cavetto-scene-mutation` | Keep independent | Scene protocol does not move into Hermes Engine |
| `crates/cavetto-capability-gateway` | Keep independent | Permission and network authorization remain Cavetto-owned |

## 4. Minimal Runtime scope

### 4.1 Required capabilities

| Capability | Requirement |
|---|---|
| Full Hermes VM | Same source identity across six platforms; compatible HBC v99 |
| JSI | In-process calls and Host Functions |
| Runtime lifecycle | Creation, disposal, independent instances |
| HBC execution | Production application loading |
| Host-side eval_source | Development/isolated execution with input and resource bounds |
| Microtask queue | Correct Promise/microtask behavior |
| Timers | setTimeout / clearTimeout |
| Console / Performance | Basic diagnostics and timing |
| Host Event Bridge | Host-to-JS events and JS-to-Scene Mutation |
| Heap / GC | Memory observation, collection, and error handling |
| Runtime isolation | SceneRuntime and EvalRuntime binding separation |
| Debugger | Separate build profile for accepted Scope Debugger requirements |

### 4.2 Explicitly out of scope

- Node.js standard library and its file/network/process APIs.
- Full browser Web API surface.
- Default Fetch/WebSocket network stack.
- Separate Permission/Grant system.
- SQLite, general-purpose KV, and Secrets.
- General package manager, remote module download, full ESM/TypeScript Loader.
- Ibex CLI, Ibex Server, or a second DevTools implementation.
- A second event, Scene, or application state system.

Host capabilities are registered only when required. Missing capabilities return explicit unsupported results; Hermes does not fabricate cross-platform behavior.

### 4.3 Existing Runtime API is the migration starting point

The first migration keeps these existing entry points. Do not create duplicate APIs merely to rename them:

- `HermesBridge`: low-level, thread-affine Hermes/JSI owner.
- `SceneRuntime`: application execution environment with Scene Mutation, Inspector, and normal Host bindings.
- `EvalRuntime`: isolated execution environment; JS-internal eval is off by default while bounded host-side `eval_source` remains available.
- `EvalWorker`: Native worker-thread command queue with honest timeout/recovery semantics.
- Web Scene Worker: current Emscripten Scene execution worker.
- Web Eval Worker: isolated Web Worker.

API convergence should remove duplication and behavior drift, not add another wrapper layer. Every FFI callback must state ownership, thread affinity, re-entry, and destruction ordering.

## 5. Version, artifact, and build authority

Continue using `tools/matrix_spec.json` as the single configuration authority. Do not add a second Hermes-specific lock file.

Every Engine Build Identity must record:

| Field | Purpose |
|---|---|
| Hermes repository | Unique upstream source |
| Hermes source commit/version | Engine source identity |
| HBC version | Compiler/VM bytecode compatibility |
| VM mode | Production Runtime is Full |
| Rust target / Engine target | Platform target identity |
| CMake profile/build flags | Build behavior identity |
| C++ compiler/version | C++ ABI and toolchain identity |
| Rust toolchain / NDK / Apple SDK / MSVC | Platform build identity |
| Emscripten SDK version | Web Engine build identity |
| hermesc version/digest | Compiler identity |
| ICU source/version/data tier/digest | Unicode/Intl data identity |
| Headers/static archives/link closure | Artifact completeness |
| Artifact SHA-256 | Download and cache verification |
| Receipt schema/version | Auditable, reproducible artifact identity |

Receipt records actual build results; Matrix declares expected configuration. They are complementary, not duplicate version systems.

Unified rules:

1. Native and Web are built from the same Hermes source commit.
2. Every artifact explicitly identifies Full VM; do not infer Full/Lean from historical feature names or filenames.
3. hermesc and target VM share the same Hermes source identity; verify HBC compatibility.
4. Platform toolchains may differ, but versions are pinned and recorded.
5. Emscripten version is part of Matrix/build configuration and asserted locally and in CI; do not merely record any emcc version discovered on PATH.
6. Verify SHA-256 and Receipt before linking downloaded artifacts.
7. Android NDK, API level, ABI, and 16 KB page-size settings are recorded with Engine build identity.
8. ICU/Intl is not described by Hermes commit alone; record actual platform behavior and data packages.
9. After migration, Cavetto's artifact resolver determines one explicit artifact identity for every target. Local and CI builds must not silently use different release generations through transient environment overrides.

## 6. Six-platform baseline and support boundary

Current target records and support levels are documented in the [P0 Baseline Audit](HERMES_RUNTIME_P0_BASELINE.md). Keep the existing declared support scope; do not expand into Windows ARM64, Android armeabi-v7a, or other architectures in this plan.

Current target families:
- Linux: x86_64, aarch64.
- macOS: arm64, x86_64.
- Windows: x86_64.
- iOS: arm64 Simulator, x86_64 Simulator artifact, arm64 Device artifact.
- Android: arm64-v8a, x86_64.
- Web: Emscripten Full Hermes WASM; GPUI Web Host remains a separate Rust WASM target.

Always distinguish build/package/run verification. An IPA that packages is not a real-device run; a Simulator artifact is not a verified simulator execution.

## 7. Implementation phases and acceptance

### P0 — Current-state audit and baseline freeze
**Status: complete as a read-only code/document/CI audit.** See [P0 Baseline Audit](HERMES_RUNTIME_P0_BASELINE.md).

Acceptance: record engine commits/HBC/artifact generations/target matrix; verify Native Full VM link path; verify Emscripten path/SDK/CI evidence; record Runtime/spec discrepancies; define migration boundaries. P0 does not claim every Native target passed a clean build.

### P1 — Cavetto Hermes Sys
Goals:
- Add minimal `cavetto-hermes-sys`.
- Move target resolution, artifact installation, Receipt verification, link closure, and HBC checks out of Ibex dependency code.
- Unify Native Full VM artifact identity across current supported targets; Android must not depend on separate v7 environment overrides.
- Put Emscripten under the same version authority as Native.
- Remove Expo Ibex Git dependency from `cavetto-hermes-bridge` when migration is complete.

Acceptance:
- Every supported Native target resolves to a Cavetto-verified Full VM artifact.
- hermesc and Full VM HBC identity match.
- Web Emscripten output has complete manifest/Receipt.
- Clean-cache builds are reproducible; corrupted/untrusted artifacts are rejected.
- Runtime does not depend on Ibex installer/runtime crates.

### P2 — Engine Integration and JSI convergence
Goals: compare duplicated Native/Web C++ bridge logic; extract only genuinely shared lifecycle/configuration/execution/exception/GC behavior; keep platform callbacks, threading/Worker, clocks, and browser JS interop in Host Adapters; align C ABI semantics without forcing identical physical ABI implementations.

Acceptance: consistent create/destroy/HBC/source/exception/GC/Heap behavior on six platforms; FFI ownership, re-entry, destruction tests; Debugger does not contaminate default Release.

### P3 — Runtime Core and Host Adapters
Goals: converge the authoritative implementation behind HermesBridge/SceneRuntime/EvalRuntime/EvalWorker; freeze Owner Thread and no-concurrent/re-entrant VM call rules; unify Console/Performance/Timers/Microtasks/Runtime state semantics; make Native thread/worker and Web Worker differences explicit; keep network/OS capabilities behind Cavetto Gateway.

Acceptance: same Runtime Conformance Tests on six platforms; Scene/Eval boundary assertions; deterministic errors/cancellation/timeouts/destruction/recreation.

### P4 — Six-platform build, behavior, and performance verification
Goals: cover every supported Matrix target at its declared verification level; test HBC, eval_source, microtasks, timers, exceptions, GC, OOM, isolation, events/Mutation, Debugger; cover Unicode/Intl differences; record package size, cold start, latency, memory, and performance.

Acceptance: build/package/run for every target declared supported_build_package_run; build/package only for targets declared supported_build_package; consistent critical behaviors with explicit contracts for differences; unverified targets remain unverified.

### P5 — Upstream synchronization and release maintenance
Goals: freeze Meta Hermes synchronization procedure; each source upgrade produces a change inventory, rebuilds six-platform artifacts and runs Conformance; maintain Cavetto publishing/Receipts/SHA/cache rules; remove replaced Ibex high-level dependencies and obsolete build paths.

Acceptance: one traceable Engine source identity; upgrades require artifact/HBC/Receipt/Conformance/performance verification, not a one-string edit; normal Cavetto builds no longer require Expo Ibex Cargo Git dependency or Runtime packages.

## 8. Out of scope

- GPUI/Zed upgrades or renderer redesign.
- Framework implementation and state-library choices.
- Rewriting Hermes VM, GC, JSI, or Hermes Compiler.
- Node.js compatibility layer, complete browser API, or generic JS standard library.
- Redesign of Capability Gateway, Permission Center, or Network Gateway.
- New package manager, remote module distribution, or user-facing features.
- Expanding CPU architecture support beyond the current Matrix.

## 9. Decision-change criteria

Change this plan only when current product requirements, a failing platform build/behavior test, or a Hermes upstream change provides evidence that the boundary is wrong. Do not expand Runtime merely because Ibex contains more features.
