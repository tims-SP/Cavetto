# `cavetto-dev` CLI Ergonomics & Friction Log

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

## Open CLI Ergonomics Improvements (Backlog)

1. **Human-readable `--format table|compact` mode:** Adding an opt-in `--pretty` / `--compact` summary mode (keeping JSON as default) for faster manual terminal debugging.
2. **Bundle switching over RPC (`app.update`):** Switching active app bundles over RPC (`DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md §7.2–7.4`) rather than `?bundle=...` query overrides.
3. **Browser connection liveness in `session.status` / `app.status`:** Surface `browser_connected: bool` explicitly in `cavetto-web-bridge` status for faster pre-flight diagnostics when no browser tab is attached.
4. **Build-launcher `--bin` Cargo flag pitfall (Fixed in `tools/dev-preview.mjs`):** Kept as build script invariant (`-p cavetto-dev-host --bins` separate from `-p cavetto-dev-cli`).
