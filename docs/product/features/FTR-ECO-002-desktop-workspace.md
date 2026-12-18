# Desktop workspace

Use the six bundled applications independently, or pin Staging board beside the current view to collect an article, a file or an excerpt. This Linux entry point uses the same [Core](../../../crates/cavetto-core/README.md) as [Reading desk](FTR-ECO-001-reading-desk.md). Desktop mounts native [GPUI](../../specs/gpui-backend.md) views as an **explicit transitional host**—future upper-layer UI will only be written with [SolidJS](../../specs/scene-and-host.md) (TSX) via [SpiderMonkey](../../specs/runtime-and-core.md#1-spidermonkey-js-运行时单一现行引擎) and Scene/Host. Reading desk exercises three retained [Scene](../../../crates/cavetto-scene-mutation/src/lib.rs::Scene) roots and a delegated article lease.

## Start and recover

Install the repository's [Linux build dependencies](../../../.github/workflows/cavetto-cross-platform-runtime.yml) and a Vulkan driver. The Android preparation profile selects the graph used by the shared lockfile. Run from the repository root.

```sh
python3 tools/prepare_gpui_source.py --fetch --profile android
cargo run --locked -p cavetto-desktop -- .cavetto/desktop .cavetto/library feeds
```

The first argument names trusted private state and the second grants the bundled applications access to a dedicated **shared library**. Both directories are created when absent. Keep them disjoint. Use a private account directory and keep other processes from replacing these roots. Each installation has private business files partitioned by the canonical library path. The task journal belongs to the installation and can contain receipts for several libraries. Select a separate state directory for each user.

The optional final argument selects `home`, `feeds`, `board`, `files`, `images`, `video` or `books`. Omit it to resume the last application. **Close app** retires that application's generation and opens another view. Switching applications keeps the existing generation. **Tabs** and **Sidebar** change navigation without discarding application state. The Host confirms a layout on a subsequent frame after a view is available. **Reset** clears the layout and unpins the board. Pass `--recover` in place of the application to bypass the saved layout and last view at startup.

### Home, placements and navigation

Choose [Home](../../../crates/cavetto-desktop-host/HOME.md) to place recent files and RSS headlines. Duplicate, reorder, resize or hide a placement, preview the result and save the layout. An independently authorized count can be displayed above each provider panel. Revoking that count leaves the provider's panel usable. Each layout has its own settings. Switching layouts retires the old Home, while unrelated providers retain their state. Importing layout data grants no access to provider counts.

| Shortcut | Action |
|---|---|
| Ctrl+0 | Open Home |
| Ctrl+1 through Ctrl+6 | Open an application in sidebar order |
| Alt+Left | Go back to the previous view |
| Tab or Shift+Tab | Move focus among keyboard controls |
| Enter or Space | Activate a focused button |
| Escape | Return focus to the shell |
| Ctrl+B | Pin or unpin the board |
| Ctrl+L | Switch the navigation layout |
| Ctrl+W | Close the current application |
| Ctrl+Shift+R | Reset the layout |

If an installation or a receipt cannot be recovered, the host isolates that record and preserves the original. See [startup recovery](../../../crates/cavetto-core/README.md#startup-recovery) before restoring private state.

## Work with the applications

| Start in | Try this | Check the result |
|---|---|---|
| [Feed reader](../../../crates/cavetto-desktop-host/FEEDS.md) | Enter a library path or public HTTPS URL, subscribe, select a story and choose **Save offline** and **Stage article**. | Reopen **Saved** without the source. The board keeps a text snapshot and a source-scoped article ID. |
| [File manager](../../../crates/cavetto-desktop-host/FILES.md) | Browse, preview, copy or move an item. Send a local file to the board. Connect an optional WebDAV collection. | A changed source invalidates the staged reference. Existing destinations survive a copy conflict. |
| [Image library](../../../crates/cavetto-desktop-host/LIBRARIES.md) | Group pictures, change the orientation, export a PNG and stage the original. | Check the new dimensions and unchanged original. |
| [Books](../../../crates/cavetto-desktop-host/LIBRARIES.md) | Find a passage, highlight it, add a note and stage an excerpt. | Return to the passage after a restart. The clipping retains the book revision, chapter and passage number. |
| [Video player](../../../crates/cavetto-desktop-host/VIDEO.md) | Play or queue a video with mpv. Select a subtitle locally or send one from a configured WebDAV collection. | Playback checkpoints survive a restart. WebDAV subtitle bytes go to the original playback session and expire on replacement. |

### Staging board

- Type a note and choose **Stage**, or use **Paste** for one clipboard read. **Record clipboard text** opts into polling new text while the board is visible in the active window. Hiding the board, deactivating the window or closing the application stops capture. Existing clipboard text is skipped at opt-in. **Forget** removes only the clipping. **Pin** protects it from capacity eviction.
- Select a file and choose **Open** to route a supported file to its viewer. An authorized library reference carries its relative name and SHA-256. Capture and verification run on the application worker. A local process can still replace a file between verification and viewer access. Use trusted libraries.
- Enter a new basename and choose **Save new copy** to request a File Manager task. The application picker is rooted at the shared library. A successful save publishes the name, length and SHA-256. **Saves** reopens the installation's recent receipts. Cancellation is a request. After interruption reconcile an unknown result against the destination before retrying.
- To transfer pinned text, enter an unused name ending in `.board.json` and choose **Sync pinned text**. The file contains readable text, including formatted excerpts. Transfer the file with Files or another trusted mechanism. In the receiving library, enter that existing name and choose the same action to merge. The merge never requests file permissions or imports a local reference. This is manual, unencrypted transfer. Check pinned content before sharing.
- The board retains up to 128 entries with an 8 MiB text and filename budget. Individual text clippings are limited to 1 MiB. A save task accepts at most 8 MiB. Use Files for large copies. Staging a large video streams its hash without loading a second video-sized buffer.

## Trust and observations

The executable binds trusted Rust code and bundled manifests. Admission and eviction apply to individual generations. The library, GUI and network adapters run within the trusted process. No untrusted package execution, OS process isolation, app store, arbitrary provider loading or hardware certification follows from these checks. Private state and receipts can outlive closed applications.

On Linux, set `CAVETTO_DESKTOP_INSPECT=1` before launch to record structural changes in the private `desktop/<library hash>/inspect.json` cache. Check the process ID and generation IDs before comparing revisions. Disabled launches leave the last snapshot untouched. It contains layout and view identifiers only. Use real input and window capture to test pixels. The cache never accepts commands.

## Acceptance on Linux

Install Xvfb, xdotool, ImageMagick and a Vulkan driver such as Mesa Lavapipe. The final test also requires mpv, FFmpeg and the [video test dependencies](../../../crates/cavetto-desktop-host/VIDEO.md). Each script starts an isolated X server and uses temporary data. The WebDAV tests use a loopback server.

```sh
cargo test --locked -p cavetto-core -p cavetto-capability-gateway -p cavetto-foundation -p cavetto-desktop
cargo build --locked -p cavetto-desktop
for scenario in workspace home inspect_desktop files libraries video
do
    python3 -B "apps/desktop/tests/$scenario.py" target/debug/cavetto-desktop || exit 1
done
```

A passing workspace run checks article identity and contents, conflict safety, receipts, opt-in capture, preservation of drafts, hidden-panel privacy, explicit text exchange and offline restart. The other runs check structural isolation, file transfers, image export, reading annotations, real decoded frames and subtitle delivery. Physical audio, Cast receivers, other platforms and production distribution require independent evidence.
