# FTR-ECO-003 — Read, collect and save a local feed article

In the [Foundation workspace](FTR-ECO-002-foundation-workspace.md), Shell, Reader, Board and Files collaborate through the [Core product contract](../../specs/runtime-and-core.md). Delivery status and test ownership live in the [product catalog](../catalog.json).

Reader body selection belongs to the current source revision, article and page. Changing any of them retires the old selectable text node, including when the displayed text is identical. Select again before copying with the platform shortcut. An unchanged state echo preserves the node. The compiled [Scene](../../specs/scene-and-host.md) regression is `node tools/run-ts.mjs tests/ts/run-reader-body-selection.ts`; it checks node retirement and selection opt-in, not OS clipboard contents. Real Host selection and clipboard acceptance remain separate.

## User contract

1. From Home, open Reader. In the bundled Linux desktop with a file chooser or an unsigned local Web Preview with browser file selection, choose **Source → Open feed** and select a UTF-8 RSS or Atom file. Android Foundation offers the same action with Reader v2, the bundled default source configuration and an available system document picker. With multiple articles, use **Previous** and **Next** or open **Titles** to search. Filtering keeps the current article open until you select another title. Use **Close** to give the text more room. Page controls stop at the beginning and end of the article. Reader does not follow links, execute HTML or fetch external entities. Local selection accepts one `.rss`, `.atom` or `.xml` file up to 2 MiB, with 1–64 nonempty articles. Channel and article titles are limited to 1024 Unicode scalars each. The exported text of each article must fit in 256 KiB.
2. Choose **Add to board** to collect a reference. Board stores the SHA-256 digest of the plain-text export. Collecting the same content again moves the reference to the front. With multiple entries, open **Titles** on Board to search the collection. Removing a reference preserves exported files.

   On the paged Board, readable articles with identical titles show the first 16 characters of their export digest, even across pages. The prefix grows one character at a time, up to 24, until the titles are distinct. A remaining tie shows a number in digest order. Search still matches the original title. Web Files keeps the selected label while the destination is open. Removing another article leaves that choice intact. Removing the reference awaiting confirmation dismisses that choice.

3. Board can initiate Save as for a collected reference. Files displays the active request, offers Documents and Archive within the host-selected library, and owns confirmation. Navigating away or cancelling before confirmation abandons that request. A stale reference cannot silently resolve to newly modified content. In the native single-pane layout, opening **Save as** with **Enter** and cancelling with **Escape** or **Enter** on **Cancel** returns focus to the original button only if the request and button are unchanged and focus has stayed within the picker. Keyboard opening first focuses the picker without selecting a destination; **Tab** moves to its choices.
4. Files writes a new UTF-8 file containing the title, an optional link, a blank line and plain text. The host chooses the name from the digest. No application supplies filesystem paths. Completion requires a read-back check. A saved receipt includes relative filename, byte count and SHA-256. Existing files produce a conflict. I/O failures and indeterminate outcomes stay distinct. The Host journals the most recent confirmed save before writing. After restart a saved receipt requires matching bytes. An interrupted request with matching bytes reports recovered content with unconfirmed authorship. Missing or changed content reports an unknown outcome. Recovery never rewrites files. Recovery of multiple concurrent saves remains open.
5. Switch layouts in the bundled Shell. Selection and Board references survive reload and restart. The mounted application’s input is scoped by host generation, composed revision and node namespace. Reusing local node numbers in separate VMs must never deliver input to another application.

On the Board, choose Open in Reader. This button is disabled when Reader sharing is off or the article is no longer in the current feed. Reader starts at the matching checkpoint when valid, otherwise at the first page, and it does not save automatically.

In Reader, **Titles** adds numbers to distinguish rows that look the same, including long titles that share the same visible beginning. The numbers stay with their articles when you filter the list or the same articles arrive in a different order. Search uses the full original titles.

On native Foundation and the Web workspace, **Titles** scrolls when more than four unfiltered articles are available. Closing and reopening the list or clearing a search restores the last viewed range by article ID. If that ID disappears from the feed, the list shows the current selection or its first entries. Hosts without this capability retain manual paging.

Reader remembers the title list separately from the reading page. Native Foundation saves the ID on orderly exit or reload and keeps a separate position for an explicit `--feed`. For a saved local feed, Web records the ID in `reader-titles.json` when the visible range changes. Scrolling and immediately turning the page should preserve both positions across a restart. The [Web Reader check](../../../tools/e2e/run-web-reader-progress.py) also replaces the feed with one of the same length to verify that an unrelated title at the old index is ignored.

Temporary Web feeds keep both positions in the current coordinator session. They neither load nor overwrite the ordinary `reader-progress.json` or `reader-titles.json` checkpoints. Reopening a temporary source starts fresh. Its body and source URI stay out of checkpoint storage. The existing Foundation shell check runs `tests/ts/run-reader-progress.ts` with isolated memory storage. Browser persistence and native window behavior require host runs.

A failed reading-position write leaves the previous checkpoint intact. A later successful write clears only the reading-position warning; it preserves newer permission or Files feedback. The compiled progress regression checks retrying from page two to page three and reopening **Continue reading** at page three. The [Linux](../../../tools/e2e/run-linux-reader-progress.py) and [static Web](../../../tools/e2e/run-web-reader-progress.py) runners check that reopen before their existing unrelated-error scenarios; these scripts still require separate live execution.

## Edit a private article copy

On the standalone Web release with Editor support, review **Board article editing** in Apps and choose **Allow editing**. Return to Board, select a readable collected article and choose **Edit article copy**. The editor opens the saved copy or starts with the selected original. Edit up to 16 KiB of UTF-8 text and choose **Save article copy**. Board confirms the save only after the private write commits. Open the same article copy again to read the stored text.

A copy belongs to Board and stays associated with the immutable source digest. Original reading, **Save as**, article reference identity and Books sharing keep their existing behavior. The editing permission is separate from Files saving and Books sharing. Revoking it retires open editors and leaves previously saved copies intact. Restoring access requires a new editor session. A write failure keeps the current input for retry. If another writer changed the copy, reopen the editor to read the new saved version.

## Finding a passage

Choose **Find text** in Reader to search the bodies of all readable articles in the current feed. **Titles** searches titles only. Typing and clearing leave the current article and page in place. **Matches** counts matching pages, including the current page. A phrase spanning two pages counts on the page where it starts. Repeated occurrences on one page count once.

**Next match** and **Previous match** move through matching pages in feed order and wrap at the ends. If the only matching page is already open, Reader shows **This page**. Moving to a match uses the regular reading checkpoint. **Add to board** collects the article currently displayed. Closing the search discards the query.

## Local sources and consent

The native host projects an active save as Reader `feed.saveBusy`, separately from file-selection `pending`. **Open feed** shows **Saving…** and is disabled until the save terminates; subscription actions share this busy state. Reading remains available. The host still rejects source requests during a save, and finishing a save grants no permission. Cancelling file selection keeps the current source and article. The compiled check is `tests/ts/run-reader-busy.ts`, connected to the Foundation shell regression. Native task and picker acceptance require a separate Host run.

On Linux the bundled Reader asks for one document on each use of **Open feed**. The system chooser must belong to the active Reader. The application never receives the absolute path or general directory access. A successful import replaces its private source file and the articles available for collection. Refresh by choosing a file again. Cancelling the chooser, losing access or selecting malformed content preserves the previous copy. If the stored XML is damaged, the desktop keeps a recovery copy before replacing it. References without a matching article remain unavailable until an import restores the same content digest. Existing exports remain intact.

An existing desktop with the exact bundled Reader v1 can keep reading without granting file selection. The host offers the optional update only if it has a configured interactive file picker and can verify a local gesture. Losing either condition during review invalidates the pending confirmation. Choose **Enable local feeds** to review the change, then **Cancel** to retain v1 or **Update Reader** to opt into v2. The host rechecks the installed role at confirmation. The new role retains private data and requires fresh **Reader to Board** approval through **Apps → Review access → Allow sharing**. Neither an unrelated package with the same name nor a remote control request can authorize the update.

The exact bundled Reader v1 can also offer this update in Android Foundation when the system document picker is available. Cancelling the review keeps v1, the original source and reading progress. If the picker is unavailable at confirmation, the update is declined and the review must be opened again. After upgrading, use the two separate connection reviews in Apps for **Reader to Board** and **Board to Files** if those connections are denied. Updating Reader grants neither connection.

On a standalone HTTPS site, the publisher can opt in to manual refresh by building with `--reader-feed` and serving a UTF-8 RSS or Atom document of at most 2 MiB at `/feed.xml`. Keep this document separate from the release assets. Reader only offers the subscription when the confirmed OPML directory contains the exact address once. Importing a directory, starting the site and opening saved articles make no subscription request.

Choose **Review site access** and **Allow for this tab**. For each update choose **Review refresh** and **Refresh once**. The trusted page displays the exact address and reads it once without cookies, redirects or the offline release cache. **Cancel refresh** stops a pending read. **Remove site access** or closing the tab ends access. A failed refresh leaves the previous saved articles available. The private subscription snapshot is separate from the current local feed, its reading position and Board. The optional setting grants no network access to installed packages.

The [local Web Preview](../../../platforms/web/cavetto-foundation.js) enables this action on loopback HTTP or HTTPS pages with browser file selection, the welcome source and no installed package. It parses selected bytes on the developer’s computer and stores a copy of articles in the browser profile for the current origin. Signed Web Preview installations receive no new permission through this route. The browser and desktop have separate stores. An explicit `--feed` supplies a session-only source on either host and leaves the saved reading list untouched. The embedded welcome articles remain the default for a fresh profile.

On an ordinary Android Foundation launch, Reader v2 restores the saved local feed when one is available. Choose **Source → Open feed** and select one local UTF-8 RSS or Atom document in the Android system chooser. The system lets the Android host read the chosen document for that request. Reader receives the content after validation. Cancelling or choosing an invalid feed keeps the current source, article and reading progress. A successful import saves a private copy for the next ordinary launch. An explicit build-time feed stays session-only even when it points to the welcome file.

The [JVM lifecycle regression](../../../platforms/mobile/cavetto-dev-host/tests/DocumentPickerLifecycleTest.java) covers cancellation, Activity rebinding and late callbacks with controlled Android and JNI substitutes. The [compiled Reader regression](../../../tests/ts/run-reader-busy.ts) covers the busy state, the retained article after cancellation and the next **Open feed** action. Android device acceptance of system selection, cancellation and reopening the saved feed is still pending.

The [platform capabilities](../../specs/capability-and-platform.md) report interactive support independently of permission. The Windows and macOS desktop paths can load explicit feeds but lack an interactive native file adapter. The [Android](../../../crates/cavetto-dev-host-android/src/lib.rs) and [iOS](../../../crates/cavetto-dev-host/src/bin/cavetto-dev-host-ios.rs) development hosts use the feed embedded by the [native host](../../../crates/cavetto-dev-host/src/sm_host.rs). Device document selection and full Reader verification remain open on both. Web Preview evidence covers its tested browser and origin only.

## Confirmed local saves

On Linux, if the latest save is unconfirmed, open **Activity** and choose **Select** on that save. If the row is already selected, reopen **Activity**. When Files can verify the published copy, **Latest result** shows **Recovered after interruption**. The original task stays unconfirmed. Open **Files** to see the receipt.

Where the Host exposes connection controls, revoking article sharing disables **Add to board**. Revoking file access disables **Save as…**. Review the connection in **Apps** to restore access, then return to the article. The Host checks permission again when it handles the action.

The native Host also checks Board’s own `storage.app` permission. Losing this permission hides saved references and disables collection. Reading remains available. After Board regains access, the mounted Board or Reader refreshes without navigation. Runtime permission commands do not change Board’s grant. Web Preview uses the browser library for this workflow. A pending destination choice expires with its original grant. Even if permission is restored, start **Save as…** again. A choice rejected before admission creates no task.

The save worker rechecks Board’s storage permission while waiting for the library lock, during staging and before publication. Revocation while waiting cancels the task without replacing the last completed receipt. A later revocation cannot turn a published file into a cancelled save. Files still verifies the actual result.

Files accepts one active save per Workspace. A second Save as while it runs reopens the existing task. Switching Shell layout, navigating away or removing a Board reference leaves confirmed work intact. Files receives a complete snapshot with a generation-local task ID, revision, phase, prepared bytes and total bytes. The terminal snapshot accompanies the existing typed receipt. The Shell sees a short status. Neither Reader nor Board receives the task handle. Task IDs alone grant no access.

The Host coalesces intermediate progress into one current snapshot. Opening Files again reads that snapshot. The native thread stages bounded chunks in a temporary file, while the Web provider prepares a validated byte array. These counters describe preparation. Completion requires a successful independent read. Waiting for a contended library writer lock is bounded to 90 seconds. On browsers without Web Locks only the transactional IndexedDB path is supported and the competing-lock test is unavailable.

Cancel save is offered while waiting or preparing. The request may race with the decision to publish. If cancellation wins, the provider stops before publication. After the final cancellation check only the storage outcome determines the receipt. A waiter cancelled before it owns the lock does not replace the current writer's journal. Reload is rejected while the task is pending. Killing the process stops observation and uses the normal journal recovery policy. There is no resumable background execution guarantee.

This is a local provider projection. Revision is scoped to one task. Durable stream cursors, replay, multiple subscribers, provider-independent Task operations and remote cancellation are still open in [Task and Event design](../../rfcs/APPLICATION_TASK_EVENT_DESIGN.md).

## Optional WebDAV destination on the installed Linux desktop

Remote saves are off by default. The operator can set `CAVETTO_FILES_WEBDAV_URL` in the [desktop launch environment](../../../crates/cavetto-dev-host/src/sm_host/desktop.rs) to one existing HTTPS collection, for example `https://files.example.org/dav/`. Use a lowercase public DNS name, a directory path and a final slash. The [collection rules](../../../crates/cavetto-foundation-host/src/remote/collection.rs) exclude credentials, explicit ports, query strings and fragments. Invalid settings leave local saving available. The gateway sends no login credentials. Restrict collection access at the service and require atomic conditional creation and immediate read-back. Anyone able to read the collection can see the content and digest-derived filenames.

1. Open the bundled **Files** app and choose **Choose WebDAV folder**. If you see **Update Files**, review the change and confirm it. This updates the bundled role. Choose the folder again to request site access. Review the Board connection in **Apps** if the update reset it.
2. Check the displayed site and directory. Choose **Allow for this session** to enable the destination. Core retains the site decision. Files requires a fresh user confirmation after each restart. Use **Revoke WebDAV access** to stop further transfers and revoke the stored site decision.
3. On Board, choose **Save as** for an article. Select the WebDAV destination and choose **Review upload details**. Check the title, public filename and byte count. Only **Upload and verify** authorizes creation and read-back. **Cancel upload** ends the request. Start a new save from Board to choose again.
4. After an interruption or a restart, allow the site again if needed. When Files offers **Check remote copy**, choose it for a single read-only GET of the recorded version. A match confirms the current contents. The original upload remains unconfirmed. A local Home receipt can still appear alongside the remote check.

The [Linux gateway adapter](../../../crates/cavetto-foundation-host/src/remote/provider.rs) uses a 10-second timeout per request within the Files plan's 30-second limit. A conflict preserves the existing object. A timeout or revocation after sending a request can leave the outcome unknown. Files never repeats the PUT automatically.

## Optional WebDAV destination on the standalone Web site

The default site offers the local library. For a private deployment with an existing same-origin HTTPS collection at `/dav/`, the operator can opt in with `python3 tools/package_web.py --out site --webdav`. Only enable this on a trusted private service that enforces conditional creation with `If-None-Match: *`, returns 201 for new files and supports immediate read-back. Requests omit credentials, prohibit redirects and bypass the offline asset cache. A browser sign-in cookie cannot authorize the transfer. The operator remains responsible for restricting access to the collection. Never expose it as a public writable directory.

In Files, use **Choose WebDAV folder** and check the origin and directory before allowing access for this tab. Choose **Save as** in Board, select the WebDAV destination, review the article and confirm the upload. **Back** returns to the choices. **Cancel** leaves the destination unchanged. Revoking access stops new transfers and ends an in-flight read-back. A request already sent may still have written the file.

A verified save requires a byte-for-byte read-back. A conflict keeps the existing file. A disconnect or timeout can leave the result unknown. A late response cannot start a read-back or confirm a save after its request expires. The latest saved article's digest and byte count remain in the Files journal. Reloading neither restores access nor repeats the upload. Grant access again and click **Check remote copy** to compare the content using a single read. If you cancel a new destination choice, reopen Files to check the previous upload while its journal entry is still current. This also works after restarting from a previously successful upload. A match verifies the current bytes while leaving the interrupted upload unconfirmed. This flow is specific to the standalone Web site. Native and Preview destinations require their own verification.

Run `tools/e2e/run-web-remote-article.py --site site --out evidence` with an opted-in build for isolated loopback checks. The test uses synthetic feed data and a temporary in-memory collection.

## WebDAV request plans in Files

The [Files provider](../../../apps/foundation/file-manager.tsx) answers `files_webdav_protocol` with `{"version":1}`. The `value` for `files_webdav` must contain exactly `sha256` (64 lowercase hexadecimal digits), `bytes` (an integer from 1 through 262144) and `purpose`. An invalid request returns `null`. A host must obtain and check the plans for an upload and its read-back before it starts the transfer. The [shared policy](../../../apps/foundation/files-webdav.ts) derives the single leaf name `article-<first 16 digest digits>.txt` and a 30,000 ms deadline per request.

| Purpose | Request | Required evidence |
| --- | --- | --- |
| `create` | PUT with `If-None-Match: *` and `Content-Type: text/plain;charset=UTF-8` | 201 permits read-back. 409 and 412 indicate a conflict. |
| `readback` | GET of the created file | 200 and an exact byte-for-byte match permit a saved receipt. |
| `verify` | GET with fresh approval | 200, matching length and matching SHA-256 permit a recovered receipt. |

A plan grants no access. The trusted host owns the destination and permission lifetime and validates each operation before issuing it. An interrupted upload with an uncertain result must never trigger an automatic PUT. The [Web packager](../../../tools/package_web.py) includes this same policy in the [browser adapter](../../../platforms/web/site/article-webdav.js) before computing the offline manifest. The [tab-specific grant](../../../platforms/web/site/files-webdav.js) remains separate from saved journal data.

## Platform storage and animation

Native Hosts export under the app's private library. Browser Hosts use origin-private files (OPFS) and Web Locks where both are present. On browsers without these APIs the local library uses an IndexedDB object store with unique file keys, transactional inserts and independent read-back. Files labels the backend. An IndexedDB entry is a library object, not an OS-visible download. State belongs to the current browser origin and profile. Quota, private browsing and site-data removal can limit retention. Do not silently fall back to volatile storage after a write error.

In the browser, reopen **Files** to check the latest local copy if the file was written but the first read-back did not confirm it. This requires the same session, access and recorded outcome. A matching copy shows **Original save unconfirmed**. The check does not repeat the save or change the task history.

The [workspace](../../../apps/foundation/workspace.tsx) requests a 180 ms destination indicator for the standard layout and 160 ms for Deck. The Host applies [Motion](../../specs/motion.md) values. Verify their effect through observed frames on each target. Keep provider tracks scoped to the mounted owner.

## Acceptance

For Linux, build the [Foundation workspace](FTR-ECO-002-foundation-workspace.md#acceptance) and install Xvfb, xauth, xfwm4, D-Bus, xprop, xdotool, ImageMagick and Pillow. Run the [reading check](../../../tools/e2e/run-linux-reading.py) from the repository root using the bundled welcome feed and two fresh output directories.

```sh
python3 tools/e2e/run-linux-reading.py --out target/reports/reading-compact
python3 tools/e2e/run-linux-reading.py --width 960 --height 680 --out target/reports/reading-desktop
```

The [X11 driver](../../../tools/e2e/foundation_x11.py) checks the actual client size against the requested dimensions. The compact run requests 320 × 568. Both sizes exercise title search in Reader and Board, selection, collection, sidebar layout and Split deck navigation. The checks use XTEST pointer and keyboard events, painted control bounds and screenshots. Keep the resulting reports separate from touch or physical-device results.

For an ordinary Linux desktop with bundled roles, run the [local feed check](../../../tools/e2e/run-linux-feeds.py). It also requires the XDG desktop portal with the GTK backend, Tesseract English and the Python support used by [the manager check](../../../tools/e2e/run-linux-manager.py). Use a new output directory for each run. The upgrade check requires a previous desktop carrying the exact supported v1 bundle.

```sh
python3 tools/e2e/run-linux-feeds.py --desktop target/debug/cavetto --out target/reports/local-feed
python3 tools/e2e/run-linux-feeds.py --previous "$PREVIOUS_CAVETTO" --desktop target/debug/cavetto --out target/reports/reader-upgrade
```

The [Linux 0152 desktop run](../../evidence/rune-linux-2026-12-19/workspace/feeds/local-0152/inputs.json) covered GTK cancellation, valid input, malformed input, a file one byte over the 2 MiB limit, a 44-byte export and two subsequent launches. The original file was removed before the final restart. The [v1 upgrade run](../../evidence/rune-linux-2026-12-19/workspace/feeds/upgrade-0152/inputs.json) records cancellation, explicit approval, lost sharing consent, renewed approval and resumed reading. Its `restored` capture reused the preceding frame. Verify the success message in [the next frame](../../evidence/rune-linux-2026-12-19/workspace/feeds/upgrade-0152/return.png). The current driver requires a new frame and a connection-specific confirmation. The [0224 upgrade recheck](../../evidence/rune-linux-2026-12-19/workspace/feeds/upgrade-0224/inputs.json) used that stricter driver and captured the [new approval frame](../../evidence/rune-linux-2026-12-19/workspace/feeds/upgrade-0224/restored.png) separately. All three runs used native debug executables with embedded release JavaScript.

Run [the real Host flow](../../../tools/e2e/run-foundation-cli.py) using two articles and a fresh library. Verify input routing, layout bounds, provider switch, cancellation without files, real bytes and receipt, no overwrite after an external edit, reload, restart, alternate destination and removal. On desktop, Web, a fresh iOS Simulator or a debuggable Android emulator add `--task` to occupy the real writer lock, detach and reattach Files, cancel the confirmed request, verify no export, release the lock and verify a new save. Use `--motion` to retarget the Shell indicator after 90 ms, compare resolved widths against rendered layout, and require interruption, restart and completion on both tracks. A virtual clock does not measure physical display time. Repeat on each declared platform. See [evidence and limitations](../../evidence/CORE_VERIFICATION.zh-CN.md).

Run `--references` separately on desktop and Web. The driver restarts the application three times using its own temporary RSS inputs. The second input has an identical title and link but different text. Check deduplication, leaving an unconfirmed picker, invalid Shell preference recovery, refusal to save through a stale reference, independent saved bytes and file retention when removing both references.

The trusted host mediates a fixed set of operations. Its storage directory must be controlled by that host. Dynamic installation, third-party providers, a user-installable Skin, remote storage and a general task broker require separate contracts.

## Local OPML subscription directory

Reader’s **Source → Subscriptions · OPML** previews a UTF-8 `.opml` file up to 2 MiB. The existing feeds provider parses public HTTPS entries, rejects DTDs and bounds the directory to 32 subscriptions. The application proposes the merge and displays added and skipped entries before **Import subscriptions**. **Cancel import** and an empty proposal leave the stored directory unchanged. A storage failure stays visible and requires a fresh directory read before retrying. Import never fetches subscription URLs and never replaces the current RSS/Atom source or reading position.

After import, choose **Browse directory** to search saved subscriptions by name, folder or URL. Select a row to see the full name, folder and address. Browsing displays local text only. It leaves your article and reading position unchanged.

When the directory is full, choose **Cancel import** if a preview is open. In **Browse directory**, select the subscription, check its address, then choose **Remove subscription** and **Confirm removal**. **Cancel** keeps the entry. Removing one entry frees one of the 32 places. Preview the OPML file again to import another subscription.

Removal affects only the selected directory entry. It keeps the local article, reading position and exported files, and never requests a feed. If the directory changed or the Reader session ended before saving, reopen the directory and review the selection again. On Web, a directory change also retires the previous site approval. Review site access again before refreshing an eligible subscription.

The confirmed directory belongs to Reader’s private business data (`reader-subscriptions.json`). Reopening restores that directory independently of the saved source and cursor. **Export OPML to Files** uses the common provider writer and a new leaf `.opml` filename in Cavetto Home. A conflicting file is preserved; choose another filename to retry. An unreadable or externally changed directory cannot be silently replaced.

Native selection uses the existing one-use Reader gesture and Core file picker boundary. Preview uses the authenticated local Bridge parser; standalone Web uses the same L2 parser through the Host’s compiled WebAssembly exports. A Host without those OPML exports shows the feature as unavailable. Build, component and parser checks do not establish matching native-window, standalone Web or Preview acceptance; those runs remain separate.
