# FTR-ECO-004 — Install and restore a signed Foundation release

This is the first-party deployment path for [the article workflow](FTR-ECO-003-article-save.md). It covers a coordinated update of Shell, Reader, Board, Files, Home, Images, Books and Video. Each application has its own source digest. The optional shell-deck skin shares the signed release. The local operator controls the Host, verification key and installation directory. See the [Foundation CLI workflow](../../../crates/cavetto-dev-cli/README.md#foundation-整组签名与试用) for signing and staging. A developer distributing an [independent SDK application](FTR-ECO-005-independent-apps.md) uses a separate package, trust pin and installation profile.

## Trust and compatibility

The [installer](../../../crates/cavetto-install/src/lib.rs) owns envelope authentication, version checks and exclusive OS leases for both trusted Rust and [Foundation](FTR-ECO-003-article-save.md) releases. [Core](../../../crates/cavetto-core/src/lib.rs::Core) owns the Rust schema and data migration. The [Foundation registry](../../../crates/cavetto-install/src/foundation/registry.rs) owns group trials and first-frame recovery. Inconsistent version pins, overlapping trials and invalid grant epochs block launch and publication.

The local Dev CLI signs the release with Ed25519. Keep the private key outside the repository, distribution and served directories. The installer takes a separate raw public key and pins its SHA-256 on first successful staging. The Host checks it on every launch. The signed message consists of the ASCII header `Cavetto/Foundation/v1\n` and the exact UTF-8 JSON bytes. The last 64 bytes are the signature. The maximum total size is 16 MiB and each source is limited to 3 MiB.

The installer checks format, engine, version, data schema, roles, Feature versions, dependency lists and source digests before registration. Only schema 1 is supported. Incompatible releases require a separate migration policy. JavaScript runs only at Host startup. Publisher key rotation, independent providers, optional dependencies, arbitrary third-party code and mobile distribution are outside this path.

## Selection and recovery

- Stage a verified package in the reserved `releases` directory. This selects a candidate for the next launch. Only one Host or writer can hold the installation lock.
- The Host rechecks the archive and loads one immutable in-memory set, including on reload. Trial activation requires a rendered Reader with usable controls. A Web activation needs the local development bridge and browser to remain open through this frame.
- On an interrupted trial or a damaged candidate the next launch records the failure and returns to the active version. If no active version exists, stage a working package. A damaged active version fails closed. Explicit rollback stages the previous verified release and goes through trial again.
- Keep the highest confirmed version across rollback and uninstall. Normal updates must exceed it. After uninstall, the same highest digest can also be restored. Rollback only changes the code. It preserves current compatible user data.
- Uninstall deactivates the group, advances the grant epoch and removes verified, content-addressed packages from the managed directory. Both levels preserve the publisher pin, version history, installation identity, Cavetto Home and independent exports.
- The default `retain` level preserves compatible application data for a trusted reinstall. Choose `delete-app-data` explicitly to remove host-managed private data, caches and grant records. If cleanup is interrupted after deactivation, repeat this deletion before staging another release. Browser storage remains tied to the browser profile and origin and must be managed separately.

## Acceptance

Run [the Dev CLI workflow](../../../tools/e2e/run-foundation-cli.py) with `--signed`. Check the visible versions and actual file contents after failure, update, rollback and restore. Check busy and tampered-package rejections. [Installer tests](../../../crates/cavetto-install/src/foundation/tests.rs) additionally check compatibility and identity. See [instructions and verified targets](../../evidence/CORE_VERIFICATION.zh-CN.md).
