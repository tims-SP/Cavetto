# Foundation workspace

Cavetto's Foundation workspace hosts eight bundled [SolidJS](../../specs/scene-and-host.md) applications—Shell, Feed Reader, Staging Board, File Manager, Home, Images, Books and Video—on one [Core](../../../crates/cavetto-core/README.md) and [Foundation Host](../../../crates/cavetto-foundation-host/src/lib.rs). All upper-layer application UI is written in [SolidJS](../../specs/scene-and-host.md)/TSX through [SpiderMonkey](../../specs/runtime-and-core.md) and [Scene](../../specs/scene-and-host.md) mutations; there are no Rust/[GPUI](../../specs/gpui-backend.md) application views.

## Start and storage

Run `npm run build` and `npm run dev` for the local development window, or `npm run preview:web` for the Web bridge. The Host loads the bundled release manifests, activates the eight application subjects and mounts their Surfaces into the replaceable Shell skins (`shell` columns/rows and `shell-deck`). Switching skins preserves provider generations and state.

Each application owns its Three-Space boundary: business state lives under the Provider sandbox `business/` directory via `Core::data_dir`, regenerable caches (image thumbnails and previews) live under `Core::app_cache_dir`, small settings use `storage.app`, and user exports go to create-only [Cavetto Home](../../../crates/cavetto-core/src/storage.rs) files through `Core::write_home_file`. Uninstall retain keeps Provider business data, delete removes it, and cleanup removes caches without touching Cavetto Home.

| Application | Capabilities | Persistence |
|---|---|---|
| Home | Add, reorder, resize, hide, duplicate and remove placements; corrupt layout falls back to the previous valid layout | `home.json` with `home.previous.json` backup |
| Images | Import local library images, edit rotation/mirror/monochrome/square/brightness/favorite, tag, export PNG, remove | `images.json`, original under `images/`, export `Documents/images/image-<id>.png`, cache thumbnails/previews |
| Books | Import text/Markdown/HTML/EPUB, page navigation, bookmarks, excerpts, markdown export, remove | `books.json`, book bytes under `books/`, export `Documents/books/excerpt-<hash>.md` |
| Video | Import playlist references, select/play/pause/seek, next/previous, subtitle validation, remove | `videos.json`; media remains in the user library and is referenced by validated relative path |
| Feed Reader / Staging Board / File Manager | Existing local feed reading, board collection and explicit article export | `cavetto-host-feeds` business/cache split, board JSON, task journal and Cavetto Home exports |

See the [workspace controls](../../FEATURE_MAP.zh-CN.md#workspace) and [provider operations](../../FEATURE_MAP.zh-CN.md#providers). The image provider accepts brightness and hidden-state edits. The TSX controls change brightness in steps of 15 within −90 to 90, move images between the library and the hidden view, and apply a fixed `picked` tag. Hiding an image changes a library flag only. The video list arrows move a local cursor. Select commits the choice. Previous video and Next video switch the current playlist item and pause it without changing the candidate. The subtitle action submits sample text for validation. The book export button requests excerpt index zero.

The [PR #167 interface guide](../../design-system/prototypes/README.md) lists the local prototype controls separately from the Foundation request paths. In the [prototype subtitle flow](../../design-system/prototypes/README.md#single-action), the player selects a file for the current video. File providers supply bytes and have no control over the playback session.

## Behavior and limits

- **Capability reuse.** Image processing uses `cavetto-host-images`, book parsing `cavetto-host-books`, video validation/captions `cavetto-host-video`, layout persistence `cavetto-host-home`, feed parsing/caching `cavetto-host-feeds` and local/DAV storage `cavetto-host-files`. The Host reuses these L2 providers rather than duplicating desktop state.
- **Authority.** Core validates package identity, resolves declared operation versions and routes input through the mounted Surface revision. Each provider action is accepted only from its own mounted owner; cross-provider actions and invalid parameters are rejected.
- **Web bridge.** `platforms/web/cavetto-foundation.js` mirrors the same Action/state contract over OPFS/IndexedDB, including conflict-safe Cavetto Home exports and available-library candidate scans.
- **Limits.** Headless logic and state-machine tests are complete. Real hardware playback (mpv/GPU), device-specific input, WebDAV accounts and production signing require separate platform verification. Video playback persistence and subtitle validation are implemented; decoding/rendering is a platform adapter concern.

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
