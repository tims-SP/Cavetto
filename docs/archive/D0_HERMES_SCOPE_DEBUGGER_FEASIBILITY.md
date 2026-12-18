# D0 — Hermes Scope Debugger Feasibility Report

> **Scope after engine selection:** this document applies only to the existing Hermes implementation and historical evidence. The accepted target is [SpiderMonkey](../specs/runtime-and-core.md); new engine work follows the [migration plan](../specs/runtime-and-core.md). Do not pursue a second long-term Hermes roadmap. Necessary maintenance of the current implementation remains valid until replacement is verified.

- **Status:** Historical source/API feasibility report; current implementation status is tracked by FTR-DEV-005 in docs/product/catalog.json
- **Version:** 0.1
- **Date:** 2026-12-03
- **Scope:** The exact Hermes source and build path pinned by this repository
- **Authority:** Evidence report for D0 in [DEVTOOLS_IMPLEMENTATION_PLAN.md](../specs/dev-runtime-control-plane.md)
- **Design:** [DEV_RUNTIME_DESIGN.md](../specs/dev-runtime-control-plane.md)

## 1. Executive result

The pinned Hermes source already contains the native C++ primitives needed to inspect active JavaScript execution frames and lexical variables. A blank-slate VM debugger or AST-wide variable instrumentation is not the right starting point.

The project should build a **debugger-enabled variant of the same pinned Hermes source**, then call Hermes' in-process `DebuggerAPI` / `AsyncDebuggerAPI` through a narrow project-owned C++ boundary. The project still owns the Rust inspection protocol, permissions, snapshots, UI and Agent-facing controls.

This is not an integration with a third-party DevTools product. Do not instantiate Hermes' CDP agent, run an inspector server, depend on `hdb`, or expose a browser debugging protocol. The Hermes APIs are used only as native VM primitives.

### Original D0 feasibility status (2026-12-03)

| Question | Result |
|---|---|
| Does the pinned VM source contain call-frame inspection? | **Confirmed in source** |
| Does it contain lexical scope and local-value retrieval? | **Confirmed in source** |
| Does it provide pause / step / resume APIs? | **Confirmed in source** |
| Can the exact pinned source produce a debugger-enabled lean archive? | **Build path exists in expo/ibex** |
| Does the current selected local archive have debugger enabled? | **Not established from repository source alone; inspect its receipt** |
| Has the debug VM and matching HBC been built in this execution environment? | **No** |
| Have local and closure values been retrieved from a running pinned VM? | **Not yet demonstrated** |
| Is D0 implementation gate passed? | **No — executable proof remains required** |

This report records the source/API and binary-selection questions at the time of the original audit. The repository subsequently added the feature-gated native observer, Rust bridge, scope-debug tests and interactive control checks. Consult FTR-DEV-005 in docs/product/catalog.json for the current implementation and verification status; this dated report is not the live status registry.

## 2. Exact source and dependency chain

The project pins `hermes-lean-sys` to expo/ibex commit:

- `24cd0ae8cdd20106bed04cd3a4a2378d1dd81995`

At that commit, `scripts/hermes-version.sh` identifies the unmodified Hermes source as:

- Hermes source commit: `d412d3bd851278712c20cca25d094e32641a0465`
- Hermes release identity: `260318099.0.4`
- Source reference: `hermes-v260318099.0.4`

The wrapper commit and the Hermes source commit are different identities. The former pins the Rust/build integration; the latter pins the VM and compiler source.

The project crate selects the lean archive through `hermes-lean-sys` with `features = ["link-lean"]`. Its build resolver authenticates the selected archive and matching compiler through `hermes-input-receipt.json`, then exports the selected engine digest and bytecode version.

**Important:** the source tree does not prove which binary is selected on every developer machine or CI target. The selected install can come from a prebuilt bundle or a local build. Inspect the selected install's receipt and digest; do not infer the local binary profile from the Git dependency revision.

Pinned sources:
- [expo/ibex version pin](https://github.com/expo/ibex/blob/24cd0ae8cdd20106bed04cd3a4a2378d1dd81995/scripts/hermes-version.sh)
- [expo/ibex Linux builder](https://github.com/expo/ibex/blob/24cd0ae8cdd20106bed04cd3a4a2378d1dd81995/scripts/build-hermes-linux.sh)
- [expo/ibex vanilla release builder](https://github.com/expo/ibex/blob/24cd0ae8cdd20106bed04cd3a4a2378d1dd81995/scripts/build-hermes-vanilla-release.sh)
- [hermes-lean-sys resolver](https://github.com/expo/ibex/tree/24cd0ae8cdd20106bed04cd3a4a2378d1dd81995/crates/hermes-lean-sys)

## 3. Native debugger capabilities already present in Hermes

All code references below are pinned to Hermes commit `d412d3bd851278712c20cca25d094e32641a0465`.

### 3.1 Public in-process DebuggerAPI

`API/hermes/DebuggerAPI.h` exposes:

- `Debugger::setEventObserver(...)`;
- `Debugger::triggerAsyncPause(...)`;
- `Debugger::getProgramState()` while the VM is paused;
- `ProgramState::getStackTrace()`;
- `ProgramState::getLexicalInfo(frameIndex)`;
- `ProgramState::getVariableInfo(frameIndex, scopeDepth, variableIndex)`;
- `ProgramState::getVariableInfoForThis(frameIndex)`;
- breakpoint management and step/continue commands.

`VariableInfo` contains the source variable name and a `jsi::Value`. The API therefore exposes both the name and the current value; it is not merely a stack trace or source-position facility.

References:
- [DebuggerAPI.h](https://github.com/meta/hermes/blob/d412d3bd851278712c20cca25d094e32641a0465/API/hermes/DebuggerAPI.h)
- [DebuggerAPI.cpp](https://github.com/meta/hermes/blob/d412d3bd851278712c20cca25d094e32641a0465/API/hermes/DebuggerAPI.cpp)
- [DebuggerTypes.h](https://github.com/meta/hermes/blob/d412d3bd851278712c20cca25d094e32641a0465/public/hermes/Public/DebuggerTypes.h)

### 3.2 VM implementation reads real frame environments

The pinned VM implementation in `lib/VM/Debugger/Debugger.cpp` provides:

- `getLexicalInfoInFrame(frame)` — resolves the active frame and lexical-scope metadata;
- `getVariableInFrame(frame, scopeDepth, variableIndex, outName)` — resolves the variable metadata and reads its value from the frame's Environment chain;
- `getThisValue(frame)` — reads the frame's `this` value.

The code follows the current instruction location to a scope index, obtains variable metadata from the HBC `DebugInfo`, resolves the associated environment and reads the corresponding Environment slot. This is actual VM-frame inspection, not an application-side variable registry.

Reference:
- [Debugger.cpp — frame and lexical environment lookup](https://github.com/meta/hermes/blob/d412d3bd851278712c20cca25d094e32641a0465/lib/VM/Debugger/Debugger.cpp)

### 3.3 Async pause and safe runtime-thread work

`API/hermes/AsyncDebuggerAPI.h/.cpp` provides an asynchronous wrapper:

- a pause callback receives `HermesRuntime&`, the async debugger and the pause event;
- the callback runs on the Hermes runtime thread;
- only methods explicitly suffixed `_TS` are documented as thread-safe;
- `triggerInterrupt_TS` queues work for execution on the runtime thread;
- `resumeFromPaused` and `evalWhilePaused` are runtime-thread-only operations;
- the helper must be constructed with the Runtime and destroyed before it.

`Debugger::triggerAsyncPause(Explicit)` can be requested from another thread, but its API documentation says the exact pause point is not guaranteed. The first deterministic test should use a source `debugger;` statement or a known breakpoint; external asynchronous pause is a separate test.

References:
- [AsyncDebuggerAPI.h](https://github.com/meta/hermes/blob/d412d3bd851278712c20cca25d094e32641a0465/API/hermes/AsyncDebuggerAPI.h)
- [AsyncDebuggerAPI.cpp](https://github.com/meta/hermes/blob/d412d3bd851278712c20cca25d094e32641a0465/API/hermes/AsyncDebuggerAPI.cpp)

### 3.4 Hermes already has an in-process example of reading locals

The pinned Hermes source's `tools/hdb/hdb.cpp` sample uses the native `DebuggerAPI` to enumerate scopes and print each variable's name and value from a paused frame. The source test `unittests/API/DebuggerTest.cpp` exercises debugger pauses, frame information and lexical scopes.

These files are useful evidence of the API's intended use. They are **not** product dependencies or components to integrate.

References:
- [hdb.cpp — printVariables](https://github.com/meta/hermes/blob/d412d3bd851278712c20cca25d094e32641a0465/tools/hdb/hdb.cpp)
- [DebuggerTest.cpp](https://github.com/meta/hermes/blob/d412d3bd851278712c20cca25d094e32641a0465/unittests/API/DebuggerTest.cpp)

## 4. Two independent debug requirements

Enabling the debugger in the VM and emitting complete debug metadata in HBC are separate requirements. Both must be satisfied.

### 4.1 VM build: enable the debugger

Hermes CMake defines `HERMES_ENABLE_DEBUGGER` with a default of OFF. When enabled, the full `DebuggerAPI` and `AsyncDebuggerAPI` implementations are compiled; when disabled, their headers expose stub behavior.

The expo/ibex pinned Linux builder accepts `--debug` and builds both the regular and lean VM archives with `HERMES_ENABLE_DEBUGGER=true` by default. The vanilla release builder instead sets `HERMES_ENABLE_DEBUGGER=false`.

The pinned Hermes CMake graph confirms that the lean VM is not missing this API by design: `API/hermes/CMakeLists.txt` compiles `DebuggerAPI.cpp` and `AsyncDebuggerAPI.cpp` into `hermesapi_obj` when debugger support is enabled, and `lib/CMakeLists.txt` links `hermesapi_obj` into both `hermesvm_a` and `hermesvmlean_a`. The exact built lean archive still needs an `nm` symbol check as part of D0 preflight.

Therefore:
- use a debugger-enabled build of the exact same Hermes source commit for D0;
- retain the lean archive if the GPUI runtime is to continue using `link-lean`;
- inspect the generated receipt and verify the actual archive digest and `HERMES_ENABLE_DEBUGGER` flag;
- do not silently replace the project's normal release bundle with a debug bundle.

References:
- [Hermes CMake option](https://github.com/meta/hermes/blob/d412d3bd851278712c20cca25d094e32641a0465/CMakeLists.txt)
- [Hermes API CMake wiring](https://github.com/meta/hermes/blob/d412d3bd851278712c20cca25d094e32641a0465/API/hermes/CMakeLists.txt)
- [expo/ibex Linux build profile](https://github.com/expo/ibex/blob/24cd0ae8cdd20106bed04cd3a4a2378d1dd81995/scripts/build-hermes-linux.sh)
- [expo/ibex vanilla release profile](https://github.com/expo/ibex/blob/24cd0ae8cdd20106bed04cd3a4a2378d1dd81995/scripts/build-hermes-vanilla-release.sh)

### 4.2 HBC build: emit lexical-scope debug metadata

The compiler distinguishes four debug-info levels:

| Option | Pinned compiler behavior |
|---|---|
| `-g0` | No debug info |
| `-g1` | Locations needed for backtraces |
| `-g2` | Locations for all instructions |
| `-g3` | Deprecated; behaves like `-g2`, not full lexical debug info |
| `-Xg3` | Hidden option that emits full debug info, including lexical-scope information |

The compiler source explicitly rejects `-Xg3` with full optimization `-O`. Use `-Og -Xg3` for the initial debug HBC. `-Og` selects debug-oriented optimization rather than the full optimization pipeline.

`DebugInfoSetting::ALL` is what causes the compiler to include lexical-scope information used by `getLexicalInfoInFrame` and `getVariableInFrame`. Ordinary backtrace metadata is insufficient.

References:
- [DebugInfoSetting](https://github.com/meta/hermes/blob/d412d3bd851278712c20cca25d094e32641a0465/include/hermes/AST/Context.h)
- [hermesc debug-info options and validation](https://github.com/meta/hermes/blob/d412d3bd851278712c20cca25d094e32641a0465/lib/CompilerDriver/CompilerDriver.cpp)
- [HBC DebugInfo storage](https://github.com/meta/hermes/blob/d412d3bd851278712c20cca25d094e32641a0465/include/hermes/BCGen/HBC/Bytecode.h)

### 4.3 Current Cavetto build does not request full scope info

The current `crates/cavetto-hermes-bridge/src/main.rs::compile_hbc` invokes the matched `hermesc` with `-O -emit-binary -out`. It does not pass `-Xg3`, and its full optimization setting is incompatible with `-Xg3`.

This is correct for the existing benchmark/release-oriented workload, but it cannot serve as the scope-debugger test artifact. Add a separate D0/Debug compile profile. Do not change the existing benchmark bytecode flags just to make the debugger experiment pass.

The Runtime's `compileFlags_.debug = true` path applies to source compiled by the Runtime itself. It does not retroactively add lexical scope metadata to an already-generated HBC file.

## 5. Recommended integration boundary

The implementation should use a narrow C++ shim around the pinned Hermes native API:

~~~text
Rust Development Runtime
        |
  typed debug commands / snapshots
        |
  project-owned C ABI
        |
 Hermes DebuggerAPI / AsyncDebuggerAPI
        |
 paused Hermes Runtime / ProgramState
~~~

The C++ shim owns the `EventObserver` or `AsyncDebuggerAPI` lifetime and reads frame data on the Hermes runtime thread.

### 5.1 Do not re-enter Rust while HBC evaluation is active

The existing `SceneRuntime::eval_hbc(&mut self, ...)` call remains active while Hermes executes HBC. A synchronous debugger callback can occur inside that call.

For the first proof:
1. let the C++ observer read the paused `ProgramState`;
2. convert primitive locals and scope metadata into a C++-owned bounded snapshot;
3. return `Command::continueExecution()`;
4. only after HBC evaluation returns, let Rust retrieve the completed snapshot through a separate C ABI read;
5. do not call back into Rust with a mutable runtime/session borrow from the pause callback.

This respects the existing rule against re-entering a mutably borrowed Hermes runtime and avoids retaining `ProgramState` or borrowed frame state beyond the pause.

For an interactive paused session later, the controller must post commands through a thread-safe queue that is drained by Hermes on its owner thread. Runtime-thread-only methods must never be called directly from a CLI/MCP or GPUI thread.

### 5.2 ProgramState and value lifetime

Hermes documents that `ProgramState` cannot be copied or retained after the pause returns. `getProgramState()` is valid only while paused.

Consequently:
- enumerate stack frames, scopes and variables inside the pause callback;
- copy strings and scalar values before resuming;
- do not store `ProgramState`, `VariableInfo` JSI values or raw VM frame pointers for later use;
- object values should initially be represented as opaque, generation-scoped handles or a bounded type/identity summary;
- object expansion is a separate Inspection operation on the VM owner thread.

### 5.3 Honest unsupported states

The pinned API has known limitations:

- Global-frame local enumeration is not implemented by `getVariableInFrame`.
- Native frames have no JavaScript CodeBlock/local-scope metadata.
- Scope lookup can fail when the current bytecode location has no corresponding scope metadata.
- A missing Environment can yield an `undefined` VM value; the wrapper must avoid presenting this as a successfully read variable.
- Values optimized out or not captured must not be displayed as ordinary `undefined`.
- A stack trace at a source position does not prove that every variable in the source lexical scope is still available.

The project adapter must report these cases explicitly. D0 must determine which can be distinguished through the public API and which need an additional narrow VM-level diagnostic.

## 6. Minimal executable experiment

Run this against the exact debug-enabled lean archive and its paired compiler, not against the current unknown local archive.

### 6.1 Build the exact VM variant

On a Linux x86_64 development host, the pinned expo/ibex script provides the required build path:

~~~bash
HERMES_VERSION=d412d3bd851278712c20cca25d094e32641a0465 \
  scripts/build-hermes-linux.sh --debug \
  d412d3bd851278712c20cca25d094e32641a0465
~~~

The builder must produce a receipt whose source commit is exactly `d412d3bd851278712c20cca25d094e32641a0465`, whose `HERMES_ENABLE_DEBUGGER` flag is true, and whose receipt authenticates both the regular and lean VM archives plus the matching `hermesc`.

This is a proposed reproducible command, not an executed build result. The builder installs the engine under `.ibex-source/linux/Frameworks-vanilla/` and the matching host compiler under `.ibex-source/tools/hermes-vanilla/`. The GPUI crate's pinned `hermes-lean-sys` resolver expects its local engine under `linux/Frameworks-vanilla/` and compiler under `tools/hermes-vanilla/`. Stage both into that layout; do not point `HERMES_LEAN_SYS_DIR` directly at the expo/ibex engine directory because the paired compiler is outside it.

~~~bash
rm -rf linux/Frameworks-vanilla
mkdir -p linux tools/hermes-vanilla
cp -a .ibex-source/linux/Frameworks-vanilla linux/
cp .ibex-source/tools/hermes-vanilla/hermesc-linux-x64 tools/hermes-vanilla/hermesc-linux-x64
cargo test --locked --manifest-path crates/cavetto-hermes-bridge/Cargo.toml --features scope-debug --test scope_debugger -- --nocapture
~~~

Leave `HERMES_LEAN_SYS_DIR` unset for this repository-local layout. Verify that the resulting `HERMES_ENGINE_DIGEST` matches the receipted lean archive selected by `link-lean`, not the full archive digest.

Add `/linux/Frameworks-vanilla/` and `/tools/hermes-vanilla/` to `.gitignore`; never commit generated binaries.
### 6.2 Compile a dedicated scope-debug HBC

~~~bash
"$HERMESC_PATH" \
  -Og -Xg3 -emit-binary \
  -out scope-probe.hbc \
  scope-probe.js
~~~

Use the `hermesc` from the same authenticated build receipt. Do not use a system `hermesc`, `-O`, or `-g3`.

### 6.3 Initial probe source

~~~javascript
function makeWorker(prefix) {
  let outerCount = 7;
  const outerObject = { prefix, id: 42 };

  return function worker(step) {
    const localNumber = step + 1;
    if (step > 0) {
      const blockLabel = "inside-block";
      debugger;
      outerCount += localNumber;
      return { outerCount, blockLabel, outerObject };
    }
    return null;
  };
}

const worker = makeWorker("scope-probe");
worker(5);
~~~

The observer must collect:
- the current stack trace and frame names;
- the current frame's scope count;
- each scope's variable count;
- each variable's exact name and primitive value;
- the captured outer variables visible through the closure environment;
- `this` availability where applicable.

The test must assert values, not merely that a pause occurred or that a scope count is nonzero.

### 6.4 Required test matrix

| Case | What must be proven |
|---|---|
| Parameters and local variables | Names and values are correct at the pause location |
| Nested block | Block-local values are visible only at the relevant scope |
| Closure | Captured outer variables can be read from the nested function frame |
| Shadowing | Same-name variables in different scopes are distinguishable |
| Object local | Object can be identified without invoking getters or coercion |
| Explicit `undefined` | A real variable whose value is undefined is distinct from unavailable metadata |
| Async after `await` | Actual live frame/local behavior is recorded; no assumption about preserved caller frames |
| Optimized / missing metadata | Values are reported as unavailable/optimized-out, not fabricated |
| Release/debugger-off VM | Capability is reported unavailable rather than returning misleading empty scopes |

The first executable proof only needs parameters, block locals and one captured closure value. Async, optimized and performance cases follow after that narrow vertical slice passes.

### 6.5 Measurement

Record at minimum:
- debug and non-debug VM archive digest and size;
- matching `hermesc` digest and bytecode version;
- HBC file size for the same source in benchmark (`-O`) and Debug (`-Og -Xg3`) profiles;
- VM creation and HBC load time;
- pause-to-snapshot latency;
- cost of enumerating N frames and M variables;
- runtime behavior after resume.

No performance threshold is assumed before a baseline exists.

## 7. Execution constraints and current blocker

The source audit was performed against the exact pinned GitHub revisions. The actual build/run experiment was not executed in this task environment:

- the container does not have `cargo` installed;
- outbound DNS resolution for GitHub is unavailable in the container;
- the GitHub source connector can inspect source but cannot execute the native VM archive.

Therefore this report is a source/API feasibility result, not a passing runtime test. The next executable action must run the command and probe in a Linux build environment that has the required toolchain and access to the pinned source.

## 8. D0 gate decision

**Decision: proceed with the Hermes-native DebuggerAPI route for the minimal experiment. Do not start a custom VM debugger or global AST instrumentation.**

D0 remains open until the executable probe proves:
1. the selected debug-enabled lean archive is the one linked by the GPUI spike;
2. the paired `hermesc -Og -Xg3` emits the required lexical scope metadata;
3. the C++ observer reads local and closure variable names/values at a real pause;
4. the snapshot can be copied out without retaining `ProgramState` or re-entering Rust during active HBC evaluation;
5. the VM resumes and continues normal application execution afterward.

If any condition fails, revise the integration boundary based on the failing condition. Do not mark Scope Debugger implementation as started merely because the API exists in source.
