# FTR-ECO-003 — Read, collect and save a local feed article

The [Core article workflow](../../specs/runtime-and-core.md) uses four trusted applications within the [eight-application workspace](FTR-ECO-002-foundation-workspace.md). Delivery status and test ownership live in [the product catalog](../catalog.json).

## User contract

1. Launch with a local UTF-8 RSS or Atom document. Reader displays the title, paged article text and a local progress indicator. The indicator follows the article selection across navigation and reverses from its current width on a rapid return. It does not visit links, execute HTML or fetch external entities. The local import accepts up to 2 MiB, at most 64 candidate entries and at most 256 KiB of exported text per article.
2. Reader can ask Board to collect an article from this import. Board stores the SHA-256 reference of the plain-text export. Collecting the same content again moves the reference to the front. Removing the reference preserves exported files.
3. Board can initiate Save as for a collected reference. Files displays the active request, offers Documents and Archive within the host-selected library, and owns confirmation. Navigating away or cancelling before confirmation abandons that request. A stale reference cannot silently resolve to newly modified content.
4. Files writes a new UTF-8 file containing the title, link, blank line and plain text. The host chooses the name from the digest. No application supplies filesystem paths. Completion requires a read-back check. A saved receipt includes relative filename, byte count and SHA-256. Existing files produce a conflict. I/O failures and indeterminate outcomes stay distinct. The Host journals the most recent confirmed save before writing. After restart a saved receipt requires matching bytes. An interrupted request with matching bytes reports recovered content with unconfirmed authorship. Missing or changed content reports an unknown outcome. Recovery never rewrites files. Recovery of multiple concurrent saves remains open.
5. Top tabs and the sidebar are two layouts in the bundled Shell. Selection and Board references survive reload and restart. The mounted application's input is scoped by host generation, composed revision and node namespace. Reusing local node numbers in different VMs must never deliver input to another application.

## Confirmed local saves

Files accepts one active save per Workspace. A second Save as while it runs reopens the existing task. Switching Shell layout, navigating away or removing a Board reference leaves confirmed work intact. Files receives a complete snapshot with a generation-local task ID, revision, phase, prepared bytes and total bytes. The terminal snapshot accompanies the existing typed receipt. The Shell sees a short status. Neither Reader nor Board receives the task handle. Task IDs alone grant no access.

The Host coalesces intermediate progress into one current snapshot. Opening Files again reads that snapshot. The native thread stages bounded chunks in a temporary file, while the Web provider prepares a validated byte array. These counters describe preparation. Completion requires a successful independent read. Waiting for a contended library writer lock is bounded to 90 seconds. On browsers without Web Locks only the transactional IndexedDB path is supported and the competing-lock test is unavailable.

Cancel save is offered while waiting or preparing. The request may race with the decision to publish. If cancellation wins, the provider stops before publication. After the final cancellation check only the storage outcome determines the receipt. A waiter cancelled before it owns the lock does not replace the current writer's journal. Reload is rejected while the task is pending. Killing the process stops observation and uses the normal journal recovery policy. There is no resumable background execution guarantee.

This is a local provider projection. Revision is scoped to one task. Durable stream cursors, replay, multiple subscribers, provider-independent Task operations and remote cancellation are still open in [Task and Event design](../../rfcs/APPLICATION_TASK_EVENT_DESIGN.md).

## Platform storage and animation

Native Hosts export under the app's private library. Browser Hosts use origin-private files (OPFS) and Web Locks where both are present. On browsers without these APIs the local library uses an IndexedDB object store with unique file keys, transactional inserts and independent read-back. Files labels the backend. An IndexedDB entry is a library object, not an OS-visible download. State belongs to the current browser origin and profile. Quota, private browsing and site-data removal can limit retention. Do not silently fall back to volatile storage after a write error.

Shell owns a 180 ms selection indicator for each destination. The app providers do not need a JS timer to animate it. Mounted provider motion tracks are rejected until track namespaces are supported.

## Acceptance

Run [the real Host flow](../../../tools/e2e/run-foundation-cli.py) using two articles and a fresh library. Verify input routing, layout bounds, provider switch, cancellation without files, real bytes and receipt, no overwrite after an external edit, reload, restart, alternate destination and removal. On desktop, Web, a fresh iOS Simulator or a debuggable Android emulator add `--task` to occupy the real writer lock, detach and reattach Files, cancel the confirmed request, verify no export, release the lock and verify a new save. Use `--motion` to retarget the Shell indicator after 90 ms, compare resolved widths against rendered layout, and require interruption, restart and completion on both tracks. A virtual clock does not measure physical display time. Repeat on each declared platform. See [evidence and limitations](../../evidence/CORE_VERIFICATION.zh-CN.md).

Run `--references` separately on desktop and Web. The driver restarts the application three times using its own temporary RSS inputs. The second input has an identical title and link but different text. Check deduplication, leaving an unconfirmed picker, invalid Shell preference recovery, refusal to save through a stale reference, independent saved bytes and file retention when removing both references.

The trusted host mediates a fixed set of operations. Its storage directory must be controlled by that host. Dynamic installation, third-party providers, a user-installable Skin, remote storage and a general task broker require separate contracts.
