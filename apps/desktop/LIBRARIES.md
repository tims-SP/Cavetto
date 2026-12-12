# Image library and Books

These local GPUI apps open the directory selected for the Cavetto desktop. Start either app from the repository root after preparing the workspace dependencies.

```sh
cargo run -p cavetto-desktop -- /tmp/cavetto-state "$HOME/LibraryDemo" images
cargo run -p cavetto-desktop -- /tmp/cavetto-state "$HOME/LibraryDemo" books
```

Choose separate, trusted directories for private app state and user files. Both apps recursively list UTF-8 filenames, skip hidden entries and symlinks, and limit a scan to 50,000 entries. Refresh after adding files or editing them elsewhere. Private JSON state is scoped to the canonical library path. File operations such as moving or renaming an original belong to the File manager.

## Image library

1. Open a JPEG, PNG, GIF, WebP or BMP. Browse original thumbnails in pages of 12. The header includes dimensions, file size and available camera, lens, exposure and date fields. The viewer applies orientation when the decoder reports it. Changing pages releases the previous thumbnail queue.
2. Enter a label and press **± Album**, **± Collection** or **± Tag**. The same action again removes membership. Labels and favorites are logical and can overlap. Search matches paths, labels, favorites and indexed metadata. **Hide** removes an item from the ordinary list. Use **Show hidden** and **Restore** to return it.
3. Rotate, mirror, center crop to a square, switch to monochrome or adjust brightness. **Reset** clears the recipe. A preview is limited to 1280 pixels on its longest side. The recipe is applied at source resolution on export.
4. **Export PNG** creates `<stem>-edited.png` in the library root. A changed original or existing destination stops the export. Source files are never overwritten. The PNG contains pixels from the first frame and omits original EXIF and animation data.
5. **Stage original** sends the selected file reference to the Staging board. To share the edited version, export first and select the new PNG. The board applies its own size and revision checks.

The editor accepts files up to 48 MiB, dimensions up to 16,384 per axis and decoded pixel data up to 128 MiB. Recipes are tied to the source digest. Labels are tied to the relative filename. External renames do not automatically migrate labels.

## Books

- Open a listed publication to import it in place. The shelf stores its title and last selection. Publications stay in their original locations. Text, Markdown and HTML use UTF-8. EPUB supports unencrypted ZIP packages with HTML/XHTML text in reading order. Remote content, scripts, media, fixed layouts and publisher styling are omitted.
- Use the contents list or **Previous** and **Next** to navigate. Click a passage to select it. A green rule identifies the current location. **A−**, **A+**, **Serif** and **Paper** change reading preferences. Search scans passages and notes after the current location and wraps to the beginning.
- Toggle **Bookmark** or **Highlight** for the selected passage. Enter an annotation and use **Save note**. Saving an empty note removes it. Click any saved entry to jump back. A changed book starts a separate reading record, preserving annotations for the original digest.
- **Stage excerpt** sends a structured quotation with the book title, chapter, one-based passage number and SHA-256 source revision. **Read aloud** passes the passage over stdin to an installed `espeak-ng`, `espeak` or `say` executable. **Stop**, navigation and closing the reader end that process. Playback depends on the system voice and audio setup.

The reader accepts a 32 MiB input, up to 32 MiB of EPUB text with an 8 MiB per-entry limit, up to 4,096 chapters and 120,000 passages. Publication parsing and image decoding run on background workers.

## Verification

```sh
cargo test -p cavetto-desktop
cargo build -p cavetto-desktop
python3 apps/desktop/tests/libraries.py target/debug/cavetto-desktop
```

The Python test uses Linux Xvfb, xdotool and the native GPUI window at its default 1200 × 800 size and 1× scale. It creates temporary PNG and Markdown fixtures. It checks album membership, rotated PNG dimensions, original bytes, file staging, text search, bookmarks, highlights, annotations and excerpt delivery after a process restart. The Rust suite exercises EPUB spine ordering, Unicode, hidden HTML, path boundaries, revision changes, persistence and image transforms. Audio playback is outside these checks.
