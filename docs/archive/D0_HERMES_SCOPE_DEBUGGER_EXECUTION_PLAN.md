# D0 — Hermes Scope Debugger Execution Plan

> **Scope after engine selection:** this document applies only to the existing Hermes implementation and historical evidence. The accepted target is [SpiderMonkey](../specs/runtime-and-core.md); new engine work follows the [migration plan](../specs/runtime-and-core.md). Do not pursue a second long-term Hermes roadmap. Necessary maintenance of the current implementation remains valid until replacement is verified.

> Historical/scoped D0 feasibility procedure, not the current DevTools roadmap or a restriction on independent diagnostic tools.

- **Status:** Original implementation plan; current implementation and verification status is tracked by FTR-DEV-005 in docs/product/catalog.json
- **Version:** 0.1
- **Date:** 2026-12-03
- **Branch:** `design/agent-gui-development-v0.1`
- **Feasibility evidence:** [D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md](./D0_HERMES_SCOPE_DEBUGGER_FEASIBILITY.md)
- **Parent plan:** [DEVTOOLS_IMPLEMENTATION_PLAN.md](../specs/dev-runtime-control-plane.md)
- **Runtime design:** [DEV_RUNTIME_DESIGN.md](../specs/dev-runtime-control-plane.md)

## 1. Objective and original acceptance criteria

This document preserves the reproducible pinned-engine build and verification procedure for the scope-debugger work. It is not a statement that runtime code remains unchanged; the current implementation is in `crates/cavetto-hermes-bridge` and its status is recorded by `FTR-DEV-005`.

Prove that the exact Hermes VM already linked by `cavetto-hermes-bridge` can report actual local and captured closure variables at a real execution pause, without changing application behavior or re-entering Rust while `SceneRuntime::eval_hbc(&mut self)` is active.

D0 is an engine-feasibility and integration-boundary experiment. It is not a general debugger implementation.

D0 is complete only when the repository can reproducibly:
1. build the exact pinned Hermes source with native debugger support;
2. link the debugger-enabled **lean** archive used by the existing GPUI spike;
3. compile a dedicated HBC fixture with full lexical-scope metadata using the matching `hermesc`;
4. pause at a deterministic `debugger;` statement;
5. retrieve correct names and values for parameters, locals, block locals and at least one captured closure binding;
6. copy an immutable snapshot out of the C++ pause callback without calling into Rust or retaining Hermes pause-state objects;
7. resume and prove the same HBC execution continues normally;
8. record receipt, archive/compiler digests, HBC version, test output and basic overhead measurements.

Source/API inspection alone does not pass this gate.

## 2. Repository baseline

| Existing file | Current responsibility | Planned D0 change |
|---|---|---|
| `crates/cavetto-hermes-bridge/Cargo.toml` | Pins expo/ibex `24cd0ae8...`; selects `hermes-lean-sys` with `link-lean` | Add opt-in Cargo feature `scope-debug` and a feature-gated test target |
| `crates/cavetto-hermes-bridge/build.rs` | Reads selected include dir, paired compiler, linked engine digest and bytecode version; compiles `hermes_shim.cc` | Define debugger header macros only when `scope-debug` is enabled |
| `crates/cavetto-hermes-bridge/src/hermes_shim.cc` | Owns RuntimeHandle, JSI Host Function, runtime creation, HBC evaluation and C ABI | Add feature-gated synchronous DebuggerAPI observer and snapshot retrieval |
| `crates/cavetto-hermes-bridge/src/lib.rs` | Owns thread-affine HermesBridge / SceneRuntime and Rust scene callback state | Add narrow attach / take-snapshot methods |
| `crates/cavetto-hermes-bridge/src/main.rs` | Compiles benchmark bundles using `-O` and runs Svelte/Solid workloads | Leave normal benchmark compile flags and execution unchanged |
| `.github/workflows/hermes-gpui-live-spike.yml` | Runs normal Svelte/Solid HBC-to-JSI-to-Rust integration | Keep unchanged; add a separate D0 workflow |
| `.gitignore` | Ignores `target/` and `.ibex-source/` | Ignore staged local Hermes engine/compiler outputs |

The Rust bridge is already thread-affine: HermesBridge contains `PhantomData<Rc<()>>` and is not Send/Sync. The existing FFI callbacks are synchronous. D0 preserves those properties.

## 3. Build and link plan

### 3.1 Pinned engine

Use the existing pins:
- expo/ibex: `24cd0ae8cdd20106bed04cd3a4a2378d1dd81995`
- Hermes source: `d412d3bd851278712c20cca25d094e32641a0465`
- release identity: `260318099.0.4`

The expo/ibex builder's `--debug` option means “build with Hermes debugger support”; its CMake build still uses `CMAKE_BUILD_TYPE=Release`. This is the desired initial profile: Release optimization with debugger APIs compiled in.

### 3.2 Keep the lean VM

Do not switch the GPUI spike to the full `link` archive pre-emptively.

The pinned Hermes CMake graph has been inspected:
- `API/hermes/CMakeLists.txt` includes `DebuggerAPI.cpp` and `AsyncDebuggerAPI.cpp` in `api_sources` when `HERMES_ENABLE_DEBUGGER` is enabled.
- `lib/CMakeLists.txt` links `hermesapi_obj` into both `hermesvm_a` and `hermesvmlean_a`.

Therefore the lean VM is expected to contain the native debugger API. Still inspect the actual selected lean archive with `nm` for `DebuggerAPI` / `AsyncDebuggerAPI` symbols. The receipt's high-level `engine.variant` alone is not proof that the selected lean archive exports those symbols.

If symbols are absent, stop and inspect the pinned CMake/link graph. Only consider the full archive if the exact lean target genuinely omits the API.

### 3.3 Stage the engine where the GPUI resolver expects it

The pinned expo/ibex Linux builder outputs:
- engine bundle: `.ibex-source/linux/Frameworks-vanilla/`
- compiler: `.ibex-source/tools/hermes-vanilla/hermesc-linux-x64`

The GPUI crate's pinned `hermes-lean-sys` resolver expects:
- engine root: `linux/Frameworks-vanilla/`
- compiler: `tools/hermes-vanilla/hermesc-linux-x64`

Do not point `HERMES_LEAN_SYS_DIR` directly at the expo/ibex engine directory: the builder puts the paired compiler beside that directory, not inside it. Stage both outputs into the GPUI repository's existing local resolver layout instead.

~~~bash
git clone https://github.com/expo/ibex .ibex-source
git -C .ibex-source checkout --detach 24cd0ae8cdd20106bed04cd3a4a2378d1dd81995
.ibex-source/scripts/build-hermes-linux.sh --debug d412d3bd851278712c20cca25d094e32641a0465
rm -rf linux/Frameworks-vanilla
mkdir -p linux tools/hermes-vanilla
cp -a .ibex-source/linux/Frameworks-vanilla linux/
cp .ibex-source/tools/hermes-vanilla/hermesc-linux-x64 tools/hermes-vanilla/hermesc-linux-x64
~~~

Use `set -euo pipefail` in the actual runner. Verify the source checkout HEAD before building and fail if any expected archive, header, compiler or receipt is absent. Add these generated paths to `.gitignore`:

~~~gitignore
/linux/Frameworks-vanilla/
/tools/hermes-vanilla/
~~~

Do not commit generated VM archives, compiler binaries or receipts. Leave `HERMES_LEAN_SYS_DIR` unset for this staged repository-local layout.

### 3.4 Receipt and archive preflight

Before compiling the probe, verify:
- receipt `upstream.sourceCommit` is the pinned Hermes source commit;
- receipt `build.flags` contains `-DHERMES_ENABLE_DEBUGGER=true`;
- receipt `engine.variant` is `debugger`;
- receipt compiler digest matches the paired `hermesc`;
- the receipt manifest authenticates both full and lean archives;
- the selected lean archive digest matches the digest exported by the GPUI build script;
- `nm` finds debugger API symbols in the lean archive;
- `hermesc -version` reports the HBC version exported by `hermes-lean-sys`.

Make this a reusable local/CI preflight, not an undocumented manual check.

## 4. HBC compilation

Do not change `main.rs::compile_hbc`. It intentionally compiles the existing framework benchmark with `-O`.

Add an isolated D0 fixture and compile helper using the `HERMESC_PATH` already exported by `crates/cavetto-hermes-bridge/build.rs`:

~~~bash
"$HERMESC_PATH" -Og -Xg3 -emit-binary -out target/scope-debug/scope-probe.hbc tests/fixtures/scope-probe.js
~~~

Use the compiler authenticated by the selected VM receipt. Do not use `-O -g3` or a system Hermes compiler. Store HBC under `target/` and record compiler digest, HBC version and HBC digest with the test output.

## 5. Runtime integration

### 5.1 Opt-in build boundary

Add Cargo feature `scope-debug`, disabled by default.

When enabled, `build.rs` defines `HERMES_ENABLE_DEBUGGER=1` for the C++ translation unit so `DebuggerAPI.h` selects its real declarations, and enables the dedicated scope-debug test target. When disabled, the existing shim and normal benchmark remain unchanged.

A scope-debug build against a debugger-off VM must fail at preflight or link time; it must not return an empty snapshot and claim success.

### 5.2 Synchronous DebuggerAPI first

The first vertical slice uses `facebook::hermes::debugger::Debugger` and a small `EventObserver`:

1. install the observer on the new HermesRuntime before evaluating the probe HBC;
2. the fixture reaches a source `debugger;` statement;
3. `didPause` reads the paused `ProgramState`, stack frames, scope counts and variables;
4. copy supported values into a bounded C++-owned snapshot;
5. return `Command::continueExecution()`;
6. let HBC continue and `eval_hbc` return;
7. retrieve and parse the snapshot through a separate C ABI call.

Do not introduce `AsyncDebuggerAPI` in this first proof. A deterministic source pause is enough to test frame inspection and avoids scheduling ambiguity. External-thread pause and interactive stepping are later capabilities.

### 5.3 No Rust re-entry; no retained VM state

The pause callback runs inside the existing `eval_hbc(&mut self)` FFI call. It must not invoke a Rust callback, call back into SceneRuntime, or borrow the Rust runtime/session again.

The C++ observer owns the snapshot. It must:
- enumerate frames/scopes only while paused;
- copy variable names and supported primitive values immediately;
- represent object/function values only as opaque type summaries;
- avoid JS function calls, getters, proxies, coercion or object enumeration;
- not retain `ProgramState`, VariableInfo JSI values, frame pointers or VM handles after `didPause` returns;
- enforce bounded frame/scope/variable counts and snapshot size;
- record pause count and capture diagnostics.

RuntimeHandle owns the observer. On destruction, detach it from Hermes before destroying observer and Runtime. Preserve the existing runtime-before-Rust-callback-state destruction invariant.

### 5.4 Snapshot for this experiment

This is an internal test artifact, not a public Development Runtime wire schema.

Each frame records frame index, function name and source location when available. Each scope records depth and variable count. Each variable records name, value kind and primitive value where applicable.

Initial value kinds: Undefined, Null, Boolean, Number, String, Object and Function/Other.

A real variable whose value is Undefined keeps its variable name and value-kind Undefined. If Hermes cannot resolve the variable metadata/environment, report unavailable. Do not infer OptimizedOut from an empty value.

No generic object inspector, live variable mutation or expression evaluation is part of D0.

## 6. Test plan

### 6.1 First probe: locals, block scope and closure

Use a small deterministic fixture, not the Svelte/Solid application bundle:

~~~javascript
function makeWorker(seed) {
  let captured = seed + 1;
  const capturedObject = { id: 42 };

  return function worker(input) {
    const localNumber = input * 2;
    let shadowed = "outer";

    if (input > 0) {
      const blockValue = "inside-block";
      let shadowed = "inner";
      const explicitUndefined = undefined;
      const objectValue = { tag: "opaque" };
      debugger;
      globalThis.scopeDebugResumed = {
        captured,
        capturedObject,
        localNumber,
        blockValue,
        shadowed,
        explicitUndefined,
        objectValue,
      };
    }

    globalThis.scopeDebugResumed.outerShadowed = shadowed;
  };
}

makeWorker(41)(5);
globalThis.scopeDebugResumed.localNumber;
~~~

At the pause, assert:
- top frame is `worker`;
- `input` is 5 and `localNumber` is 10;
- `blockValue` is `"inside-block"`;
- nested and outer `shadowed` bindings are separately represented by scope;
- closure binding `captured` is 42 and captured binding `capturedObject` is reported as Object;
- local `objectValue` is reported as Object without property traversal;
- `explicitUndefined` is a named variable with value-kind Undefined.

After `eval_hbc` returns, assert exactly one expected pause, all required values, the expected final evaluation value and the post-pause assignment. This proves execution continued after the debugger statement.

### 6.2 Extended cases

| Case | Required observation |
|---|---|
| Nested closures | Captured variables are found through the active Environment chain |
| Shadowing | Same-name variables from nested scopes remain distinguishable |
| Explicit undefined | Named Undefined differs from unavailable metadata |
| Async after `await` | Resumed async frame and currently available locals are recorded accurately |
| Native/global frames | Report pinned API limitations; do not claim global locals are supported |
| Missing scope metadata | Report unavailable/capability limitation, not a fabricated variable |
| Debugger-off archive | Preflight or linking fails; scope inspection is never falsely reported as available |
| Resume semantics | Post-pause JavaScript executes and the runtime remains usable |

The pinned Hermes implementation does not support variable enumeration in the global frame; native frames have no JavaScript CodeBlock scope metadata. These are declared boundaries.

For optimized code, distinguish “scope metadata unavailable” from “variable optimized out” only when the VM provides enough evidence. Do not synthesize an OptimizedOut classification.

### 6.3 Measurement

Capture full and lean archive size/digest for debugger-off and debugger-on profiles; matching `hermesc` digest and HBC version; benchmark `-O` HBC size versus probe `-Og -Xg3` HBC size; VM construction and HBC evaluation time; pause-to-snapshot time; frame/scope/variable counts and snapshot size; runtime usability after the pause.

Do not set an arbitrary performance threshold before the first measurement. The initial goal is reproducible data and a clear separation between benchmark and debug-profile costs.

## 7. CI and reproducibility

Add a separate manually dispatchable workflow at `.github/workflows/hermes-scope-debugger.yml`.

Initial scope is Linux x86_64 only:
- checkout GPUI and the exact pinned expo/ibex revision;
- build debugger-enabled Hermes with the pinned Linux builder;
- stage engine and matching compiler into the GPUI-local resolver layout;
- run receipt/compiler/lean-symbol preflight;
- run the dedicated scope-debug test with `--features scope-debug`:

~~~bash
cargo test --locked --manifest-path crates/cavetto-hermes-bridge/Cargo.toml --features scope-debug --test scope_debugger -- --nocapture
~~~

- upload receipt, archive/compiler identities, HBC fixture, snapshot JSON, logs and measurements.

Do not change `hermes-gpui-live-spike.yml` to always use the debug engine. The normal framework benchmark remains on its existing release-oriented profile. Local and CI runs must use the same preparation and test commands. CI output must identify both source commits, selected lean archive digest and HBC version.

## 8. Work order and gates

| Order | Work item | Output | Gate |
|---:|---|---|---|
| 1 | D0.1 Build and stage pinned debugger-enabled Hermes | Receipted local debug install | Source commit, flags, compiler and lean digest verified |
| 2 | D0.2 Verify debugger symbols in lean archive | Preflight report | Native debugger symbols exist in selected lean archive |
| 3 | D0.3 Compile isolated HBC probe | Probe HBC + compiler identity | Exact compiler; `-Og -Xg3`; matching bytecode version |
| 4 | D0.4 Add opt-in C++ capture boundary | Snapshot C ABI | Pause capture has no Rust re-entry or retained VM objects |
| 5 | D0.5 Add Rust integration test | Local/closure/resume assertions | Values correct and execution continues |
| 6 | D0.6 Extend edge cases and measurements | Capability/overhead report | Unsupported cases explicitly classified |
| 7 | D0.7 Add separate CI workflow | Reproducible CI evidence | Same commands and receipts pass on Linux CI |

### Stop conditions

Stop and report a concrete blocker if the lean archive lacks debugger symbols, the exact compiler cannot emit lexical metadata, local/closure values cannot be read, safe snapshot copying requires Rust re-entry or retained VM objects, or resume changes application semantics.

D0 evidence must prove the specified Hermes scope-capture mechanism. External tools and alternative experiments may help diagnose failure but do not substitute for that proof. Establish the missing capability and reassess the method.

## 9. Out of scope

D0 does not implement the general Inspector/Object Inspector, arbitrary expression evaluation or local-variable mutation, interactive stepping or conditional breakpoints, an asynchronous remote pause controller, framework-specific inspection, CLI/MCP/Test SDK commands, public DebugValue/wire-schema changes, or benchmark optimization.

These are downstream of a passing D0 proof or independent work; they are not prerequisites for this experiment.

## 10. Planned repository changes

| Path | Planned change |
|---|---|
| `crates/cavetto-hermes-bridge/Cargo.toml` | Add opt-in `scope-debug` feature and feature-gated integration test |
| `crates/cavetto-hermes-bridge/build.rs` | Define native debugger macro only for the opt-in feature |
| `crates/cavetto-hermes-bridge/src/hermes_shim.cc` | Add synchronous observer, bounded C++ snapshot and C ABI accessors |
| `crates/cavetto-hermes-bridge/src/lib.rs` | Add safe Rust attach/read methods; never re-enter from pause callback |
| `crates/cavetto-hermes-bridge/tests/fixtures/scope-probe.js` | Keep local, block, shadowed, closure and object values live across the pause |
| `crates/cavetto-hermes-bridge/tests/scope_debugger.rs` | Compile with paired hermesc and assert values plus resume behavior |
| `tools/verify-hermes-scope-debugger.py` | Verify receipt, source/build flags, compiler and selected lean archive |
| `.github/workflows/hermes-scope-debugger.yml` | Separate manual Linux x86_64 build and test workflow |
| `.gitignore` | Ignore staged local Hermes bundle and compiler |

`crates/cavetto-hermes-bridge/src/main.rs` and `hermes-gpui-live-spike.yml` remain unchanged.

## 10. Current state

- Source/API feasibility audit: complete.
- Repository baseline inspection: complete.
- Execution plan and integration boundaries: documented here.
- Runtime code changes: none.
- Debug-engine build and executable proof: pending.
