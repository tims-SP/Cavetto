# Foundation workspace

Cavetto's Foundation workspace hosts eight bundled [SolidJS](../../specs/scene-and-host.md) applications—Shell, Feed Reader, Staging Board, File Manager, Home, Images, Books and Video—on one [Core](../../../crates/cavetto-core/README.md) and [Foundation Host](../../../crates/cavetto-foundation-host/src/lib.rs). All upper-layer application UI is written in [SolidJS](../../specs/scene-and-host.md)/TSX through [SpiderMonkey](../../specs/runtime-and-core.md) and [Scene](../../specs/scene-and-host.md) mutations; there are no Rust/[GPUI](../../specs/gpui-backend.md) application views.

## Start and storage

Run `npm run dev` for the local development window or `npm run preview:web` for the Web bridge. To build the complete set of release bundles separately, use `npm run build -- --all`. The Host loads the bundled manifests and mounts active application Surfaces into the replaceable Shell skins (`shell` columns/rows and `shell-deck`). Switching skins preserves provider generations and state.

Each application owns its Three-Space boundary: business state lives under the Provider sandbox `business/` directory via `Core::data_dir`, regenerable caches (image thumbnails and previews) live under `Core::app_cache_dir`, small settings use `storage.app`, and user exports go to create-only [Cavetto Home](../../../crates/cavetto-core/src/storage.rs) files through `Core::write_home_file`. Uninstall retain keeps Provider business data, delete removes it, and cleanup removes caches without touching Cavetto Home.

| Application | Capabilities | Persistence |
|---|---|---|
| Home | Add, reorder, resize, hide, duplicate and remove placements; corrupt layout falls back to the previous valid layout | `home.json` with `home.previous.json` backup |
| Images | Choose and preview an image, rotate, mirror, crop to square, adjust brightness, toggle monochrome, favorite, hide, tag, export PNG and remove | `images.json`, native copy under `images/`, temporary thumbnails and previews, export `Documents/images/image-<id>.png` |
| Books | Choose a book, page through text, bookmark a passage, save and browse excerpts, export a chosen quotation to Markdown and remove a book | `books.json`, native copy under `books/`, export `Documents/books/excerpt-<hash>.md` |
| Video | Add a reference, select, seek, switch videos and remove a playlist item. Linux also supports local playback and captions with mpv. | `videos.json` keeps relative paths, positions and caption text. Media files stay in Cavetto Home. |
| Feed Reader / Staging Board / File Manager | Existing local feed reading, board collection and explicit article export | `cavetto-host-feeds` business/cache split, board JSON, task journal and Cavetto Home exports |

## Using the media library

The Linux desktop uses `$XDG_DATA_HOME/cavetto/apps/foundation` for Cavetto Home, defaulting to `~/.local/share/cavetto/apps/foundation`. A window launched with `--data-dir DIR` uses `DIR/apps/foundation`. The default development Home is `.cavetto/core/apps/foundation`. To add a local file, copy it into that window's Home and reopen the relevant app in the Shell. Use visible, regular files. Symbolic links are rejected. Each scan returns up to 100 matching files.

1. Use **Previous file** or **Next file** to choose a candidate. Check the displayed path before importing. A file already listed under that name is omitted from the candidates.
2. In **Images**, select an image to see edits before exporting. **Hidden images** opens a separate view. PNG export applies all visual edits, including rotation and brightness. If the destination already exists, move or rename that file before exporting again.
3. In **Books**, browsing the shelf leaves the current passage open until you choose **Open book**. **Save excerpt** records the current passage once. Choose **Previous excerpt** or **Next excerpt** to inspect the text before exporting it.
4. In **Video**, **Previous item** and **Next item** browse the playlist. **Select video** changes the current item. On Linux, install `mpv` on the desktop user's `PATH`. **Play** opens the selected file in a separate player window. Choose a UTF-8 SRT or WebVTT file in Home and press **Load subtitles**. **Clear subtitles** removes the saved caption copy for the current video and preserves the file in Home. Switching away from Video closes the player. Reopening restores the last saved position in a paused state.
5. Removal asks for confirmation for the displayed entry. Changing the candidate cancels the prompt. Removing a book clears its bookmarks and reading position. Its saved excerpts remain available. Removing any media entry preserves original files in Home and previously exported files.

## Behavior and limits

- **Capability reuse.** Image processing uses `cavetto-host-images`, book parsing `cavetto-host-books`, video validation/captions `cavetto-host-video`, layout persistence `cavetto-host-home`, feed parsing/caching `cavetto-host-feeds` and local/DAV storage `cavetto-host-files`. The Host reuses these L2 providers rather than duplicating desktop state.
- **Authority.** Core validates package identity, resolves declared operation versions and routes input through the mounted Surface revision. Each provider action is accepted only from its own mounted owner; cross-provider actions and invalid parameters are rejected.
- **Capacity.** The library accepts up to 200 images of 48 MiB each, 64 books of 32 MiB each, 500 excerpts and 64 video references to files of up to 512 MiB. Supported video containers are MP4, Matroska and WebM. Caption files are limited to 512 KiB. Format decoding, available storage and index limits can further constrain imports.
- **Linux player.** On X11, use an mpv build with `x11vk` listed by `mpv --gpu-context=help` and `x11` listed by `mpv --vo=help`. The player tries hardware Vulkan first and can fall back to X11 software scaling. A virtual display cannot verify audio output or hardware acceleration.
- **Web bridge.** [The Web adapter](../../../platforms/web/cavetto-foundation.js) uses OPFS or IndexedDB for the current browser origin. The Web and Linux windows share application code and have separate libraries. Web image previews use browser decoders and OffscreenCanvas. A changed or missing Home source must be restored or reimported to export. Web reads UTF-8 text, basic Markdown headings and an inert HTML text projection. EPUB requires the native reader. The Web playlist supports selecting items and saving a resume position. Playback and caption controls are unavailable there.
- **Recovery.** Native provider indexes reject oversized files and filesystem links. A failed index load must preserve existing data and leave the other applications usable. During playback a checkpoint is saved approximately every five seconds, so an abrupt exit may lose the latest progress. Physical GPU/audio output, device-specific input, WebDAV accounts and production signing need separate platform checks.

## Acceptance

```sh
cargo test --locked -p cavetto-foundation-host --offline
cargo test --locked -p cavetto-foundation --offline
npm run typecheck
npm run test:protocol
npm run test:ts
python3 -m unittest discover -s tools/tests -v
```

`crates/cavetto-foundation-host/src/permissions.rs` drives all eight applications through Core, covering Home layout edits, Images import/edit/tag/export conflict/remove, Books paging/bookmarks/excerpts/export, Video seek/subtitle validation, cache cleanup, restart recovery and tiered uninstall.

For a Linux session with `ffmpeg`, `mpv`, `xvfb-run` and `xauth`, run both decoder checks. The first uses null audio and video outputs. The second creates a real player on a virtual display and checks captions, pause, seek, checkpoint recovery and shutdown when switching items.

```sh
cargo test --locked -p cavetto-host-video --lib real_av_seek_captions_speed_and_completion -- --ignored
fixture=$(mktemp -d)
ffmpeg -loglevel error -f lavfi -i testsrc2=s=160x90:r=20 -f lavfi -i sine=frequency=440 \
  -t 8 -c:v mpeg4 -c:a aac "$fixture/clip.mp4"
CAVETTO_TEST_VIDEO="$fixture/clip.mp4" xvfb-run -a cargo test --locked -p cavetto-foundation-host \
  --lib real_video_session_stops_and_restores_only_the_checkpoint -- --ignored
```

For Web, build the Web bridge, GPUI and SpiderMonkey WASM, Dev CLI and Foundation release bundles using the [browser development instructions](../../../README.md#browser-development). Install Chromium, Playwright, Pillow and ffmpeg. The [media scenario](../../../tools/e2e/run-web-media.py) seeds only Home files in a disposable browser profile. It clicks through the GPUI canvas, checks visible color and monochrome pixels, verifies export bytes and hashes, checks duplicate quotes, then starts a fresh bridge and Workers on the same origin. Each run writes a separate report and screenshots.

```sh
python3 tools/e2e/run-web-media.py --storage OPFS --out target/reports/web-media-opfs
python3 tools/e2e/run-web-media.py --storage IndexedDB --out target/reports/web-media-indexeddb
```
