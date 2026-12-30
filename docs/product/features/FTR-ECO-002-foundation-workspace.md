# Foundation workspace

The Foundation workspace bundles Shell, Feed Reader, Staging Board, File Manager, Home, Images, Books and Video. [SolidJS](../../specs/scene-and-host.md) applications use [SpiderMonkey](../../specs/runtime-and-core.md) and submit Scene mutations to the [Rune Host](../../specs/rune-backend.md). On Linux, [Core](../../../crates/cavetto-core/README.md) and the [Foundation Host](../../../crates/cavetto-foundation-host/src/lib.rs) own provider and storage operations. [Web Preview](../../../platforms/web/cavetto-foundation.js) runs the same application bundles through a browser adapter with different platform capabilities.

## Start and storage

From the source checkout, run `npm run dev` for the Linux development window or `npm run preview:web` for the Web bridge. To build all release bundles separately, use `npm run build -- --all`. See the [setup instructions](../../../README.md) for prerequisites. Verify the packaged desktop launch separately.

Start on Home with Board alongside it. Open Reader, Board, Files, Images, Books or Video from a launcher. The [workspace sections](../../../apps/foundation/workspace-sections.tsx) have these responsibilities.

- **Home** shows launchers and customizable placements. Scroll down on a narrow window to reach Board and the session card. **Recently opened** keeps up to three distinct built-in apps opened in the current session. Automatic transitions do not add entries. An unavailable or uninstalled app drops out of the list, and restarting clears the list.
- **Apps** lists the bundled applications. Where a trusted Host provides signed application management, it can show those entries too. Actions require a user gesture and a fresh Host authorization check.
- **Activity** separates the latest Files result from submitted tasks. Cancelling the destination picker leaves task history intact. Desktop and Web show up to 50 tasks here and three on Home. Choose **Follow** on a pending save or **Select** on a finished row. The selected row keeps its identity as newer tasks arrive. A completion missed while away appears as **Save updated** on the next visit. Use **Show updated save** if the filter or page hides it. Open Files for the full receipt. When the latest save failed or conflicted, **Review on Board** returns to Board to start a new request. Following a task never resubmits it.
- Web keeps one selection and its history for the current session. Reloading restores only the latest available save, without selecting it. On native hosts with task selection, Files remembers one selection for the installation while that task remains in the available history. Closing the app before a notice is drawn can lose that notice.
- **Control** reports runtime, layout and capability information supplied by the Host.
- **Settings** opens [seven sections](../../../apps/foundation/workspace-settings.tsx). Appearance changes the theme and General switches layouts. Storage & data opens Files or Activity. Privacy & security links to app details and sharing. Runtime & resources shows the current engine and running apps. Services & connections reports whether developer control and package management are available. About & recovery links to saves and app status.

On Web, the standard Shell can keep both panes open if the optional Deck exits, rejects its first update or lacks a required slot at startup. The footer identifies the fallback. Your saved layout stays in place. Choose a different layout in **Settings → General** to change it.

Use **Find** to search workspace pages and built-in apps. If no navigation label matches, Find also checks the full names **Feed Reader**, **Staging Board** and **File Manager**. For example, type `staging` to find **Board**. Press Tab to reach a matching entry and Enter to open it. Escape closes the search. On a desktop with package management, choose **Search installed apps** to filter **Apps** by name, app ID or declared capability. Search matches part of a value and ignores case. For example, search for `file.picker` to see which installed versions can request a file. Check **Details** before choosing **Open**. Each request still requires a new selection in the system dialog. **Show all apps** returns to the full list. Selecting the already active **Apps** page preserves its filter, results and editor node. Leaving Apps clears this local filter for the next visit. The compiled Shell/Deck regression is `node tools/run-ts.mjs tests/ts/run-apps-focus.ts`; it checks editor identity and subsequent input candidates, while physical focus and uninterrupted typing require real Host acceptance. Switching pages starts the new page at the top. Updates to the current page preserve its scroll container.

**Find** also accepts Chinese names for pages and built-in apps. Try `设置`, `文件管理器` or `暂存板` to find **Settings**, **Files** or **Board**. Results keep their English labels.

Reader keeps the same article and page when its source reorders entries. When the selected article disappears, changes content or no longer has a unique identifier, collection stops until you select an article again. If several articles are available, use **Titles** to search or page through them without changing your reading position or the place you left in the regular title list. **Open first article** chooses the first unambiguous entry at the top of the list. Opening a replacement feed successfully starts a new selection. Cancelling or failing to save the replacement keeps the old selection.

On desktop, **Apps → App connections** controls Reader to Board sharing and Board to Files saving. The initial built-in installation configures these two links when all three providers are new and no previous policy exists. An explicit revocation takes effect immediately. With the affected app open, use **Review sharing access** or **Review saving access** in the footer to return to Apps. Reader titles disappear from Board when sharing is off, and saving requires both links. Previously exported files stay in Cavetto Home. Changes to a participating installation, release or grant epoch retire that link. Use **Review access** and confirm the named connection in the desktop window to restore it. An RPC client cannot approve the request. See the [host authority rules](../../../crates/cavetto-foundation-host/README.md).

To add your own text or private notes, select a readable collected article on Board and choose **Edit article copy** if the action is available. On Linux builds with copy editing, use the **Reader to Board** sharing controls above and keep Board's private storage available. On the standalone Web site with copy editing, use the separate **Board article editing** connection in **Apps → App connections**. Changing Files access does not restore editing. The [article workflow](FTR-ECO-003-article-save.md) explains how to open and save the private copy.

If a write fails, keep the current editor open to retain your draft and retry. Wait for **Article copy saved** before leaving. Closing the editor or revoking required access ends that session. Choosing another article also ends the session, even if the two articles have the same title. On the standalone Web site, going to Apps ends it as well. Reopening does not restore unsaved text from the previous session. After restoring the connection, use **Edit article copy** on the same article to reopen the last saved copy. Keep any needed changes in the current editor until a save succeeds.

The original stays intact. The private copy stays on this device or in the current browser profile. Saving it does not send the original or your private notes to Files or a remote destination.

Switching workspace layouts preserves application state. A Shell-only browser view sends `shellOnly: true` with `active: 0` and `mounts: []`. Keep provider Scenes private and route input only to the Shell. An ordinary workspace update without mounts must fail.

On Linux, each application stores private business data in `business/` via `Core::data_dir`. Regenerable thumbnails and previews use `Core::app_cache_dir`. Small preferences use `storage.app`. User exports go to create-only [Cavetto Home files](../../../crates/cavetto-core/src/storage.rs) through `Core::write_home_file`. An uninstall can retain or delete provider business data. Cache cleanup and removal of a library entry leave Home files in place.

| Application | Capabilities | Persistence |
|---|---|---|
| Home | Add, reorder, resize, hide, duplicate and remove placements; corrupt layout falls back to the previous valid layout | `home.json` with `home.previous.json` backup |
| Images | Choose and preview an image, rotate, mirror, crop to square, adjust brightness, toggle monochrome, favorite, hide, tag, export PNG and remove | `images.json`, native copy under `images/`, temporary thumbnails and previews, export `Documents/images/image-<id>.png` |
| Books | Choose a book, page through text, bookmark a passage, save and browse excerpts, export a chosen quotation to Markdown and remove a book | `books.json`, native copy under `books/`, export `Documents/books/excerpt-<hash>.md` |
| Video | Add a reference, select, seek, switch videos and remove a playlist item. Linux and the Web Preview with media assets support inline playback and captions. | `videos.json` keeps relative paths, positions and caption text. Media files stay in Cavetto Home. |
| Feed Reader / Staging Board / File Manager | Existing local feed reading, board collection and explicit article export | `cavetto-host-feeds` business/cache split, board JSON, task journal and Cavetto Home exports |

## Using the media library

Open **Files → Import a file…** where available. Select one supported image, book or video of at most 32 MiB. The Host copies it into `Imports/` under Cavetto Home. The source stays in place. Choose a different name if the destination already exists. Empty files, hidden names and links are rejected by the desktop importer. Linux and Web Preview also accept SRT and WebVTT subtitle files up to 512 KiB. Browser import supports text, Markdown and HTML books. The standalone site also supports EPUB with one-time approval in Books. If EPUB import is unavailable in your browser or Web Preview, open the file in native Books.

On Web, cancel the browser's file chooser to leave without selecting a file. While **Cancel selection** is visible in Files, you can stop a pending selection or read. Once copying to Home begins, wait for the result. Check the file list before retrying an unverified copy.

**Files** lists supported direct imports, saved articles named `article-<16 lowercase hex digits>.txt` in Documents or Archive, standalone Web excerpts saved from Board as `excerpt-<16 lowercase hex digits>.txt` in Documents or Archive, direct book exports named `excerpt-<12 lowercase hex>.md` in Documents/books, and images named `image-<16 lowercase hex>.png` in Documents/images. Existing Imports and articles remain visible, and other paths are not listed. Storage totals include other Home files. Media apps scan for their own formats separately. When multiple files are listed, filter by name and choose **Clear** to restore the list. Search matches canonically equivalent Unicode spellings and preserves distinct original paths. An Agent can use `act file-search --action input --value "笔记"`, read the decimal `value` of `file-matches` and the paths in `file-list`, then run `act file-clear` through Dev CLI in the same controller session. The list supports up to 4096 entries. Web Preview also limits the serialized list to 960 KiB to leave room for the rest of the Files state. An oversized list shows an error and leaves stored files intact.

### Share an image preview on Linux

1. In the installed desktop workspace, open **Images**, choose a picture and check the preview. Select **Load preview** if needed. The bundled Images and Board apps both need private storage access.
2. Choose **Share to Board…**, then **Share preview once** or **Cancel share**. Board receives the displayed PNG with your current edits, up to 256 pixels on the longest side and 288 KiB. The original, file name, tags and source location stay private. Reselecting, editing, leaving Images or losing access retires the request. An approval expires after 65 seconds.
3. Choose **Open shared image on Board** to see the copy you just sent. The shortcut expires after 65 seconds or when the selection or copy changes. You can also open **Board → Shared images** and select **Open image** with the number of a copy. Each confirmed share creates its own copy. You can still open it after removing the original from Images. If sharing could not be confirmed, check Board before trying again.
4. Choose **Close shared item** to keep the copy. To free one of the 32 slots, choose **Remove this copy…** and **Remove copy** while that preview is still open. The source image and all other copies stay unchanged. The list can change order, so check the preview before confirming.

### Preview and share a saved text

The installed Linux desktop with the bundled Files v1 or v2 and Board v1, and the standalone Web site, can preview plain article and excerpt exports. Choose a direct file in Documents or Archive named `article-<16 lowercase hex digits>.txt` or `excerpt-<16 lowercase hex digits>.txt`. The UTF-8 text must fit in 64 KiB.

1. Narrow the file list, choose **Preview** and check the relative path before selecting **Allow once**. Preview leaves the file and its save receipt unchanged. Declining, leaving Files or losing the selection ends the request.
2. To copy this text into Board, choose **Share to Board…** and confirm **Share once**. Replacing the selected file, leaving Files or replacing Board retires an unconfirmed request. After a successful share, choose **Open shared text on Board**. With an earlier Board that lacks this shortcut, use the numbered **Open shared text** entry shown in the receipt.
3. **Block Files sharing with Board** stops new shares. Existing copies remain on Board. **Enable Board sharing prompts** allows new requests, each with its own confirmation.
4. To free space in Board, open the numbered shared text, review its contents and choose **Remove this copy…**. Confirm with **Remove copy** or choose **Cancel** to keep it. Removing a copy leaves the original file and other copies intact. Later entries can move up a number. Check the text again if the list changes.

On the standalone Web site, Board also lists **Shared images** and **Shared history** when the receiver has saved items. Open an item to see the copy. After a successful share from Images, choose **Open shared image on Board** to open that exact copy once. Changing the selection or leaving Images retires the shortcut. If the copy changed or was removed, choose an available item from the list. Choose **Close shared item** to leave it intact, or **Remove this copy…** and **Remove copy** to free a slot in that collection. Each collection holds up to 32 copies. Reopening an item requires a new confirmation. If a list is temporarily unreadable, the open preview stays visible but removal is unavailable. Reopen Board to refresh the list and review the copy again. A missing or replaced copy and loss of access each end the previous review. The source and other copies stay unchanged.

On the standalone Web site, the browser can identify an older copy when you approve that selection. To keep the displayed text outside the browser library, choose **Download preview…** and then **Download once**. Check the browser’s downloads for the result.

The [Board receiver](../../../apps/foundation/board-files-share-receiver.ts) retains the version 1 snapshot document with limits of 32 entries and 256 KiB of serialized UTF-8. A full document leaves the source in Files. Native callers check for `document: true` in `board_file_text_protocol` before requesting `board_file_text`. The Web site bundles the same rules at build time. Both paths expose a numbered receipt only after committing the approved text. Existing duplicate IDs keep their first visible position and cannot be removed by ID. Removal requires the `remove: true` protocol flag and a fresh confirmation against the current Board document. Each new share requires a fresh ID.

The Linux desktop uses `$XDG_DATA_HOME/cavetto/apps/foundation` for Cavetto Home, defaulting to `~/.local/share/cavetto/apps/foundation`. With `--data-dir DIR`, the library is `DIR/apps/foundation`. Development defaults to `.cavetto/core/apps/foundation`. You can also place regular files there and reopen the application. A scan surfaces up to 200 image candidates or 100 candidates of another media type, subject to format, size and traversal limits.

Search now covers more than titles. Book search matches title, filename and author when available. Image and subtitle lists also match filenames, images match tags only within the current group, and excerpts match chapter and text. Web Preview text imports have no author. Picking a match pins only that list. Clicking an image selects it, while clicking a subtitle only highlights it.

In **Images**, switching between **Favorites** and **All images** keeps the current image and its unsaved tag text if the image belongs to both views. When the current image is outside the new view, the first available image is selected.

In Reader, a refresh that reorders articles from the same source keeps the page you chose while the same article stays selected. If that page disappears, Reader shows the last available page. A new search or source revision resets manual paging.

For an article with multiple pages, choose **Go to…** next to **Next page**. Enter a page number starting at 1 and press Enter or choose **Go**.

Books also exposes **Search whole book** for the current publication, including passages that have never been excerpted. Type up to 256 characters in the search field, then press Enter or choose **Search whole book**. The application receives bounded UTF-8 fragments through its own message port: at most 16 fragments and 16 KiB of text per turn, preserving source passage numbers across long passages. Matching stays in the TypeScript application, supports canonical Unicode equivalence and phrases across fragment or passage boundaries, and reports completion before enabling **Previous match** and **Next match**. Cancelling, changing the query, switching publications, losing storage access or replacing the application retires the old read cursor. A result locates the exact publication revision and original passage; it cannot move a different book. Native and Web use separate stores and require separate runtime acceptance.

To open an EPUB on the standalone site, use **Files → Import a file…** to copy the file into Home. Open **Books**, select that copy and choose **Import book**. Check the filename in the browser prompt and choose **Allow once**. Declining keeps the shelf unchanged. Only a verified Home copy is eligible. If an older copy lacks version information, import it again under a new name. After a successful import, reopen Books on the same site and browser profile to keep reading offline. The [packaged-site test](../../../tools/e2e/run-web-books-epub-site.py) runs the real decoder and checks both OPFS and IndexedDB.

In a book with multiple passages, choose **Go to…** and enter a passage number starting at 1. Press Enter or choose **Go**. You can also filter your bookmarks and select a passage from the list. When **Notes and highlights** appears, **Previous** and **Next** take you to the nearest saved annotation in that direction. Each button shows its passage number.

**Next chapter** and **Previous chapter** jump to the start of an adjacent chapter. **Chapter start** returns to the first passage of the current chapter. Books offers these controls where the open publication has multiple chapters with usable boundaries. Older single-section books retain their page and bookmark controls.

Use **Smaller** and **Larger** to change the passage text size, from 14 to 28 px. Select **Page · System** to cycle through Paper, Night and the workspace colors. These preferences apply across books in the same installation. The [application](../../../apps/foundation/book-appearance.ts) interprets the settings independently of the shelf. If saving fails, check the displayed settings before retrying. An older host or unreadable preference document allows temporary changes and leaves the original data untouched.

If a native reading copy is missing, select the book and choose **Restore copy**. Put the original file back at its Home path first. Books checks its digest and saved reading context before filling the missing copy. The shelf, reading position, bookmarks and excerpts stay intact. An existing private file is never replaced. **Remove from shelf** clears progress and bookmarks.

In Web Preview, **Restore previous version** keeps the damaged Books index before restoring the last verified copy. A retry can reuse a matching archive. Different versions stay separate. If archiving fails, the damaged index stays in place. After a successful restore you can edit bookmarks immediately, without reloading.

**Save excerpt** follows a new passage after the host confirms the append. A failed save keeps the selected quotation for export. While storage access is denied, no excerpts are shown. If access returns in the same session with the same list, the previous selection returns.

Publication actions use a parsed-context revision that binds the raw-byte digest, format and actual title, author, chapters and passage text. Identical bytes imported as TXT and Markdown therefore cannot reuse a location or annotation from a different interpretation. Raw-byte digests still verify the private source copy. Context-free legacy excerpts remain exportable but do not guess a source book from a digest prefix; unknown legacy annotation bindings stay stored without being applied to a new context. Removing and reimporting a different interpretation retires old passage actions and keeps already saved excerpt snapshots and export bytes unchanged.

**Highlight passage** marks the entire current passage. **Edit passage note** saves up to 4096 UTF-8 bytes against the confirmed publication revision, position and prior annotation. The entire annotation must also fit the 8192-byte JSON slot on both hosts. If escaping the note exceeds that limit, Books keeps the editor open and explains how to shorten the note before sending a request. A failed save preserves the prior annotation and draft. An obsolete draft cannot update another passage or overwrite a newer annotation. Highlights and notes restore from the Books private index after reopening. Removing a book clears these annotations with its reading position, while saved excerpts, Home originals and exports remain independent.

Books keeps one unsaved note while you read other passages. In the same book, choose **Return to draft** to go back to it. If you start editing elsewhere, choose **Keep draft** or **Discard and edit**. **Close note** still dismisses the open draft without saving.

With the current Books interface on a desktop that can authenticate native input, the exact bundled Books v1 role offers **Review Books update**, then **Cancel** or **Update Books**. Updating opts into the Books v2 Board dependency while preserving the same JS installation, sandbox, library and annotations. Failed installation retains v1; failed activation restores only the verified v1 role. Upgrade itself never permits excerpt sharing. **Apps → App connections → Books to Board** requires its own **Review access → Allow sharing** decision, bound to both current installations. Revoking this connection does not revoke Reader to Board or Board to Files. Old connection policies migrate with Books sharing off. An older Books interface cannot trigger this new review; close it and reopen the current Cavetto release before updating the role. The role update preserves that already activated current interface, and does not relabel an old JS artifact as new. Other hosts need a separate trusted approval path; the native update is not a Web authorization.

Native Books with the reviewed connection exposes **Add to board** for a saved excerpt. Board keeps its text, title, chapter, passage and parsed source context as an immutable snapshot alongside existing Reader references, preserving their order. Removing the original book retains saved excerpts and this snapshot. Revoking Books sharing or Books storage access hides its title and text until access is available again; Reader sharing is independent. Collection remains bounded to 4096 entries and a 512 KiB document, and a stale or unreadable collection is never reset or partially replaced. Board reads long excerpts in bounded parts with **Next part** and **Previous part**; the complete snapshot is retained. A collection whose list is too large for one state message reports an unavailable view without changing its saved bytes. Choose **Save as…** on a readable excerpt to send a complete text copy, including its source context, through the normal Files destination picker and verified task receipt. This uses Books to Board and Board to Files approval independently of Reader. Files retains its existing 256 KiB copy limit and digest-based text filenames; an oversized export leaves the full snapshot unchanged. Revoking source storage invalidates an unconfirmed picker even if access is restored, and stops a writer still waiting or preparing without replacing an earlier verified copy. Revoking one source connection does not cancel the other source’s task. Direct **Export excerpt** remains available. This native connection does not grant Web sharing.

Files folder filters combine with the query. In the Dev CLI, `act excerpt-search --action input --value "sea"` then `query --id excerpt-matches`.

After a verified copy, open **Images**, **Books** or **Video**. The matching app suggests the file as **Latest from Files** only if its own scan lists the exact relative path and it is still a candidate. A manual choice stays selected while available. **Use latest** switches the candidate without adding it. A new file selection clears the previous suggestion, even if cancelled or rejected. Suggestions are local to the running workspace. No selection, library entry or playback is committed by the suggestion.

For an SRT or WebVTT file on Linux or Web, check the subtitle section for the current video. If **Latest from Files** differs from **File to load**, choose **Use latest** to select it. Check the filename, then choose **Load subtitles** or **Replace subtitles**.

An Agent can compare the names of `book-candidate` and `book-origin` using Dev CLI `query --id`. When a manual choice takes priority, activate `book-latest` to return to the suggested file, verify its exact path, then activate `book-import` to add it. For Images and Video use the `image-` and `video-` prefixes. Opening the system chooser still requires a direct user action.

1. Check the candidate path. When several files are available, use **Browse files** to search by name or folder, or step through them with **Previous file** and **Next file**. Selecting a result changes only the candidate. **Cancel** keeps the previous choice. Choose **Import image**, **Import book** or **Add video**. A file already listed under that name is omitted from the candidates.
2. In **Images**, choose a file and use **Load preview** when offered. Edit the displayed item before exporting. **Favorites** and **Hidden images** filter the library. PNG export applies visual edits including rotation and brightness. The installed Linux desktop and standalone Web site keep existing exports intact. If you edit the same picture again, choose **Export PNG**, then **Save a copy** when the new rendering differs. Look in **Files** for the second PNG under Documents/images. Its name uses the first 16 hex digits of the rendered file’s SHA-256. A retry checks the complete file before reporting **Copy already saved**. Another file at that name stays untouched. On Linux, leaving Images or restarting retires the offer. Choose **Export PNG** again to check the conflict. When you reopen Images on Linux, a changed or missing export shows a warning. The original save record stays intact. Reopening never recreates a missing file.

   On Linux and Web, open **Edit collections** on an image. Type a name and press Enter or choose **Add to collection**. An image can belong to up to 16 collections. Each name can use up to 32 UTF-8 bytes. If saving fails while the image stays open, you can retry without retyping the name. Use **Collections** to browse images with that name in the current library view. Removing the membership leaves the image in the library. A name with no remaining images disappears from the collection list. Membership is saved in the Images index and reopens with the library. Original files and PNG exports stay in their existing locations.

   If **Add tag** fails because Web cannot save the image index, the editor keeps your draft on the selected image. When storage is available, press **Add tag** again without retyping the tag.

   If Web verifies the PNG but cannot update the Images index, it tries to keep a separate recovery record of up to 1 KiB in the Images sandbox. If that also fails, check Files before retrying. On reopening the same index, Web checks the permitted Home path, byte count and full SHA-256 without writing to the PNG or index. **Content verified. Original export unconfirmed.** means the current file matches the record. A missing, changed or unreadable file leaves the export unconfirmed.
3. In **Books**, filter by title and browse the shelf. The current passage stays open until you choose **Open book**. Adjust reading size or navigate to a bookmark. **Save excerpt** records a passage once. Browse saved excerpts, return to the matching passage when available or export the selected quotation. On Linux, Books checks the published Markdown file before reporting success. When you reopen Books, it checks the last saved export again. If you changed, moved or deleted the file, Books keeps the original save record and warns that it cannot verify the current file. It leaves your changes intact.
4. In **Video**, search the playlist by filename. **Select video** changes the current item. **Play** opens the selected file inside Video. The player adapts to the available width, with a height of 144 to 360 logical pixels. If audio output fails, reconnect the device and reopen the video. **Pause** holds the current frame. Check the video named in the subtitle heading. Choose a UTF-8 SRT or WebVTT file from Home under **File to load** and press **Load subtitles**. The filename identifies the candidate. Only a successful **Replace subtitles** changes a loaded track. **Clear subtitles** removes the saved caption copy and preserves the source file. Switching away closes the player. Reopening restores the last saved position without autoplay.
5. Confirm removal for the displayed entry. Changing the candidate cancels the prompt. Removing a book clears its bookmarks and reading position. Saved excerpts, originals and previously exported files remain available.

On Linux, **Could not update the library index** can appear after a PNG or Markdown excerpt has reached Home. Check the file in **Files** before trying again. Images and Books each try to keep a private recovery record of up to 1 KiB. Reopening the same installation with the original index and storage access lets the app check the exact Home path, length and full SHA-256. **Content verified. Original export unconfirmed.** describes the file you have now. A missing, changed or unreadable file leaves the export unconfirmed. This check leaves the file and index untouched and never renews a **Save a copy** offer. If the app cannot keep the record, a later session may have only the previous index.

On Web, PNG and excerpt export conflicts preserve the existing Home file and show its relative path. The first conflict updates the media index. A repeat keeps the same receipt without writing the media index when the last confirmed content, status and complete receipt all match. Books also checks that its recovery copy already matches before skipping both writes. A changed result, including a changed **Save a copy** offer, still updates the index. If the browser cannot compare the existing PNG, check access in Files and try **Export PNG** again. The offer appears only when the stored length or content differs.

## Timed text on embedded video

The [shared subtitle parser](../../../crates/cavetto-host-video/src/captions.rs) accepts UTF-8 SRT and WebVTT up to 512 KiB. A leading byte-order mark, CRLF, multiple lines and out-of-order cues are supported. Choose up to 4,096 cues in the first 24 hours of playback. Each cue needs nonempty text, no more than 16 lines and at most 4,096 UTF-8 bytes of visible text. Invalid times, reversed or empty intervals, missing text, malformed encoding or more than eight simultaneous cues reject the selection. A failed selection must preserve the current track.

The host stores validated source text privately. Only the result of `TimedCaptions::text_at` belongs on the video surface. Query it with the current media position in microseconds after playback, seeking or pausing. The start is inclusive, the end is exclusive. Empty intervals between captions clear the overlay. When cues overlap, display their lines in start-time order, breaking ties by file order. Render them as plain text, including in a browser. Ignore positioning, style and comment blocks. Do not interpret markup, load links or submit subtitle text to a remote service.

The parser has no decoder or window dependency. The same contract applies to Linux, Windows, macOS, Android, iOS and Web. Parser tests exercised Linux x86-64 and WASI under Node. Windows cross-compiled metadata and the WebAssembly library build only check compilation. Playback surfaces, clock synchronization, text layout and font coverage require separate checks on each target. Standalone player evidence does not verify embedded rendering.

Run the format checks independently of the playback backend from the repository root.

```sh
checks=$(mktemp -d)
rustc --edition 2021 --test crates/cavetto-host-video/src/captions.rs -o "$checks/captions"
"$checks/captions"
```

For playback acceptance, load a track with overlapping Chinese and English cues. Pause at a boundary, seek backward into an overlap, seek past the final cue, switch videos and clear the track. Check the painted lines against the actual media position and confirm that old text disappears. Repeat with an invalid replacement and confirm that the previous track is still selectable.

## Behavior and limits

- **Capability reuse.** Image processing uses `cavetto-host-images`, book parsing `cavetto-host-books`, video validation/captions `cavetto-host-video`, layout persistence `cavetto-host-home`, feed parsing/caching `cavetto-host-feeds` and local/DAV storage `cavetto-host-files`. The Host reuses these L2 providers rather than duplicating desktop state.
- **Authority.** Core validates package identity, resolves declared operation versions and routes input through the mounted Surface revision. Each provider action is accepted only from its own mounted owner; cross-provider actions and invalid parameters are rejected.
- **Capacity.** The library accepts up to 200 images of 48 MiB each, 64 books of 32 MiB each, 500 excerpts and 64 video references to files of up to 512 MiB. Supported video containers are MP4, Matroska and WebM. Caption files are limited to 512 KiB. Format decoding, available storage and index limits can further constrain imports.
- **Linux player.** The worker reads an already authorized file. Rune displays the frame inside the clipped media area. The default ALSA PCM may route through a PulseAudio or PipeWire plugin. Test with a physical output before claiming audible playback or synchronization.
- **Web bridge.** [The Web adapter](../../../platforms/web/cavetto-foundation.js) uses OPFS or IndexedDB for the current browser origin. The Web and Linux windows share application code and have separate libraries. Web image previews use browser decoders and OffscreenCanvas. A changed or missing Home source must be restored or reimported to export. Web reads UTF-8 text, basic Markdown headings and an inert HTML text projection. The standalone site also supports EPUB through its [reader Worker](../../../platforms/web/site/reader.js), WASM parser and one-time Home file approval. Use native Books if the browser or Web Preview lacks those capabilities. A Web Preview with the static reactor, caption bridge and Worker can play local videos and save progress. Playback requires a browser gesture. A legacy browser-only run does not establish static decoder acceptance.
- **Recovery.** Native provider indexes reject oversized files and filesystem links. A failed index load must preserve existing data and leave the other applications usable. During playback a checkpoint is saved approximately every five seconds, so an abrupt exit may lose the latest progress. Physical GPU/audio output, device-specific input, WebDAV accounts and production signing need separate platform checks.

## Embedded video

The shared Video app places the transport controls above the picture so opening the surface keeps Pause in reach. The clock appears below the picture, ahead of the file name. The playlist panel groups imports and subtitle controls. The subtitle heading names the current video even when you highlight another playlist entry. “File to load” identifies a candidate. If replacement fails, the previous track remains active.

Use **Hide subtitles** and **Show subtitles** to change the current video's display during this session, even while paused. Other videos keep their own settings. **Clear subtitles** removes the saved track and resets its display setting.

To check the installed Linux app, run `python3 tools/e2e/run-linux-installed-video.py --desktop "$(command -v cavetto)" --out target/installed-video` using a new output directory. The [test](../../../tools/e2e/run-linux-installed-video.py) uses the desktop suite’s X11 prerequisites and FFmpeg to create a disposable clip. It uses the normal launcher window size, real X11 input, alternating video frames and private ALSA output. A second clip has a blue picture, sound and a caption only between 10 and 20 seconds. The check seeks to 10 seconds, closes the application and verifies the saved position, the restored clock and all three signals before playback from zero could reach that segment. Speaker quality and GPU acceleration require separate checks.

For a quick edit cycle, run `node tools/build.mjs --target=video` in a built workspace, then `python3 tools/e2e/run-web-media.py --desktop-window --out target/preview-video`. The 960 × 720 browser viewport reserves 40 pixels for preview controls. Both checks exercise the same 960 × 680 application area and [clip](../../../tools/e2e/video_window.py). Run `python3 tools/e2e/video_window.py --desktop "$(command -v cavetto)" --preview target/preview-video --linux target/installed-video` from the built workspace. It checks the tested executable, its embedded video.js, the preview bundle digest, the clip digest, every screenshot checksum and the four shared button positions. Both movie regions must remain pixel-identical during pause. Preview checks the paused clock’s visible bounds and the contrast of its painted region. The clock must hold for at least 2.1 seconds and advance from the paused position after one click. Linux checks silent PCM during the hold and audible samples after resume. The installed window test alone cannot establish the exact resume timestamp. Run the full media suite separately for subtitle timing, persistence and permissions.

The [build recipe](../../../tools/build_media.py) pins FFmpeg 8.1.4 and miniaudio 0.11.23 by SHA-256. Native Cargo builds and the WebAssembly reactor share the [decoder ABI](../../../crates/cavetto-host-video/native/decoder.h). Input is bounded random access to one authorized file or Blob. FFmpeg has no URL protocols, network access, programs or external playlist reader. Output is SDR RGBA8 and interleaved 48 kHz float stereo with microsecond timestamps. The player confirms a seek only once a new frame has been accepted. A position saved for a closed item is a resume request. A paused item retains its visible frame until stop, replacement or revocation.

The shared [six-platform decision and outstanding checks](../feature-catalog.md) are tracked under `M4-VIDEO`. Native device adapters target ALSA on Linux, WASAPI on Windows, CoreAudio on macOS and iOS, and AAudio on Android. The browser uses a dedicated WASI Worker, canvas and Web Audio. Linux software output and Chromium Preview results do not verify the other hosts. The native transport test exercises 2× playback with a corresponding pitch change. There is no public speed selector. HDR tone mapping, commercial codec distribution rights, hardware decoding and physical output still require acceptance.

For offline builds, use the [cache instructions](../../../README.md#run-cavetto-from-source). For redistribution, include the matching Cavetto source, FFmpeg source and any changes, license text and a tested relinking path. The generated notices and download URLs alone do not close this release requirement. See the [native and WASI comparison](../../evidence/rune-linux-2026-12-19/static-decoder/README.md) for fixture generation, exact build commands and measured AAC differences.

## Android Images camera upgrade

On Android, an existing exact bundled Images v1 installation offers **Check camera upgrade** in Images. Review **Update Images** or **Cancel update**. Only a current native click may confirm the reviewed installation; RPC input, a stale view, a replaced installation or a different generation cannot confirm it. Startup does not upgrade an existing role. Confirmation replaces only the known built-in declarations with Images v2; the image index, original images and edits stay in place. A disabled or removed installation is not silently restored.

Updating declarations grants no camera or sharing permission. Choose **Take photo**, then confirm the native camera dialog and Android permission separately. Cancelling or denying the OS prompt saves no photo. After OS denial, choose **Take photo** again for a fresh native confirmation and, where Android permits it, another OS prompt. Android may require its system settings after repeated denial. An existing explicit application revocation is not restored by this retry. Non-Android hosts do not receive these upgrade controls.

Portable Core/package and compiled Images UI tests check identity, review expiry, unchanged data and request presentation. Android compilation, real native input, OS denial/retry and old-data upgrade still require a matching APK and device run; portable checks do not establish those results.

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

Use the FFmpeg command line only to create test files. These worker and authorization checks consume a private ALSA null device. They verify frame delivery, audio scheduling, captions, pause, seek, cancellation and recovery. Use the GUI scenario below to test window input and painting.

```sh
fixture=$(mktemp -d)
printf 'pcm.!default {type null}\n' > "$fixture/alsa.conf"
export ALSA_CONFIG_PATH="$fixture/alsa.conf"
CAVETTO_REQUIRE_AUDIO=1 cargo test --locked -p cavetto-host-video --lib real_ -- --ignored --test-threads=1
ffmpeg -loglevel error -f lavfi -i testsrc2=s=160x90:r=20 -f lavfi -i sine=frequency=440 \
  -t 8 -c:v mpeg4 -c:a aac "$fixture/clip.mp4"
CAVETTO_TEST_VIDEO="$fixture/clip.mp4" cargo test --locked -p cavetto-foundation-host \
  --lib real_video -- --ignored --test-threads=1
unset ALSA_CONFIG_PATH
```

For Linux, build the application bundles, development Host and CLI. Install Xvfb, xauth, xfwm4, D-Bus, xprop, xdotool, ImageMagick, Pillow, ffmpeg, ffprobe and the ALSA runtime. Run the [native media scenario](../../../tools/e2e/run-linux-media.py) with a new evidence directory. The CLI locates painted controls. X11 input operates the actual windows.

```sh
npm run build -- --all
cargo build --locked -p cavetto-dev-host --bin cavetto-dev-host -p cavetto-dev-cli --bin cavetto-dev
python3 tools/e2e/run-linux-media.py --out target/reports/linux-media
```

With CJK fonts installed, run the [workspace checks](../../../apps/foundation/README.md) in separate private X11 sessions. The [reading run](../../evidence/rune-linux-2026-12-19/workspace/reading/report.json) checks the visible heights of both lines of the selected title in split view. The [320 × 568 run](../../evidence/rune-linux-2026-12-19/workspace/narrow-current/report.json) and [1.5× run](../../evidence/rune-linux-2026-12-19/workspace/scaled-current/report.json) cover the five main pages, keyboard search, access to the app connections list, theme persistence and clearing recent history after restart. These runs use a development Host and release JS bundles.

For Web, build the bridge, Rune and SpiderMonkey WASM assets, Dev CLI and Foundation release bundles using the [browser development instructions](../../../README.md#browser-development). Install Chromium, Playwright, Pillow and ffmpeg. The [Web media scenario](../../../tools/e2e/run-web-media.py) seeds Home files in a disposable browser profile. It uses real browser clicks, checks color and monochrome pixels, export bytes, hashes and duplicate quotes, then restarts the bridge and Workers on the same origin. Each storage mode requires a separate report. For both platforms, record the exact Host and assets used. Historical renderer runs cannot verify the current builds.

```sh
python3 tools/e2e/run-web-media.py --storage OPFS --require-static --out target/reports/web-media-opfs
python3 tools/e2e/run-web-media.py --storage IndexedDB --require-static --out target/reports/web-media-indexeddb
```

Home layout recovery distinguishes malformed saved JSON from unavailable storage.
Malformed current JSON may use a valid previous layout without overwriting it;
permission or other read failures retain their existing failure boundary. A failed
layout write keeps the displayed layout and recovery notice, reports an
unconfirmed save, and leaves the shared input queue available for an explicit
retry. Only confirmed writes clear the recovery notice and publish success.
