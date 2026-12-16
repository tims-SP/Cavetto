# Home on the Linux desktop

Open **Home** in the top bar, press **Ctrl+0**, or start the desktop with a private state directory and a separate existing library.

```sh
cargo run --locked -p cavetto-desktop -- /path/to/private-state /path/to/library home
```

## Arrange a dashboard

**Edit layout** shows every placement, including hidden ones. Add a Recent files or RSS panel, duplicate one, move it earlier or later, hide it, show it again, or remove it. **Resize** cycles through Standard, Wide and Compact. Rows wrap to fit the window. **Defaults** prepares a fresh two-panel layout.

**Preview** runs temporary widgets. **Back to edit** keeps the draft. **Discard** returns to the saved layout. **Save layout** applies the draft and keeps one previous layout available under **Restore previous**. Restoring goes through preview and needs an explicit save. Closing Home, switching skins or restarting discards an unsaved draft.

The Sidebar and Tabs skins keep separate layouts for each library in `STATE/desktop/home-{sidebar,tabs}/<library digest>/`. A malformed `home.json` falls back to `home.previous.json`, then to the built-in layout. Recovery leaves the damaged file in place until the next successful save. An incompatible saved widget version leaves a placeholder that can be removed in the editor. If a provider fails to start, its **Open app** button retries and the other panel remains usable.

## Choose what Home can display

The two built-in providers render their own lists. **Open** navigates to the corresponding app. The header starts without a badge. Choose **Share count** on a single panel to let Home draw the number of visible files in the latest local listing or the unread article count. **Revoke count** stops that subscription and clears the badge. Duplicates share provider state and have separate permissions.

Leaving Home pauses updates. Moving or resizing an existing placement preserves its session choice. Saving a hidden or removed placement, replacing a layout, closing Home or closing the provider ends the affected subscriptions. Preview choices expire on leaving preview. The live layout resumes its own choices after a discarded preview. No grant survives a restart.

This is a first-party GPUI experiment. The only delegated action opens the selected built-in app. This exercise covers neither a general business-operation broker nor process isolation for third-party code.

## Exchange layouts

Enter a visible filename ending in `.home.json` such as `dashboard.home.json`. **Export** creates a new file in the library root and refuses to overwrite an existing one. **Import** validates a local regular file and opens a preview. Saving that preview creates fresh widgets even when IDs match the current layout.

Version 1 accepts at most 20 placements and 32 KiB. Each placement records a unique positive ID, provider (`Files` or `News`), contract version 1, size and visibility. The layout also records its version and next ID. The importer rejects unsupported versions, unknown fields, invalid IDs, links and nested paths. The file carries no counts, grants, private content, URLs, credentials or runtime handles.

## Reproduce the checks

Use a Linux GPUI build environment with Xvfb, xdotool, ImageMagick `import`, Python 3 and a Vulkan driver.

```sh
cargo test --locked -p cavetto-desktop home::
cargo build --locked -p cavetto-desktop
python3 -B apps/desktop/tests/home.py target/debug/cavetto-desktop
```

The GUI test uses disposable data on a private X display at default scaling. It clicks the rendered controls, checks the small badge regions, inspects saved layout files and restarts the process. It also exercises provider failure and recovery, rejection of a future version, consent expiry, restoration and corrupt-layout fallback.
