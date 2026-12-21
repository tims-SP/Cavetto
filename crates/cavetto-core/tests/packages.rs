use cavetto_core::exchange::Operation::{Collect, Save};
use cavetto_core::execution::QUEUE_LIMIT;
use cavetto_core::install::DataPolicy;
use cavetto_core::package::{Dependency, Feature, Manifest, Phase, Requirement};
use cavetto_core::{Core, Subject};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs;
use std::sync::mpsc;
use std::time::Duration;
use tempfile::tempdir;

const WAIT: Duration = Duration::from_secs(3);

fn pin(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn bundle(app: &str, version: u64) -> Manifest {
    Manifest::new(app, "trusted", version, 1)
}

fn import(core: &mut Core, m: &Manifest) -> Result<(), String> {
    let package = m.pack(m.app.as_bytes())?;
    assert_eq!(core.import_package(&package, &pin(&package))?, *m);
    Ok(())
}

fn activate(core: &mut Core, app: &str) -> Subject {
    core.activate(app, |r| {
        assert_eq!(r.artifact, app.as_bytes());
        assert_eq!(r.sha256, pin(&r.artifact));
        Ok(())
    })
    .unwrap()
}

#[test]
fn pin_covers_header_publisher_contract_and_payload_and_no_feature_is_available_before_bind() {
    let root = tempdir().unwrap();
    let mut core = Core::open(root.path()).unwrap();
    let mut provider = bundle("board", 17);
    provider.provides.push(Feature::new(Collect, 1));
    let bytes = provider.pack(b"board").unwrap();
    let trusted = pin(&bytes);
    let path = root.path().join("board.cavetto");
    for index in [0, 10, 25, bytes.len() - 1] {
        let mut corrupt = bytes.clone();
        corrupt[index] ^= 1;
        fs::write(&path, corrupt).unwrap();
        assert!(core.import_file(&path, &trusted).is_err());
    }
    let mut malformed = bytes.clone();
    malformed[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(core.import_package(&malformed, &pin(&malformed)).is_err());
    assert!(core.manifest("board").is_err());
    fs::write(&path, bytes).unwrap();
    core.import_file(&path, &trusted).unwrap();
    assert!(core.exchange().providers(Collect, 1).is_empty());
    assert!(core
        .activate("board", |_| Err("incompatible runtime".into()))
        .is_err());
    assert!(core.exchange().providers(Collect, 1).is_empty());
    let board = activate(&mut core, "board");
    assert_eq!(core.exchange().providers(Collect, 1), vec![board]);
    provider.provides.clear();
    assert!(import(&mut core, &provider).is_err());
    provider.publisher = "unrelated".into();
    provider.version += 1;
    assert!(import(&mut core, &provider).is_err());
}

#[test]
fn exact_dependency_version_and_phase_are_separate_from_grants() {
    let root = tempdir().unwrap();
    let mut core = Core::open(root.path()).unwrap();
    let mut reader = bundle("reader", 1);
    let mut provider = bundle("board", 11);
    let contract = Feature::new(Collect, 1);
    reader.dependencies.push(Dependency::new(
        "board",
        contract,
        Requirement::Required,
        Phase::Install,
    ));
    assert!(import(&mut core, &reader).is_err());
    provider.provides.push(Feature::new(Collect, 2));
    import(&mut core, &provider).unwrap();
    assert!(import(&mut core, &reader).is_err());
    reader.dependencies[0].phase = Phase::Launch;
    reader.dependencies.push(Dependency::new(
        "files",
        Feature::new(Save, 1),
        Requirement::Recommended,
        Phase::Install,
    ));
    import(&mut core, &reader).unwrap();
    assert!(core
        .activate("reader", |_| panic!("incompatible provider reached bind"))
        .is_err());
    provider.version += 1;
    provider.provides = vec![contract];
    import(&mut core, &provider).unwrap();
    assert_eq!(core.activation_plan("reader").unwrap(), ["board", "reader"]);
    assert!(core.activate("reader", |_| Ok(())).is_err());
    let board = activate(&mut core, "board");
    let caller = activate(&mut core, "reader");
    assert_eq!(core.resolve_dependency(&caller, Collect, 1).unwrap(), board);
    assert!(core.resolve_dependency(&caller, Collect, 2).is_err());
    let article = core
        .exchange()
        .publish(&caller, "article", b"text".to_vec())
        .unwrap();
    assert!(core
        .exchange()
        .collect(&caller, &board, &article, WAIT)
        .is_err());
    core.exchange().grant(&caller, &board, Collect, 1).unwrap();
    core.exchange()
        .collect(&caller, &board, &article, WAIT)
        .unwrap();
    core.close("board");
    assert!(core.resolve_dependency(&caller, Collect, 1).is_err());
    let fresh = activate(&mut core, "board");
    assert!(core
        .exchange()
        .collect(&caller, &fresh, &article, WAIT)
        .is_err());
}

#[test]
fn cycles_are_bounded_and_only_declared_substitutes_are_eligible() {
    let root = tempdir().unwrap();
    let mut core = Core::open(root.path()).unwrap();
    let mut a = bundle("a", 1);
    let mut b = bundle("b", 1);
    let collect = Feature::new(Collect, 1);
    let save = Feature::new(Save, 1);
    a.provides.push(collect);
    b.provides.push(save);
    a.dependencies.push(Dependency::new(
        "b",
        save,
        Requirement::Required,
        Phase::Launch,
    ));
    b.dependencies.push(Dependency::new(
        "a",
        collect,
        Requirement::Required,
        Phase::Launch,
    ));
    import(&mut core, &a).unwrap();
    import(&mut core, &b).unwrap();
    assert!(core.activation_plan("a").unwrap_err().contains("cycle"));
    let mut other = bundle("other", 1);
    other.provides.push(save);
    import(&mut core, &other).unwrap();
    let alternative = activate(&mut core, "other");
    let mut reader = bundle("reader", 1);
    reader.dependencies.push(Dependency::new(
        "files",
        save,
        Requirement::Optional,
        Phase::OnDemand,
    ));
    import(&mut core, &reader).unwrap();
    let caller = activate(&mut core, "reader");
    assert!(core.resolve_dependency(&caller, Save, 1).is_err());
    reader.version += 1;
    reader.dependencies[0].alternatives.push("other".into());
    import(&mut core, &reader).unwrap();
    let next = activate(&mut core, "reader");
    assert!(core.resolve_dependency(&caller, Save, 1).is_err());
    assert_eq!(
        core.resolve_dependency(&next, Save, 1).unwrap(),
        alternative
    );
}

#[test]
fn failed_update_restores_last_confirmed_release_and_revocation_survives_restart() {
    let root = tempdir().unwrap();
    let mut core = Core::open(root.path()).unwrap();
    let mut provider = bundle("files", 1);
    provider.provides.push(Feature::new(Save, 1));
    import(&mut core, &provider).unwrap();
    let original = activate(&mut core, "files");
    let doc = core.data_dir(&original).unwrap().join("draft");
    fs::write(&doc, b"saved").unwrap();
    for version in [2, 3] {
        provider.version = version;
        import(&mut core, &provider).unwrap();
    }
    assert!(core.data_dir(&original).is_err());
    assert!(core
        .activate("files", |_| panic!("binding fault"))
        .unwrap_err()
        .contains("restored"));
    assert!(core.exchange().providers(Save, 1).is_empty());
    assert_eq!(core.manifest("files").unwrap().version, 1);
    let restored = activate(&mut core, "files");
    assert_eq!(restored.installation(), original.installation());
    assert_eq!(fs::read(&doc).unwrap(), b"saved");
    core.revoke_package("files", DataPolicy::Retain).unwrap();
    assert!(!restored.is_live());
    assert!(core.exchange().providers(Save, 1).is_empty());
    drop(core);
    let mut core = Core::open(root.path()).unwrap();
    assert!(import(&mut core, &provider).is_err());
    provider.version = 4;
    import(&mut core, &provider).unwrap();
    let fixed = activate(&mut core, "files");
    assert_ne!(fixed.installation(), original.installation());
    assert_eq!(
        fs::read(core.data_dir(&fixed).unwrap().join("draft")).unwrap(),
        b"saved"
    );
    core.uninstall("files", DataPolicy::Delete).unwrap();
    assert!(!doc.exists());
}

#[test]
fn process_exit_during_bind_recovers_previous_selection() {
    const CHILD: &str = "CAVETTO_TEST_EXIT_DURING_BIND";
    if let Some(path) = std::env::var_os(CHILD) {
        let mut core = Core::open(std::path::Path::new(&path)).unwrap();
        core.activate("reader", |release| {
            assert_eq!(release.version, 2);
            std::process::exit(73)
        })
        .unwrap();
        unreachable!();
    }
    let root = tempdir().unwrap();
    let mut core = Core::open(root.path()).unwrap();
    import(&mut core, &bundle("reader", 1)).unwrap();
    activate(&mut core, "reader");
    import(&mut core, &bundle("reader", 2)).unwrap();
    drop(core);
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "process_exit_during_bind_recovers_previous_selection",
        ])
        .env(CHILD, root.path())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(73));
    let mut core = Core::open(root.path()).unwrap();
    assert_eq!(activate(&mut core, "reader").version(), 1);
    import(&mut core, &bundle("reader", 2)).unwrap();
    assert_eq!(activate(&mut core, "reader").version(), 2);
    drop(core);
    let mut core = Core::open(root.path()).unwrap();
    assert_eq!(activate(&mut core, "reader").version(), 2);
}

#[test]
fn blocked_owner_has_a_bounded_queue_independent_progress_and_stale_reply_rejection() {
    let root = tempdir().unwrap();
    let mut core = Core::open(root.path()).unwrap();
    let mut reader = bundle("reader", 1);
    reader.capabilities.push("storage.app".into());
    import(&mut core, &reader).unwrap();
    import(&mut core, &bundle("board", 1)).unwrap();
    let a = activate(&mut core, "reader");
    let b = activate(&mut core, "board");
    let (entered, started) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let (checked, retired) = mpsc::channel();
    let pending = core
        .dispatch(&a, move |ctx| {
            entered.send(std::thread::current().id()).unwrap();
            gate.recv_timeout(WAIT).unwrap();
            checked
                .send(
                    ctx.invoke("storage.app", "set", &json!({"key":"x","value":"stale"}))
                        .is_err(),
                )
                .unwrap();
            Ok(42)
        })
        .unwrap();
    let reader_thread = started.recv_timeout(WAIT).unwrap();
    assert!(pending.try_take().unwrap().is_none());
    let mut queued = Vec::new();
    for _ in 0..QUEUE_LIMIT {
        queued.push(core.dispatch(&a, |_| Ok(1)).unwrap());
    }
    assert!(core.dispatch(&a, |_| Ok(2)).is_err());
    // Exercise the worker unwind boundary without spending the peer's deadline
    // symbolizing the test harness backtrace on Windows.
    let crash = core
        .dispatch::<()>(&b, |_| std::panic::resume_unwind(Box::new("worker fault")))
        .unwrap();
    assert!(crash.wait(WAIT).unwrap_err().contains("panicked"));
    let board_thread = core
        .dispatch(&b, |ctx| {
            assert!(ctx
                .invoke("storage.app", "get", &json!({"key":"x"}))
                .is_err());
            Ok(std::thread::current().id())
        })
        .unwrap()
        .wait(WAIT)
        .unwrap();
    assert_ne!(reader_thread, board_thread);
    let fresh = core.reload(&a, |_| Ok(())).unwrap();
    assert!(core.dispatch(&a, |_| Ok(())).is_err());
    for stale in queued {
        assert!(stale.wait(WAIT).is_err());
    }
    release.send(()).unwrap();
    assert!(retired.recv_timeout(WAIT).unwrap());
    assert!(pending.wait(WAIT).is_err());
    let result = core
        .dispatch(&fresh, |ctx| {
            ctx.invoke("storage.app", "get", &json!({"key":"x"}))
        })
        .unwrap()
        .wait(WAIT)
        .unwrap();
    assert!(result["value"].is_null());
}

#[test]
fn detached_ed25519_signature_must_match_both_publisher_and_whole_envelope() {
    use cavetto_core::package::Source;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    let root = tempdir().unwrap();
    let mut core = Core::open(root.path()).unwrap();
    let signer = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
    let wrong = Ed25519KeyPair::from_seed_unchecked(&[9; 32]).unwrap();
    let bytes = bundle("reader", 1).pack(b"reader").unwrap();
    let signature = signer.sign(&bytes);
    let source = |publisher, public_key| Source::Ed25519 {
        publisher,
        public_key,
        signature: signature.as_ref(),
    };
    assert!(core
        .import_from(&bytes, source("other", signer.public_key().as_ref()))
        .is_err());
    assert!(core
        .import_from(&bytes, source("trusted", wrong.public_key().as_ref()))
        .is_err());
    let tampered = bundle("reader", 1).pack(b"changed").unwrap();
    assert!(core
        .import_from(&tampered, source("trusted", signer.public_key().as_ref()))
        .is_err());
    assert!(core.manifest("reader").is_err());
    core.import_from(&bytes, source("trusted", signer.public_key().as_ref()))
        .unwrap();
    activate(&mut core, "reader");
}

#[test]
fn schema_migration_is_staged_and_failed_activation_recovers_exact_old_files() {
    use cavetto_core::{migration::BusinessFiles, package::Source};
    use std::path::Path;
    let root = tempdir().unwrap();
    let mut core = Core::open(root.path()).unwrap();
    import(&mut core, &bundle("reader", 1)).unwrap();
    let reader = activate(&mut core, "reader");
    let original = core.data_dir(&reader).unwrap().join("library");
    fs::create_dir(&original).unwrap();
    fs::write(original.join("state"), b"before").unwrap();
    let new = Manifest::new("reader", "trusted", 2, 2)
        .pack(b"reader")
        .unwrap();
    let sha = pin(&new);
    let transform = |mut files: BusinessFiles| {
        assert_eq!(files.remove(Path::new("library/state")).unwrap(), b"before");
        files.insert("library/v2".into(), b"after".to_vec());
        Ok(files)
    };
    assert!(core
        .migrate_package(&new, Source::Sha256(&sha), transform)
        .is_err());
    core.close("reader");
    assert!(core.import_package(&new, &sha).is_err());
    assert!(core
        .migrate_package(&new, Source::Sha256(&sha), |_| Err(
            "migration failed".into()
        ))
        .is_err());
    assert!(core
        .migrate_package(&new, Source::Sha256(&sha), |mut files| {
            files.insert("../escape".into(), vec![]);
            Ok(files)
        })
        .is_err());
    core.migrate_package(&new, Source::Sha256(&sha), transform)
        .unwrap();
    assert!(core
        .activate("reader", |_| Err("startup failure".into()))
        .is_err());
    let restored = activate(&mut core, "reader");
    assert_eq!(restored.version(), 1);
    assert_eq!(
        fs::read(core.data_dir(&restored).unwrap().join("library/state")).unwrap(),
        b"before"
    );
    core.close("reader");
    core.migrate_package(&new, Source::Sha256(&sha), transform)
        .unwrap();
    let upgraded = activate(&mut core, "reader");
    assert_eq!(upgraded.version(), 2);
    assert!(core.rollback("reader").is_err());
    assert!(upgraded.is_live());
    drop(core);
    let mut core = Core::open(root.path()).unwrap();
    let reopened = activate(&mut core, "reader");
    let data = core.data_dir(&reopened).unwrap();
    assert_eq!(fs::read(data.join("library/v2")).unwrap(), b"after");
    assert!(!data.join("library/state").exists());
    core.uninstall("reader", DataPolicy::Delete).unwrap();
    assert!(!data.exists());
    assert!(!original.exists());
}

#[test]
fn each_stream_range_revalidates_lease_and_owner_and_preserves_a_snapshot() {
    use cavetto_core::exchange::{StreamSource, MAX_CHUNK_BYTES};
    let root = tempdir().unwrap();
    let mut core = Core::open(root.path()).unwrap();
    let mut board = bundle("board", 1);
    board.provides.push(Feature::new(Collect, 1));
    import(&mut core, &board).unwrap();
    import(&mut core, &bundle("reader", 1)).unwrap();
    let owner = activate(&mut core, "reader");
    let reader = activate(&mut core, "board");
    let file = root.path().join("large");
    let mut payload = vec![b'a'; 3 * 1024 * 1024];
    payload.extend_from_slice(b"end");
    fs::write(&file, &payload).unwrap();
    let path = file.clone();
    let spool = core
        .dispatch(&owner, move |_| {
            StreamSource::capture(fs::File::open(path).map_err(|e| e.to_string())?)
        })
        .unwrap()
        .wait(WAIT)
        .unwrap();
    fs::write(&file, b"changed").unwrap();
    let exchange = core.exchange();
    let resource = exchange.publish_stream(&owner, "large", spool).unwrap();
    exchange.grant(&owner, &reader, Collect, 1).unwrap();
    let lease = exchange.collect(&owner, &reader, &resource, WAIT).unwrap();
    assert!(exchange.read(&reader, &lease).is_err());
    assert!(exchange
        .read_chunk(&reader, &lease, 0, MAX_CHUNK_BYTES + 1)
        .is_err());
    assert!(exchange.read_chunk(&owner, &lease, 0, 10).is_err());
    let mut read = Vec::new();
    loop {
        let bytes = exchange
            .read_chunk(&reader, &lease, read.len(), MAX_CHUNK_BYTES)
            .unwrap();
        if bytes.is_empty() {
            break;
        }
        read.extend(bytes);
    }
    assert_eq!(read, payload);
    exchange.revoke(&owner, &reader, Collect, 1);
    assert!(exchange.read_chunk(&reader, &lease, 0, 10).is_err());
    exchange.unpublish(&owner, &resource).unwrap();
    assert!(StreamSource::capture(std::io::repeat(0)).is_err());
}

#[test]
fn owned_export_needs_live_grant_and_provider_picker_approval() {
    let root = tempdir().unwrap();
    let out = tempdir().unwrap();
    let mut core = Core::open(root.path()).unwrap();
    let mut files = bundle("files", 1);
    files.provides.push(Feature::new(Save, 1));
    files.capabilities.push("file.picker".into());
    let mut board = bundle("board", 1);
    board.dependencies.push(Dependency::new(
        "files",
        Feature::new(Save, 1),
        Requirement::Optional,
        Phase::OnDemand,
    ));
    import(&mut core, &files).unwrap();
    import(&mut core, &board).unwrap();
    let board = activate(&mut core, "board");
    let files = activate(&mut core, "files");
    let save = |core: &mut Core, name: &str| {
        core.save_owned(&board, &files, out.path(), name, b"item".to_vec())
    };
    assert!(save(&mut core, "before").is_err());
    core.exchange().grant(&board, &files, Save, 1).unwrap();
    assert!(save(&mut core, "../escape").is_err());
    let id = save(&mut core, "export").unwrap();
    let status = core
        .tasks()
        .watch(&board, &id)
        .unwrap()
        .wait(WAIT)
        .unwrap()
        .status;
    assert!(matches!(status, cavetto_core::tasks::Status::Succeeded(_)));
    assert_eq!(fs::read(out.path().join("export")).unwrap(), b"item");
    core.exchange().revoke(&board, &files, Save, 1);
    assert!(save(&mut core, "revoked").is_err());
    core.exchange().grant(&board, &files, Save, 1).unwrap();
    core.gateway(&files)
        .unwrap()
        .set_os_denied(files.generation(), "file.picker", true)
        .unwrap();
    assert!(save(&mut core, "denied").is_err());
    assert_eq!(fs::read_dir(out.path()).unwrap().count(), 1);
}

#[test]
fn damaged_selection_and_journal_do_not_erase_migrated_data_or_block_healthy_apps() {
    use cavetto_core::package::Source;
    let root = tempdir().unwrap();
    let mut core = Core::open(root.path()).unwrap();
    import(&mut core, &bundle("reader", 1)).unwrap();
    import(&mut core, &bundle("board", 1)).unwrap();
    let board = activate(&mut core, "board");
    let board_data = core.data_dir(&board).unwrap().join("items");
    fs::write(&board_data, b"board state").unwrap();
    let update = Manifest::new("reader", "trusted", 2, 2);
    let bytes = update.pack(b"reader").unwrap();
    core.migrate_package(&bytes, Source::Sha256(&pin(&bytes)), Ok)
        .unwrap();
    let reader = activate(&mut core, "reader");
    let latest = core.data_dir(&reader).unwrap().join("library");
    fs::write(&latest, b"new state").unwrap();
    drop(core);

    let path = root
        .path()
        .join("installs")
        .join(pin(b"reader"))
        .join("record.json");
    let journal = root.path().join("tasks/broken.json");
    fs::write(&journal, b"{").unwrap();
    let intact = fs::read(&path).unwrap();
    for field in ["business", "previous_business", "data"] {
        let mut record: serde_json::Value = serde_json::from_slice(&intact).unwrap();
        if field == "data" {
            record[field] = json!("Deleted");
            record["installation"] = json!(null);
            record["active"] = json!(null);
            record["previous"] = json!(null);
        } else {
            // A legacy record without the checksum must still be complete.
            let fields = record.as_object_mut().unwrap();
            fields.remove("format");
            fields.remove("checksum");
            fields.remove(field);
        }
        let corrupt = serde_json::to_vec(&record).unwrap();
        fs::write(&path, &corrupt).unwrap();
        let mut core = Core::open(root.path()).unwrap();
        assert_eq!(core.recovery_issues().len(), 2);
        let reopened = activate(&mut core, "board");
        assert_eq!(reopened.installation(), board.installation());
        assert_eq!(fs::read(&board_data).unwrap(), b"board state");
        assert!(import(&mut core, &update).is_err());
        assert!(core.activate("reader", |_| Ok(())).is_err());
        assert_eq!(fs::read(&journal).unwrap(), b"{");
        assert_eq!(fs::read(&path).unwrap(), corrupt);
        assert_eq!(fs::read(&latest).unwrap(), b"new state");
    }
    fs::write(&path, intact).unwrap();
    fs::remove_file(journal).unwrap();
    let mut core = Core::open(root.path()).unwrap();
    assert!(core.recovery_issues().is_empty());
    let reopened = activate(&mut core, "reader");
    assert_eq!(core.data_dir(&reopened).unwrap(), latest.parent().unwrap());
}

fn save_candidates(core: &mut Core) -> (Subject, Subject, Subject) {
    let feature = Feature::new(Save, 1);
    let mut board = bundle("board", 1);
    board.provides.push(Feature::new(Collect, 1));
    let mut dep = Dependency::new("files-a", feature, Requirement::Optional, Phase::OnDemand);
    dep.alternatives.push("files-b".into());
    board.dependencies.push(dep);
    import(core, &board).unwrap();
    for id in ["files-a", "files-b"] {
        let mut files = bundle(id, 1);
        files.provides.push(feature);
        files.capabilities.push("file.picker".into());
        import(core, &files).unwrap();
    }
    (
        activate(core, "board"),
        activate(core, "files-a"),
        activate(core, "files-b"),
    )
}

#[test]
fn selected_save_keeps_default_order_and_requires_owner_confirmation() {
    let root = tempdir().unwrap();
    let out = tempdir().unwrap();
    let mut core = Core::open(root.path()).unwrap();
    let (board, a, b) = save_candidates(&mut core);
    assert_eq!(core.resolve_dependency(&board, Save, 1).unwrap(), a);
    let name = "article.txt";
    let authorize = |core: &Core, target: &Subject| {
        core.authorize_selected_save(&board, target, out.path(), name)
    };
    assert_eq!(
        core.resolve_selected_dependency(&board, Save, 1, &b)
            .unwrap(),
        b
    );
    core.exchange().grant(&board, &a, Save, 1).unwrap();
    assert!(authorize(&core, &b).is_err());
    core.exchange().grant(&board, &b, Save, 1).unwrap();
    assert!(core.authorize_save(&board, &b, out.path(), name).is_err());

    let mut reader = bundle("reader", 1);
    reader.dependencies.push(Dependency::new(
        "board",
        Feature::new(Collect, 1),
        Requirement::Optional,
        Phase::OnDemand,
    ));
    import(&mut core, &reader).unwrap();
    let owner = activate(&mut core, "reader");
    assert_eq!(
        core.resolve_selected_dependency(&owner, Collect, 1, &board)
            .unwrap(),
        board
    );
    let exchange = core.exchange();
    exchange.grant(&owner, &board, Collect, 1).unwrap();
    let article = exchange
        .publish(&owner, "item", b"original".to_vec())
        .unwrap();
    let lease = exchange.collect(&owner, &board, &article, WAIT).unwrap();
    assert!(exchange.delegate_save(&board, &lease, &b).is_err());
    assert!(exchange.request_save(&board, &b, &lease).is_err());
    exchange.delegate_save(&owner, &lease, &b).unwrap();
    assert!(exchange.request_save(&board, &a, &lease).is_err());
    let wrong_target = exchange.request_save(&board, &b, &lease).unwrap();
    assert!(exchange.accept_save(&a, wrong_target).is_err());
    let request = exchange.request_save(&board, &b, &lease).unwrap();
    let directory = authorize(&core, &b).unwrap();
    let bytes = core.exchange().accept_save(&b, request).unwrap();
    let id = core
        .tasks()
        .save(&board, &b, &directory, name, bytes)
        .unwrap();
    assert!(core.tasks().snapshot(&a, &id).is_err());
    let status = core
        .tasks()
        .watch(&b, &id)
        .unwrap()
        .wait(WAIT)
        .unwrap()
        .status;
    assert!(matches!(status, cavetto_core::tasks::Status::Succeeded(_)));
    assert_eq!(fs::read(out.path().join(name)).unwrap(), b"original");

    let pending = core.exchange().request_save(&board, &b, &lease).unwrap();
    core.exchange().revoke(&board, &b, Save, 1);
    assert!(authorize(&core, &b).is_err());
    assert!(core.exchange().request_save(&board, &a, &lease).is_err());
    core.exchange().grant(&board, &b, Save, 1).unwrap();
    assert!(core.exchange().accept_save(&b, pending).is_err());
    authorize(&core, &a).unwrap();
    let exchange = core.exchange();
    exchange.delegate_save(&owner, &lease, &a).unwrap();
    let fresh = exchange.request_save(&board, &a, &lease).unwrap();
    assert_eq!(exchange.accept_save(&a, fresh).unwrap(), b"original");
    assert_eq!(core.resolve_dependency(&board, Save, 1).unwrap(), a);
}

#[test]
fn selected_dependency_never_follows_another_provider_or_generation() {
    let root = tempdir().unwrap();
    let mut core = Core::open(root.path()).unwrap();
    let (board, a, b) = save_candidates(&mut core);
    let resolve = |core: &Core, target: &Subject| {
        core.resolve_selected_dependency(&board, Save, 1, target)
    };
    let mut other = bundle("other", 1);
    other.provides.push(Feature::new(Save, 1));
    other.capabilities.push("file.picker".into());
    import(&mut core, &other).unwrap();
    let other = activate(&mut core, "other");
    core.exchange().grant(&board, &other, Save, 1).unwrap();
    assert!(resolve(&core, &other).is_err());
    assert!(core
        .authorize_selected_save(&board, &other, root.path(), "other.txt")
        .is_err());
    assert!(core
        .resolve_selected_dependency(&board, Save, 2, &b)
        .is_err());

    let fresh = core.reload(&b, |_| Ok(())).unwrap();
    core.exchange().grant(&board, &fresh, Save, 1).unwrap();
    assert!(resolve(&core, &b).is_err());
    assert_eq!(resolve(&core, &fresh).unwrap(), fresh);
    core.exchange().retire(&fresh);
    assert!(resolve(&core, &fresh).is_err());
    let mut incompatible = bundle("files-b", 2);
    incompatible.provides.push(Feature::new(Save, 2));
    import(&mut core, &incompatible).unwrap();
    let v2 = activate(&mut core, "files-b");
    core.exchange().register(&v2, Save, 1).unwrap();
    assert!(resolve(&core, &v2).is_err());
    assert_eq!(resolve(&core, &a).unwrap(), a);
    core.reload(&board, |_| Ok(())).unwrap();
    assert!(resolve(&core, &a).is_err());
}

#[test]
fn selected_save_requires_picker_declaration_and_live_destination_approval() {
    let root = tempdir().unwrap();
    let out = tempdir().unwrap();
    let mut core = Core::open(root.path()).unwrap();
    let (board, _, b) = save_candidates(&mut core);
    core.exchange().grant(&board, &b, Save, 1).unwrap();
    assert!(core
        .authorize_selected_save(&board, &b, out.path(), "../escape")
        .is_err());
    core.gateway(&b)
        .unwrap()
        .set_os_denied(b.generation(), "file.picker", true)
        .unwrap();
    assert!(core
        .authorize_selected_save(&board, &b, out.path(), "denied")
        .is_err());

    let mut update = bundle("files-b", 2);
    update.provides.push(Feature::new(Save, 1));
    import(&mut core, &update).unwrap();
    let fresh = activate(&mut core, "files-b");
    core.exchange().grant(&board, &fresh, Save, 1).unwrap();
    assert_eq!(
        core.authorize_selected_save(&board, &fresh, out.path(), "missing")
            .unwrap_err(),
        "provider did not declare file.picker"
    );
    assert_eq!(fs::read_dir(out.path()).unwrap().count(), 0);
}
