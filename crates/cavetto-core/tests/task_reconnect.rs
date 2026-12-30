//! Signed releases and a real create-only worker. The Host retirement and
//! durable approval checks are supplied locally; no process transport is used.
use cavetto_core::{
    app::{self, InstalledApp},
    exchange::{Exchange, Operation},
    execution::SourceGeneration,
    tasks::{admission::ReconnectChecks, AdmittedSave, Snapshot, Status, TaskCursor, Tasks},
    Core, Subject,
};
use cavetto_install::{sha256, SigningKey};
use ring::{rand::SystemRandom, signature::Ed25519KeyPair};
use serde_json::json;
use std::{
    cell::{Cell, RefCell},
    fs,
    time::{Duration, Instant},
};

const CONTENT: &[u8] = b"original file";
const APPROVAL: [u8; 32] = [42; 32];

fn import_release(core: &mut Core, id: &str, version: u64, key: &[u8]) {
    let build = tempfile::tempdir().unwrap();
    let secret = build.path().join("publisher.pk8");
    let package = build.path().join("app.cavetto");
    let source = b"void 0;\n";
    let digest = sha256(source);
    fs::write(&secret, key).unwrap();
    fs::write(build.path().join("app.js"), source).unwrap();
    fs::write(
        build.path().join("app.js.manifest.json"),
        json!({
            "artifact_id": id, "name": "Test App", "version": version,
            "capabilities": [], "artifact_digest": digest,
            "code_revision": format!("rev-{}", &digest[..12]),
            "framework": "solid", "build_profile": "release", "artifact_format": "source_js",
            "sourcemap_file": null, "sourcemap_digest": null,
            "modules": [{"module_id":"src/main.tsx", "digest":digest,
                         "hmr_accepted":false, "state_policy":"preserve"}]
        })
        .to_string(),
    )
    .unwrap();
    app::pack(build.path(), &secret, &package).unwrap();
    let public = SigningKey::from_pkcs8(key).unwrap();
    core.import_app(&fs::read(package).unwrap(), public.public_key())
        .unwrap();
}

fn launch(core: &mut Core, id: &str) -> (InstalledApp, SourceGeneration) {
    let app = core.begin_trusted_app(id).unwrap();
    let (generation, _) = SourceGeneration::prepare_installed(&app).unwrap();
    if app.needs_confirmation {
        core.confirm_app(&app).unwrap();
    }
    (app, generation)
}

fn await_result(
    mut read: impl FnMut() -> Option<(Snapshot, TaskCursor)>,
) -> (Snapshot, TaskCursor) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(result) = read() {
            return result;
        }
        assert!(Instant::now() < deadline, "expected a terminal receipt");
        std::thread::yield_now();
    }
}

#[test]
fn verified_signed_successor_reads_once_per_committed_cursor_and_never_executes() {
    let root = tempfile::tempdir().unwrap();
    let mut core = Core::open_apps(root.path()).unwrap();
    let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    import_release(&mut core, "test.caller", 1, key.as_ref());
    import_release(&mut core, "test.provider", 1, key.as_ref());
    let (_caller_app, caller) = launch(&mut core, "test.caller");
    let (provider_app, mut provider) = launch(&mut core, "test.provider");
    let caller = caller.subject();
    let original = provider.subject().clone();
    let exchange = RefCell::new(Exchange::default());
    let allow_current = |provider: &Subject| {
        let mut exchange = exchange.borrow_mut();
        exchange.register(provider, Operation::Save, 1).unwrap();
        exchange
            .grant(caller, provider, Operation::Save, 1)
            .unwrap();
    };
    allow_current(&original);
    let live = |caller: &Subject, provider: &Subject| {
        let exchange = exchange.borrow();
        exchange
            .has_grant(caller, provider, Operation::Save, 1)
            .then(|| exchange.save_epoch(caller, provider))
            .flatten()
    };
    let approval = Cell::new(Some(APPROVAL));
    let verify_approval =
        |caller: &Subject, provider: &Subject| live(caller, provider).and(approval.get());
    let successor =
        |before: &str, _: &Subject| before == original.generation() && !original.is_live();
    let checks = ReconnectChecks {
        approval: &verify_approval,
        successor: &successor,
    };
    let destination = tempfile::tempdir().unwrap();
    let journal = root.path().join("tasks");
    let mut tasks = Tasks::open(&journal).unwrap();
    let id = tasks.reserve_admission(caller, &original, &live).unwrap();
    let before = tasks
        .admission_cursor(&original, &id, caller, &original, &live)
        .unwrap();
    tasks
        .accept_recoverable_admission(
            &id,
            caller,
            &original,
            CONTENT.len(),
            &live,
            &verify_approval,
        )
        .unwrap();
    let input = |name| AdmittedSave {
        directory: destination.path(),
        name,
        content: CONTENT.to_vec(),
        journal: None,
    };
    tasks
        .save_admitted_with_journal(&id, caller, &original, &live, input("original.txt"))
        .unwrap();
    let (result, _) = await_result(|| {
        tasks
            .read_admission_result(&original, &id, &before, caller, &original, &live)
            .unwrap()
    });
    assert!(matches!(result.status, Status::Succeeded(_)));
    assert!(tasks
        .read_rebound_admission_result(&original, &id, &before, caller, &original, checks)
        .is_err());
    // A legacy receipt must remain bound to the original live generation.
    let legacy = tasks.reserve_admission(caller, &original, &live).unwrap();
    let legacy_cursor = tasks
        .admission_cursor(&original, &legacy, caller, &original, &live)
        .unwrap();
    tasks
        .accept_admission(&legacy, caller, &original, 0, &live)
        .unwrap();
    // This task was accepted under the same approval but never executed.
    let interrupted = tasks.reserve_admission(caller, &original, &live).unwrap();
    let interrupted_cursor = tasks
        .admission_cursor(&original, &interrupted, caller, &original, &live)
        .unwrap();
    tasks
        .accept_recoverable_admission(&interrupted, caller, &original, 0, &live, &verify_approval)
        .unwrap();
    let uncommitted = tasks.reserve_admission(caller, &original, &live).unwrap();
    let uncommitted_cursor = tasks
        .admission_cursor(&original, &uncommitted, caller, &original, &live)
        .unwrap();
    tasks
        .accept_recoverable_admission(
            &uncommitted,
            caller,
            &original,
            CONTENT.len(),
            &live,
            &verify_approval,
        )
        .unwrap();
    let record = journal.join(format!("{}.json", id.as_str()));
    let original_file = destination.path().join("original.txt");
    let receipt = fs::read(&record).unwrap();
    let receipt_mtime = fs::metadata(&record).unwrap().modified().unwrap();
    let output_mtime = fs::metadata(&original_file).unwrap().modified().unwrap();
    drop(tasks);

    // A prior task already published these same bytes at the named path.
    // Simulate a visible terminal journal replacement without this task's
    // commit proof. The original receipt and destination stay untouched.
    let uncommitted_path = journal.join(format!("{}.json", uncommitted.as_str()));
    let mut visible: serde_json::Value =
        serde_json::from_slice(&fs::read(&uncommitted_path).unwrap()).unwrap();
    let mut apparent_result = result.clone();
    apparent_result.id = uncommitted.clone();
    visible["snapshot"] = serde_json::to_value(apparent_result).unwrap();
    let visible = serde_json::to_vec(&visible).unwrap();
    fs::write(&uncommitted_path, &visible).unwrap();
    let uncommitted_mtime = fs::metadata(&uncommitted_path).unwrap().modified().unwrap();

    provider.retire();
    drop(provider_app);
    let (new_app, mut new_provider) = launch(&mut core, "test.provider");
    let replacement = new_provider.subject().clone();
    // The Host reattaches the same durable approval to the new live subject.
    allow_current(&replacement);
    assert_eq!(original.installation(), replacement.installation());
    assert_ne!(original.generation(), replacement.generation());
    let mut tasks = Tasks::open(&journal).unwrap();
    assert!(
        tasks
            .read_rebound_admission_result(
                &replacement,
                &uncommitted,
                &uncommitted_cursor,
                caller,
                &replacement,
                checks,
            )
            .is_err(),
        "matching old bytes must not certify this task or yield a committed cursor"
    );
    assert!(tasks
        .save_admitted_with_journal(
            &uncommitted,
            caller,
            &replacement,
            &live,
            input("unexpected.txt"),
        )
        .is_err());
    assert_eq!(fs::read(&uncommitted_path).unwrap(), visible);
    assert_eq!(
        fs::metadata(&uncommitted_path).unwrap().modified().unwrap(),
        uncommitted_mtime
    );
    assert_eq!(fs::read(&original_file).unwrap(), CONTENT);
    assert_eq!(
        fs::metadata(&original_file).unwrap().modified().unwrap(),
        output_mtime
    );
    assert!(
        tasks
            .read_rebound_admission_result(
                &replacement,
                &interrupted,
                &interrupted_cursor,
                caller,
                &replacement,
                checks,
            )
            .is_err(),
        "startup reconciliation must not certify a terminal receipt"
    );
    let no_fence = ReconnectChecks {
        approval: &verify_approval,
        successor: &|_, _| false,
    };
    assert!(tasks
        .read_rebound_admission_result(&replacement, &id, &before, caller, &replacement, no_fence)
        .is_err());
    assert!(tasks
        .read_rebound_admission_result(
            &replacement,
            &legacy,
            &legacy_cursor,
            caller,
            &replacement,
            checks
        )
        .is_err());
    assert!(tasks
        .read_admission_result(&original, &id, &before, caller, &original, &live)
        .is_err());
    let (recovered, committed) = tasks
        .read_rebound_admission_result(&replacement, &id, &before, caller, &replacement, checks)
        .unwrap()
        .unwrap();
    assert_eq!(recovered, result);
    assert!(tasks
        .read_rebound_admission_result(&replacement, &id, &committed, caller, &replacement, checks)
        .unwrap()
        .is_none());
    assert!(tasks
        .save_admitted_with_journal(&id, caller, &replacement, &live, input("duplicate.txt"))
        .is_err());
    let committed_record = journal.join(format!("{}.committed", id.as_str()));
    let proof = fs::read(&committed_record).unwrap();
    let mut damaged = proof.clone();
    damaged[0] ^= 1;
    fs::write(&committed_record, damaged).unwrap();
    assert!(tasks
        .read_rebound_admission_result(&replacement, &id, &before, caller, &replacement, checks)
        .is_err());
    fs::write(committed_record, proof).unwrap();
    exchange
        .borrow_mut()
        .revoke(caller, &replacement, Operation::Save, 1);
    approval.set(None);
    assert!(tasks
        .read_rebound_admission_result(&replacement, &id, &before, caller, &replacement, checks)
        .is_err());
    allow_current(&replacement);
    approval.set(Some([17; 32]));
    assert!(tasks
        .read_rebound_admission_result(&replacement, &id, &before, caller, &replacement, checks)
        .is_err());
    approval.set(Some(APPROVAL));
    // A delayed VM shutdown cannot extend the signed launch. The installation
    // lock may already belong to another process even while the VM survives.
    drop(new_app);
    assert!(tasks
        .read_rebound_admission_result(&replacement, &id, &before, caller, &replacement, checks)
        .is_err());
    assert!(!replacement.is_live());
    new_provider.retire();
    assert!(tasks
        .read_rebound_admission_result(&replacement, &id, &before, caller, &replacement, checks)
        .is_err());
    import_release(&mut core, "test.provider", 2, key.as_ref());
    let (_upgraded_app, upgraded) = launch(&mut core, "test.provider");
    let upgraded = upgraded.subject();
    assert_eq!(original.installation(), upgraded.installation());
    assert_ne!(original.version(), upgraded.version());
    allow_current(upgraded);
    let (unverified, _) = SourceGeneration::prepare(
        original.app(),
        original.installation(),
        original.version(),
        None,
        root.path().join("unsigned"),
        &[],
    )
    .unwrap();
    let unverified = unverified.subject();
    allow_current(unverified);
    assert!(tasks
        .read_rebound_admission_result(unverified, &id, &before, caller, unverified, checks,)
        .is_err());
    assert!(tasks
        .read_rebound_admission_result(upgraded, &id, &before, caller, upgraded, checks)
        .is_err());
    assert_eq!(fs::read(&record).unwrap(), receipt);
    assert_eq!(
        fs::metadata(&record).unwrap().modified().unwrap(),
        receipt_mtime
    );
    assert_eq!(fs::read(&original_file).unwrap(), CONTENT);
    assert_eq!(
        fs::metadata(&original_file).unwrap().modified().unwrap(),
        output_mtime
    );
    assert_eq!(fs::read_dir(destination.path()).unwrap().count(), 1);
}
