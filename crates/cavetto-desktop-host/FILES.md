# Files on Linux

Open **File manager** in the desktop shell. The library argument grants access to the selected directory tree. Keep the shell's state directory separate. Use a disposable library for trials.

```sh
work=$(mktemp -d)
mkdir -p "$work/state" "$work/library/Research"
printf 'A morning walk by the river.\n' >"$work/library/Notes.txt"
cargo run --locked -p cavetto-desktop -- "$work/state" "$work/library" files
```

## Local workflow

- Double-click a folder or select it and choose **Open folder**. **Up** stays within the library. **Search** or Enter matches names in the current folder and its descendants. **Refresh** clears the search.
- Select a file and choose **Preview** for up to 8 KiB of text or a hexadecimal sample of binary content. **Send to Board** shares its validated local path with the in-process Staging Board. The recipient needs to recheck the file when opening it. This reference does not freeze its contents.
- Enter a new name in the details panel. **New folder** creates a directory. **Save clipboard text** saves UTF-8 text up to 8 MiB from the system clipboard. To rename an item, select it first, edit the name and choose **Rename**.
- **Copy** or **Move** stages a selection. Browse to the destination, optionally type a different name and choose **Paste here**. Alternatively, select a destination folder and choose **Paste into folder** to keep the original name. Local destinations must be new. A folder copy fails as a unit if it contains an unsupported entry.
- **Delete** displays the path and requires a second click on **Delete permanently**. Only local files and empty local directories are eligible in the local library. There is no trash or undo.

## Connect a WebDAV collection

Set `CAVETTO_WEBDAV_URL` to the final HTTPS collection URL before launch. Set both `CAVETTO_WEBDAV_USER` and `CAVETTO_WEBDAV_PASSWORD` for HTTP Basic authentication, or omit both for anonymous access. Use an account with limited permissions. The desktop process receives these environment variables. Files does not store a password in app state. Credentials in URLs, query strings, fragments, redirects and automatic proxy use are disabled. Anonymous HTTP to `127.0.0.1` is available for local fixtures.

Choose **WebDAV** to browse the configured collection. The two locations remember their current folders while Files is open.

| Operation | Local | WebDAV |
| --- | --- | --- |
| Browse and search | Recursive name search, up to 10,000 entries and 32 nested levels | One collection per request with depth-one PROPFIND, up to 4 MiB of XML |
| Preview | Bounded local read | GET with a byte range and a bounded reader |
| Download | New file in the current local folder | Select a remote file, then choose **Download** |
| Upload | Select a local file, choose **Upload** and confirm the destination | PUT with `If-None-Match: *` and a required 201 creation receipt |
| Create a folder | New directory | MKCOL if advertised |
| Copy, move, rename | Files and folder trees | Files only, using advertised COPY or MOVE with a strong source ETag and `Overwrite: F` |
| Delete | Files and empty folders after confirmation | Confirmed files with a strong ETag when DELETE is advertised. Remote folders are protected. |
| Share | Send a file to the Staging Board | Download a local copy first. |

The details panel reports extra authoring methods from OPTIONS for the open collection. A server may still deny an operation on a specific file. If OPTIONS is unavailable, Files offers only listing, search, preview, download and upload attempts. COPY and MOVE run on the server. Files never silently substitutes a copy followed by a delete.

Remote transfers stream up to 512 MiB per file. A strong entity tag from the listing is sent with GET as `If-Match`. Without a strong tag, the remote version can change between listing and reading. Server enforcement of conditional PUT is required. A timeout or disconnect can leave the result unknown. Refresh the collection and verify the destination before retrying. No resumable transfer, automatic retry or other remote protocol is implemented.

## Boundaries and verification

Local traversal requires Linux `openat2`, `/proc/self/fd` and filesystem support for no-replace renames. Directory queries report skipped and partial results. The provider excludes symlinks, multiply linked files, special files, nested mounts, non-UTF-8 names and private state. It rechecks selected file identity and change time before modifying a path. Avoid concurrent external changes in the library. A check followed by a filesystem operation is not an atomic comparison against an adversarial writer.

Local copies and downloads use temporary destinations and publish only after successful transfer. Cancellation is cooperative between stream reads and traversal steps. It cannot interrupt a blocked network call immediately or undo a committed operation. A crash may leave hidden staging files. Directory copies preserve names and contents, without replicating ownership, timestamps, ACLs or extended attributes.

Run `cargo test --locked -p cavetto-desktop files::`. The tests use temporary directories and a loopback HTTP server. They exercise local operations, stale selections, private subtrees, path and link rejection, cancellation, interrupted writes, WebDAV listing and byte transfers, conditional authoring requests, conflicts and redirects. A live TLS account and third-party server interoperability require separate verification.

For the Linux GUI test, install Xvfb and xdotool and run the following from the repository root.

```sh
cargo build --locked -p cavetto-desktop
python3 -B apps/desktop/tests/files.py target/debug/cavetto-desktop
```

The test opens a private display and an anonymous loopback WebDAV collection. It drives the GPUI window with pointer events, checks the preview request, compares downloaded bytes, reads the persisted Staging Board item and verifies that the upload only arrives after explicit confirmation. No external account or existing library is used.
