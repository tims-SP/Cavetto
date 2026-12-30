# FTR-ECO-005 — Publish and operate an independently signed application

A developer builds one Solid application outside the Cavetto checkout. A Linux user obtains the signed file and an independently authenticated publisher key. Unlike a [coordinated release](FTR-ECO-004-signed-install.md) of [Foundation applications](../../../apps/foundation/app.tsx), this package has one application identity, its own private storage and a separate update history. The operator can host a controlled loopback registry without holding the publisher's private key.

## Identity and storage

- Bind the lower-case reverse-domain ID, positive integer version, display name, entry point, source digest, build profile and requested capabilities to the exact signed release. Debug builds, unknown grants and mismatched identities must fail before code runs. The [release validator](../../../crates/cavetto-core/src/app/artifact.rs::validate_declarations) accepts an empty list or any subset of `storage.app`, `file.picker`, `notifications` and `clipboard` with no duplicates. Review the exact requests on every update.
- The name is a label. Show the ID, full public key fingerprint, capabilities and version separately before a user commits an installation. Obtain the public key independently. Downloading both files from an unverified source cannot authenticate the publisher.
- The registry verifies against its configured pin on admission. A receiving client verifies the exact downloaded bytes against its own pin. A package, catalog response or developer workspace cannot grant itself trust. A different publisher cannot take over the same ID by uninstalling it.
- Runtime, developer and registry roots have different owners. No application may use its manifest to name a filesystem path, borrow another application's grants or change the registry. The private application sandbox survives upgrades. A new installation does not inherit runtime permission grants.
- Retain and delete are separate uninstall choices. Explain what is kept and require an explicit destructive choice. Never remove Cavetto Home. A failed cleanup stays visible for retry. Disabling an app must prevent launch without discarding its state.

### Check a signed name on Linux

The installation window includes Cavetto Han for common Chinese characters and checks available system fonts before showing a verified name. No setting or download is needed for the bundled characters. If some glyphs are still missing, the window keeps the original name and shows its Unicode code points in signed order. For example, `笔记` appears as `U+7B14 U+8BB0`. Spaces and joining characters have their own codes.

Compare the name with an independent record. Always verify the app ID and the publisher’s full fingerprint before accepting. If you cannot verify the name, cancel the review, install a system font that covers its characters and reopen Cavetto.

## Publication and launch

Keep signing keys and operator credentials outside the SDK project, served data, packaged app and logs. Use separate read and publish credentials. Only configured publisher and ID pairs can enter the controlled registry. Publishing identical content twice must not create a second revision. Changing the bytes of an existing release must fail.

Installation verifies and selects a candidate. Opening the application rechecks the locally pinned package offline. A trial cannot commit persistent changes before confirmation. Confirm only a painted application with visible content. Recover the preceding working version after an interrupted or failed trial. Preserve the highest selected version across rollback and uninstall, including a trial that failed. Reinstallation of the same signed bytes follows the [Core trust and recovery rules](../../../crates/cavetto-core/README.md#signed-sdk-applications).

On Linux, the [desktop trial](../../../crates/cavetto-dev-host/src/bin/cavetto/trial.rs::launch) starts a 30 second timer when the VM is ready to open a window. The drawn generation and snapshot must match the running application. Include visible text, a labeled button, an image, an editor or a toggle in the initial view. A listener on an empty panel cannot confirm a release. If the deadline passes without a usable frame or the confirmation cannot be persisted, the host asks the window to close and reports the failure. Closing before the first usable frame also leaves the trial unconfirmed. After a failed trial, the desktop releases the VM and asks Core to recover before reporting the failure. If a verified working version is available, open it from Apps without restarting the workspace. A first installation has no earlier version to restore. After a crash or a busy profile, the next profile open retries recovery. This check cannot certify that every control works.

A stable window owns a lease for its own VM. A second window for a different ID can start while the first runs. Refuse changes that would revoke, replace or delete a live VM's resources. A profile-wide transaction may block other writers during a trial or update. Indicate when retrying after closing an application is necessary.

An app launched by this manager can be inspected, but close that app before changing it. Its controls return after the app exits, other app IDs remain usable, and changes still need confirmation.

For a verified, enabled app that has completed its first launch and declares `storage.app`, open **Manage** and choose **Storage access**. Review the current permission before blocking or restoring reads and writes. Cancelling leaves access unchanged. Blocking keeps the private data. Reopen the sample and check that it reports denied access, then restore access and verify the original note. These controls do not authorize file selection.

For a confirmed Linux app declaring `clipboard`, close the app and choose **Manage → Clipboard**. Allow access, open the [note example](../../../packages/cavetto-sdk/README.md#粘贴与复制纯文本) and paste plain text copied from another app. Close it and block access. Reopen and check that paste and copy both report denial and the external clipboard remains unchanged. Restore access and paste the original text again.

For a confirmed Linux app declaring `notifications`, close the app and choose **Manage → Notifications**. Review the publisher and allow desktop notifications. Open the [SDK reminder](../../../packages/cavetto-sdk/README.md#发送-linux-桌面通知) and send one reminder. Close it, block notifications and reopen it. The initial and blocked states must deny delivery. The runtime controller has separate permissions.

If a confirmed archive is lost or damaged, the manager reports an incomplete list while keeping intact applications available. Choose the original signed file and a separately trusted public key. Only a matching release offers **Repair app**. A different version, changed confirmation, redirected file or damaged record must fail closed. The [local recovery command](../../../crates/cavetto-dev-cli/README.md#恢复损坏的已安装包) uses the same verification and replacement path. A repair must preserve disabled status and the highest version even after an explicit rollback.

## Browse site apps on the Web

In **Apps → Manage packages**, choose **Browse site apps** to request the current list from this site. Select an app ID and version with **Download package**. Each click makes a separate request. Close the dialog to cancel. The listing is unverified. Obtain the publisher’s 32-byte `.pub` file independently and choose **Choose public key**. Check the publisher fingerprint against a trusted record before approving the first-frame trial. The signed app ID, version, name, publisher fingerprint, package digest and ordered permissions must all match the selection.

Use **Back to packages** to return to installed apps. If browsing is unavailable, use **Choose package** with a local signed `.cavetto` file. Downloading a package grants no permissions. An app that completes installation can reopen from its local verified copy while the site catalog is offline.

To enable browsing, build the site with [`tools/package_web.py`](../../../tools/package_web.py) and `--app-catalog`. This option is off by default. Deploy the site at the root of an HTTPS origin. Provide two public, read-only routes on that same origin separately from the offline release assets.

| Request | Required response |
| --- | --- |
| `GET /v1/apps` | `application/json` containing an `applications` array of up to 256 entries. The UTF-8 catalog and its verified projection must each fit in 512 KiB. Each entry contains `id`, `version`, `name`, `publisher`, `digest` and `capabilities`. |
| `GET /v1/apps/{id}/{version}` | `application/octet-stream` containing the exact signed package, at most 32 MiB plus 64 signature bytes. The listing’s `digest` covers the entire file. |

Return HTTP 200 with an exact `Content-Length`, no `Content-Encoding` and no redirects. The [site reader](../../../platforms/web/site/app-catalog.js::appCatalog) omits credentials and bypasses caches. Each read has a 30-second limit. The packaging option adds the site entry point only. The operator supplies the public files and keeps publisher keys, private invitations and publishing endpoints outside the site.

## Returning to a confirmed release on the Web

The production [package manager](../../../platforms/web/site/package-review.js::reviewRollback) offers one previous version after an enabled app has completed a signed update in the same installation. The [user guide](../../../packages/cavetto-sdk/README.md#在正式-web-站点回退已更新的应用) explains the confirmation and permission controls. A trial that failed, a retained data snapshot and an anonymous inactive slot cannot establish a rollback target.

- Record the previous confirmed version, digest, installation and frame identity only when the update commits. Before another trial overwrites that package slot, verify and copy the archive, then persist the backup location. An interrupted trial keeps the confirmed selection and any intact previous release. Removing the installation clears the rollback selection and removes the package backup.
- Review and confirmation each acquire the package selection lock, compare the complete installation record and verify both signed packages against the pinned publisher. A running app, a stale confirmation or a damaged target prevents switching. Cancelling at review leaves the selection unchanged.
- [Copy the current private data](../../../platforms/web/site/app-storage.js::appStorage) into the inactive slot under a fresh storage epoch. Check the copy and both package digests before changing the selection. The original frame receipt remains attributable to its confirmed epoch. The restored app starts with no permissions. Older code may not understand newer application data.
- A successful switch consumes the rollback target. Keep the highest selected version and its digest, even after a failed higher trial. Normal installs must still pass [release selection](../../../platforms/web/site/package-review.js::checkSelection).

For acceptance, update an app after saving a note, edit the note again, then cancel and repeat the rollback. Reopen the site and check the version and denied permissions before granting storage again. Confirm the newer edit survives. Repeat with a failed later trial, a corrupt rollback package, insufficient storage and a stale confirmation from a second tab. Check both browser storage backends.

## Registry compatibility review

**Proposed decision.** Use one controlled distribution service and keep signed file installation available independently. Defer migration until the [proposal in PR #162](https://github.com/tims-SP/Cavetto/blob/1b907f782b1ead945151994fafbbfc2261372af6/docs/UNIFIED_SERVER_WEB_EVOLUTION_PLAN.zh-CN.md) explicitly covers signed releases. If adopted, reuse the distribution logic behind the existing client contract. Keep static Web hosting independent of package distribution.

| Area | Current owner | Conditions for a switch |
| --- | --- | --- |
| Identity | The [listener](../../../crates/cavetto-dev-cli/src/registry/server.rs::Service::authorize) separates read and publish access. Desktop invitations are read-only for one listener. | Define how to grant and revoke each scope. Preserve independent publisher pins at the registry and recipient. Define browser access separately. |
| Storage | The [registry](../../../crates/cavetto-dev-cli/src/registry/store.rs::Store) holds an exclusive lease and rebuilds its catalog from signed packages. | Before a switch in either direction, stop writes and verify all signatures and digests under the same pins, including newly published versions. Admit only one writer. Keep installation records, grants and private data on the client. |
| Publication | The [client](../../../crates/cavetto-registry-client/src/transport.rs::Client) lists releases at `GET /v1/apps` and downloads at `GET /v1/apps/{id}/{version}`. The `publisher` feature enables POST there. | Preserve the routes, limits, digest receipts, safe retries after a lost response and rejection of changed bytes at the same version. Establish compatibility before any write. |
| Updates | The [Linux manager](../../../crates/cavetto-dev-host/src/bin/cavetto/manager/registry.rs::Browser::set_updates) filters offers. [Core](../../specs/runtime-and-core.md) owns installation trust and recovery. The [Web package manager](../../../platforms/web/site/package-review.js::packageReview) reviews local files and [explicitly selected site packages](#browse-site-apps-on-the-web) using the same installation flow. | Recheck the exact selection and signer at approval. Cancellation or expiry must leave the selection uncommitted. Preserve offline launch, trial recovery and the highest selected version, including failed trials. Keep [Web discovery](../catalog.json#/delivery/decisions/registry/targets/Web) opt-in and exclude listings and downloads from offline caches. |

A failed first trial leaves no confirmed release. Keep visible-frame confirmation bound to the current trial. Preserve [Web rollback](#returning-to-a-confirmed-release-on-the-web) within one installation, with current data and fresh permission review.

The [Linux integration run](../../evidence/rune-linux-2026-12-28/registry/README.md) covered restart, conflicting releases and recovery after directory sync failure. The [manager run](../../evidence/rune-linux-2026-12-28/registry/window-b.json) covered selection, cancellation and retry. Both used loopback. For a proposed migration, compare the same signed releases before and after switching hosts in an isolated copy. Repeat the client workflows after switching back and check the installed version and retained data. Remote deployment and embedding need separate evidence.

## Acceptance

Follow the [publisher and registry instructions](../../../crates/cavetto-dev-cli/README.md#本机受控分发服务) using distinct publisher, registry and user directories. Exercise a fresh SDK project with [the Linux distribution runner](../../../tools/e2e/run-registry.py). Record the actual package digests, visible state, user input and responses at each transition.

1. Publish, discover, download and install. Close the service and launch offline. Save a note, close and reopen it.
2. Ensure a different ID cannot read the first note. Reject a second launch of the same ID and mutation of an active installation.
3. Disable, re-enable, then try a faulty signed update. Verify the old version and note after recovery. Update successfully, roll back, and reject an ordinary downgrade.
4. Retain data across removal and reinstall. Remove application data explicitly and verify an empty state after reinstall. Verify the other application's data and any Home files are unchanged.
5. Repeat the user operations from the graphical entry. Check cancellation, stale confirmation, damaged downloads, wrong keys, authentication failures and interrupted writes. A CLI-only path cannot establish graphical usability.

### Discover and update in the Linux manager

The [local registry instructions](../../../crates/cavetto-dev-cli/README.md#在-linux-窗口里发现应用和更新) show how an operator issues temporary read access. The manager uses the same [bounded registry client](../../../crates/cavetto-registry-client/src/transport.rs::Client) as the CLI. A host file chooser opens a private invitation for one server process. Selection does not connect. The recipient checks the numeric loopback destination and explicitly requests the catalog. No invitation goes to application JS. Unverified catalog entries can only start a separate review. The manager checks the exact requested version with an independent public key, compares the downloaded metadata against the selected listing and uses the [existing confirmation flow](../../../crates/cavetto-dev-host/src/bin/cavetto/manager/model.rs::Draft::commit).

With a verified installation and a nonempty catalog, **Show updates** lists newer releases that claim the same app ID and publisher fingerprint. The filter uses the manager’s local inventory and makes no network request. It excludes revoked releases and versions below the installation’s recorded high-water mark, even after rollback. It preserves catalog order and does not establish trust. Returning from a release keeps the filtered page and clears the key. **All releases** and **Refresh catalog** return to the first page of the full list. To pick up a changed installation, return to the manager library and refresh it.

Use the [registry window test](../../../tools/e2e/run-linux-registry.py) with the [manager prerequisites](../../../tools/e2e/run-linux-manager.py). It creates a disposable publisher, operator, GUI profile and four signed releases (1, 2, 9 and 10). A local file chooser supplies only the invitation and independent keys. The CLI publishes the releases and checks resulting selection metadata. Only the GUI discovers and downloads the packages, authorizes installation and selects the update.

```sh
python3 tools/e2e/run-linux-registry.py \
  --dev-home "$CAVETTO_DEV_HOME" --sdk "$SDK_TARBALL" \
  --desktop "$(command -v cavetto)" --out "$PWD/target/registry-window"
```

Require an empty profile after cancellation and wrong-key rejection. During the update, stop the service after choosing the version and key, verify the error and reopen the installed app offline. Restart at the same numeric loopback address. The original invitation must fail authentication. Use fresh access to cancel a pending download, retry the update and confirm the saved note. Edit it in version 2. The first page must list 10, 9 and 2 in descending numeric order. The second page lists 1. Reject an ordinary downgrade, then explicitly restore the previous installation and check the edited text again. Finish by uninstalling and confirming deletion of private application data. No test credential, private key, system picker contents or raw command line belongs in the report.

### Check one-file consent in a signed Linux application

Follow the [SDK feed example](../../../packages/cavetto-sdk/README.md#打开本地订阅文件). A signed declaration of `file.picker` permits a user-initiated request. Each request still needs a new choice in the system dialog. Only the selected UTF-8 text reaches the application. The 2 MiB input limit includes any byte order mark. A cancellation, denial or invalid file must yield an error code alone, without a path, name, content or reusable grant.

Run the [signed picker test](../../../tools/e2e/run-linux-picker.py) using the [manager prerequisites](../../../tools/e2e/run-linux-manager.py), an unpacked development kit and the matching packed SDK. Each run needs a fresh output directory. Use `--portal-prefix` for a custom GTK portal installation and `--offline` only if npm has a populated cache.

```sh
python3 tools/e2e/run-linux-picker.py \
  --dev-home "$CAVETTO_DEV_HOME" --sdk "$SDK_TARBALL" \
  --desktop "$(command -v cavetto)" --out "$PWD/target/signed-picker"
```

Install version 1 with no requests and check denial. Cancel the update that adds `file.picker` and confirm that version 1 still cannot read. Install version 2 and verify that a delayed request fails. Exercise cancellation, invalid input, RSS selection and a second selection after editing the same file. Close the reader and open **Manage → Feed requests**. Cancel the change, then confirm **Block requests**. Restart and verify that version 2 reports denial when you try to open a feed. Cancel a restore, then confirm **Allow requests**. Check the same profile with `package access --history`. Only confirmed changes should have Host UI receipts. Cancel the system chooser, then choose an Atom document and check the article and character counts. Version 3 removes the permission. A click must be denied again. Uninstall and check removal of private application data.

### One project from development to installation

Run the [combined acceptance test](../../../tools/e2e/run-ecosystem.py) from the repository root. Use the unpacked development kit with its Web assets, a packed SDK and the **installed** desktop executable. Follow the [desktop test prerequisites](../../../tools/e2e/run-linux-manager.py) and install Python Playwright, Chromium, Tesseract with English data, Pillow, Node and npm. Pass `--portal-prefix` for a nonstandard installation of the GTK portal. Use `--offline` only with a populated npm cache. The evidence directory must be new.

```sh
python3 tools/e2e/run-ecosystem.py \
  --dev-home "$CAVETTO_DEV_HOME" --sdk "$SDK_TARBALL" \
  --desktop "$(command -v cavetto)" --executable "$(command -v chromium)" \
  --out "$PWD/target/ecosystem-first-run"
```

The test scaffolds one application with the public SDK. Chromium and a native Linux window watch the same directory. Both must use Rune and report the [SpiderMonkey](../../../crates/cavetto-spidermonkey/src/lib.rs) version pinned by the [engine manifest](../../../tools/mozjs_prebuilt_manifest.json). A successful code reload advances each host by one generation. A page refresh preserves the current generation. After each replacement the browser must expose one new application Worker and retire the previous one. The [Cargo checks](../../../tools/verify_mozjs_prebuilt.py) verify the common adapter and bindings separately. A matching runtime version alone does not establish build provenance. Both must reject a broken edit and accept the next change. The run compares source maps in both directions, checks the TSX and configuration digests against the release manifest, then compares the first release bundle with the one that was signed. Browser, native development and installed profiles must keep separate notes. After the CLI exercises the update and recovery paths, a fresh desktop user installs the same downloads with the system file chooser, edits the note, restarts, updates and uninstalls. The last event in `summary.json` must identify both recipients. A successful CLI run alone does not satisfy this check.

Keep the run's `summary.json` and `downloads/` together. The directory contains the test publisher's public key and three signed downloads. Version 2 deliberately fails on launch. Use a trusted development kit to recheck all three files after the temporary registry stops.

```sh
python3 tools/e2e/run-ecosystem.py --verify-only \
  --dev-home "$CAVETTO_DEV_HOME" --out "$PWD/target/ecosystem-first-run"
```

This command runs `package verify` without installing or launching the samples. It compares the signed identities, permissions and digests with the recorded publication and desktop selections. It checks that the CLI refused version 1 after rollback and removal, with the same publisher, retained data and highest version 3 before and after the refusal. It also checks the order of installation, recovery, desktop restarts and removal. Older runs without the signed downloads or both status snapshots cannot pass this check.

An archived key and report establish internal consistency. For publisher authentication, compare the fingerprint with a trusted independent source. Review the original screenshots and input records separately. A controlled registry does not establish production hosting, external publisher vetting, review, revocation distribution, platform store approval or public availability.
