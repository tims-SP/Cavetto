# Opt-in Node async compatibility experiment

This is an independent research feature on the actual Cavetto Core (SpiderMonkey 153.9.0), not the default runtime. Earlier uncommitted Node compatibility scratch files could not be recovered after the environment was rebuilt. This implementation intentionally uses a fresh single-authority module graph; earlier 67/94 test results are not regression evidence for this tree.

## Architecture

The permission engine atomically registers a scoped endpoint handle and its trusted nonblocking cancellation callback. Denial, revocation, lifecycle exit and generation teardown invalidate the handle and wake native cancellation. One Tokio reactor per Core drives connect, TLS/STARTTLS, partial writes, reads, and coalesced timers; generation workers never invoke JSAPI from reactor threads. The headless coordinator waits on ready notifications (no fixed-frequency I/O scans). It is not yet wired to GPUI's production scheduler.

The JS build resolves each Node builtin to a single module instance. Buffer 6.0.3, Events 3.3.0, readable-stream 4.7.0, StringDecoder 1.3.0 and other pure dependencies are pinned in package-lock.json. Driver bundles resolve to that installed registry rather than duplicate these implementations. The native adapter implements only the network/crypto/timer subset needed by the selected applications. GJSify's previously patched sources were lost; benchmarking and replacing the selected pure modules against a new official-test baseline is still required. Async hooks, diagnostics, process, TLS certificate introspection, keepalive/ref and text decoding are limited compatibility surfaces, not full Node implementations. The follow-up P0 provider adds a capability-scoped app filesystem, OS DNS lookup, HTTP(S) client and compression. Listening sockets, complete file descriptor APIs, DNS RR query families and unsupported codecs are not installed. The host chooses one exact socket endpoint, trust roots and app-owned environment.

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


## P0 HTTP, filesystem, DNS and compression

Direct upstream reuse is recorded in [the source audit](../../docs/evidence/node-p0-source-audit.md). HTTP/1.1 client requests and responses reuse the existing Rust TCP/TLS authority; no independent egress grant or native HTTP server. The existing gateway's separate HTTP policy is not silently bypassed as a new grant: the trusted host explicitly admits the exact TCP endpoint. Production HTTP policy/forwarded gateway needs a separate integration decision. Request bodies and response bodies are bounded to 8 MiB, one request per connection, with streamed response consumption (no socket pooling, chunked upload, HTTP/2 or upgrade). The portable parser is a compatibility experiment, not a production HTTP security audit.

The new `storage.app.files` grant opens only a cap-std directory under the trusted App data root, not the host filesystem or existing KV storage. The new `network.dns.lookup` grant permits only trusted host names, and resolution does not implicitly authorize a TCP connection. Sync file APIs are bounded; async file/DNS and codec work is dispatched via the existing Tokio blocking pool with eight outstanding operations per generation and per-operation limits. Permission admission and result delivery are checked; an already executing OS syscall cannot always be interrupted or undone. File handles, watchers, true ranged streams, total storage quota, DNS record queries and full OS semantics remain open.

Native one-shot compression uses flate2 through the existing binary task bridge, with bounded output (8 MiB cap). JS-facing stream classes and Web use the pinned browserify-zlib/pako implementation. Non-default options may use the portable codec; stateful stream output budgets and newer Brotli/Zstd APIs are not claimed. Native output transfers ownership to an external ArrayBuffer; async input takes one owned copy. It is not whole-path zero-copy.

`vm` adaptation is explicitly out of scope: no eval-based Realm emulation will be advertised as Node VM compatibility.

### P0 tests

```sh
node tools/node-compat/build.cjs
cargo test --locked --features node-compat --manifest-path crates/cavetto-spidermonkey/Cargo.toml --test node_p0 --test node_async --test runtime
cargo build --release --locked --features node-compat --manifest-path crates/cavetto-spidermonkey/Cargo.toml --example node_async
bash tools/node-compat/run-p0-ci.sh
# Official source checkout must match the pinned commit documented by official-baseline.cjs.
node tools/node-compat/official-baseline.cjs /path/to/node-source crates/cavetto-spidermonkey/target/release/examples/node_async results/node-compat/official
```

Official baseline uses unchanged official test bodies with a narrow explicitly limited harness, and independently executes each case under actual Node. It is a reproducible stratified subset, not a full official-suite pass rate. Missing internals, skipped cases, timeouts and unsupported harness helpers remain visible. Web tests portable stream/compression only; raw TCP/TLS, DNS and app-directory provider are not exposed to the WASI browser module. Native mobile simulator runs use the same real node-fetch/jsonfile workload.
