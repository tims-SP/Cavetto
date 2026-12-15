# P0 Node API upstream and implementation audit

- GJSify source: [a92ab2184bfdcf0b6cacfb1fda607d2fb5a19603](https://github.com/gjsify/gjsify/tree/a92ab2184bfdcf0b6cacfb1fda607d2fb5a19603/packages/node).
- Node reference: [v24.24.0, 5ce7963b998f5e944b6f18def1dbe23e7e2e164d](https://github.com/nodejs/node/tree/5ce7963b998f5e944b6f18def1dbe23e7e2e164d/test/parallel).
- Reuse decision: no GJS/Gio/Soup libraries become dependencies of the Core.

| Source boundary | GJSify implementation | Cavetto P0 implementation |
|---|---|---|
| HTTP status/name validation/IncomingMessage | host-independent TypeScript | Three original MIT source files copied unchanged in vendor/gjsify-http, with a transport-specific subclass and Node 24 method mapping |
| HTTP(S) client/server | Soup.Session, Soup/Vala bridge and Gio/TLS | Existing scoped Tokio/Rustls transport plus pinned http-parser-js; client subset, servers absent |
| Filesystem | Gio fd/file/stream and browser OPFS adapters | cap-std app-scoped capability directory, callback/Promise adapters; no direct OS path or second KV store |
| DNS | Gio resolver, JS callback/Promise surface | Trusted hostname-scoped OS resolver via bounded blocking jobs; no arbitrary DNS server or RR resolution |
| Compression | Gio native, browser CompressionStream | Browserify-zlib/pako shared stateful streams, flate2 for bounded native one-shot codec, portable Web |
| vm | eval-oriented compatibility surface | Deliberately excluded, not an isolation mechanism |

Public APIs never inject the raw host task bindings into normal Apps. Filesystem inputs are virtual paths; symlink escape and parent traversal are rejected. Explicit file/DNS grant revocation is checked on native admission and on delivery; bytes already supplied to the App and already executing OS writes cannot be retracted. No permission prompts for local compression; resource limits still apply.

The Node source checkout contains 963 prefix-matched test filenames (including non-CommonJS/non-.js cases). 866 CommonJS .js files form the sample frame. The same deterministic 56-case sample was run under the original Node harness and the actual Core using a deliberately narrow common adapter. Coverage counts sample passes only; unrun files are not assumed compatible. No Node internal binding is simulated.
