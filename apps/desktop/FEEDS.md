# Feed reader

Run the desktop against separate private state and user library directories after preparing the workspace dependencies.

```sh
cargo run -p cavetto-desktop -- /tmp/cavetto-state "$HOME/LibraryDemo" feeds
```

## Subscriptions and reading

- Enter a relative path inside the library, for example `news/channel.xml`, or a public HTTPS feed URL. Choose **Subscribe** or press Enter. The reader accepts UTF-8 RSS, Atom and JSON Feed 1 or 1.1. It reads up to 500 items and 2 MiB per response, across up to 32 subscriptions including the removable sample.
- Select a source, **All**, or **Saved**. Search matches article titles and text. **Unread** filters the current list. Clicking an article marks it read and records the last selection. **Mark unread** or **Mark read** changes one article. **Read all** marks the articles in the current filtered list.
- **Save offline** retains an independent snapshot. Later changes to the source do not replace the snapshot. **Unsave** removes it. At most 200 articles can be saved. **Stage article** delivers the source-scoped article ID and a text clipping to the Staging board.
- **Organize** lists subscription locations, unread counts and refresh errors. Type a folder name and choose **Set folder** next to one or more subscriptions. Apply an empty name to ungroup. Choose **Open** beside the folder name to read across its sources. **Unsubscribe** removes the subscription and its cached articles. Explicitly saved snapshots remain available.

## Move a subscription list between libraries

1. Place an OPML file in the user library. In **Organize**, enter its relative path in the first field and choose **Preview OPML**. The preview parses the local file without DNS lookup or network access. It skips duplicates, local references, unsupported addresses and excess entries. Nested folder names become a single label separated by ` / `.
2. Review every proposed address. **Cancel** or **Back to articles** discards the preview. Only **Import & fetch** subscribes and starts contacting those destinations. Newly imported subscriptions remain available for retry if the first fetch fails.
3. For export, enter a new filename such as `reading.opml` or leave the field blank for `subscriptions.opml`. **Export OPML** creates the file at the library root without replacing an existing file. The export contains HTTPS addresses, titles and folder labels. It omits local sources, reading activity and article bodies. Review URLs for private query parameters before sharing.

## Offline and failure behavior

Opening the app restores the local cache without contacting remote sources. **Refresh** fetches the selected source or folder, or all subscriptions in the aggregate views. Refresh jobs fetch one source at a time. A failed refresh leaves prior articles intact and marks the subscription with `!`. Use **Organize** to inspect and retry it. Article text comes from the feed and may be a summary.

Remote fetches use the desktop public HTTPS client on port 443. Redirects, credentials in URLs and private destinations are rejected. OPML cannot grant access to local files. The reader uses no scheduled background polling.

## Verification

Run `cargo test -p cavetto-desktop news::` for normalization, source identity, snapshot retention, OPML preview and round trip, local-path rejection, stale-cache recovery and persisted reading activity. These tests use local fixtures and do not require a live subscription server.
