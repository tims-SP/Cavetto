# `cavetto-dev` CLI Ergonomics & Friction Log

> **Status:** Historical development friction log; resolved items are retained as a record, current CLI behavior comes from source and contracts.

Recorded during Web Preview (`cavetto-web-bridge` + `gpui_web`) and Host integration per user direction: track every friction discovered while dogfooding `cavetto-dev` so future iterations fix them systematically.

## Resolved in Phase 1

1. **Hardcoded default endpoint (`127.0.0.1:8787`) broke ephemeral Web Bridge discovery:** `cavetto-web-bridge` binds `127.0.0.1:0`, forcing users/agents to parse stdout JSON manually and pass `--endpoint` on every command.
   - *Fix:* Implemented `RuntimeReadyDescriptor` (`cavetto-runtime-ready/v1`) written to `$XDG_RUNTIME_DIR/cavetto/targets/target-<pid>.json` + `--ready-file .cavetto/runtime-ready.json`; added `cavetto-dev targets`, `--target <selector>`, and automatic single-target discovery in `cavetto-dev` CLI.
2. **`cavetto-dev capture --out <file.png>` only saved `.json` metadata:** It did not extract the captured PNG bytes from `SqliteEvidenceStore`.
   - *Fix:* Added `evidence.artifact.read` RPC and updated `cavetto-dev capture --out <file.png>` to write both the decoded PNG file and metadata `.json`.
3. **Web `ui.capture_frame` relied solely on X11 `import -window root`:** Failed whenever the browser ran remotely or without an active X11 `DISPLAY` matching the browser window.
   - *Fix:* Added `capture_canvas` browser bridge readback (with `preserveDrawingBuffer: true` on WebGL2) as primary Web capture path, falling back to `NativeFrameCapture` only if unavailable.
4. **`session.hot_reload` mixed Session identity with Application lifecycle:**
   - *Fix:* Clean-break replaced `"session.hot_reload"` with `"app.reload"` + `"app.status"` (`cavetto-dev app status|reload` / `cavetto-dev reload`) per `DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md §7.3`.

## Resolved in Phase 2 / CLI Ergonomics Iteration

5. **Lease epoch friction on CLI mutating calls:**
   - *Fix:* `cavetto-dev` now caches `lease_epoch` per `(endpoint, principal)` under `$XDG_RUNTIME_DIR/cavetto/leases` (fallback `temp_dir/cavetto-leases`) on `acquire` and automatically injects it in subsequent mutating RPCs (`act`, `reload`, `cap grant`, `scenario`). Verified by `tests::lease_cache_persists_per_endpoint_and_principal` and E2E `run-uikit-cli-suite.py`.
6. **`--ready-file` symmetry on Native `cavetto-dev-host`:**
   - *Fix:* Added `--ready-file <path>` to `cavetto-dev-host` matching `cavetto-web-bridge`, forwarding through `start_dev_host` across desktop/iOS/Android hosts.
7. **Startup `SCENE_EMPTY` exit status during readiness polling & stale target files:**
   - *Fix:* Added `cavetto-dev wait --ready [--id <ID>]` to poll until `ui.observe` returns `sceneRevision >= 1` and `nodeCount >= 1` (and optional positive `BoundsRect`), plus `cavetto-dev targets --prune` to clean dead PID descriptors.

## SpiderMonkey and Linux CLI acceptance

The Linux acceptance target connects the real `cavetto-dev` binary to the existing Rust HTTP Runtime, Controller lease, SQLite evidence store and Scene. A native SpiderMonkey process owns one application global for the active generation. This is a headless development Host. The desktop GPUI Host and Web Bridge still report Hermes. See the [migration gates](SPIDERMONKEY_RUNTIME_MIGRATION_PLAN.md).

### Reproduce

On Linux install Rust, a C++17 compiler, pkg-config, the Debian `libmozjs-128-dev` package and the repository's Node toolchain. Verify that `pkg-config --modversion mozjs-128` resolves the same library used at runtime. From the repository root run

```sh
npm ci
python3 tools/e2e/run-spidermonkey-cli.py
```

The runner builds Settings Solid in debug mode, compiles the worker and builds the CLI and MCP example from the repository crates in a temporary Cargo workspace seeded with the root lockfile. It needs no Zed checkout. The default Cargo output directory is `target/dev-cli`. It isolates discovery in a temporary runtime directory, creates a random token and stops the server on completion.

For interactive use, set the same private `CAVETTO_DEV_RUNTIME_TOKEN` in two shells and use the same runtime directory. In the first shell run `python3 tools/e2e/run-spidermonkey-cli.py --serve`. Press Enter to stop it. In the second shell run

```sh
node tools/build.mjs --target=settings-solid --profile=debug
cli=target/dev-cli/debug/cavetto-dev
"$cli" targets --format table
"$cli" --target spidermonkey engine --expect spidermonkey
"$cli" --target spidermonkey acquire
"$cli" --target spidermonkey app update-validate --source-file dist/settings-solid.debug.js
"$cli" --target spidermonkey app update-reload --source-file dist/settings-solid.debug.js
"$cli" --target spidermonkey dev eval --expect-engine spidermonkey "__cavettoAppDrive('tab','data'); __cavettoTick()"
"$cli" --target spidermonkey query --id audit-table --format compact
```

### Behavior and limits

- `targets` reads startup metadata. `engine`, `doctor`, `status`, `capabilities` and `debug targets` read the connected Host. An engine selector must identify one target. Use its session ID if several match. Keep the default JSON for automation or use `--format compact` for one line. `--format table` renders field paths and values for a terminal.
- `dev eval --file probe.js --source-url test://probe.js --revision REV --expect-engine spidermonkey` uses the live application. The Runtime checks lease, engine and revision before execution. `--max-output-bytes` limits the returned evaluation data. Ordinary evaluation can mutate the running application even if the script later throws.
- `app update-validate` verifies compatibility, UTF-8 and SHA-256 without executing the program. `--source-file` uses the adjacent `.manifest.json` when present. Rebuild stale manifests. Standalone scripts receive a computed digest and default to that digest as their revision. `--revision` can set an explicit revision. The existing `--file` option takes a JSON RPC payload.
- `app update-reload` starts a candidate worker with the verified bytes. Only successful startup and Scene mutations replace the active worker and advance the generation. `app reload` re-executes the current bundle. Check `app update-status` and `app update-receipts` for identity and history. The worker's five-second alarm terminates runaway execution. If live eval exhausts that limit, use `app reload` to recreate the application.
- The example supports trusted development scripts, standard JS, Promise job draining and `cavettoEmit`. It provides no GPU presentation, OS input, paused-frame debugging, module HMR or fresh-VM replay. The development process boundary is not a production sandbox.
- Web Bridge status includes `data.telemetry.browser_connected` when a browser has polled in the last five seconds. This is a liveness hint. The existing launcher continues building the Host bins separately from the CLI.

### Local result

On 2026-12-12, Debian Linux x86-64 with native SpiderMonkey `JavaScript-C128.14.0` passed 54 CLI calls. These covered discovery, authentication, Controller fencing, live UTF-8 evaluation, Promise completion, revision mismatch, intervention evidence, digest and format checks, real Settings Solid tab changes observed through the Rust Scene, failed candidate preservation on syntax error, exception and timeout, and repeat reload. The focused Rust workspace passed 60 tests and `npm run ci` passed. This run covers the Linux control plane. It leaves Web liveness, GPUI rendering, engine debugger integration and six-platform cutover to their own acceptance runs.
