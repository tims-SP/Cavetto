# Cavetto App — TypeScript Analysis Module Design

- **Status:** Current approved direction; implementation not started.
- **Product owner:** Cavetto App (first-party foundation application).
- **Runtime:** Pinned Hermes Lean VM, HBC v99.
- **Compiler API:** `@typescript/typescript6@6.0.2`.
- **Scope authority:** This document records the current plan for the Cavetto App TypeScript tool. Where an older general architecture passage conflicts with this scoped plan, this plan takes precedence for this module. It does not reopen unrelated application-ecosystem or DevTools decisions.

## 1. Product placement and boundaries

The TypeScript analysis capability is an **optional internal tool module of the Cavetto App foundation application**.

The user invokes a TypeScript analysis action in Cavetto App. Cavetto App obtains the corresponding first-party tool resource when it is first needed, verifies it, caches it according to the app's resource lifecycle, and makes it available to the tool runtime. The analysis module is not part of the app's mandatory startup payload.

This is not:

- a third-party plugin, extension marketplace, provider package, or application installer;
- a new Foundation App or a standalone Developer Workbench;
- a service inside Cavetto Dev Runtime or a new DevTools control-plane RPC;
- a TypeScript compiler or type checker implemented in Rust;
- a new JavaScript runtime, a Node.js installation, or an arbitrary source-code execution facility.

The Cavetto App owns the user-facing tool entry, resource acquisition/cache lifecycle, project-file selection and authorization, and presentation of diagnostics. The TypeScript module owns TypeScript compiler logic and in-memory project analysis. Hermes owns JavaScript execution of the precompiled tool module. The Rust boundary is limited to the existing Hermes bridge and the minimal worker/request transport needed by the app.

The older `DOM-ECO` package/provider design is not a dependency of this capability. The module is a first-party resource shipped for Cavetto App, not a dynamically installed application package.

## 2. Core decision

Ship the TypeScript 6 compiler API as a **precompiled HBC tool module** and execute it in the existing Hermes Lean VM.

The data and execution paths are distinct:

```text
TypeScript project source files
        |
        | bounded project snapshot (data)
        v
TypeScript 6 Compiler API (HBC module)
        |
        | Program / CompilerHost / TypeChecker
        v
Diagnostics and structured analysis results
```

The TypeScript source being analyzed is input data. It is parsed and analyzed by TypeScript; it is not passed to Hermes `eval`, `eval_source`, or another source execution API.

Build-time tool packaging is separate:

```text
@typescript/typescript6@6.0.2
        |
        | bundle the public Compiler API entry point
        v
JavaScript tool bundle
        |
        | pinned hermesc from the Cavetto Hermes build
        v
HBC v99 TypeScript tool artifact
        |
        | lazy resource acquisition by Cavetto App
        v
Hermes Lean VM
```

The device does not need Node.js, npm, a shell, or a TypeScript CLI. Node/esbuild may be used on the trusted build machine to assemble the tool artifact; they are not runtime dependencies on the device.

## 3. TypeScript compiler strategy

### 3.1 Pin the JavaScript Compiler API

Use the public API re-exported by `@typescript/typescript6@6.0.2`. Pin the version used to build the artifact; do not resolve an unbounded `latest` version at app runtime.

TypeScript 7's native compiler is not a drop-in replacement for the TypeScript 6 programmatic Compiler API used by this module. The selected package deliberately retains the TypeScript 6 API surface. Re-evaluate this decision only when a replacement API meets the same embedded-runtime requirements and has passed the same acceptance suite.

### 3.2 Project-level checking uses Program

The primary operation is multi-file project analysis. Build a TypeScript `Program` using `createProgram()` and a Cavetto-owned in-memory `CompilerHost`.

The checker path is:

1. Construct a normalized virtual file map from the supplied project snapshot and the selected TypeScript standard-library declaration files.
2. Create the `CompilerHost` over that map; do not use the default Node-backed filesystem host.
3. Create one `Program` over the declared root files and supported compiler options.
4. Collect configuration, options, syntactic, global, and semantic diagnostics.
5. Use `program.getTypeChecker()` for structured symbol/type inspection operations that are explicitly requested by the app.
6. Normalize diagnostics and analysis results into the Cavetto tool response schema.

Use `getPreEmitDiagnostics(program)` or the equivalent specific diagnostic methods for full project checking. `transpileModule()` is a single-file transpilation helper and is **not** a substitute for cross-file type checking.

The first implementation is a checker, not a replacement for the existing app build pipeline. JavaScript emit, a language server, watch mode, refactoring, code fixes, and a full editor integration are outside the first acceptance boundary.

### 3.3 Virtual CompilerHost

All compiler file access is backed by an in-memory virtual file system owned by the TypeScript module. Implement the required CompilerHost surface, including:

- source-file creation and reads;
- `fileExists`, `readFile`, and `writeFile` (writes remain in-memory unless the app explicitly consumes an emitted artifact in a later feature);
- current directory, canonical path, case-sensitivity, and newline behavior;
- directory enumeration and module resolution against the supplied virtual file set;
- TypeScript standard-library declaration lookup.

Do not invoke `ts.sys` or fall back to Node `fs`, `path`, `process`, environment variables, or host filesystem discovery. Do not fetch missing type packages from the network during a check.

The project snapshot may include source files, declaration files, and package metadata needed for module resolution. The app is responsible for providing only files the user has authorized the tool to inspect. The compiler module never broadens that scope by scanning the device or an arbitrary directory.

The standard `lib.*.d.ts` files required by supported compiler targets must be packaged with the TypeScript tool resource or supplied through its versioned resource manifest. Additional environment typings such as Node or DOM are included only when declared and provided; they are not silently assumed.

## 4. Runtime topology and existing Hermes interfaces

### 4.1 Dedicated Hermes tool worker

Run the compiler in a dedicated worker thread owned by Cavetto App, separate from the interactive application `SceneRuntime`.

The worker creates and uses its own `HermesBridge` on that same thread. This respects the bridge's `!Send + !Sync` thread-affinity contract and prevents a synchronous project check from blocking the UI/Scene Runtime thread.

Do not construct a `SceneRuntime` for the compiler. It does not render UI, emit Scene mutations, or need the application mutation sink and Inspector wiring.

### 4.2 Existing bridge calls are sufficient

The current Cavetto Hermes bridge already exposes the operations required for the first version:

1. `HermesBridge::new()` creates a runtime.
2. `HermesBridge::eval_hbc()` loads the TypeScript compiler HBC module.
3. `HermesBridge::call_global()` invokes one known, module-owned global dispatcher with a serialized, typed request and returns its serialized result.

The module should expose a stable entry point such as `globalThis.__cavettoTs6Dispatch`. The Rust worker calls that one registered entry point; the caller cannot select arbitrary global functions or JSI methods.

The existing runtime configuration keeps `withEnableEval(false)`. The implementation does not require `eval_source()`, unrestricted `eval()`, a Full Hermes VM, a new C++ shim function, or a change to Hermes upstream source.

Do not add an API to Hermes solely to pass TypeScript source text. Source text belongs in the virtual project snapshot handled by the compiler module, not in the VM's source-evaluation interface.

### 4.3 Request lifecycle

A bounded request follows this sequence:

1. Cavetto App checks whether the first-party TypeScript tool resource is available locally.
2. If absent, the app obtains the pinned artifact through its own resource-delivery mechanism and verifies the manifest digest and HBC compatibility metadata.
3. The tool worker creates its Hermes Lean runtime and evaluates the HBC artifact once.
4. The app submits a typed project-check request to the worker.
5. The worker calls `__cavettoTs6Dispatch` through `call_global()` and returns structured JSON.
6. The app displays or stores the normalized diagnostics under the current user action.
7. The worker may reuse the loaded compiler module for subsequent checks; project-specific virtual files and compiler state must be released or reset at the end of their declared lifecycle.

If the tool artifact is missing, has a digest mismatch, or targets an incompatible HBC version, the feature reports unavailable and does not attempt to execute it.

## 5. Tool request and response contract

The first public operation is `project.check`. Keep the request typed and bounded; do not expose arbitrary JavaScript callbacks, custom compiler transformers, host hooks, or arbitrary compiler object graphs.

Conceptual request:

```json
{
  "protocolVersion": 1,
  "operation": "project.check",
  "requestId": "request-identifier",
  "rootFiles": ["src/index.ts"],
  "files": [
    { "path": "src/index.ts", "text": "import { value } from './value';" },
    { "path": "src/value.ts", "text": "export const value: number = 1;" }
  ],
  "compilerOptions": {
    "strict": true,
    "target": "ES2022",
    "module": "ESNext",
    "moduleResolution": "Bundler"
  }
}
```

This is a conceptual wire shape, not a finalized schema. The implementation must define:

- a normalized, relative virtual path format and deterministic path/case behavior;
- maximum file count, per-file size, total snapshot size, and diagnostic count based on measured device limits;
- an explicit allowlist and validation rules for compiler options;
- deterministic handling of missing imports, unsupported options, and unavailable declaration packages;
- a stable diagnostic response containing file path, start/end offsets, line/column, category, diagnostic code, message, and related information when available;
- a distinction between a successful check with diagnostics and a tool/runtime failure.

The initial interface may send file contents in bounded JSON batches through the existing `call_global()` path. Benchmark serialization and memory-copy costs with realistic project snapshots. Add a binary/typed-array bridge only if measured payload sizes or latency make the JSON path inadequate; do not expand the Hermes C++ API preemptively.

## 6. Security and resource boundaries

- TypeScript source is compiler input data and is never executed as part of `project.check`.
- The compiler worker has no Node filesystem, shell, network, process, or arbitrary native capability.
- The module receives only the project snapshot and compiler libraries explicitly provided by Cavetto App.
- Do not expose custom transformers, arbitrary module loaders, plugin execution, eval, or general JSI dispatch.
- Normalize virtual paths and reject paths that escape the virtual project root.
- Bound project inputs, compiler options, diagnostics, and retained virtual files. Determine concrete limits from the device benchmark rather than inventing a universal cross-platform limit.
- Run compilation off the interactive UI thread. A timeout can report an over-budget operation, but it must not be described as hard cancellation until the pinned Hermes runtime can safely interrupt synchronous compiler execution. Cancellation between requests and worker recreation are separate, testable behaviors.
- Treat this as logical runtime separation, not an OS-process sandbox. The input is not executed, but malformed or pathological projects can still consume CPU and memory; resource limits and adversarial tests remain required.

## 7. Implementation sequence

### T0 — HBC feasibility proof

Build the pinned TypeScript 6 API bundle, compile it with the same pinned `hermesc` used by Cavetto, and load it in a standalone Hermes Lean worker. Prove that the module initializes and that a known exported dispatcher can be called through the existing `call_global()` interface.

**Gate:** no Hermes upstream change, no `eval_source()`, no Node runtime on the target.

### T1 — Virtual multi-file type-check proof

Implement the in-memory CompilerHost and verify:

- syntax and semantic diagnostics across multiple files;
- relative imports and the supported module-resolution modes;
- TypeScript standard-library declarations for the selected target;
- strict type errors, missing symbols, and declaration-file diagnostics;
- deterministic results when the same snapshot is checked repeatedly.

**Gate:** the checker does not touch Node or host filesystem APIs.

### T2 — Cavetto App module integration

Connect the existing first-party optional-resource lifecycle to the HBC artifact, digest/version verification, worker start/reuse/teardown, typed requests, and diagnostic presentation.

**Gate:** the module is not downloaded or initialized until the user invokes the TypeScript tool; removing its optional resource does not break Cavetto App's baseline startup.

### T3 — Device-envelope and security verification

Measure artifact size, cold initialization, warm check latency, peak memory, and input-copy overhead on representative native/mobile targets. Exercise large projects, deep import graphs, malformed declarations, path traversal attempts, unsupported compiler options, repeated checks, and worker failure/recovery.

**Gate:** limits are based on observed device envelopes and failure results remain explicit.

## 8. Acceptance criteria

The design is accepted as implemented only when all of the following are demonstrated:

1. Cavetto App can acquire the TypeScript analysis module on demand without making it part of the mandatory application startup bundle.
2. The artifact is pinned, integrity-checked, and compatible with the deployed Hermes HBC version.
3. Hermes Lean loads the compiler module through `eval_hbc()` and invokes its fixed dispatcher through `call_global()`.
4. Multi-file TypeScript projects receive cross-file semantic/type diagnostics using `createProgram()` and the in-memory CompilerHost.
5. The compiler can resolve the declared standard library and supplied project declaration files without Node or network access.
6. TypeScript source is analyzed as data and is not executed by the tool.
7. Analysis runs outside the interactive Scene/UI Runtime thread.
8. Project and compiler resource limits are enforced, and resource/worker failures are reported distinctly from TypeScript diagnostics.
9. The same project snapshot produces deterministic normalized diagnostics on repeated runs.
10. No Hermes upstream source modification, Full VM dependency, arbitrary `eval`, plugin system, package manager, Dev Runtime compiler service, or Rust implementation of TypeScript semantics is introduced.

## 9. Explicit non-goals for the first version

- TypeScript Language Service, tsserver, LSP, editor completion, rename/refactor, code fixes, watch mode, and incremental background checking.
- Running arbitrary project JavaScript or evaluating the user's source after compilation.
- General-purpose package installation, third-party plugin discovery, provider registration, or executable-code hot loading.
- A replacement for Cavetto App's existing project/build pipeline.
- A second JavaScript runtime or a Node.js compatibility layer.
- Implementing TypeScript parsing, type checking, or semantic rules in Rust.
- A new Dev Runtime operation family or arbitrary Agent-accessible code execution API.

## 10. References

- [TypeScript Compiler API guide](https://github.com/microsoft/TypeScript/wiki/Using-the-Compiler-API)
- [`@typescript/typescript6` package](https://www.npmjs.com/package/@typescript/typescript6)
- [TypeScript Virtual File System](https://www.typescriptlang.org/dev/typescript-vfs/)
- [Cavetto Lean Hermes VM contract](./product/features/FTR-FRM-001-lean-hermes-vm-lifecycle.md)
- [Cavetto Framework Runtime domain](./product/domains/framework-runtime.md)
