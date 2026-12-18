# Single Framework & Solid 2.0 Migration Plan

> Historical migration plan (pre-migration baseline and gates retained). Current framework selection and status are in DOM-FRM and FTR-FRM-004.

- **Status:** Historical migration record; current status in FTR-FRM-004.
- **Owner:** `DOM-FRM` / `DOM-UIK` / `DOM-DEV`
- **Target direction:** One first-party UI framework — SolidJS — over the existing framework-neutral Scene and GPUI Host
- **Current baseline:** `solid-js@1.9.15`, `babel-preset-solid@1.9.10`, four framework adapters
- **Candidate target:** `solid-js@2.0.5`, `@solidjs/universal@2.0.5`, `@solidjs/babel-plugin@2.0.4` (exact pins; subject to Hermes/HBC proof)

## 1. Decision boundary

Cavetto should maintain one first-party application framework, SolidJS. Svelte, Vue and React are not required as parallel product runtimes, component implementations, DevTools targets or CI acceptance dimensions.

This does **not** make the Rust runtime Solid-specific. Keep these boundaries framework-neutral:

- Hermes VM ownership and HBC execution;
- typed JSI Mutation sink;
- retained Scene and Mutation contract;
- GPUI Host Renderer, layout, hit testing, native input and painting;
- Agent Development Runtime, operation protocol, Evidence Store and Test Control;
- Capability Registry, Dynamic Permission Engine and Network Gateway.

Solid owns framework-side composition, state and component lifecycle. Its adapter converts Solid renderer operations into the existing Scene contract. Do not move Solid signals, memos, owners or effects into Rust.

The single-framework decision is independent of the Solid 2.0 upgrade. If the Solid 2.0 compatibility proof fails, Cavetto can still converge on Solid 1.9.15 while the 2.0 issue remains isolated. Do not retain the other frameworks merely to wait for a version upgrade.

## 2. Research findings (2026-12-09)

### 2.1 Candidate package set

The official Solid repository currently publishes the following compatible release line:

| Package | Candidate exact version | Role |
|---|---:|---|
| `solid-js` | `2.0.5` | Solid core / reactive runtime |
| `@solidjs/universal` | `2.0.5` | Custom renderer runtime |
| `@solidjs/babel-plugin` | `2.0.4` | JSX compilation for the existing Babel + esbuild build |
| `@solidjs/compiler` | Not in first migration | Optional native/Oxc compiler path; not needed to prove the current build |

The `@solidjs/universal@2.0.5` package declares `solid-js ^2.0.5` as a peer dependency and `node >=22.12.0` as its engine. Pin the Solid runtime and universal package together; the universal implementation imports `solid-js/internal`, so avoid floating versions that can create an untested internal API pairing.

Use the Babel plugin as the first migration path. Cavetto currently has a custom esbuild build using Babel for JSX. The official plugin supports Babel 7 and Babel 8; the repository's current Babel 7.28.5 satisfies its published peer range. Do not introduce Vite or a second compiler pipeline just to adopt Solid 2.0. Evaluate `@solidjs/compiler` separately only if a measured build-time problem justifies it.

Upstream references:

- [Solid releases](https://github.com/solidjs/solid/releases)
- [Solid Universal 2.0 README](https://github.com/solidjs/solid/blob/main/packages/universal/README.md)
- [Solid Universal renderer implementation](https://github.com/solidjs/solid/blob/main/packages/universal/src/universal.ts)
- [Solid 2.0 Babel plugin](https://github.com/solidjs/solid/blob/main/packages/babel-plugin/README.md)
- [Solid 2.0 migration guide](https://github.com/solidjs/solid/blob/main/documentation/solid-2.0/MIGRATION.md)

### 2.2 Universal Renderer contract changes

The Solid 1.x adapter at `renderers/solid.js` imports `createRenderer` from `solid-js/universal` and exports the returned `use` helper. Solid 2.0 moves the package to `@solidjs/universal` and the returned Renderer contract now exposes `applyRef` and `ref` instead of `use`.

The 2.0 renderer contract also:

- accepts optional `staticProps` in `createElement(tag, staticProps)`;
- exposes a split-phase renderer `effect(compute, apply, options?)`;
- supports named renderer-effect options;
- accepts optional `createSentinel` and `cleanupNodes` host hooks;
- wraps `render()` with deferred top-level mounting and a tail `flush()`, so uncaught top-level async work can hold the initial commit.

Consequently, the adapter cannot be migrated by changing only the import path. It must implement the new return contract, apply static properties when creating host nodes, and prove the scheduling / disposal semantics against Scene.

### 2.3 Compiler changes

The current build script uses `babel-preset-solid` as a Babel preset with `generate: "universal"`. Solid 2.0 replaces that package with `@solidjs/babel-plugin`, configured as a Babel plugin and pointed at the custom renderer module:

- preserve `generate: "universal"`;
- set `moduleName` to the Cavetto Solid renderer entry;
- verify that emitted helper imports resolve to the new Renderer exports;
- set `builtIns` explicitly to the control-flow exports that Cavetto actually forwards (currently `For` and `Show`), or add the required exports deliberately. Do not inherit the full plugin default list when the custom renderer does not export every built-in;
- validate the generated event path. The custom renderer uses its own Scene listener table, so the Universal output must not silently assume DOM delegated-event helpers;
- preserve the existing esbuild output, HBC v99 compilation, source maps and artifact manifest behavior;
- evaluate dev-only `sourceNames` (component names, binding names and source locations) as an optional improvement to Agent attribution, without enabling extra metadata in production builds.

Do not add the experimental/native compiler path to this migration unless the Babel path fails a required compile or runtime case.

### 2.4 Application API and semantic changes

The migration guide documents behavior changes beyond package names. The current repository scan has already identified the following affected patterns:

| Solid 1.x pattern | Solid 2.0 direction | Cavetto impact |
|---|---|---|
| `createEffect(fn)` callback-style side effect | `createEffect(compute, apply)` split phases | `packages/ui-kit/solid/motion.jsx` needs a deliberate compute/apply conversion |
| `Context.Provider` | Use the Context component itself as provider | `MotionGroupContext.Provider` in `packages/ui-kit/solid/motion.jsx` must change |
| Signal setter followed by immediate read | Writes become visible at the flush boundary; use explicit `flush()` only when synchronous observation is required | Audit Inspector snapshots, receipts and test assertions that read state immediately after a write |
| `onMount` | `onSettled` | Search all first-party Solid components and update any actual call sites |
| Refs run under component owner | 2.0 ref callbacks are unowned | Ensure ref callbacks only capture/use nodes; put owned setup and cleanup in the component scope or a directive factory |
| `Index` | `For keyed={false}` | Search and remove any old list API use |
| `Suspense` / `ErrorBoundary` | `Loading` / `Errored` | Audit imports and component behavior if present |
| `mergeProps` / `splitProps` | `merge` / `omit` | Audit imports and utilities if present |

A targeted inventory of the 14 JavaScript/JSX files under `apps/solid/`, `apps/settings-solid/` and `packages/ui-kit/solid/` found:

- `createSignal`, `createMemo`, `Show` and `For` are the main application/reactivity APIs in use.
- The one callback-style `createEffect` call and both `Context.Provider` tags are in `packages/ui-kit/solid/motion.jsx`.
- No `onMount`, `Index`, `Suspense`, `ErrorBoundary`, `mergeProps` or `splitProps` use was found in those 14 files. This is a scoped inventory, not a claim about every source/test/tool file in the repository.
- Ref callbacks in the inspected Solid UI Kit capture nodes and schedule registration work; no `onCleanup` was found inside those callbacks. Their ownership and teardown behavior still need executable tests.

One concrete flush-boundary hazard is already visible in `apps/settings-solid/App.jsx`: the save/retry path calls `setRetryCount` before publishing an Inspector snapshot, and the capability paths call `setCapStatus` before publishing. The snapshot currently rereads those signals immediately. Under Solid 2.0 that can publish the previous value. Prefer passing the just-computed value into the snapshot payload; use explicit `flush()` only where a synchronous read-after-write contract is genuinely required.

This inventory narrows the expected migration surface, but it is not proof of compatibility. The full source audit and executable migration tests remain required.

### 2.5 The critical unknown: Hermes

No repository evidence currently proves Solid 2.0.5 or its new compiler output runs correctly in Cavetto's pinned Hermes build on all targets. The browser/Node support statement from Solid does not establish Hermes or HBC compatibility.

This is the first technical gate. A package install or successful Node bundle is insufficient. Require:

1. JSX transformed with `@solidjs/babel-plugin` in `universal` mode;
2. HBC v99 compilation using Cavetto's pinned `hermesc`;
3. evaluation by the pinned native Hermes VM and Hermes WASM runtime;
4. actual JSI Mutation emission into Rust Scene;
5. live GPUI rendering and event round-trip;
6. disposal, updates, error and async scheduling tests.

Until that passes, Solid 2.0 compatibility is **unverified**.

## 3. Ordered work plan

The order intentionally separates the version migration from the destructive removal of the other framework implementations.

| Priority | Task | Scope and deliverable | Exit condition / dependency |
|---|---|---|---|
| **P0** | Freeze the current Solid baseline and inventory 1.x usage | Record Solid-only build output, HBC identity, initial Scene snapshot, event/update behavior and current test results. Scan Solid apps, UI Kit, Inspector and HMR for 1.x APIs and imports. | Reproducible baseline and call-site inventory; no source changes required. |
| **P1** | Solid 2.0 Universal compatibility spike | Build a minimal isolated vertical slice with exact candidate versions. Adapt a copy/branch of the Solid renderer to the 2.0 contract. Test static props, text, reactive children, `Show`, keyed `For` reorder, listener add/remove, ref application, cleanup, deferred mount and flush behavior. | Native Hermes **and** Hermes WASM both evaluate HBC v99 and produce correct Scene mutations. Otherwise stop the 2.0 upgrade and retain Solid 1.9.15 as the single framework. |
| **P2** | Migrate the first-party Solid runtime and compiler | Replace `solid-js/universal` with `@solidjs/universal`; replace `babel-preset-solid` with `@solidjs/babel-plugin`; implement the new renderer exports and static-prop path; pin the 2.0 package set. | Existing benchmark app and settings app build, mount, update, receive events and dispose with unchanged Scene/Host contracts. Depends on P1 passing. |
| **P3** | Migrate Solid UI Kit and application semantics | Convert Motion effects to compute/apply; replace Context Provider syntax; audit signal read-after-write behavior, refs/cleanup, list semantics, component imports and every other confirmed 1.x API use. | Solid UI Kit conformance and interactive settings scenarios pass; no old Solid API remains in active first-party source. |
| **P4** | Converge DevTools and application update integration | Keep one Solid Inspector adapter; remove Svelte-specific inspection. Verify state snapshots after flush, framework source attribution, Full Reload and Solid HMR/refresh recovery. Keep the Rust Dev Runtime and protocol framework-neutral. | Inspector, operation receipts, update/reload and debug-first tests work for the single Solid target. |
| **P5** | Remove Svelte, Vue and React implementations | Remove their renderers, demo apps, UI Kit directories, framework-only dependencies, build targets, parity branches, mocks and fixtures. Preserve benchmark evidence as historical evidence, not active framework support. | Active source, package manifests, build scripts and tests have only Solid as a first-party UI framework. |
| **P6** | Reconcile architecture, catalog and CI | Update ADR, DevTools architecture, Host/UI Kit plans, feature catalog, README and framework domain. Remove obsolete framework feature claims; regenerate the read-only catalog view and validate it. Reduce CI to Solid while retaining platform coverage and existing acceptance guardrails. | `python3 tools/docs_catalog.py --generate`, `python3 tools/docs_catalog.py --check`, relevant Rust/Node/TypeScript tests and CI workflows pass. |
| **P7** | Six-platform and performance acceptance | Build/run Solid 2.0 through native desktop, Web/WASM, iOS and Android paths. Compare against the frozen Solid 1.9 baseline using the same workloads and targets. Measure package and bundle size after removing the other frameworks. | All supported six-platform gates pass; no regression in Mutation/Scene correctness; measured performance and size deltas are reported rather than assumed. |

### Dependency rule

- P0 → P1 → P2 → P3 → P4.
- P5 must not start until P2 and P3 pass; otherwise three removals and a major Solid migration become one hard-to-debug change.
- P6 follows the actual source changes so the catalog describes implemented reality.
- P7 is the final acceptance gate, not a substitute for the preceding targeted tests.

## 4. Compatibility spike test matrix

| Area | Required cases | Failure signal |
|---|---|---|
| Compiler | JSX, control-flow auto imports, custom `moduleName`, source maps, dev/release transforms | unresolved helper imports or output that targets DOM instead of Universal |
| Renderer | Element/static props, text, fragments/sentinels, child insertion, keyed reorder, removal | Scene tree differs from expected node order or content |
| Reactivity | Signal/memo updates, split effects, batching and explicit flush | stale Inspector state, missed mutation or non-deterministic commit |
| Events | Handler registration, replacement, removal and GPUI-to-Hermes round-trip | duplicate, stale or missing callbacks |
| Lifecycle | Ref application, cleanup, root disposal and remount | owner leaks, callbacks after disposal or stale Scene nodes |
| Async | Deferred initial render, pending child resolution, error propagation | partial initial Scene or incorrect commit ordering |
| Hermes | Native HBC v99 and Web Hermes WASM HBC v99 | bytecode rejection, unsupported runtime primitive or divergent behavior |
| DevTools | Inspector projection, source attribution, Full Reload, HMR/refresh | inaccessible state, broken revision identity or failed recovery |

The proof must use the real GPUI Host input path for GUI claims. JS-only callback dispatch is useful for unit isolation but is not GPUI E2E evidence.

## 5. Non-goals and preservation rules

- Do not rewrite GPUI, the Rust Host Renderer, Scene, Mutation protocol or Agent Runtime to depend on Solid internals.
- Do not create a new generic multi-framework plugin system or maintain dormant adapters "for future use".
- Do not introduce Vite, React Native, DOM compatibility, a general CSS runtime or a second renderer tree.
- Do not combine this work with a Solid 2.0-to-Oxc compiler migration; prove the Babel/esbuild path first.
- Do not discard historical Svelte/Solid benchmark results, source material or evidence. Mark them historical, but remove their active build/test obligations.
- Do not claim a six-platform Solid 2.0 baseline until each platform's declared gate has actually passed.

## 6. Current status

- **Confirmed:** Solid is the selected primary framework in the existing ADR; the repository currently still builds four framework families.
- **Confirmed:** Current Solid dependencies are `solid-js@1.9.15` and `babel-preset-solid@1.9.10`.
- **Confirmed:** Current Solid renderer exports the 1.x `use` helper; the current Solid UI Kit Motion module uses callback-style `createEffect` and `Context.Provider`.
- **Confirmed upstream:** Solid 2.0.5 and `@solidjs/universal@2.0.5` are published; the universal package requires Solid 2.0.5 and Node >=22.12.0. `@solidjs/babel-plugin@2.0.4` is the corresponding 2.0 Babel compiler package.
- **Not yet verified:** Solid 2.0 HBC v99 compilation and execution on Cavetto Native Hermes and Hermes WASM.
- **Not yet implemented:** Single-framework removal, Solid 2.0 dependency migration, UI Kit migration, DevTools cleanup and CI reduction.

The plan is accepted as the work order; implementation status remains governed by `docs/product/catalog.json` and executable evidence.
