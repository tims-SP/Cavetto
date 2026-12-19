# Cavetto Core on a trusted local Host

The Host owns one `Core` per private state directory. A live `Subject` identifies an installation, a logical instance and one generation. Only the Host receives the registry, gateway controls and business storage paths. Application callbacks receive the restricted `Execution` context. This crate runs trusted Rust implementations compiled into the Host. Loading a package never loads a native library or evaluates its payload.

## Distribute and import a package

1. Build a `package::Manifest` with the app ID, publisher, monotonically increasing release number and provider data schema. Declare the provided Features, exact contract versions, dependencies and capabilities. Call `Manifest::pack(payload)` and write the resulting bytes to a regular file.
2. Authenticate the lowercase SHA-256 of the entire file through a separate trusted channel. The pin covers the publisher and declarations as well as the payload. A checksum supplied with an untrusted file establishes no provenance. Bundled releases in [Foundation](../../apps/foundation/src/lib.rs) derive both values from the trusted Host binary.
3. Call `Core::import_file(path, trusted_pin)` or `Core::import_package(bytes, trusted_pin)`. The first import pins publisher identity. Reuse of a version with different content or declarations fails. Local derivatives use a separate app identity and independent grants.
4. Use `Core::activation_plan(app)` for provider-first ordering. Activate required launch providers with Host-owned bindings, then call `Core::activate` for the consumer. Its validation callback receives the verified payload and payload SHA-256. Keep validation free of side effects until activation returns a live subject. Only then can that generation serve declared Features.

A second distribution path accepts detached Ed25519 signatures through `Core::import_from(bytes, Source::Ed25519 { publisher, public_key, signature })`. Sign the entire envelope, including its header. The Host supplies the expected publisher and its trusted 32-byte public key independently of the package, then verifies a 64-byte signature. Key distribution, rotation, and revocation of the external trust root belong to the Host. Neither source mode grants permission to run arbitrary third-party code.

The v1 envelope starts with ASCII `CAVETTO`, a single byte with value 1 and a four-byte big-endian unsigned JSON manifest length. The UTF-8 manifest precedes the remaining nonempty payload bytes. The local limits are 64 KiB of manifest and 32 MiB for the whole file. Host-private metadata and the payload are persisted separately. Imported payloads are rechecked on activation. Host metadata must remain protected.

## Signed SDK applications

Use the [package and registry commands](../cavetto-dev-cli/README.md#签名与安装独立应用) for standalone SDK projects. The Host opens the installed profile with `Core::open_apps(&data_dir)`. It owns the directories under `installed-apps`, separately from development sessions and the bundled Foundation release. Opening Core takes an exclusive profile lease for selecting, recovering and confirming releases. Each launched SDK application also owns its own OS lease. Keep the `InstalledApp` alive for the VM's entire lifetime. Release Core once the launch is confirmed, or immediately after selecting an already confirmed release. Other processes can then inspect this profile, install updates for idle applications or launch a different application. A second launch, update, rollback, disable, cache purge or removal of the running application is rejected.

### Publisher and trust boundary

`app::pack` validates the release output and signs the full Core envelope with an Ed25519 PKCS#8 private key. The release number is a positive JavaScript-safe integer. The reverse-domain ID has at least two lowercase ASCII segments, up to 128 bytes total. A segment can include digits and internal hyphens. The release currently accepts no capabilities or exactly `storage.app`. A declaration alone does not grant an OS capability. The signing key stays with the publisher.

The SDK payload starts with ASCII `Cavetto/App/v1` followed by a newline, a four-byte big-endian sidecar length, the exact UTF-8 release sidecar and the exact UTF-8 JS. The outer manifest binds the same identity, version, declarations and schema. The 64-byte signature follows the complete signed envelope. The size bounds are 1 MiB for the sidecar, 32 MiB for the envelope and 32 MiB plus 64 bytes for the resulting file. Use `app::read_package` and `app::read_public_key` for bounded regular-file reads.

When an OS chooser has already admitted a file, pass its open handle to `app::read_package_file` or `app::read_public_key_file`. Both consume the handle, rewind it and read the original file without looking up its path again. Keep the same verified bytes for the confirmation dialog and the import. Request a separate trusted public key, and show the publisher fingerprint before the user accepts a first installation.

`app::verify(bytes, public_key)` verifies the signature before trusting any metadata. Both the operator and the installing Host provision the 32-byte public key independently of the download. The publisher ID is the SHA-256 of this key. Registry discovery alone cannot establish trust. `Core::import_app(bytes, public_key)` stores the complete signed file and commits this key together with the selected revision. Later imports must match the pin and respect the version high-water mark. An exact retry of a selected release is idempotent.

### Host launch and recovery

1. Use `Core::installations` or `Core::install_status` to distinguish installed, disabled, pending and removed entries. `Core::trusted_app_info` rechecks signed metadata for display without evaluating JS or starting a trial.
2. Call `Core::begin_trusted_app` to reverify the selected archive with the saved pin. `Core::begin_app` also accepts an explicit verification key. The returned `InstalledApp` carries a host-generated installation identity and a lease. Supply its `manifest_json()`, source and declared capabilities to the trusted engine adapter. Only the Host may use its sandbox directory. The native engine permits declared storage reads during staged activation and rejects writes until activation succeeds.
3. Keep the lease until the VM has stopped. A pending launch uses its own bounded copy of the last confirmed storage generation. If `needs_confirmation` is true, call `Core::confirm_app` with the same live launch only after a usable frame is painted. A successful import, JS compilation or window creation alone does not confirm a release. Opening the profile in another process cannot confirm or revert a trial whose VM still holds its lease.
4. On startup failure stop the VM, release the launch and close the profile. Reopening restores the previous compatible release and its data. An interrupted first launch has no confirmed release to restore. It leaves an uninstalled record and preserves the publisher and version pin. Explicitly reinstall the same signed file or a higher version under the pinned key.
5. Use `Core::set_app_enabled` to control future launches. `Core::rollback` checks the previous signature and preserves edits made after a compatible successful update. `Core::uninstall_tiered` removes the active installation. Retain keeps compatible private data and delete removes the sandbox. Both preserve Cavetto Home and the publisher and version history. A reinstall has a fresh installation identity. To discard previously retained data without reinstalling, use `Core::cleanup_storage` with `CleanupScope::RetainedAppSandbox` after removal.

Signed SDK installation records use format 2 so that earlier hosts cannot ignore live VM leases. The first new launch or selection change upgrades a format 1 signed record. Use a matching CLI and desktop build. Provider records continue to use format 1.

The existing snapshot bounds below apply to SDK upgrades. A failed snapshot prevents selection of the update. Recovery covers the selected local application data. It cannot reverse effects already committed to an external service. Key rotation and public distribution remain outside the local registry contract.

## Dependencies and permissions

A dependency binds one operation and exact contract version to one named provider. Only an explicitly ordered list of alternatives permits substitution. Required install edges need an installed compatible provider. Required launch edges also need a live registered provider on activation. On-demand dependencies resolve at use. Optional and recommended dependencies never block unrelated installation or startup. Missing, cyclic or oversized mandatory plans fail before recursive activation. `Core::resolve_dependency` returns the exact live subject. Grant the invocation separately through `Exchange`. Reload, update, close and uninstall retire the old generation and its leases.

## Update, failure and removal

The store writes and syncs staged content before replacing its selection record. The local filesystem must support atomic same-directory rename. Unix builds sync parent directories after publication. An update retires the running generation. The first activation records a durable trial before validating and starting the update. Failure restores the previous compatible selection and returns an error. Reopen after process death during a trial also restores that selection. The Host explicitly reactivates the restored application. No automatic replay of side effects occurs.

`Core::rollback` restores one compatible artifact. To change the schema, close the provider, quiesce all native writers and call `Core::migrate_package(bytes, source, transform)`. The trusted transformer receives a snapshot of ordinary files under `Core::data_dir` and returns a replacement map. Each snapshot is limited to 32 MiB of data, 4,096 entries and depth 16. Symlinks and special files are rejected. Empty directories, metadata, credential storage, gateway state and external files fall outside the migration. The Host stages the new files separately and selects the data generation together with the release. Failed trial activation restores the prior selection. Once confirmed, an incompatible rollback is rejected instead of undoing later user edits. Old snapshot files can remain under private state until data deletion.

`Core::uninstall` retires the installation with explicit `DataPolicy::Retain` or `Delete`. A compatible reinstall gets a fresh installation identity and no old grants. `Core::revoke_package` additionally blocks reimport through the highest known version. `Core::data_dir` exposes a separate private business directory only to the trusted Host. Independent exports are outside this directory. See the [platform capability contract](../../docs/specs/capability-and-platform.md) for credential retention and deletion retries in native providers.

## Transfer and save

Use `Exchange::publish` for inline content up to 2 MiB. For larger resources prepare a temporary immutable copy with `StreamSource::capture` on a worker, transfer it with `publish_stream` and authorize a lease. Pull ranges with `read_chunk`. Each call checks the reader, expiration and grant, then returns at most 64 KiB. Stop pulling and release the lease to cancel. A revision change or revocation invalidates later reads. The combined published content limit is 16 MiB per owner. The temporary copy must finish before publication. This path does not implement live network streaming.

For content the caller already owns, the Host can call `Core::save_owned` with a confirmed local destination. The operation checks the live subjects, the declared dependency and provider capability for packaged apps, the Save v1 grant and picker admission before creating a task. Borrowed content requires the original owner's delegation and a one-shot request. Save tasks accept independent copies up to 8 MiB.

## Execution and limits

`Core::dispatch` submits work to a dedicated serial thread for the live generation. Each queue accepts 16 waiting callbacks. A full queue rejects submission immediately. Use `Pending::try_take` from an event loop or `Pending::wait` off the UI thread. A timeout does not cancel external work. A callback panic under Rust's unwind strategy becomes an error and the next callback can run. Waiting jobs are dropped on retirement and stale replies cannot be consumed.

Callbacks must cooperate with retirement and check `Execution::is_live` while doing lengthy work. A blocked Rust callback can outlive its generation. Core does not join that callback on close, terminate its thread or reverse an already admitted OS operation. Shutdown can wait for an in-progress gateway call or resource destructor. This is in-process scheduling for trusted applications, with no hostile-code sandbox or memory isolation claim.

Run `cargo test --locked -p cavetto-core -p cavetto-foundation` to exercise local package import, process interruption, rollback, revocation, provider resolution, queue isolation and the reading workflow.

## Startup recovery

After opening Core, the trusted Host can inspect `Core::recovery_issues()` for individual damaged installations or save journals. Show a count to users and keep detailed paths and errors private. A broken entry remains on disk. Healthy applications and receipts remain accessible. An isolated installation cannot be launched or reimported until the Host closes Core, restores consistent metadata, code and data from a trusted backup and reopens the directory. Locks and directory enumeration failures still stop startup.

Installation records include a checksum against accidental changes. Complete legacy provider records without checksums remain readable. Signed SDK applications always require a checksummed record. Records predating both migration pointers require a non-deleted data selection and the absence of versioned storage. A missing data pointer never authorizes garbage collection. An interrupted update with an intact rollback target still reverts during startup.
