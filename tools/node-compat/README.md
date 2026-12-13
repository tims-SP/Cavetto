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

The new `storage.app.files` grant opens only a cap-std directory under the trusted App data root, not the host filesystem or existing KV storage. The new `network.dns.lookup` grant permits only trusted host names, and resolution does not implicitly authorize a TCP connection. Sync file APIs are bounded; async file/DNS and codec work is dispatched via the existing Tokio blocking pool with eight outstanding operations per generation and per-operation limits. Permission admission and result delivery are checked; an already executing OS syscall cannot always be interrupted or undone. Watchers, total storage quota, DNS record queries and full OS semantics remain open; the follow-up descriptor provider below replaces the whole-file stream adapter.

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


## R4 descriptor and codec robustness

- One virtual descriptor registry per live generation; monotonic IDs are not host OS file descriptor numbers. The existing Permission Engine admits each file resource atomically under an App session grant. 128 reservations include in-flight opens and revoked resources until cleanup finishes. Separate bounded cleanup admissions ensure ordinary task pressure cannot permanently prevent closing resources.
- FileHandle, open/close/read/write, readv/writev, fstat, truncate, sync/datasync, descriptor readFile/writeFile and true range-aware read/write streams are provided as a subset. File input takes one Rust-owned copy; file-stream output directly wraps Rust external buffers, falling back to a copy at the existing external-buffer cap. Public fs.read necessarily populates the caller's buffer. Sequential and positioned operations serialize per descriptor; positioned I/O restores the cursor. Logical positioned writes/resizes are bounded to 1 GiB in this experiment (not a total App quota); individual native operations stay bounded to 8 MiB. Numeric flags are a documented fixed virtual flag subset, not host integers.
- File grants are still rooted in cap-std. Parent traversal, Windows device aliases, symlink escape, special files and Unix FIFO opens are checked. Revocation marks file slots immediately and schedules cleanup on one blocking worker per wave; no OS close or engine reentry in the permission lock. In-flight OS I/O may finish but stale data cannot be delivered. Actual descriptor and permission counters must reach zero without further JS turns. Generation teardown closes forgotten handles; do not claim Node's GC warning/finalizer behavior.
- The pinned browserify-zlib 0.2.0 source is verified by SHA-256 before a small checked build-time patch enforces output, input-work-chunk and allocation limits in the existing codec loops. One-shot inputs/outputs capped at 8 MiB; streaming output capped at 64 MiB (or smaller user limit), with large stream chunks sliced into 1 MiB work units and cancellation checked between chunks. Native one-shot remains flate2. Web uses the bounded portable path. This is an explicit provider resource policy, not unrestricted Node semantics; App userland libraries remain subject to runtime limits.
- The official Node control now runs from an isolated unmodified test tree. A reference health gate requires at least 80% of the fixed 56 cases to pass under actual Node before interpreting paired results. Source flags are allowlisted; test-source virtual filename and fixture bytes are provided by the harness. An additional predeclared 16-case descriptor/codec cohort is reported separately; the fixed baseline is not replaced. No assertions are removed or simulated.
- `node_fs` regression exercises a real graceful-fs dependency, 12 MiB streaming and range I/O, close/descriptor errors, invalid callback admission, descriptor cap, cross-generation isolation, stale pending read suppression, resource revocation and teardown, plus native/portable codec output budgets. Android and iOS run that same test in their actual simulators. Web runs portable stream/compression and output-budget tests only.

Still not supported: HTTP server/listener/upgrade permissions, complete Node FS flag and metadata semantics, watchers and GC-based FileHandle warnings/cleanup, full async OS cancellation, total storage quota, DNS RR resolver and broader codecs. These are explicit unimplemented or constrained paths, not passing stubs. `vm` remains excluded.
