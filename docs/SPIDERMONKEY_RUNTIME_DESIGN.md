# Cavetto JavaScript Runtime — SpiderMonkey target architecture

- Decision: Accepted target architecture, 2026-12-13.
- Implementation/verification: see FTR-FRM-010 in [catalog.json](product/catalog.json).
- Execution plan: [SpiderMonkey migration](SPIDERMONKEY_RUNTIME_MIGRATION_PLAN.md).
- Previous implementation: [Hermes maintenance and evidence](HERMES_RUNTIME_MAINTENANCE_PLAN.md).

## 1. Decision and scope

Mozilla SpiderMonkey is the single target production JavaScript engine for Cavetto across Windows, Linux, macOS, Android, iOS and Web. This closes the open-ended engine selection research. It is a target decision, not proof of current implementation. SpiderMonkey now powers the default development entry points ([integration evidence](CORE_ACTIONS.zh-CN.md)); Hermes remains the retained distribution and comparison baseline during the migration; replace it once the replacement passes the relevant gates. Do not sustain two production engine families indefinitely. Reopen selection only with evidence of a material blocker to the product goals, not because an isolated benchmark favors another engine.

Bun/JSC, Node/V8, Deno, Hermes, QuickJS and browser-native JS remain useful for independent experiments, build tooling, benchmarks and diagnosis. Browser-native JS is not a substitute for the selected Cavetto App execution backend on Web. Host JS glue, developer tooling and independent controls may use browser JS normally. Do not build a speculative multi-engine framework or a new JS interpreter, GC or JIT.

The purpose is controlled execution, portability, useful performance and Agent-first debugging, not a complete Node/Bun replacement. Node/Bun API coverage is secondary; it is not an engine acceptance gate. Preserve the existing Solid Universal renderer, default first-party Redux Toolkit convention, Scene/Mutation protocol, Motion, application identity, Shell/Skin, Capability and DevTools control plane. This decision does not select or modify a UI backend.

## 2. Upstream and platform boundaries

Prefer maintained Mozilla SpiderMonkey and Servo [mozjs](https://github.com/servo/mozjs) Rust bindings. Use the current supported upstream version that passes the gates; pin exact engine revision, binding revision, toolchain, features, ABI and build receipts in the actual build configuration. Use the same engine source revision across platforms wherever feasible; report and justify a necessary divergence before accepting it. Prefer upstream fixes or narrowly tested patches, not wholesale forks. Do not invent a second version authority for existing matrix tooling.

See the [GitHub Actions probe results](SPIDERMONKEY_RUNTIME_PROBE.md) for standalone execution, build limitations and reproducible samples.

| Target | Execution direction | Evidence boundary |
|---|---|---|
| Windows / Linux / macOS | Native SpiderMonkey, JIT where permitted | Standalone Rust host ran on all three desktop systems. Product integration pending. |
| Android | Native SpiderMonkey / NDK, JIT where permitted | x86_64 emulator ran the probe. ARM64 built. Device verification pending. |
| iOS | Native JITless, evaluate Portable Baseline Interpreter (PBL) | Patched ARM64 device and simulator builds linked. Simulator ran JITless with PBL off. Signed device execution pending. |
| Web | SpiderMonkey WASM, prefer WASI P1 first; PBL if supported | Linux Workers executed JS and debugger callbacks. Safari and Cavetto integration pending. |

Do not globally disable JIT to match iOS. On iOS do not depend on debugger-granted executable memory, runtime native machine-code generation/execution or unauthorized entitlements. Compilation to interpreted Stencil/bytecode is distinct from native AOT/JIT. A simulator is not a physical-device or distribution proof.

Web uses a dedicated application Worker and a real SpiderMonkey WASM instance, not an alternate engine or a precomputed Scene. WASI P1 is the initial integration route, not an exclusive long-term ABI mandate. Evaluate P2 only for an evidenced need. The GPUI Web host can retain its existing Rust target and separate WASM module. Implement only necessary imports, with explicit ownership and capability checks; no need for a full virtual OS. Document cross-origin isolation, browser support, message transport, cancellation and memory limitations; do not silently fall back to browser JS if unsupported.

## 3. Application source and compilation lifecycle

Canonical distribution is a source JS bundle plus Manifest, assets and source maps (TS may be transformed by build tooling). It must not require a specific engine bytecode version. Existing HBC v99 remains only the retained Hermes distribution format until cutover.

- Install/update: compile source without executing target application code, prefer SpiderMonkey Stencil for ordinary scripts and ESM. Evaluate eager compilation/delazification controls; confirm which functions really compile. Do not instantiate/evaluate application modules as a substitute for compile-only installation.
- Cache: serialize supported Stencil/bytecode and compiler metadata; scope to source/dependency identity, engine/build/ABI, target and compilation options. Treat caches as regenerable local data, not portable executable distribution or untrusted bytecode accepted from arbitrary sources.
- Start: validate cache identity and integrity, decode and instantiate for the actual Realm, then run the application. Verify cross-process hits; invalid/corrupt caches fail safely and regenerate from trusted source. Verify that cache ownership and application update boundaries cannot leak another application's state.
- Training and feedback: runtime delazification collection and JIT profiling may improve later runs when justified. Label separately from no-execution compilation. Do not promise that Stencil persists optimized JIT machine code or improves steady throughput.
- PBL interprets CacheIR without JIT machine code; validate actual build and execution mode. Weval, Wizer, PGO, snapshots and AOT are optional, evidence-driven optimizations, not mandatory migration stages. Explicitly distinguish compile-only from initialization that executes target code and from signed native AOT.

## 4. Isolation, ownership and scheduling

Default to a separate JS Runtime for each independent App Instance (including independently executing Skin applications). Multiple Realms may share an instance where semantics and trust permit. Realm has its own global environment; Compartment controls cross-compartment wrappers/object access; Zone partitions GC management. None alone is a complete security sandbox. Avoid one VM per component/page merely for architectural purity.

Keep engine APIs and rooted handles on their owning execution thread/Worker. No unsound re-entry while evaluating or crossing Host callbacks. Preserve logical identity, listener generation and ordering, task cancellation, resource disposal and failure receipts. The host owns event scheduling; use engine Promise/job facilities and explicit microtask checkpoints, timer scheduling, async completion and error delivery. Do not force identical thread topology on every platform.

Web separates untrusted apps by Worker and WASM instance by default; verify other applications remain responsive when one is paused, looping, traps or exhausts memory. Native independent Runtime is an execution isolation layer, not a process/OS security boundary; use stronger process/platform isolation when the threat model requires it. Provide heap/stack and execution budgets, interrupt, cancellation, destroy/recreate and recovery. Account separately for external/native memory and handles; document OOM cases which cannot safely continue. No unverified claim of hard total-memory enforcement. Avoid depending on discovered private memory offsets to interrupt an engine.

## 5. Rust Host, API and capability boundary

| Engine responsibility | Cavetto responsibility |
|---|---|
| ECMAScript, objects, GC, JIT/PBL, compilation | Application identity, lifecycle, resources, scheduling |
| JS function/object semantics and exceptions | Host functions, typed events, Scene/Mutation, GUI and Motion |
| Promise/job mechanisms | Platform I/O, task completions, cancellation and job checkpoints |
| Debugger primitives | DevTools authorization, target selection, transport, evidence |

System resources (files, network, sockets, databases, media, devices, native extensions, cross-app services) are mediated by the existing Capability Registry, Permission Engine, Network Gateway and Platform Providers. Default-deny, app identity and scoped authorization apply; do not expose unrestricted WASI or a second independent Node/Bun/StarlingMonkey permission system. Platform-specific features are negotiated explicitly, not reduced to a lowest-common-denominator emulation. Unsupported functionality is reported honestly.

Pure computation stays inside the engine or local adapter. Host data must preserve semantics and lifetime: rooted object/function handles, string conversion, typed arrays and ArrayBuffer ownership/borrowing where safe, Promise completion handles, batched events and streaming resources. Do not require JSON for all calls, nor pass raw pointers between independent WASM memories/VMs. Reuse compatible upstream pure JS/Rust libraries as actual applications need them. No obligation to reproduce every Node module, Native Addon ABI, virtual shell, package manager or operating system.

Preserve actual Host input routing, typed transactional mutation application, frame coalescing, control value semantics, Scene and presentation evidence. Keep application code, SDK and Host contracts independent of engine implementation names where their behavior is genuinely identical. Do not prematurely rewrite the existing engine-specific build/evidence machinery before the replacement exists.

## 6. Agent-first debugging and development

Use SpiderMonkey's engine Debugger API in a trusted separate Compartment/Realm, attached to the actual target application. Prefer reusing relevant [StarlingMonkey debugger](https://github.com/bytecodealliance/StarlingMonkey/tree/main/debugger) logic (including DAP where useful); not an obligation to depend on its full Runtime or TCP transport. Keep the existing Cavetto DevTools Session, leases, identities, provider/inspection, recording/replay, coverage, Mock/Fake/Fault, live intervention, update and evidence contracts. No new parallel timeline or permission service.

Validate breakpoints, step in/over/out, pause/resume, real frames and lexical variable inspection, mutations when supported, evaluation in paused frames, error/exception information, source maps and coverage. Heap/GC profiling, live replacement and optimized-out bindings are capability-dependent: report actual limitations and retain provenance. Do not silently reroute target execution into an isolated VM. Authorized Controller/Owner development sessions retain actual target JS execution and live state intervention without mandatory pre-registered typed experiments; ordinary production permissions and isolated evaluation remain separate. Debugger Realm and privileged bindings are not accessible to application code.

Web debugging must be controlled by Cavetto without requiring users to install an extension or open a browser remote debug port. A paused synchronous Worker cannot rely on its ordinary onmessage loop. First verify a bounded shared-memory command/response queue and atomic wakeup under COOP/COEP (or another proven suspension/transport mechanism when needed). Native may use local IPC. Do not claim a synthetic pause callback proves a real SpiderMonkey breakpoint. Verify disconnect/timeout recovery and other app progress while paused.

## 7. Evidence and change policy

See [migration plan](SPIDERMONKEY_RUNTIME_MIGRATION_PLAN.md) for gates. Retain current Hermes G1–G5, packaging, HBC checks and same-SHA evidence until the corresponding replacement is verified. Engine identity, actual execution mode, cache status, platform, build flags, benchmark workload and real Host render path must be explicit. Historical Hermes success is not SpiderMonkey success. Engine-level benchmark success is not product integration or physical presentation proof.

Primary references: [SpiderMonkey](https://spidermonkey.dev/), [Mozilla WASI browser demo](https://mozilla-spidermonkey.github.io/sm-wasi-demo/), [mozjs build workflow](https://github.com/servo/mozjs/blob/main/.github/workflows/build.yml), [Stencil API](https://github.com/servo/mozjs/blob/main/mozjs-sys/mozjs/js/public/experimental/JSStencil.h), [WASI PBL configuration](https://github.com/servo/mozjs/blob/main/mozjs-sys/mozjs/js/src/devtools/automation/variants/wasi-pbl), [StarlingMonkey debugger implementation](https://github.com/bytecodealliance/StarlingMonkey/blob/main/runtime/debugger.cpp), [Weval](https://github.com/bytecodealliance/weval), [Wizer](https://github.com/bytecodealliance/wizer). These are upstream implementation evidence and research entry points, not Cavetto acceptance results.

### Native source activation and string compilation

The trusted loader verifies source and supplies release metadata. Core binds a logical Subject and a session gateway to the source generation. SpiderMonkey Runtime maps its private Target to that binding and owns the JS thread, interrupts and turn budget. A reload prepares a fresh generation and gateway before replacement. Failure to prepare preserves the old generation. A failed running VM retires its authority before joining the worker. An installation manifest binds each role to the installation nonce and grant epoch, independent of the retained data directory. Bundled development artifacts have a separate identity and no inherited grants.

The JSAPI security callback denies application string compilation, including indirect eval and async/generator constructors. The Host still compiles trusted source and authorized DevTools input directly. Native JS may request declared health and private `storage.app` get/set. Storage accepts a JSON string of at most 64 KiB with a nonempty key of at most 256 bytes. Only key and value reach the provider. The Host derives the directory from both app and installation. Staged boot may read but cannot write. Contending writers fail without replacing a peer's data. AppGateway checks OS policy and dynamic denial. WASI has no native gateway. Node transport acceptance is separate.

Foundation submits independent Shell and provider messages before waiting for either reply. Each worker owns one Scene during its turn. The Host drains every submitted reply, even on failure, and uses the time from dispatch for the native wait budget. The browser waits for both Worker mailboxes before publishing a group. Neither path creates another engine scheduler. A coherent presentation can still wait for its slowest required provider.
