# Cavetto Hermes Runtime P0 Baseline Audit

> **Scope after engine selection:** this document applies only to the existing Hermes implementation and historical evidence. The accepted target is [SpiderMonkey](SPIDERMONKEY_RUNTIME_DESIGN.md); new engine work follows the [migration plan](SPIDERMONKEY_RUNTIME_MIGRATION_PLAN.md). Do not pursue a second long-term Hermes roadmap. Necessary maintenance of the current implementation remains valid until replacement is verified.

> Historical P0 inventory and audit; current engine maintenance and verification are tracked under DOM-FRM/FTR-FRM-*.

- **Audit date:** 2026-12-09
- **Audit target:** Read-only source snapshot of Cavetto main, its pinned Expo Ibex revision, and corresponding build/CI evidence
- **Cavetto baseline:** `tims-SP/Cavetto@9d78a51c889037767e517977a684de4cd1896a2b`
- **Working branch:** `plan/hermes-runtime-six-platform-p0`
- **Status:** Historical P0 inventory/audit at the recorded revision; see FTR-FRM-008/009 for current status
- **Parent plan:** [Cavetto Hermes Runtime Maintenance Plan](HERMES_RUNTIME_MAINTENANCE_PLAN.md)

## 1. P0 conclusions

1. Current Meta Hermes source identity is commit `d412d3bd851278712c20cca25d094e32641a0465`, version `260318099.0.4`, HBC v99.
2. Cavetto Native currently links the **Full Hermes VM**, not the Lean VM. The ADR's Native `link-lean` description was inaccurate and is corrected in this change.
3. Native still uses Expo Ibex's `hermes-lean-sys` to resolve artifacts; most targets follow its v5 pin, while Android CI downloads v7 artifacts with explicit target overrides. This is the current build arrangement, not the desired architecture.
4. Web Hermes is already a Full VM Emscripten build. Current CI pins Emscripten 3.1.74. GPUI Web Host uses `wasm32-unknown-unknown` separately from Hermes.
5. Cavetto already has a Hermes Rust Bridge, C++ shim, Web bridge, Scene/Eval Runtime split, and Worker entry points. Porting the complete Ibex Runtime is unnecessary.
6. Current SceneRuntime JS-internal eval behavior differs from the accepted Runtime design and needs an explicit decision/fix before P2.
7. The latest main-branch Browser workflow successfully built the Hermes Emscripten artifact; subsequent Browser and cross-platform workflows failed during npm installation because the package lock was out of sync. Those failures are not evidence of a Hermes compile failure and do not prove the Native six-platform matrix passes.

## 2. Snapshot identity and upstream provenance

| Item | P0 observation | Source |
|---|---|---|
| Cavetto main | `9d78a51c889037767e517977a684de4cd1896a2b` | [Cavetto commit](https://github.com/tims-SP/Cavetto/commit/9d78a51c889037767e517977a684de4cd1896a2b) |
| Cavetto Cargo dependency | `expo/ibex@24cd0ae8cdd20106bed04cd3a4a2378d1dd81995` | `crates/cavetto-hermes-bridge/Cargo.toml` and `Cargo.lock` |
| Expo Ibex pinned commit | `24cd0ae8cdd20106bed04cd3a4a2378d1dd81995` | [Ibex pinned commit](https://github.com/expo/ibex/commit/24cd0ae8cdd20106bed04cd3a4a2378d1dd81995) |
| Expo Ibex main observed | `1400f3a5819eaae6e412b984a90c7460059dbdf1` | [Ibex main commit](https://github.com/expo/ibex/commit/1400f3a5819eaae6e412b984a90c7460059dbdf1) |
| Ibex delta | Observed main was one commit ahead of Cavetto's pin | GitHub compare |
| Hermes repository | `https://github.com/facebook/hermes.git` | Ibex `scripts/hermes-version.sh` and Cavetto Web builder |
| Hermes source commit | `d412d3bd851278712c20cca25d094e32641a0465` | Ibex version script and Cavetto Web builder |
| Hermes version | `260318099.0.4` | Ibex version script and artifact Receipt |
| HBC | v99 | Cavetto Matrix, Runtime spec, Web builder |

### 2.1 Is the pinned Ibex revision stale?

Cavetto pins Ibex commit `24cd0ae8...`. Observed Ibex main `1400f3a5...` is one commit ahead. That additional commit changes image work to accept a chosen document as a source; it does not change `hermes-lean-sys`, Hermes Engine build support, or Native link path.

**P0 conclusion:** for the current Hermes Engine/build audit, Cavetto's pinned Ibex commit remains a valid reference snapshot. There is no evidence-based reason to update the Cargo Git revision merely to follow Ibex main. The target architecture is to remove the high-level Ibex dependency rather than continuously follow Ibex Runtime updates.

## 3. Current Native Engine dependency and link path

### 3.1 Cargo dependency

Current `crates/cavetto-hermes-bridge/Cargo.toml`:
- Direct Git dependency on `hermes-lean-sys` pinned at `24cd0ae8...`.
- Explicit feature is `icu`.
- It does not enable `hermes-lean-sys/link` or `hermes-lean-sys/link-lean`.

### 3.2 Evidence that the actual Native archive is Full VM

1. Ibex `hermes-lean-sys/build_support.rs::install_layout` resolves the normal Full VM archive as `libhermesvm_a.a` (Apple/Linux/Android) or `hermesvm_a.lib` (Windows). The Lean archive is a separate `libhermesvmlean_a.a` / `hermesvmlean_a.lib`.
2. Ibex `hermes-lean-sys/build.rs` emits a VM link closure only when its `link` or `link-lean` feature is enabled.
3. Cavetto's own `crates/cavetto-hermes-bridge/build.rs` reads `DEP_HERMES_LEAN_ARCHIVE`, derives the library name, and directly emits link lines for that Full archive, `jsi`, `boost_context`, and target C++/system libraries.
4. `DEP_HERMES_LEAN_ARCHIVE` is the normal Full archive metadata. Cavetto's build script explicitly requires the full archive.

**Conclusion: Native currently links Full VM.** The old ADR statement that Native uses `link-lean` conflicts with Cargo features, Ibex archive resolution, and Cavetto's build script.

P0 corrects the ADR. P1 must remove indirect selection through Ibex Cargo features and make the Full VM artifact explicit in Cavetto Sys.

## 4. Native artifact generations and version split

### 4.1 v5 default pin

The pinned Ibex revision sets the default release tag in `hermes-lean-sys/build_support.rs` to:

`hermes-vanilla-d412d3bd8512-v5`

It contains Full and Lean VM archives, headers, host hermesc, and a Receipt. Pinned bundle targets include:
- macOS arm64 / x86_64;
- iOS arm64 Device and universal iOS Simulator (the universal archive serves two Rust targets);
- tvOS Device/Simulator (Ibex ships these, but Cavetto Matrix does not declare them as targets);
- Linux x86_64 / aarch64;
- Android arm64;
- Windows x86_64.

The v5 resolver does not contain Android x86_64, Windows ARM64, or Android armeabi-v7a.

### 4.2 Android v7 override

Cavetto's Android workflow does not use only the Ibex default v5 resolver:

- Android x86_64 v7 SHA-256: `acb4986fa61307d108dcd229591aa4ef23fd6f936041a8b4abb752c86f5f09f6`.
- Android arm64 v7 SHA-256: `7caacc204f4561d36e574e20b97edd6a1c15e0a3444179ce215983972485473c`.
- The extracted directories are passed through `HERMES_LEAN_SYS_DIR_x86_64_linux_android` and `HERMES_LEAN_SYS_DIR_aarch64_linux_android`.

| Build context | Current Engine artifact source |
|---|---|
| Native macOS/Linux/Windows/iOS | Ibex v5 resolver pins |
| Android CI arm64-v8a | Explicit Ibex v7 override |
| Android CI x86_64 | Explicit Ibex v7 override |
| Android local without override | Can fall back to Ibex v5 arm64 default pin |
| Web | Builds Emscripten Full VM from the same Hermes source commit |

This creates different artifact generations/build profiles from one Hermes source commit. Ibex release notes describe OOM exception and RTTI changes in v6/v7; Android v7 also includes ABI and 16 KB page-size requirements. Source commit equality alone does not prove artifact behavior and resource semantics are identical.

### 4.3 v7 release Receipt status needs complete verification

Cavetto CI pins v7 download URLs and SHA values. An Expo/Exact issue #753 maintainer comment on 2026-11-19 says Exact moved to v7. However, the top of Ibex `docs/hermes-vanilla-release.md` observed during this audit still labels v7 as a “Staged v7 release”.

This audit does **not** claim all v7 assets, release attestations, and Receipts have been revalidated. P1 must fetch actual release assets and verify target coverage, SHA-256, Sigstore attestations, and canonical Receipts before selecting one artifact policy for every Cavetto Native target.

References:
- [Ibex vanilla release notes](https://github.com/expo/ibex/blob/main/docs/hermes-vanilla-release.md)
- [Exact Android x86_64 Hermes bundle issue #753](https://github.com/expo/exact/issues/753)
- [Cavetto Android build workflow](../.github/workflows/cavetto-cross-platform-runtime.yml)

## 5. Current six-platform target matrix

Matrix declares 13 target records: 9 marked build/package/run, 2 marked build/package, and 2 unsupported.

| Platform | Target | Current status | Notes |
|---|---|---|---|
| Linux | x86_64 | supported build/package/run | GNU |
| Linux | aarch64 | supported build/package/run | GNU |
| Windows | x86_64 | supported build/package/run | MSVC |
| Windows | ARM64 | unsupported | No current Hermes resolver archive |
| macOS | arm64 | supported build/package/run | Apple |
| macOS | x86_64 | supported build/package/run | Intel / Rosetta runner |
| iOS | arm64 Simulator | supported build/package/run | Current Simulator runtime evidence |
| iOS | x86_64 Simulator | supported build/package | Matrix does not declare Run |
| iOS | arm64 Device | supported build/package | Unsigned IPA; physical-device run excluded |
| Android | arm64-v8a | supported build/package/run | KVM AVD / ARM translation |
| Android | x86_64 | supported build/package/run | Native x86_64 Hermes v7 artifact |
| Android | armeabi-v7a | unsupported | No current Hermes bundle |
| Web | wasm32 | supported build/package/run | Hermes and GPUI Web use different WASM targets |

P1 must not silently expand this scope to Windows ARM64 or Android 32-bit.

## 6. Current Web/Emscripten build path

### 6.1 Target and artifacts

- Source: `https://github.com/facebook/hermes.git` at commit `d412d3bd...`.
- Runtime mode: Full VM.
- Outputs: `hermes.js` + `hermes.wasm`.
- Build entry: `tools/bench/build_hermes_wasm.py`.
- C++ bridge: `platforms/web/hermes-wasm/hermes_wasm_bridge.cpp`.
- Scene Runtime Worker: `platforms/web/cavetto-hermes-worker.js`.
- Isolated Eval Worker: `platforms/web/cavetto-hermes-eval-worker.js`.
- GPUI Web Host Rust crate: `wasm32-unknown-unknown`, not Hermes Engine target.

### 6.2 Current build configuration

The Browser workflow pins Emscripten SDK **3.1.74**. Emscripten Full VM build configuration includes:
- Full `hermesvm_a` and JSI;
- `HERMESVM_ALLOW_CONCURRENT_GC=OFF`;
- `HERMESVM_EXCEPTION_ON_OOM=true`;
- `HERMES_ENABLE_RTTI=true`;
- `HERMES_UNICODE_LITE=true`;
- `HERMES_ENABLE_INTL=false`;
- Debugger behind a separate build argument;
- single-thread SerialExecutor patch for the non-pthread Web build.

The builder records emcc version in its manifest, but accepts any emcc already on PATH. It does not require the CI version. P1 must make Emscripten version part of Matrix/build configuration and assert it.

### 6.3 Latest CI evidence

On Cavetto baseline commit `9d78a51c...`:
- Workflow Run [48081393802](https://github.com/tims-SP/Cavetto/actions/runs/48081393802) contains successful job **p0-build-pinned-hermes-wasm**.
- That job used Emscripten 3.1.74 to build Full Hermes WASM and JSI Bridge, then checked manifest and SHA-256.
- Subsequent Browser benchmark macOS/Linux jobs failed at `npm ci` because package manifest and lockfile were out of sync, specifically missing `@cavetto/devtools-redux@0.1.0`. This is not a Hermes WASM build failure.

The Web Engine build path therefore has a recent successful CI build record. A complete Browser behavior matrix cannot be inferred from that run.

## 7. Runtime API and behavior audit

### 7.1 Existing Runtime entry points

| Implementation | Current responsibility |
|---|---|
| `HermesBridge` | Thread-affine Hermes VM, JSI globals, HBC/source evaluation, Debugger, Heap |
| `SceneRuntime` | Hermes VM plus Scene Mutation Sink and Inspector |
| `EvalRuntime` | Independent Full VM, base shims, source-size/heap limits |
| `EvalWorker` | Native worker thread, command queue, soft timeout and recreation |
| Web Scene Worker | Emscripten Hermes WASM, Scene/Capability/Inspector bridge |
| Web Eval Worker | Dedicated Web Worker, isolated globals, resource limits, hard termination on timeout |

These are current implementation facts, not proof every behavior passed on every target in the latest CI run.

### 7.2 P0 finding: SceneRuntime JS-internal eval differs from accepted design

The accepted [Cavetto Runtime Eval Design](CAVETTO_RUNTIME_EVAL_DESIGN.md) says SceneRuntime always uses `withEnableEval(false)` for JS-internal `eval()` / `new Function()`. Host-side `eval_source()` remains available through Full Hermes.

Actual code:
- Native `HermesBridge::new()` sets `enable_eval: cfg!(feature = "scope-debug")`.
- `SceneRuntime::new()` calls `HermesBridge::new()`; Native SceneRuntime therefore allows JS-internal eval in a scope-debug build.
- Web Scene Worker `createAndBootVm()` calls `cavetto_hermes_wasm_create(..., enable_eval=1, isolated=0)`; Web Scene VM also enables JS-internal eval.
- Eval Worker defaults `enableEval=false`, matching the design.

**P0 does not guess which side should change.** Before P2, confirm the accepted rule and align implementation/spec. If SceneRuntime must remain eval-disabled, pass false in Native and Web Scene Runtime. Debugger paused-frame evaluation should use dedicated Debugger API / host-side `debug.eval_frame`, not JS-internal eval. Add cross-platform assertions.

### 7.3 Scheduler and timeout semantics differ internally

- Native HermesBridge is `!Send + !Sync`; VM access is constrained to its owner thread.
- Native EvalWorker uses an OS thread and channel. Its timeout returns to the caller and detaches a stuck worker; it does not necessarily terminate synchronous C++ execution.
- Web EvalWorker uses a dedicated Worker; the caller can hard-terminate it with `worker.terminate()`.
- Web Scene Worker's synchronous capability call uses SharedArrayBuffer/Atomics and requires browser isolation headers.
- Web Hermes SerialExecutor has a dedicated single-thread adaptation. Native pthread assumptions must not leak into that build.

Unify observable Runtime behavior and timeout/error classification, not internal execution mechanism.

## 8. CI baseline and verification status

Push workflows associated with Cavetto main baseline `9d78a51c...`:

| Workflow | Run | Result | Evidence |
|---|---|---|---|
| Docs Catalog & Traceability Check | [48081393741](https://github.com/tims-SP/Cavetto/actions/runs/48081393741) | success | Documentation catalog and traceability check passed |
| Cross-Platform Standard Runtime & Baseline Gate | [48081393763](https://github.com/tims-SP/Cavetto/actions/runs/48081393763) | failure | Platform jobs stopped at `npm ci` due to missing `@cavetto/devtools-redux@0.1.0` in lockfile |
| Standalone Release Performance Suite | [48081393727](https://github.com/tims-SP/Cavetto/actions/runs/48081393727) | failure | Platform jobs stopped at the same `npm ci` lockfile mismatch |
| Browser Engine Differential & Extreme Stress Benchmark | [48081393802](https://github.com/tims-SP/Cavetto/actions/runs/48081393802) | failure | Hermes Emscripten build job succeeded; later Browser jobs stopped at `npm ci` |

Keep verification claims separate:

- **Verified:** Docs Catalog & Traceability workflow succeeded.
- **Verified:** Latest Browser workflow Full Hermes Emscripten build and manifest/SHA check succeeded.
- **Unverified:** Complete clean Native six-platform build/package/run matrix for this SHA; workflows stopped at npm installation.
- **Unverified:** This P0 audit did not execute local Cargo builds or full test suite.
- **Non-Hermes blocker:** npm lockfile mismatch is an independent repository issue. Do not report it as a Hermes compilation defect.

## 9. P0 findings and follow-up

| ID | Finding | Priority | Follow-up |
|---|---|---|---|
| HERM-P0-01 | ADR incorrectly described Native as `link-lean`; actual link path selects Full VM | P0 doc error, corrected in this change | P0 |
| HERM-P0-02 | Native mostly uses v5 resolver pins while Android CI uses v7 overrides; local Android can fall back to v5 | High | P1 |
| HERM-P0-03 | Matrix records only Android x86_64 release tag, not full arm64+x86_64 artifact identity and digests | High | P1 |
| HERM-P0-04 | Emscripten SDK is pinned only in CI; local builder accepts any emcc from PATH | Medium | P1 |
| HERM-P0-05 | SceneRuntime JS eval differs between implementation and accepted design on Native scope-debug and Web Worker | High | Resolve before P2 |
| HERM-P0-06 | Web uses Unicode Lite with Intl disabled; Native artifact ICU/Intl profiles differ | High | P1/P4 |
| HERM-P0-07 | Native/Web C++ bridges duplicate some Runtime management behavior; convergence boundary needs code-level audit | Medium | P2 |
| HERM-P0-08 | Latest complete cross-platform CI is blocked by npm lockfile drift, so no same-SHA full Native matrix evidence exists | High | Independent dependency fix; rerun during P4 |

## 10. P0 completion

The requested P0 read-only investigation is complete:
- Read Cavetto AGENTS.md and required documentation trace chain.
- Checked product catalog entries FTR-FRM-001, FTR-FRM-002, FTR-FRM-007, FTR-INP-001, FTR-INP-002, and FTR-DEV-005, including source/test ownership.
- Checked Native Cargo dependency, Cargo.lock pin, C++ build script, Hermes archive selection, and link libraries.
- Checked Web Hermes WASM bridge, both Worker entry points, Emscripten builder, and CI SDK version.
- Checked all 13 Matrix target records and their build/package/run statuses.
- Compared Cavetto's Ibex pin with the observed Ibex main commit.
- Inspected latest main-branch workflows and failure steps, separating successful Hermes WASM build from later npm installation failures.

P0 does not include P1 code migration. It does not add Engine Sys, change Hermes source commit, update Ibex Cargo revision, or expand platform support.

**P0 verdict:** baseline and primary conflicts are identified; P1 design/implementation may begin. Complete Native six-platform acceptance remains unverified.
