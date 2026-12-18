# Cavetto Reading desk

A reader selects an RSS item, collects a reference on Staging Board and asks File Manager to save the article text. Three provider-owned Scenes share one [GPUI](../../specs/gpui-backend.md) window. The same application logic also runs headlessly. This is a local, trusted Rust composition. Keep the existing JavaScript application host and engine migration separate.

[Desktop](../../../crates/cavetto-desktop-host/src/main.rs) is a separate Linux application. It offers six native GPUI views, a shared library and optional WebDAV support in [File Manager](../../../crates/cavetto-desktop-host/FILES.md). This feature covers only the [Foundation](../../../apps/foundation/src/lib.rs) workflow and its [GPUI example](../../../crates/cavetto-dev-host/examples/core_desktop.rs).

## Run on Linux

Use the repository's [Linux GPUI build dependencies](../../../.github/workflows/cavetto-cross-platform-runtime.yml), Rust with file locking support (1.89 or later, tested with 1.100.1), Python 3 and a Vulkan-capable desktop. Prepare the pinned GPUI workspace on a fresh checkout. The Android patch profile matches the dependency graph in the workspace lockfile.

```sh
python3 tools/prepare_gpui_source.py --fetch --profile android
cargo run --locked -p cavetto-dev-host --example core_desktop
```

Choose **Next article**, **Collect**, then **Choose destination**. Enter a filename in File manager and press **Save**. Leave it empty for `article.txt`. Existing files must survive retries and conflicts. **Stack panels** and **Show columns** change the layout. **Reset layout** clears the selected shell preference.

The defaults are [a local RSS file](../../../apps/foundation/feed.xml), private state in `.cavetto/reading-desk` and exports in `.cavetto/clippings`. To supply your own inputs, append `-- feed.xml state-dir existing-export-dir` to the Cargo command. Select a dedicated, private state directory and a trusted local export folder outside it. Feed Reader reads a snapshot of a regular UTF-8 RSS 2.0 file up to 2 MiB. Only items with textual descriptions participate. It does not retrieve links. File Manager selects a new basename within the chosen folder. This is an application picker, without a system file dialog or a WebDAV backend.

## Behavior and limits

- **Execution and deployment.** The Host imports trusted [Core packages](../../../crates/cavetto-core/README.md) whose manifests and Rust bindings ship together. The store verifies bytes, pins publisher and release identity, rejects downgrades and publishes the selection by atomic rename. A failed first activation of a package update restores the previous compatible selection. A process exit during activation triggers recovery on reopen. The Host must then activate the restored release. Artifact rollback never undoes user edits or external side effects. [Reading desk](FTR-ECO-003-article-save.md) uses one data schema.
- **Scheduling.** Each live generation has a serial worker and up to 16 queued callbacks. Feed parsing and Board storage calls use their respective workers. The synchronous Foundation API waits for those replies. A blocked native callback may outlive its generation. Retired callbacks cannot use the execution context for new Host calls or return a current reply.
- **Authority.** [Core](../../../crates/cavetto-core/src/lib.rs::Core) owns one live instance per installation. A reload preserves the logical instance and issues a new generation. A fresh activation after close gets a new instance. The Host binds the subject and scopes the existing Linux gateway to that installation. Only trusted Host code can grant, report OS restrictions, confirm a file choice or register a provider. Active handles are bounded to 256 per app and released individually, on revoke or at retirement. Retry failed revocation persistence before allowing a new generation. Reinstallation gets a new identity even when private data is retained. Uninstall leaves user exports alone.
- **Interoperability.** The declared on-demand dependencies identify the exact Board and File Manager providers. Resolving a matching operation version requires separate authorization before invocation. Collect v1 authorizes a bounded immutable article. The Board persists the source identity, installation, item ID and text digest. Reopening the same selected feed may restore that exact reference with a fresh one-hour lease. Reused IDs with changed content require a new collection. A renewed selection invalidates the previous picker. Save v1 requires the Board's grant, Reader's delegation and a confirmed destination. No raw file handle, credentials or private database crosses to another app.
- **Tasks.** File Manager accepts an independent copy after confirmation. Four workers can save up to 8 MiB each. Subscribers see an initial snapshot and coalesced updates. Disconnecting or switching skins leaves work running. Retiring a participant requests cancellation and joins its workers. Cancellation can lose to a committed write. Only success supplies a basename, byte count and SHA-256 receipt. An interrupted nonterminal operation recovers as unknown and must be reconciled before retry. The private journal retains up to 128 records across providers, including receipt metadata after uninstall. Reinstalls cannot recover old authority. No automatic replay.
- **Presentation.** Host-approved placement confers no business grant. Each mount owns separate [Scene](../../../crates/cavetto-scene-mutation/src/lib.rs::Scene), input and renderer state. Route events using the actual mount, revision, node and listener. Reject stale events, wrong-owner commits and hidden targets. Release capture and restore valid focus on detach. Resolve the persisted layout against its installation and preflight before switching. Restore a trusted layout if the shell cannot activate. An unresponsive process still requires external supervision.

The trusted Host owns mutable Core services and selects file paths. Applications in this slice are cooperating in-process code. Private roots and export directories must be protected from concurrent replacement by other processes. There is no hostile-code sandbox, remote package signing service, independent JS VM per app or multi-platform product certification.

## Acceptance

```sh
cargo test --locked -p cavetto-core -p cavetto-foundation -p cavetto-capability-gateway -p cavetto-scene-mutation
cargo build --locked -p cavetto-dev-host --example core_desktop
python3 tools/test_core_desktop.py
```

The [package tests](../../../crates/cavetto-core/tests/packages.rs) interrupt a child process during activation and reopen the same private state. The [lifecycle tests](../../../crates/cavetto-core/tests/lifecycle.rs) verify isolation, resource release and retained data after reinstallation.

The Linux smoke test uses Xvfb, xdotool and a Vulkan driver such as Mesa Lavapipe. It starts a private display, selects the second item through GPUI, types a filename, verifies the receipt and actual bytes, edits the destination externally and requires a conflict. After a process restart it saves the restored selection from the stacked layout, resets the layout and checks cancellation and retry. The test assumes the default window dimensions and scale. The Rust tests separately exercise capture, stale events, generation replacement, resource release, journal recovery, installation policy and independent grants. Neither a logical capture test nor a virtual display measures physical presentation.
