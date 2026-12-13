# Opt-in Node async compatibility experiment

This is an independent research feature on the actual Cavetto Core (SpiderMonkey 153.9.0), not the default runtime. Earlier uncommitted Node compatibility scratch files could not be recovered after the environment was rebuilt. This implementation intentionally uses a fresh single-authority module graph; earlier 67/94 test results are not regression evidence for this tree.

## Architecture

The permission engine atomically registers a scoped endpoint handle and its trusted nonblocking cancellation callback. Denial, revocation, lifecycle exit and generation teardown invalidate the handle and wake native cancellation. One Tokio reactor per Core drives connect, TLS/STARTTLS, partial writes, reads, and coalesced timers; generation workers never invoke JSAPI from reactor threads. The headless coordinator waits on ready notifications (no fixed-frequency I/O scans). It is not yet wired to GPUI's production scheduler.

The JS build resolves each Node builtin to a single module instance. Buffer 6.0.3, Events 3.3.0, readable-stream 4.7.0, StringDecoder 1.3.0 and other pure dependencies are pinned in package-lock.json. Driver bundles resolve to that installed registry rather than duplicate these implementations. The native adapter implements only the network/crypto/timer subset needed by the selected applications. GJSify's previously patched sources were lost; benchmarking and replacing the selected pure modules against a new official-test baseline is still required. Async hooks, diagnostics, process, TLS certificate introspection, keepalive/ref and text decoding are limited compatibility surfaces, not full Node implementations. Unsupported filesystem/DNS/server/compression paths are not installed. The host chooses one exact socket endpoint, trust roots and app-owned environment.

Rust receive allocations transfer to external ArrayBuffers; finalizers return original capacity. Reads have one outstanding credit per socket; external capacity is bounded to 32 MiB with explicit-copy fallback. Async writes take one safe owned copy, total queued bytes are limited to 32 MiB, and per-socket commands to 32. Timers carry sequence identity and coalesce pending repeats. Completion delivery uses a bounded 32,768-event queue; overflow rejects further admissions and fails the generation I/O closed rather than dropping events silently. Socket and timer limits count live native actors as well as guest handles. TLS verification is mandatory. Data already delivered to an app cannot be retracted.

## Verify

    npm ci --prefix tools/node-compat --no-audit --no-fund
    node tools/node-compat/build.cjs
    cargo test --locked --features node-compat --manifest-path crates/cavetto-spidermonkey/Cargo.toml --test node_async --test runtime -- --nocapture
    cargo build --release --locked --features node-compat --manifest-path crates/cavetto-spidermonkey/Cargo.toml --example node_async
    RUNNER_TEMP="$(mktemp -d)" bash tools/node-compat/run-linux-ci.sh
    # Extended stress: 1000 direct TLS clients for each driver plus 1000 queries per pool wave
    NODE_ASYNC_SQL_CONNECTIONS=1000 NODE_ASYNC_POOL_QUERIES=1000 RUNNER_TEMP="$(mktemp -d)" bash tools/node-compat/run-linux-ci.sh

The Linux workload compares original Node/npm and Cavetto for 1000 real Redis clients and 64 PG/MySQL clients using TLS. The revoke scenario acknowledges that blocking commands were dispatched, revokes during pending requests, verifies native resources close even without JS turns, checks all promises reject and fresh admission is denied. Normal and revoked workloads must drain socket/timer/permission/write resources while the App remains alive, then release external ArrayBuffer capacity during generation teardown. Test-only credentials and CA keys are generated in the isolated lab and are never committed.

Six-target CI runs desktop native tests, targets Android/iOS simulators with their actual native test executable, and runs a WASI browser pure-module test. Simulator results must be observed independently of cross-build success. Raw TCP is unsupported in ordinary browser WASI mode; an authorized remote gateway is a separate future provider. No physical mobile execution is claimed by a cross-build. The standalone pool workload is bundled into `dist/pool.js`, reuses the same builtin registry, runs two waves of 1,000 queries with at most 16 native connections, and uses the same Core lifecycle acceptance runner. See `docs/evidence/node-async-1000-local.json` for observed local direct and pool results.
