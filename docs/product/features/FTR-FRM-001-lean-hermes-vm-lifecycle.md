# FTR-FRM-001 — Full Hermes VM Lifecycle & Eval Boundary

> **Runtime transition:** [SpiderMonkey target architecture](../../SPIDERMONKEY_RUNTIME_DESIGN.md) is the accepted next-generation engine decision (FTR-FRM-010); [migration and gates](../../SPIDERMONKEY_RUNTIME_MIGRATION_PLAN.md) govern implementation order. The Hermes/HBC/JSI specifics below describe the existing implementation and evidence, not the target engine. Preserve applicable behavior and security boundaries; replace engine-specific mechanisms and re-verify them at cutover.

- **Catalog Record (SSOT):** [`catalog.json`](../catalog.json) (`FTR-FRM-001`)
- **Domain:** [`Framework Runtime`](../domains/framework-runtime.md)

> Do not duplicate status, dependency lists, component paths, or CI evidence tables in this file; [`catalog.json`](../catalog.json) is the sole source of truth for metadata.

## 1. Purpose

Provide a deterministic, thread-affine, in-process **Full Hermes VM** lifecycle across native, mobile, and Web/WASM targets (`DEP_HERMES_LEAN_ARCHIVE` natively via `expo/ibex` and Full `hermesvm_a` Emscripten WASM on Web), supporting both precompiled `HBC v99` (`eval_hbc`) and host-controlled dynamic JS evaluation (`eval_source`) while isolating JS execution from Rust rendering and separating `SceneRuntime` from isolated `EvalRuntime` / `EvalWorker` instances.

## 2. Actors & Scenarios

- **Framework Runners (`Native`, `Mobile`, `Web`)**: Instantiate `SceneRuntime` / `HermesBridge` (or Web `cavetto-hermes-worker.js` with `isolated = 0`), install host globals (`bootstrap.js`), evaluate framework HBC `v99` bundles, and invoke `click.hbc` / `dynamic_step.hbc` / `matched_step.hbc`.
- **Isolated Eval Consumers (`EvalRuntime` / `EvalWorker` / `cavetto-hermes-eval-worker.js`)**: Instantiate an isolated Full Hermes VM (`install_runtime_shims` natively; `isolated = 1` on Web) with configurable heap bounds, `max_source_bytes`, default `withEnableEval(false)`, and zero UI/Scene/Capability bindings.
- **Future Event Bridge (`FTR-INP-002`) & Scope Debugger (`FTR-DEV-005`)**: Depend on `HermesBridge`'s owner-thread affinity and strict non-reentry boundary during `eval_hbc` and `eval_source`.

## 3. Preconditions

- `HERMESC_PATH` and paired Full `hermes-lean-sys` (`expo/ibex` `24cd0ae8cdd20106bed04cd3a4a2378d1dd81995` v5, `DEP_HERMES_LEAN_ARCHIVE`) are linked natively; Web builds `hermesvm_a` (`libhermesvm_a.a`) via `tools/bench/build_hermes_wasm.py`.
- Bytecode payloads carry valid Hermes `v99` headers (`\xc6\x1f\xbc\x03`).

## 4. Behavior & Lifecycle

1. **Runtime Creation (`cavetto_hermes_create_with_config` / `cavetto_hermes_wasm_create`)**: Configures `RuntimeConfig` with configurable `withEnableEval(enable_eval)` (default `false`), `withMicrotaskQueue(true)`, `withAsyncBreakCheckInEval(true)`, `withES6BlockScoping(true)`, and optional `GCConfig` heap limits (`init_heap_mb`, `max_heap_mb`) via `makeHermesRuntimeNoThrow`.
2. **Thread Affinity**: Historically `HermesBridge` (`crates/cavetto-hermes-bridge/src/lib.rs`, retired in SM7) held `PhantomData<Rc<()>>` (`!Send`, `!Sync`), confining all VM calls to the foreground owner thread or dedicated `cavetto-eval-worker` thread.
3. **Two-Tier Binding Installation**:
   - `SceneRuntime::new` boxed `MutationState` and installed JSI `cavettoEmit` / `cavettoEmitBinary` (`apply_mutation_batch`), `requestAnimationFrame`, and base runtime shims before evaluating bytecode.
   - `EvalRuntime::new` installed only `install_runtime_shims` (`console`, `performance`, `queueMicrotask`, `setTimeout`/`clearTimeout`, `cavettoVmProof`), leaving `cavettoEmit`, `cavettoEmitBinary`, `requestAnimationFrame`, `__cavettoInspectorPublish`, and `__cavettoCapabilityCall` undefined.
4. **Synchronous Evaluation & Timing**: `eval_hbc` / `eval_hbc_timed` and `eval_source` executed synchronously; `cavettoEmit` callbacks recorded `T0` (`t0_jsi_entry`), decoded and applied batches to `Scene`, and recorded `T1` (`t1_scene_commit`).
5. **Drop Order Safety**: Historically `SceneRuntime` (`crates/cavetto-hermes-bridge/src/lib.rs`, retired in SM7) explicitly dropped `HermesBridge` before `Box<MutationState>` so the JSI closure was destroyed prior to freeing `user_data`.

## 5. Inputs / Outputs

- **Inputs**: Compiled HBC `v99` byte slices (`&[u8]`) or bounded UTF-8 JS source slices (`&[u8]` + `source_url`).
- **Outputs**: Evaluated string result or structured error string; `eval_total_us` and optional `PendingTiming` (`t0_jsi_entry`, `t1_scene_commit`, `apply_us`).

## 6. Failure Semantics & Constraints

- **Panic Containment**: `apply_mutation_batch` wraps callback execution in `catch_unwind(AssertUnwindSafe(...))` across the C++ FFI boundary, storing errors in `MutationState::error` and returning non-zero status codes (`1` for application/JSON error, `2` for Rust panic).
- **In-JS `eval()` Policy**: Ordinary application execution defaults to disabled. Isolated EvalWorker may enable it explicitly; authorized development SceneRuntime host-side eval_source is permitted. Development-only JS-internal eval opt-in may be supported where needed and verified. Production defaults and isolated binding separation remain unchanged.
- **Honest Timeout Semantics**: Native `EvalWorker` enforces a soft wall-clock timeout by returning `eval_timeout` and detaching/replacing the stuck worker; Web `cavetto-hermes-eval-worker.js` supports hard termination via `worker.terminate()`.
- **Debugger Feature Gating**: `HERMES_ENABLE_DEBUGGER` remains gated on `scope-debug` (`FTR-DEV-005`) / Web `--enable-debugger`, independent of Full VM compiler support.

## 7. Acceptance Criteria

- Persistent `SceneRuntime` evaluates `bootstrap.hbc`, framework app HBC, `click.hbc`, `dynamic_step.hbc`, and `matched_step.hbc` across all 6 targets with `live_hermes_vm: true` and `live_jsi_to_gpui: true`.
- Isolated `EvalRuntime` / `EvalWorker` and Web `cavetto-hermes-eval-worker.js` evaluate dynamic JS source via `eval_source` without exposing `cavettoEmit`, Inspector, or Capability Gateway bindings, while enforcing `withEnableEval`, `max_source_bytes`, heap bounds, and timeout recovery.
- Malformed JSI payloads fail cleanly without panicking across C++ FFI or corrupting `Scene`.
- Supported targets build and execute cleanly while `windows-arm64` and `android-armeabi-v7a` remain explicitly `unsupported` in `tools/matrix_spec.json`.
