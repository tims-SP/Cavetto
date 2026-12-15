# Cavetto Runtime — Dynamic Eval & Execution Boundary Design

> **Runtime transition:** [SpiderMonkey target architecture](SPIDERMONKEY_RUNTIME_DESIGN.md) is the accepted next-generation engine decision (FTR-FRM-010); [migration and gates](SPIDERMONKEY_RUNTIME_MIGRATION_PLAN.md) govern implementation order. The Hermes/HBC/JSI specifics below describe the existing implementation and evidence, not the target engine. Preserve applicable behavior and security boundaries; replace engine-specific mechanisms and re-verify them at cutover.

- **Status:** Current execution contract. Implementation and verification in FTR-FRM-001/008/009.
- **Product owner:** Cavetto Runtime (`DOM-FRM`).
- **Runtime:** Full Hermes VM (`expo/ibex` v5 / upstream `d412d3bd`, `HBC v99` + on-device JS compiler across all 6 targets).
- **Scope authority:** This document freezes the authoritative **Cavetto Runtime** `eval` boundary. Upper-layer products, compiler tooling, resource lifecycle and UI presentation are outside this contract; their owners may design them independently without changing the isolation boundary.

## 1. Purpose and Frozen Boundary

Cavetto Runtime provides a unified, deterministic Hermes execution substrate across all six targets (`Linux`, `macOS`, `Windows`, `iOS`, `Android`, and `Web`). While precompiled `HBC v99` remains the standard production UI bundle format, Cavetto Runtime also exposes a bounded, host-controlled `eval_source` capability for dynamic JavaScript evaluation (for example, to support future upper-layer developer tools, scripting, or optional TypeScript analysis modules without building a second JS runtime).

**What this design covers (Cavetto Runtime core only):**

1. **Full Hermes VM across all 6 targets**: Native links `DEP_HERMES_LEAN_ARCHIVE` unconditionally (`crates/cavetto-hermes-bridge/build.rs`), and Web builds `hermesvm_a` (`tools/bench/build_hermes_wasm.py`) with `_cavetto_hermes_wasm_eval_source` exported (`platforms/web/hermes-wasm/hermes_wasm_bridge.cpp`).
2. **Explicit separation between host `eval_source()` and JS `eval()`**: Full Hermes host-side source execution is available independently of JS-internal eval/new Function. Ordinary application execution defaults to disabled JS-internal eval; explicit isolated or authorized development-only opt-in may enable it where the pinned engine supports it. See §1.1.
3. **Two-tier host-binding isolation**: `SceneRuntime` (UI/Scene thread) retains UI/Scene mutation and Capability bindings; isolated `EvalRuntime` / `EvalWorker` (Native) and `cavetto-hermes-eval-worker.js` (`isolated = true` on Web) receive **only** base runtime shims (`console`, `performance.now`, `queueMicrotask`, bounded `setTimeout`/`clearTimeout`, `cavettoVmProof`) and **zero** UI, Scene, Inspector, or Capability Gateway globals.
4. **Explicit resource and timeout bounds**: Configurable GC heap limits (`init_heap_mb`, `max_heap_mb`), source byte caps (`max_source_bytes`), and honest platform-specific timeout semantics.

**What was outside the original Runtime deliverable (not a prohibition on future features):**

- User-facing application shell and product naming (owned by the product and naming documents).
- Any TypeScript compiler bundling (`@typescript/typescript6`), `CompilerHost`, `lib.*.d.ts` packaging, or TypeScript analysis dispatcher.
- Any remote download, optional-resource cache lifecycle, manifest distribution server, or file-picker UI.
- Any `DOM-ECO` package manager, plugin system, or DevTools / Dev Runtime RPC endpoint (`cavetto-dev-runtime` / `cavetto-dev-mcp`).
- Upstream engine maintenance (owned by the Hermes maintenance policy).

### 1.1 Trusted development execution

An explicitly enabled, authenticated Development Session grants its authorized Controller/Owner full target-application JavaScript execution (including host eval_source and paused-frame evaluation), variable/state mutation, temporary function/code changes, and diagnostic experiments supported by the actual engine. Do not require every experiment to be pre-registered or typed at the application level. Keep the transport, target/session authorization, owner-thread execution, resource accounting, provenance and honest results explicit. This is a trusted development-only capability, not a production application API, not an Observer capability, and not authorization for another app or unrelated OS resources. Ordinary application execution remains HBC-first; the isolated EvalWorker remains isolated. The DevTools control plane owns authorization and receipts; this does not change normal production SceneRuntime loading, JS-internal eval defaults or isolated EvalWorker bindings. Host-controlled evaluation of the actual selected SceneRuntime is permitted in an explicitly enabled development session, because isolated workers cannot inspect or mutate that live application's state. Do not silently reroute such requests to an isolated VM or claim that this feature is verified without platform evidence.

## 2. Runtime Topology & Two-Tier Isolation

Cavetto Runtime separates **UI/Scene execution** from **isolated dynamic eval execution**:

> **Historical Hermes Design (superseded by SM7):** Active runtime evaluation and isolated worker architecture live in [SpiderMonkey Runtime Design](SPIDERMONKEY_RUNTIME_DESIGN.md). The entries below document the retired Hermes topology using historical file paths.

| Dimension | `SceneRuntime` (UI / Scene Host) | Isolated Eval (`EvalRuntime` / `EvalWorker` / Web Eval Worker) |
|---|---|---|
| **Native Entry** | `SceneRuntime` (`crates/cavetto-hermes-bridge/src/lib.rs`, retired in SM7) | `EvalRuntime` / `EvalWorker` (`crates/cavetto-hermes-bridge/src/lib.rs`, retired in SM7) |
| **Web WASM Entry** | `platforms/web/cavetto-hermes-worker.js` (`isolated = 0`, retired in SM7) | `platforms/web/cavetto-hermes-eval-worker.js` (`isolated = 1`, retired in SM7) |
| **Thread / Worker** | UI / Scene owner thread (`!Send + !Sync`) | Dedicated worker thread (`cavetto-eval-worker`) or dedicated Web Worker |
| **VM Engine** | Full Hermes VM (`HBC v99` + `eval_source`) | Full Hermes VM (`HBC v99` + `eval_source`) |
| **`withEnableEval`** | false in ordinary execution; explicit development-only opt-in where supported and verified | false by default; configurable per instance by host (enable_eval) |
| **UI / Capability Globals** | `cavettoEmit`, `cavettoEmitBinary`, `requestAnimationFrame`, `__cavettoInspectorPublish`, `__cavettoCapabilityCall`, `cavettoResetHostScene` | **None** (strictly omitted at C++/WASM binding time) |
| **Base Runtime Shims** | `console`, `performance.now`, `queueMicrotask`, `setTimeout`/`clearTimeout`, `cavettoVmProof` | `console`, `performance.now`, `queueMicrotask`, `setTimeout`/`clearTimeout`, `cavettoVmProof` |

### 2.1 Why base shims are decoupled from `install_mutation_sink`

Previously, `hermes_shim.cc` (`crates/cavetto-hermes-bridge/src/hermes_shim.cc`) installed `console`, `performance`, `queueMicrotask`, and `setTimeout` only inside `cavetto_hermes_install_mutation_sink`, and `hermes_wasm_bridge.cpp` (`platforms/web/hermes-wasm/hermes_wasm_bridge.cpp`) installed `cavettoEmit` and `__cavettoCapabilityCall` unconditionally in `cavetto_hermes_wasm_create`.

Both bridges now separate base runtime shims from UI/Scene/Capability bindings:

- **Native:** `cavetto_hermes_install_runtime_shims` installs only base shims (`console`, `performance.now`, `queueMicrotask`, `setTimeout`/`clearTimeout`, `cavettoVmProof`), while `cavetto_hermes_install_mutation_sink` adds `cavettoEmit`, `cavettoEmitBinary`, `requestAnimationFrame`, and calls the shared base-shim helper.
- **Web WASM:** `cavetto_hermes_wasm_create(init_heap_mb, max_heap_mb, enable_eval, isolated)` skips `self`/`window`, `cavettoEmit`, `cavettoEmitBinary`, `__cavettoInspectorPublish`, `__cavettoCapabilityCall`, `requestAnimationFrame`, `__cavettoAsyncDone`, and `cavettoResetHostScene` whenever `isolated != 0`.

## 3. Native and Web Interface Contracts

### 3.1 Native (`crates/cavetto-hermes-bridge`)

- **`HermesRuntimeConfig`**: `{ init_heap_mb: u32, max_heap_mb: u32, enable_eval: bool }`.
- **`HermesBridge::new_with_config(config)`**: creates a Full Hermes VM via `cavetto_hermes_create_with_config`, configuring `GCConfig::Builder()` (`withInitHeapSize` / `withMaxHeapSize`) when non-zero and `RuntimeConfig::Builder().withEnableEval(config.enable_eval)`.
- **`HermesBridge::install_runtime_shims()`**: installs non-UI base globals only.
- **`EvalLimits`**: `{ init_heap_mb, max_heap_mb, max_source_bytes, enable_eval, timeout }` (defaults: `8 MiB` init, `64 MiB` max heap, `2 MiB` source cap, `enable_eval: false`, `5s` timeout).
- **`EvalRuntime`**: thread-affine isolated VM enforcing empty-source and `max_source_bytes` rejection before crossing FFI.
- **`EvalWorker`**: dedicated worker thread (`cavetto-eval-worker`) exposing `eval_source`, `eval_hbc`, `call_global`, `heap_stats_json`, and `reset`.

### 3.2 Web WASM (`hermes_wasm_bridge.cpp` & `build_hermes_wasm.py`)

- **Build target:** `tools/bench/build_hermes_wasm.py` (retired in SM7) compiled upstream Hermes target `hermesvm_a` (`libhermesvm_a.a`, Full VM with JS compiler) instead of `hermesvmlean_a`, exported `_cavetto_hermes_wasm_eval_source`, and recorded `"vm_mode": "full"` and `"eval_source_supported": true` in `manifest.json`.
- **C exports:**
  - `cavetto_hermes_wasm_create(init_heap_mb, max_heap_mb, enable_eval, isolated)`
  - `cavetto_hermes_wasm_eval_source(handle, bytes, len, source_url)` -> JSON `{ ok, eval_us, result, proof }` or `{ ok: false, failure_kind, error }`.
- **Worker boundary:** `platforms/web/cavetto-hermes-eval-worker.js` ran an isolated Full Hermes WASM VM (`isolated = 1`) completely separate from `platforms/web/cavetto-hermes-worker.js` (`isolated = 0` UI preview worker).

### 3.3 `call_global` and `eval_source` serialization contract

Both Native `cavetto_hermes_call_global` (`crates/cavetto-hermes-bridge/src/hermes_shim.cc`) and Web `cavetto_hermes_wasm_call_global` (`platforms/web/hermes-wasm/hermes_wasm_bridge.cpp`) parse `arg_json` via `JSON.parse()` and stringify the return value via `ret.toString(rt)`. Any JS function invoked through `call_global` that returns structured data **must** explicitly return a `JSON.stringify(...)` string (returning a plain JS object yields `"[object Object]"`).

## 4. Security, Resource Bounds, and Honest Timeout Semantics

1. **Heap & Input Caps:** Both Native and Web enforce `init_heap_mb`, `max_heap_mb` (`JSOutOfMemoryError` caught cleanly across FFI/WASM), and `max_source_bytes` (rejected before allocating in C++/WASM).
2. **Honest Timeout Semantics:**
   - **Web (`cavetto-hermes-eval-worker.js`):** The browser host enforces **hard termination** via `worker.terminate()` on timeout and respawns a fresh isolated worker.
   - **Native (`EvalWorker`):** Synchronous C++ Hermes execution (`evaluateJavaScript`) cannot be safely interrupted across arbitrary release builds without an explicit Hermes timeout/async-break hook (`trigger_async_pause` is compiled only under `HERMES_ENABLE_DEBUGGER`). Native `EvalWorker` therefore enforces a **soft wall-clock deadline**: on timeout, it returns `eval_timeout` immediately, detaches the stuck worker without blocking `.join()`, and spawns a fresh isolated worker on the next request. Do not claim Native preemptive hard-kill unless a pinned Hermes timeout interrupt hook is implemented and verified.
3. **In-Process Isolation Disclaimer:** `EvalRuntime` and `cavetto-hermes-eval-worker.js` provide logical VM/binding isolation (no UI/Capability access), not an OS-process security sandbox against hostile native exploits or unbounded synchronous CPU loops on Native.

## 5. Relationship to Historical Baselines & `FTR-FRM-001`

Switching Cavetto Runtime globally from Lean VM (`hermesvmlean_a` / `DEP_HERMES_LEAN_LEAN_ARCHIVE`) to Full Hermes VM (`hermesvm_a` / `DEP_HERMES_LEAN_ARCHIVE`) intentionally increases binary/WASM footprint to provide on-device `eval_source` across all 6 targets. Existing `P11` standalone package-size and cold-start baselines ([`EXECUTION_STATUS.md`](./EXECUTION_STATUS.md)) and [`FTR-FRM-001`](./product/features/FTR-FRM-001-lean-hermes-vm-lifecycle.md) must be re-baselined in CI against Full Hermes VM artifacts.

## 6. Acceptance Criteria (Runtime Boundary)

1. Native `cavetto-hermes-bridge` links Full Hermes VM (`DEP_HERMES_LEAN_ARCHIVE`) across all profiles (`scope-debug` remains solely for `HERMES_ENABLE_DEBUGGER=1`).
2. `EvalRuntime` evaluates JS source strings via `eval_source` with `console`, `performance.now`, `queueMicrotask`, `setTimeout`, and `cavettoVmProof` (`vmMode: "full"`, `evalSourceSupported: true`), and verifies `cavettoEmit`, `cavettoEmitBinary`, `requestAnimationFrame`, `__cavettoInspectorPublish`, and `__cavettoCapabilityCall` are all `undefined`.
3. Verify withEnableEval(false) rejects JS-internal eval/new Function while host-side source evaluation works. Verify explicit enablement only for configured isolated or authorized development instances, and absence from ordinary production control.
4. `max_source_bytes` and `max_heap_mb` bounds reject oversized inputs / OOM cleanly without crashing the host process.
5. `EvalWorker` returns `eval_timeout` on runaway synchronous JS without hanging the caller and executes subsequent requests cleanly on a recreated worker.
6. Web `build_hermes_wasm.py` builds `hermesvm_a` (`vm_mode: "full"`), exports `_cavetto_hermes_wasm_eval_source`, and `cavetto-hermes-eval-worker.js` runs isolated (`isolated = 1`) from the UI worker.

### SpiderMonkey development implementation

Native [Runtime::eval_isolated](../crates/cavetto-spidermonkey/src/native.rs) uses the same worker startup and interrupt path with a fresh context and no application endpoint. It accepts nonempty UTF-8 source up to 2 MiB, sets a 64 MiB JS heap limit and uses the Runtime turn budget. It returns the synchronous JS string result after a job checkpoint. There is no application global, UI mutation, capability, Inspector, native logging or timer binding. Nested string compilation stays disabled. The worker joins on return, including after an interrupt. The [real-worker regression](../crates/cavetto-spidermonkey/tests/runtime.rs) exercises isolation, interruption and a subsequent clean evaluation alongside two live applications. This is a native host API. Browser isolated evaluation, public SDK parity and hard process memory containment remain unverified for this engine.
