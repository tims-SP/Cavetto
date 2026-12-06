# FTR-FRM-001 — Lean Hermes VM Lifecycle

- **Catalog Record (SSOT):** [`catalog.json`](../catalog.json) (`FTR-FRM-001`)
- **Domain:** [`Framework Runtime`](../domains/framework-runtime.md)

> Do not duplicate status, dependency lists, component paths, or CI evidence tables in this file; [`catalog.json`](../catalog.json) is the sole source of truth for metadata.

## 1. Purpose

Provide a deterministic, thread-affine, in-process Hermes JavaScript VM lifecycle across native, mobile, and Web/WASM targets (`hermes-lean-sys` `link-lean` natively via `expo/ibex` and Emscripten WASM on Web), avoiding out-of-process JSON-RPC overhead while isolating JS execution from Rust rendering.

## 2. Actors & Scenarios

- **Framework Runners (`Native`, `Mobile`, `Web`)**: Instantiate `SceneRuntime` / `HermesBridge`, install host globals (`bootstrap.js`), evaluate framework HBC `v99` bundles, and invoke `click.hbc` / `dynamic_step.hbc` / `matched_step.hbc`.
- **Future Event Bridge (`FTR-INP-002`) & Scope Debugger (`FTR-DEV-005`)**: Depend on `HermesBridge`'s owner-thread affinity and strict non-reentry boundary during `eval_hbc`.

## 3. Preconditions

- `HERMESC_PATH` and paired `hermes-lean-sys` (`expo/ibex` `24cd0ae8cdd20106bed04cd3a4a2378d1dd81995` v5, plus `hermes-vanilla-d412d3bd8512-v7` for Android `x86_64`) are linked at build time.
- Bytecode payloads carry valid Hermes `v99` headers (`\xc6\x1f\xbc\x03`).

## 4. Behavior & Lifecycle

1. **Runtime Creation (`gpui_hermes_create`)**: Configures `RuntimeConfig` with `withEnableEval(false)`, `withMicrotaskQueue(true)`, `withAsyncBreakCheckInEval(true)`, and `withES6BlockScoping(true)` via `makeHermesRuntimeNoThrow`.
2. **Thread Affinity**: [`HermesBridge`](../../../crates/cavetto-hermes-bridge/src/lib.rs#L32-L35) holds `PhantomData<Rc<()>>` (`!Send`, `!Sync`), confining all VM calls to the foreground owner thread.
3. **Mutation Sink Installation**: `SceneRuntime::new` boxes `MutationState` and installs JSI `cavettoEmit` (`apply_mutation_batch`) before evaluating any bytecode.
4. **Synchronous Evaluation & Timing**: `eval_hbc` / `eval_hbc_timed` executes HBC synchronously; `cavettoEmit` callbacks record `T0` (`t0_jsi_entry`), decode and apply batches to `Scene`, and record `T1` (`t1_scene_commit`).
5. **Drop Order Safety**: [`SceneRuntime`](../../../crates/cavetto-hermes-bridge/src/lib.rs#L148-L201) explicitly drops `HermesBridge` before `Box<MutationState>` so the JSI closure is destroyed prior to freeing `user_data`.

## 5. Inputs / Outputs

- **Inputs**: Compiled HBC `v99` byte slices (`&[u8]`).
- **Outputs**: Evaluated string result or structured error string; `eval_total_us` and optional `PendingTiming` (`t0_jsi_entry`, `t1_scene_commit`, `apply_us`).

## 6. Failure Semantics & Constraints

- **Panic Containment**: `apply_mutation_batch` wraps callback execution in `catch_unwind(AssertUnwindSafe(...))` across the C++ FFI boundary, storing errors in `MutationState::error` and returning non-zero status codes (`1` for application/JSON error, `2` for Rust panic).
- **Eval Disabled**: Runtime `eval()` is disabled (`withEnableEval(false)`); execution uses precompiled HBC bundles (`bootstrap.js`, `svelte.js`, `solid.js`, etc.).
- **Debugger Disabled by Default**: Lean benchmark builds exclude `HERMES_ENABLE_DEBUGGER`; scope debugging requires the separate D0-gated `scope-debug` path (`FTR-DEV-005`).

## 7. Acceptance Criteria

- Persistent `SceneRuntime` evaluates `bootstrap.hbc`, framework app HBC, `click.hbc`, `dynamic_step.hbc`, and `matched_step.hbc` across all 9 runnable CI targets with `live_hermes_vm: true` and `live_jsi_to_gpui: true`.
- Malformed JSI payloads fail cleanly without panicking across C++ FFI or corrupting `Scene`.
- Supported targets build and execute cleanly while `windows-arm64` and `android-armeabi-v7a` remain explicitly `unsupported` in `tools/matrix_spec.json`.
