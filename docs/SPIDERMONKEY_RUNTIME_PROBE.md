# SpiderMonkey engine probes on GitHub Actions

> **Status:** Historical engine probe evidence (PR #46); migration progress is tracked in FTR-FRM-010 and the catalog.

**2026-12-12 UTC · [PR #46](https://github.com/tims-SP/Cavetto/pull/46) · FTR-FRM-010**

The standalone Rust host ran JavaScript on Windows, Linux, macOS, the Android emulator, the iOS simulator and three Linux browser engines. The largest performance concern in this workload was the cost of enabling Portable Baseline (PBL) in Firefox and WebKit. Keep both configurations in the Web experiment until application workloads explain the difference.

These experiments cover parts of SM0–SM3 and SM5 in the [migration plan](SPIDERMONKEY_RUNTIME_MIGRATION_PLAN.md). They do not exercise the Cavetto Host, input, Scene, rendering, capability enforcement, remote DevTools transport or Stencil cache. Keep Hermes and G1–G5 in place. Product development and verification remain tracked in the [catalog](product/catalog.json).

## What ran

The [probe source](https://github.com/tims-SP/Cavetto/tree/209c452fc72d2b89489fb22de16892c8eb845fee/sm-check) derives from PR head `3333c3b`. It uses Rust 1.100.1, Servo `mozjs 0.29.1` and `mozjs_sys 153.9.0-0`. Each successful run reported `JavaScript-C153.9.0`. The desktop, Android and WASI experiments linked Servo's prebuilt libraries into a new Rust host. The iOS experiment compiled from source. These pins belong to the experiment only.

- Two Realms in one runtime checked for leakage of a global property. A Rust callback returned 42 from 41. Promise work completed after the host drained jobs.
- A separate debugger Realm handled a real `debugger` statement, read a local variable with value 7 and wrote 42. The target function returned 42. The host asserted a major GC and reported runtime and engine destruction.
- The native JIT-off control called `DisableJitBackend` before initialization and cleared Ion, Baseline JIT and Baseline Interpreter. The logs record option readback. They do not trace individual functions through compiler tiers.
- Each browser Worker instantiated the Rust host and SpiderMonkey WASM through WASI Preview 1. The browser supplied WASI imports. SpiderMonkey evaluated the workload. The [Linux job](https://github.com/tims-SP/Cavetto/actions/runs/49000021576/job/150714251824) recorded WASM SHA-256 `343f90afbf26fc65f05a7a6a8396eb4b15a06d6ce9025ac478461d22a11782c0`.

## Execution evidence

| Target | What the runner verified | Source and result |
|---|---|---|
| Linux x64 and ARM64 | Native JIT on and off, 30 processes per mode on each architecture | [x64](https://github.com/tims-SP/Cavetto/actions/runs/49000021576/job/150714251824), [ARM64](https://github.com/tims-SP/Cavetto/actions/runs/49000021576/job/150714252106) |
| Windows x64 MSVC | One functional run per native mode | [Windows job](https://github.com/tims-SP/Cavetto/actions/runs/49000021576/job/150714252104) |
| macOS ARM64 | Native JIT on and off, 30 processes per mode | [SSH runner](https://github.com/tims-SP/Cavetto/actions/runs/49000370412), [client artifacts](https://github.com/tims-SP/Cavetto/actions/runs/49000325358), [scripts](https://github.com/tims-SP/Cavetto/tree/015c3398c17fd16d6c69358c629c8f18e89307a2/sm-check) |
| Android API 35 | Linked x86_64 and aarch64 with NDK 30.0.16248370. Ran both modes on an x86_64 emulator only | [Passing job](https://github.com/tims-SP/Cavetto/actions/runs/49001291949/job/150718415745), [script](https://github.com/tims-SP/Cavetto/blob/1181c340dcab7ba70eaed1811f27811ee0df60a3/sm-check/android.sh) |
| iOS ARM64 | Built device and simulator Mach-O executables from patched source. Executed on the iPhone 16 Pro simulator only, with JIT and PBL off | [Passing client](https://github.com/tims-SP/Cavetto/actions/runs/49003613084/job/150725896436), [SSH runner](https://github.com/tims-SP/Cavetto/actions/runs/49004101384) |
| Web | Chromium 151.0.7922.34, Firefox 153.0 and WebKit 26.5 on Linux. Three Workers per browser and PBL setting | [Worker job](https://github.com/tims-SP/Cavetto/actions/runs/49000021576/job/150714251824), [driver](https://github.com/tims-SP/Cavetto/blob/209c452fc72d2b89489fb22de16892c8eb845fee/sm-check/web.py) |

Read the individual jobs and receipts. The first matrix was cancelled after the three linked jobs passed because its macOS job remained queued. The macOS measurements come from the subsequent SSH experiment. Its client reported failure for mobile builds after saving the successful macOS records. A successful SSH session alone only confirms the session lifecycle.

## iOS ARM64

The [first source build](https://github.com/tims-SP/Cavetto/actions/runs/49000325358) selected a missing cross-GCC. [Selecting Clang](https://github.com/tims-SP/Cavetto/actions/runs/49001205141) reached header export but mixed host and target settings. [Separating the toolchains](https://github.com/tims-SP/Cavetto/actions/runs/49001706763) produced macOS host tools and reached final linkage for both iOS targets. The linker still required two `be_memory_inline_jit_restrict_*` symbols with JIT disabled. The device link also lacked `___chkstk_darwin`. Its deployment target was 10.0 while C++ objects used 16.0.

The [isolated source patch](https://github.com/tims-SP/Cavetto/blob/2133ab6e269db0e69e8e5947aa7f03a9f704034a/sm-check/ios-source.py) gates the Apple JIT configuration on JIT being enabled and keeps the iOS deployment environment out of the macOS make process. The [build script](https://github.com/tims-SP/Cavetto/blob/2133ab6e269db0e69e8e5947aa7f03a9f704034a/sm-check/apple.sh) targets iOS 16.0 with Xcode. See the [SSH session](https://github.com/tims-SP/Cavetto/actions/runs/49004101384) and [client results](https://github.com/tims-SP/Cavetto/actions/runs/49003613084).

Both ARM64 builds linked with Xcode 16.4, SDK 18.5 and minimum iOS 16.0. Both emitted `JS_CODEGEN_NONE=1`. The iPhone 16 Pro simulator ran the command-line probe via `simctl spawn`. It reported zero for Ion, Baseline JIT, Baseline Interpreter and PBL, passed all 11 checksums and completed the Promise, debugger, GC and shutdown checks. The device binary was built only. Ordinary signed physical-device execution, distribution, PBL on iOS and adoption of the source patch remain open.

| Mach-O platform | SHA-256 |
|---|---|
| IOSSIMULATOR | `80a1ba5d1c6f68ed97618bf6c1e6b03e755284c80fe4c8b2900cc6ddf6e2ddcc` |
| IOS | `0ad1c1311bfd2036d38b7a83d2faa920165ef1a8c7314d358b591babd39f375c` |

## Workload and results

The [workload](https://github.com/tims-SP/Cavetto/blob/209c452fc72d2b89489fb22de16892c8eb845fee/sm-check/rows.js) reuses the label and row algorithm from [buildRows](../benchmarks/shared/bench_driver.js). Each round resets the ID counter and creates ten batches of 1,000 rows. The sum of IDs and label lengths must equal 50,184,833. This checksum detects missing work but does not check every label. Node ran the same JS as a separate control. It calls the function directly while the Rust host evaluates `work()`.

| Native platform | JIT on (ms) | JIT off (ms) |
|---|---:|---:|
| Linux x64 | 0.824 | 10.596 |
| Linux ARM64 | 0.922 | 13.826 |
| macOS ARM64 | 0.856 | 15.519 |

| Linux browser | PBL on (ms) | PBL off (ms) |
|---|---:|---:|
| Chromium | 14.8 | 15.1 |
| Firefox | 516 | 224 |
| WebKit | 110 | 16 |

The [per-instance samples](evidence/spidermonkey-2026-12-12.csv) retain all 11 rounds in microseconds. Discard round 0 for the table, take the median of rounds 1–10 within each instance, then the median across instances per target and mode. The native runner rotates modes. The Worker sequence is on, off, off, on, on, off. Single-process Windows, Android and iOS results are suitable for functional checks only.

CPU time and peak RSS cover the whole native process. The CSV converts Darwin bytes and Linux KiB to bytes. Web memory is the final linear memory capacity. Explicit GC time is a single forced collection. Empty fields mean unavailable. This small sample cannot characterize tail latency, mobile energy use or full application performance. Linux WebKit does not cover Safari. A matched Hermes benchmark remains open.

## Reproduction notes

Use the linked revisions to reproduce each job. Run `bash prepare.sh` inside `sm-check` before the locked Cargo build. The probe initializes internal job queues before self-hosted code. Omitting this step caused debugger callbacks to fail. The [WASI build](https://github.com/tims-SP/Cavetto/blob/209c452fc72d2b89489fb22de16892c8eb845fee/sm-check/build-web.sh) uses SDK 25.0 for C++ and the getpid shim while keeping Rust's WASI libc. Adding the whole SDK library directory previously stalled teardown. Android requires the matching NDK shared C++ library alongside the executable.

The next checks are ordinary signed iOS and Android device runs, Safari, repeated Web profiling, JS source installation and Stencil invalidation, a matched Hermes baseline and real Host integration. Keep the experimental patches separate from production until these checks justify adoption.
