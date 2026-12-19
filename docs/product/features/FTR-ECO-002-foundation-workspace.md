# Foundation workspace

The Foundation workspace bundles Shell, Feed Reader, Staging Board, File Manager, Home, Images, Books and Video. [SolidJS](../../specs/scene-and-host.md) applications use [SpiderMonkey](../../specs/runtime-and-core.md) and submit Scene mutations to the [Rune Host](../../specs/rune-backend.md). On Linux, [Core](../../../crates/cavetto-core/README.md) and the [Foundation Host](../../../crates/cavetto-foundation-host/src/lib.rs) own provider and storage operations. [Web Preview](../../../platforms/web/cavetto-foundation.js) runs the same application bundles through a browser adapter with different platform capabilities.

## Start and storage

From the source checkout, run `npm run dev` for the Linux development window or `npm run preview:web` for the Web bridge. To build all release bundles separately, use `npm run build -- --all`. See the [setup instructions](../../../README.md) for prerequisites. Verify the packaged desktop launch separately.

Start on Home with Board alongside it. Open Reader, Board, Files, Images, Books or Video from a launcher. The [workspace sections](../../../apps/foundation/workspace-sections.tsx) have these responsibilities.

- **Home** shows launchers and customizable placements.
- **Apps** lists the bundled applications. Where a trusted Host provides signed application management, it can show those entries too. Actions require a user gesture and a fresh Host authorization check.
- **Activity** shows the current save and up to 50 recent task states. Keep private paths and receipts out of this overview.
- **Control** reports runtime, layout and capability information supplied by the Host.
- **Settings** changes theme and layout and opens Files for storage details.

Switching workspace layouts preserves application state. A Shell-only browser view sends `shellOnly: true` with `active: 0` and `mounts: []`. Keep provider Scenes private and route input only to the Shell. An ordinary workspace update without mounts must fail.

On Linux, each application stores private business data in `business/` via `Core::data_dir`. Regenerable thumbnails and previews use `Core::app_cache_dir`. Small preferences use `storage.app`. User exports go to create-only [Cavetto Home files](../../../crates/cavetto-core/src/storage.rs) through `Core::write_home_file`. An uninstall can retain or delete provider business data. Cache cleanup and removal of a library entry leave Home files in place.

| Application | Capabilities | Persistence |
|---|---|---|
| Home | Add, reorder, resize, hide, duplicate and remove placements; corrupt layout falls back to the previous valid layout | `home.json` with `home.previous.json` backup |
| Images | Choose and preview an image, rotate, mirror, crop to square, adjust brightness, toggle monochrome, favorite, hide, tag, export PNG and remove | `images.json`, native copy under `images/`, temporary thumbnails and previews, export `Documents/images/image-<id>.png` |
| Books | Choose a book, page through text, bookmark a passage, save and browse excerpts, export a chosen quotation to Markdown and remove a book | `books.json`, native copy under `books/`, export `Documents/books/excerpt-<hash>.md` |
| Video | Add a reference, select, seek, switch videos and remove a playlist item. Linux also supports local playback and captions with mpv. | `videos.json` keeps relative paths, positions and caption text. Media files stay in Cavetto Home. |
| Feed Reader / Staging Board / File Manager | Existing local feed reading, board collection and explicit article export | `cavetto-host-feeds` business/cache split, board JSON, task journal and Cavetto Home exports |

## Using the media library

Open **Files → Import a file…** where available. Select one supported image, book or video of at most 32 MiB. The Host copies it into `Imports/` under Cavetto Home. The source stays in place. Choose a different name if the destination already exists. Empty files, hidden names and links are rejected by the desktop importer. Linux also accepts an SRT or WebVTT subtitle file of at most 512 KiB. Browser import supports text, Markdown and HTML books. Use Linux for EPUB and subtitles.

The Linux desktop uses `$XDG_DATA_HOME/cavetto/apps/foundation` for Cavetto Home, defaulting to `~/.local/share/cavetto/apps/foundation`. With `--data-dir DIR`, the library is `DIR/apps/foundation`. Development defaults to `.cavetto/core/apps/foundation`. You can also place regular files there and reopen the application. A scan surfaces up to 200 image candidates or 100 candidates of another media type, subject to format, size and traversal limits.

1. Check the candidate path. **Previous file** and **Next file** appear when more than one file is available. Choose **Import image**, **Import book** or **Add video**. A file already listed under that name is omitted from the candidates.
2. In **Images**, choose a file and use **Load preview** when offered. Edit the displayed item before exporting. **Favorites** and **Hidden images** filter the library. PNG export applies visual edits including rotation and brightness. If a destination already exists, move or rename the earlier export before trying again.
3. In **Books**, filter by title and browse the shelf. The current passage stays open until you choose **Open book**. Adjust reading size or navigate to a bookmark. **Save excerpt** records a passage once. Browse saved excerpts, return to the matching passage when available or export the selected quotation.
4. In **Video**, search the playlist by filename. **Select video** changes the current item. On Linux, install `mpv` on the desktop user’s `PATH`. **Play** opens the selected file in a separate player window. Choose a UTF-8 SRT or WebVTT file in Home and press **Load subtitles**. **Clear subtitles** removes the saved caption copy and preserves the source file. Switching away closes the player. Reopening restores the last saved position without autoplay.
5. Confirm removal for the displayed entry. Changing the candidate cancels the prompt. Removing a book clears its bookmarks and reading position. Saved excerpts, originals and previously exported files remain available.

## Behavior and limits

- **Capability reuse.** Image processing uses `cavetto-host-images`, book parsing `cavetto-host-books`, video validation/captions `cavetto-host-video`, layout persistence `cavetto-host-home`, feed parsing/caching `cavetto-host-feeds` and local/DAV storage `cavetto-host-files`. The Host reuses these L2 providers rather than duplicating desktop state.
- **Authority.** Core validates package identity, resolves declared operation versions and routes input through the mounted Surface revision. Each provider action is accepted only from its own mounted owner; cross-provider actions and invalid parameters are rejected.
- **Capacity.** The library accepts up to 200 images of 48 MiB each, 64 books of 32 MiB each, 500 excerpts and 64 video references to files of up to 512 MiB. Supported video containers are MP4, Matroska and WebM. Caption files are limited to 512 KiB. Format decoding, available storage and index limits can further constrain imports.
- **Linux player.** On X11, use an mpv build with `x11vk` listed by `mpv --gpu-context=help` and `x11` listed by `mpv --vo=help`. The player tries hardware Vulkan first and can fall back to X11 software scaling. A virtual display cannot verify audio output or hardware acceleration.
- **Web bridge.** [The Web adapter](../../../platforms/web/cavetto-foundation.js) uses OPFS or IndexedDB for the current browser origin. The Web and Linux windows share application code and have separate libraries. Web image previews use browser decoders and OffscreenCanvas. A changed or missing Home source must be restored or reimported to export. Web reads UTF-8 text, basic Markdown headings and an inert HTML text projection. EPUB requires the native reader. The Web playlist supports selecting items and saving a resume position. Playback and caption controls are unavailable there.
- **Recovery.** Native provider indexes reject oversized files and filesystem links. A failed index load must preserve existing data and leave the other applications usable. During playback a checkpoint is saved approximately every five seconds, so an abrupt exit may lose the latest progress. Physical GPU/audio output, device-specific input, WebDAV accounts and production signing need separate platform checks.

## Acceptance

```sh
cargo test --locked -p cavetto-foundation-host
cargo test --locked -p cavetto-foundation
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

For Linux, build the application bundles, development Host and CLI. Install Xvfb, xauth, xfwm4, D-Bus, xprop, xdotool, ImageMagick, Pillow, ffmpeg and mpv. Run the [native media scenario](../../../tools/e2e/run-linux-media.py) with a new evidence directory. The CLI locates painted controls. X11 input operates the actual windows.

```sh
npm run build -- --all
cargo build --locked -p cavetto-dev-host --bin cavetto-dev-host -p cavetto-dev-cli --bin cavetto-dev
python3 tools/e2e/run-linux-media.py --out target/reports/linux-media
```

For Web, build the bridge, Rune and SpiderMonkey WASM assets, Dev CLI and Foundation release bundles using the [browser development instructions](../../../README.md#browser-development). Install Chromium, Playwright, Pillow and ffmpeg. The [Web media scenario](../../../tools/e2e/run-web-media.py) seeds Home files in a disposable browser profile. It uses real browser clicks, checks color and monochrome pixels, export bytes, hashes and duplicate quotes, then restarts the bridge and Workers on the same origin. Each storage mode requires a separate report. For both platforms, record the exact Host and assets used. Historical renderer runs cannot verify the current builds.

```sh
python3 tools/e2e/run-web-media.py --storage OPFS --out target/reports/web-media-opfs
python3 tools/e2e/run-web-media.py --storage IndexedDB --out target/reports/web-media-indexeddb
```
