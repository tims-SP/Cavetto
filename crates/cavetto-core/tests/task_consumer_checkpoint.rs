use cavetto_core::{
    app::{self, InstalledApp},
    execution::SourceGeneration,
    tasks::{
        admission::ReconnectChecks, AdmittedSave, ConsumerAuthority, Status, TaskConsumer,
        TaskDelivery, Tasks,
    },
    Core, Subject,
};
use cavetto_install::{sha256, SigningKey};
use ring::{rand::SystemRandom, signature::Ed25519KeyPair};
use serde_json::json;
use std::{
    cell::Cell,
    fs,
    path::Path,
    time::{Duration, Instant},
};
use uuid::Uuid;

const CONTENT: &[u8] = b"original";
const AUTHORITY: [u8; 16] = [31; 16];
const APPROVAL: [u8; 32] = [47; 32];

fn participant(root: &Path, name: &str) -> SourceGeneration {
    SourceGeneration::prepare(name, name, 1, None, root.join(name), &[])
        .unwrap()
        .0
}

fn terminal(mut read: impl FnMut() -> Option<TaskDelivery>) -> TaskDelivery {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(delivery) = read() {
            assert!(matches!(
                delivery.snapshot().unwrap().status,
                Status::Succeeded(_)
            ));
            return delivery;
        }
        assert!(Instant::now() < deadline, "expected terminal delivery");
        std::thread::yield_now();
    }
}

fn input(destination: &Path) -> AdmittedSave<'_> {
    AdmittedSave {
        directory: destination,
        name: "original",
        content: CONTENT.to_vec(),
        journal: None,
    }
}

#[test]
fn only_explicit_durable_acknowledgements_advance_the_exact_consumer_subscription() {
    let root = tempfile::tempdir().unwrap();
    let caller = participant(root.path(), "caller");
    let provider = participant(root.path(), "provider");
    let other = participant(root.path(), "other");
    let (caller, provider) = (caller.subject(), provider.subject());
    let current = Cell::new(Some(AUTHORITY));
    let verify = |c: &Subject, p: &Subject| {
        (c == caller && p == provider)
            .then(|| current.get())
            .flatten()
    };
    let consumer = |requester| TaskConsumer {
        requester,
        caller,
        provider,
        authority: ConsumerAuthority::Live(&verify),
    };
    let own = consumer(caller);
    let journal = root.path().join("tasks");
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    let mut tasks = Tasks::open(&journal).unwrap();
    let id = tasks.reserve_admission(caller, provider, &verify).unwrap();
    let wrong_task = tasks.reserve_admission(caller, provider, &verify).unwrap();
    let legacy = tasks
        .admission_cursor(caller, &id, caller, provider, &verify)
        .unwrap();
    let initial = tasks.prepare_consumer_initial(&own, &id).unwrap();
    let subscription = initial.subscription();
    let second = tasks.prepare_consumer_initial(&own, &id).unwrap();
    assert!(initial.snapshot().is_none());
    assert!(!journal.join("consumer-checkpoints").exists());
    assert!(tasks
        .prepare_consumer_initial(&consumer(other.subject()), &id)
        .is_err());
    assert!(tasks
        .commit_consumer_checkpoint(&own, &wrong_task, subscription, &initial)
        .is_err());
    assert!(tasks
        .commit_consumer_checkpoint(&own, &id, second.subscription(), &initial)
        .is_err());
    assert!(tasks
        .commit_consumer_checkpoint(&consumer(provider), &id, subscription, &initial)
        .is_err());

    let files = journal.join("consumer-checkpoints");
    fs::write(&files, b"unrelated blocking file").unwrap();
    assert!(tasks
        .commit_consumer_checkpoint(&own, &id, subscription, &initial)
        .is_err());
    assert_eq!(fs::read(&files).unwrap(), b"unrelated blocking file");
    fs::remove_file(&files).unwrap();
    tasks
        .commit_consumer_checkpoint(&own, &id, subscription, &initial)
        .unwrap();
    tasks
        .commit_consumer_checkpoint(&own, &id, second.subscription(), &second)
        .unwrap();

    assert!(tasks
        .read_consumer_result(&own, &id, subscription)
        .unwrap()
        .is_none());

    tasks
        .accept_admission(&id, caller, provider, CONTENT.len(), &verify)
        .unwrap();
    assert!(tasks
        .read_consumer_result(&own, &id, subscription)
        .unwrap()
        .is_none());
    tasks
        .save_admitted_with_journal(&id, caller, provider, &verify, input(&destination))
        .unwrap();
    let delivery = terminal(|| tasks.read_consumer_result(&own, &id, subscription).unwrap());
    let raw_snapshot = tasks
        .read_admission_result(caller, &id, &legacy, caller, provider, &verify)
        .unwrap()
        .unwrap()
        .0;
    assert_eq!(delivery.snapshot(), Some(&raw_snapshot));
    assert!(tasks
        .read_consumer_result(&own, &id, subscription)
        .unwrap()
        .is_some());
    assert!(tasks
        .read_consumer_result(&consumer(provider), &id, subscription)
        .is_err());
    assert!(tasks
        .commit_consumer_checkpoint(&own, &id, second.subscription(), &delivery)
        .is_err());

    let producer_path = journal.join(format!("{}.json", id.as_str()));
    let producer_before = fs::read(&producer_path).unwrap();
    let ack_path = files
        .join(id.as_str())
        .join(format!("{subscription}.terminal"));
    fs::create_dir(&ack_path).unwrap();
    assert!(tasks
        .commit_consumer_checkpoint(&own, &id, subscription, &delivery)
        .is_err());
    assert!(ack_path.is_dir());
    fs::remove_dir(&ack_path).unwrap();
    assert!(tasks
        .read_consumer_result(&own, &id, subscription)
        .unwrap()
        .is_some());

    tasks
        .commit_consumer_checkpoint(&own, &id, subscription, &delivery)
        .unwrap();
    let saved_ack = fs::read(&ack_path).unwrap();
    tasks
        .commit_consumer_checkpoint(&own, &id, subscription, &delivery)
        .unwrap();
    assert_eq!(fs::read(&ack_path).unwrap(), saved_ack);
    drop(tasks);
    let mut tasks = Tasks::open(&journal).unwrap();
    assert!(tasks
        .read_consumer_result(&own, &id, subscription)
        .unwrap()
        .is_none());
    assert!(tasks
        .read_consumer_result(&own, &id, second.subscription())
        .unwrap()
        .is_some());
    assert!(tasks
        .read_admission_result(caller, &id, &legacy, caller, provider, &verify)
        .unwrap()
        .is_some());

    let unconsumed = tasks
        .read_consumer_result(&own, &id, second.subscription())
        .unwrap()
        .unwrap();
    current.set(None);
    assert!(tasks
        .commit_consumer_checkpoint(&own, &id, second.subscription(), &unconsumed)
        .is_err());
    current.set(Some([32; 16]));
    assert!(tasks
        .commit_consumer_checkpoint(&own, &id, second.subscription(), &unconsumed)
        .is_err());
    assert!(tasks
        .save_admitted_with_journal(&id, caller, provider, &verify, input(&destination))
        .is_err());
    assert!(!files
        .join(id.as_str())
        .join(format!("{}.terminal", second.subscription()))
        .exists());
    assert_eq!(fs::read(&producer_path).unwrap(), producer_before);
    assert_eq!(fs::read(destination.join("original")).unwrap(), CONTENT);
}

#[test]
fn unguarded_legacy_marker_has_no_consumer_acknowledgement_provenance() {
    let root = tempfile::tempdir().unwrap();
    let caller = participant(root.path(), "caller");
    let provider = participant(root.path(), "provider");
    let (caller, provider) = (caller.subject(), provider.subject());
    let verify = |c: &Subject, p: &Subject| (c == caller && p == provider).then_some(AUTHORITY);
    let consumer = TaskConsumer {
        requester: caller,
        caller,
        provider,
        authority: ConsumerAuthority::Live(&verify),
    };
    let journal = root.path().join("control-journal");
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    let mut control = Tasks::open(&journal).unwrap();
    let id = control
        .reserve_admission(caller, provider, &verify)
        .unwrap();
    let cursor = control
        .admission_cursor(caller, &id, caller, provider, &verify)
        .unwrap();
    let initial = control.prepare_consumer_initial(&consumer, &id).unwrap();
    let subscription = initial.subscription();
    control
        .commit_consumer_checkpoint(&consumer, &id, subscription, &initial)
        .unwrap();
    control
        .accept_admission(&id, caller, provider, CONTENT.len(), &verify)
        .unwrap();
    control
        .save_admitted_with_journal(&id, caller, provider, &verify, input(&destination))
        .unwrap();
    let delivery = terminal(|| {
        control
            .read_consumer_result(&consumer, &id, subscription)
            .unwrap()
    });

    let task_record = format!("{}.json", id.as_str());
    let checkpoint_dir = Path::new("consumer-checkpoints").join(id.as_str());
    let initial_path = checkpoint_dir.join(format!("{subscription}.initial"));
    let marker_path = checkpoint_dir.join(format!("{subscription}.terminal"));
    let copy = root.path().join("residue-journal");
    fs::create_dir_all(copy.join(&checkpoint_dir)).unwrap();
    fs::copy(journal.join(&task_record), copy.join(&task_record)).unwrap();
    fs::copy(journal.join(&initial_path), copy.join(&initial_path)).unwrap();
    let mut residue = Tasks::open(&copy).unwrap();
    let unread = residue
        .read_consumer_result(&consumer, &id, subscription)
        .unwrap()
        .unwrap();
    assert_eq!(unread.snapshot(), delivery.snapshot());

    // Only the control has a successful acknowledgement call. Construct the
    // copied journal's pre-guard residue with the same bytes and no such call.
    control
        .commit_consumer_checkpoint(&consumer, &id, subscription, &delivery)
        .unwrap();
    fs::copy(journal.join(&marker_path), copy.join(&marker_path)).unwrap();
    let committed_marker = fs::read(journal.join(&marker_path)).unwrap();
    assert_eq!(fs::read(copy.join(&marker_path)).unwrap(), committed_marker);
    for root in [&journal, &copy] {
        assert!(!root
            .join(&marker_path)
            .with_extension("terminal-pending")
            .exists());
    }

    // Report the current interpretation without requiring future readers to
    // trust an unguarded marker, and never acknowledge the copied delivery.
    let readout = match residue.read_consumer_result(&consumer, &id, subscription) {
        Ok(None) => "no unread delivery",
        Ok(Some(result)) => {
            assert_eq!(result.snapshot(), delivery.snapshot());
            "original result still unread"
        }
        Err(_) => "read rejected",
    };
    println!("Legacy marker with no acknowledged delivery in the copied journal: {readout}");
    let (original, _) = residue
        .read_admission_result(caller, &id, &cursor, caller, provider, &verify)
        .unwrap()
        .unwrap();
    assert_eq!(Some(&original), delivery.snapshot());

    let copied_destination = root.path().join("residue-destination");
    fs::create_dir(&copied_destination).unwrap();
    let result_path = copied_destination.join("original");
    fs::copy(destination.join("original"), &result_path).unwrap();
    let result_mtime = fs::metadata(&result_path).unwrap().modified().unwrap();
    let producer_before = fs::read(copy.join(&task_record)).unwrap();
    assert!(residue
        .save_admitted_with_journal(
            &id,
            caller,
            provider,
            &verify,
            AdmittedSave {
                name: "replay",
                ..input(&copied_destination)
            },
        )
        .is_err());
    assert!(!copied_destination.join("replay").exists());
    assert_eq!(fs::read(&result_path).unwrap(), CONTENT);
    assert_eq!(
        fs::metadata(result_path).unwrap().modified().unwrap(),
        result_mtime
    );
    assert_eq!(fs::read(copy.join(&task_record)).unwrap(), producer_before);
    assert_eq!(fs::read(copy.join(&marker_path)).unwrap(), committed_marker);
    assert_eq!(
        fs::read(copy.join(&initial_path)).unwrap(),
        fs::read(journal.join(initial_path)).unwrap()
    );
}

fn import(core: &mut Core, id: &str, key: &[u8]) {
    let build = tempfile::tempdir().unwrap();
    let source = b"void 0;\n";
    let digest = sha256(source);
    let secret = build.path().join("key.pk8");
    let package = build.path().join("app.cavetto");
    fs::write(&secret, key).unwrap();
    fs::write(build.path().join("app.js"), source).unwrap();
    fs::write(
        build.path().join("app.js.manifest.json"),
        json!({
            "artifact_id": id, "name": id, "version": 1, "capabilities": [],
            "artifact_digest": digest, "code_revision": format!("rev-{}", &digest[..12]),
            "framework": "solid", "build_profile": "release", "artifact_format": "source_js",
            "sourcemap_file": null, "sourcemap_digest": null, "modules": []
        })
        .to_string(),
    )
    .unwrap();
    app::pack(build.path(), &secret, &package).unwrap();
    core.import_app(
        &app::read_package(&package).unwrap(),
        SigningKey::from_pkcs8(key).unwrap().public_key(),
    )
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

#[test]
fn a_verified_current_successor_can_acknowledge_a_fresh_delivery_but_not_the_old_one() {
    let root = tempfile::tempdir().unwrap();
    let mut core = Core::open_apps(root.path()).unwrap();
    let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    import(&mut core, "org.example.caller", key.as_ref());
    import(&mut core, "org.example.provider", key.as_ref());
    let (_caller_app, caller) = launch(&mut core, "org.example.caller");
    let (old_app, mut old) = launch(&mut core, "org.example.provider");
    let caller = caller.subject();
    let original = old.subject().clone();
    let verify = |c: &Subject, p: &Subject| (c == caller && p == &original).then_some(AUTHORITY);
    let approval = Cell::new(Some(APPROVAL));
    let verify_approval =
        |c: &Subject, _: &Subject| (c == caller).then(|| approval.get()).flatten();
    let consumer = TaskConsumer {
        requester: &original,
        caller,
        provider: &original,
        authority: ConsumerAuthority::Live(&verify),
    };
    let journal = root.path().join("tasks");
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    let mut tasks = Tasks::open(&journal).unwrap();
    let id = tasks.reserve_admission(caller, &original, &verify).unwrap();
    let initial = tasks.prepare_consumer_initial(&consumer, &id).unwrap();
    let subscription = initial.subscription();
    tasks
        .commit_consumer_checkpoint(&consumer, &id, subscription, &initial)
        .unwrap();
    tasks
        .accept_recoverable_admission(
            &id,
            caller,
            &original,
            CONTENT.len(),
            &verify,
            &verify_approval,
        )
        .unwrap();
    tasks
        .save_admitted_with_journal(&id, caller, &original, &verify, input(&destination))
        .unwrap();
    let stale = terminal(|| {
        tasks
            .read_consumer_result(&consumer, &id, subscription)
            .unwrap()
    });
    let producer_proof = journal.join(format!("{}.committed", id.as_str()));
    let proof = fs::read(&producer_proof).unwrap();
    let checkpoint = journal
        .join("consumer-checkpoints")
        .join(id.as_str())
        .join(format!("{subscription}.terminal"));
    assert!(!checkpoint.exists());

    old.retire();
    drop(old_app);
    let (_app, replacement) = launch(&mut core, "org.example.provider");
    let replacement = replacement.subject();
    let successor = |generation: &str, candidate: &Subject| {
        generation == original.generation() && !original.is_live() && candidate == replacement
    };
    let rebound = TaskConsumer {
        requester: replacement,
        caller,
        provider: replacement,
        authority: ConsumerAuthority::Rebound(ReconnectChecks {
            approval: &verify_approval,
            successor: &successor,
        }),
    };
    assert!(tasks
        .commit_consumer_checkpoint(&consumer, &id, subscription, &stale)
        .is_err());
    assert!(tasks
        .commit_consumer_checkpoint(&rebound, &id, subscription, &stale)
        .is_err());
    assert!(tasks
        .read_consumer_result(&rebound, &id, Uuid::new_v4())
        .is_err());
    fs::remove_file(&producer_proof).unwrap();
    assert!(tasks
        .read_consumer_result(&rebound, &id, subscription)
        .is_err());
    fs::write(&producer_proof, &proof).unwrap();
    let fresh = tasks
        .read_consumer_result(&rebound, &id, subscription)
        .unwrap()
        .unwrap();
    assert_eq!(fresh.snapshot(), stale.snapshot());
    approval.set(Some([48; 32]));
    assert!(tasks
        .commit_consumer_checkpoint(&rebound, &id, subscription, &fresh)
        .is_err());
    assert!(!checkpoint.exists());
    approval.set(Some(APPROVAL));
    tasks
        .commit_consumer_checkpoint(&rebound, &id, subscription, &fresh)
        .unwrap();
    assert_eq!(fs::read(&producer_proof).unwrap(), proof);
    assert_eq!(fs::read(destination.join("original")).unwrap(), CONTENT);
    drop(tasks);
    let tasks = Tasks::open(&journal).unwrap();
    assert!(tasks
        .read_consumer_result(&rebound, &id, subscription)
        .unwrap()
        .is_none());
}
