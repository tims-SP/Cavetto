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

## Open CLI Ergonomics Improvements (Backlog)

1. **Lease epoch friction on CLI mutating calls:** Every mutating command (`act`, `reload`, `cap grant`, `scenario`) currently requires manually passing `--lease-epoch <N>` after `cavetto-dev acquire`, or caching it in an external shell variable. A local CLI state cache (e.g. keyed by `session_id` + `endpoint` under `$XDG_RUNTIME_DIR/cavetto/`) or an interactive `cavetto-dev session attach` helper would eliminate repetitive `--lease-epoch` flags while keeping explicit lease enforcement on the server.
2. **Human-readable `--format table|compact` mode:** Currently `cavetto-dev` prints raw multi-hundred-line JSON for `observe` and `status` (required by E2E Python scripts). Adding an opt-in `--pretty` / `--compact` summary mode (keeping JSON as default) will make manual terminal debugging much faster.
3. **Bundle switching over RPC (`app.update`):** Currently switching between `uikit-showcase` and `settings-solid` in Web Preview requires changing `?bundle=...` in the browser HUD rather than `cavetto-dev app update --artifact ...`. Implementing the typed Build Artifact manifest and `app.update` (`DEVTOOLS_CONTROL_PLANE_ARCHITECTURE.md §7.2–7.4`) will unify CLI-driven target switching across Native and Web.
4. **Browser must stay connected before `ui.observe`/`ui.capture_frame`:** When `cavetto-web-bridge` starts without a browser tab open, `ui.capture_frame` waits 5s and falls back/fails. `session.status` / `app.status` should surface `browser_connected: bool` explicitly so `cavetto-dev` fails fast with an actionable message ("no browser client connected to preview_url").
5. **`--ready-file` symmetry on Native `cavetto-dev-host`:** `cavetto-dev-host` already publishes `RuntimeReadyDescriptor` to `$XDG_RUNTIME_DIR/cavetto/targets/`, whereas `--ready-file` is currently only accepted by `cavetto-web-bridge`. Adding `--ready-file` to `cavetto-dev-host` will give Native and Web launchers identical explicit ready-file contracts.
6. **Build-launcher `--bin` Cargo flag pitfall (Fixed in `tools/dev-preview.mjs`):** Combining `-p cavetto-dev-host -p cavetto-dev-cli --bin cavetto-web-bridge` skips building `cavetto-dev`; split into separate package builds in `dev-preview.mjs`.
7. **Startup `SCENE_EMPTY` exit status during readiness polling:** Polling `cavetto-dev query` right after bridge launch returns exit code `2` (`SCENE_EMPTY`) until the browser executes its initial bundle flush; a dedicated `cavetto-dev wait --ready` (or quiet retry flag) would avoid noisy error loops in automation scripts.
