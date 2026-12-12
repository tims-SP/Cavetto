# Cavetto Core on a trusted local Host

The Host owns one `Core` per private state directory. A live `Subject` identifies an installation, a logical instance and one generation. Only the Host receives the registry, gateway controls and business storage paths. Application callbacks receive the restricted `Execution` context. This crate runs trusted Rust implementations compiled into the Host. Loading a package never loads a native library or evaluates its payload.

## Distribute and import a package

1. Build a `package::Manifest` with the app ID, publisher, monotonically increasing release number and provider data schema. Declare the provided Features, exact contract versions, dependencies and capabilities. Call `Manifest::pack(payload)` and write the resulting bytes to a regular file.
2. Authenticate the lowercase SHA-256 of the entire file through a separate trusted channel. The pin covers the publisher and declarations as well as the payload. A checksum supplied with an untrusted file establishes no provenance. Bundled releases in [Foundation](../../apps/foundation/src/lib.rs) derive both values from the trusted Host binary.
3. Call `Core::import_file(path, trusted_pin)` or `Core::import_package(bytes, trusted_pin)`. The first import pins publisher identity. Reuse of a version with different content or declarations fails. Local derivatives use a separate app identity and independent grants.
4. Use `Core::activation_plan(app)` for provider-first ordering. Activate required launch providers with Host-owned bindings, then call `Core::activate` for the consumer. Its validation callback receives the verified payload and payload SHA-256. Keep validation free of side effects until activation returns a live subject. Only then can that generation serve declared Features.

A second distribution path accepts detached Ed25519 signatures through `Core::import_from(bytes, Source::Ed25519 { publisher, public_key, signature })`. Sign the entire envelope, including its header. The Host supplies the expected publisher and its trusted 32-byte public key independently of the package, then verifies a 64-byte signature. Key distribution, rotation, and revocation of the external trust root belong to the Host. Neither source mode grants permission to run arbitrary third-party code.

The v1 envelope starts with ASCII `CAVETTO`, a single byte with value 1 and a four-byte big-endian unsigned JSON manifest length. The UTF-8 manifest precedes the remaining nonempty payload bytes. The local limits are 64 KiB of manifest and 32 MiB for the whole file. Host-private metadata and the payload are persisted separately. Imported payloads are rechecked on activation. Host metadata must remain protected.

## Dependencies and permissions

A dependency binds one operation and exact contract version to one named provider. Only an explicitly ordered list of alternatives permits substitution. Required install edges need an installed compatible provider. Required launch edges also need a live registered provider on activation. On-demand dependencies resolve at use. Optional and recommended dependencies never block unrelated installation or startup. Missing, cyclic or oversized mandatory plans fail before recursive activation. `Core::resolve_dependency` returns the exact live subject. Grant the invocation separately through `Exchange`. Reload, update, close and uninstall retire the old generation and its leases.

## Update, failure and removal

The store writes and syncs staged content before replacing its selection record. The local filesystem must support atomic same-directory rename. Unix builds sync parent directories after publication. An update retires the running generation. The first activation records a durable trial before validating and starting the update. Failure restores the previous compatible selection and returns an error. Reopen after process death during a trial also restores that selection. The Host explicitly reactivates the restored application. No automatic replay of side effects occurs.

`Core::rollback` restores one compatible artifact. To change the schema, close the provider, quiesce all native writers and call `Core::migrate_package(bytes, source, transform)`. The trusted transformer receives a snapshot of ordinary files under `Core::data_dir` and returns a replacement map. Each snapshot is limited to 32 MiB of data, 4,096 entries and depth 16. Symlinks and special files are rejected. Empty directories, metadata, credential storage, gateway state and external files fall outside the migration. The Host stages the new files separately and selects the data generation together with the release. Failed trial activation restores the prior selection. Once confirmed, an incompatible rollback is rejected instead of undoing later user edits. Old snapshot files can remain under private state until data deletion.

`Core::uninstall` retires the installation with explicit `DataPolicy::Retain` or `Delete`. A compatible reinstall gets a fresh installation identity and no old grants. `Core::revoke_package` additionally blocks reimport through the highest known version. `Core::data_dir` exposes a separate private business directory only to the trusted Host. Independent exports are outside this directory.

## Transfer and save

Use `Exchange::publish` for inline content up to 2 MiB. For larger resources prepare a temporary immutable copy with `StreamSource::capture` on a worker, transfer it with `publish_stream` and authorize a lease. Pull ranges with `read_chunk`. Each call checks the reader, expiration and grant, then returns at most 64 KiB. Stop pulling and release the lease to cancel. A revision change or revocation invalidates later reads. The combined published content limit is 16 MiB per owner. The temporary copy must finish before publication. This path does not implement live network streaming.

For content the caller already owns, the Host can call `Core::save_owned` with a confirmed local destination. The operation checks the live subjects, the declared dependency and provider capability for packaged apps, the Save v1 grant and picker admission before creating a task. Borrowed content requires the original owner's delegation and a one-shot request. Save tasks accept independent copies up to 8 MiB.

## Execution and limits

`Core::dispatch` submits work to a dedicated serial thread for the live generation. Each queue accepts 16 waiting callbacks. A full queue rejects submission immediately. Use `Pending::try_take` from an event loop or `Pending::wait` off the UI thread. A timeout does not cancel external work. A callback panic under Rust's unwind strategy becomes an error and the next callback can run. Waiting jobs are dropped on retirement and stale replies cannot be consumed.

Callbacks must cooperate with retirement and check `Execution::is_live` while doing lengthy work. A blocked Rust callback can outlive its generation. Core does not join that callback on close, terminate its thread or reverse an already admitted OS operation. Shutdown can wait for an in-progress gateway call or resource destructor. This is in-process scheduling for trusted applications, with no hostile-code sandbox or memory isolation claim.

Run `cargo test --locked -p cavetto-core -p cavetto-foundation` to exercise local package import, process interruption, rollback, revocation, provider resolution, queue isolation and the reading workflow.

## Startup recovery

After opening Core, the trusted Host can inspect `Core::recovery_issues()` for individual damaged installations or save journals. Show a count to users and keep detailed paths and errors private. A broken entry remains on disk. Healthy applications and receipts remain accessible. An isolated installation cannot be launched or reimported until the Host closes Core, restores consistent metadata, code and data from a trusted backup and reopens the directory. Locks and directory enumeration failures still stop startup.

Installation records include a checksum against accidental changes. Complete legacy records without checksums remain readable. Records predating both migration pointers require a non-deleted data selection and the absence of versioned storage. A missing data pointer never authorizes garbage collection. An interrupted update with an intact rollback target still reverts during startup.
