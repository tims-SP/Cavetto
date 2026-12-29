//! The Core admission and storage worker run in one Host with isolated paths.
use cavetto_core::{
    exchange::{Exchange, Operation},
    execution::SourceGeneration,
    package::{Dependency, Feature, Manifest, Phase, Requirement},
    tasks::{AdmittedSave, SaveError, SaveJournal, Snapshot, Status, TaskCursor, TaskId, Tasks},
    Core, Subject,
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc,
    },
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(5);
const CONTENT: &[u8] = b"original payload";

fn authority(exchange: &Exchange) -> impl Fn(&Subject, &Subject) -> Option<[u8; 16]> + Copy + '_ {
    |caller, provider| {
        if exchange.has_grant(caller, provider, Operation::Save, 1) {
            exchange.save_epoch(caller, provider)
        } else {
            None
        }
    }
}

fn await_result(
    mut read: impl FnMut() -> Option<(Snapshot, TaskCursor)>,
) -> (Snapshot, TaskCursor) {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(result) = read() {
            return result;
        }
        assert!(
            Instant::now() < deadline,
            "original task has no terminal result"
        );
        std::thread::yield_now();
    }
}

struct CountPublication {
    started: SyncSender<()>,
    proceed: Receiver<()>,
    writes: Arc<AtomicUsize>,
}

impl SaveJournal for CountPublication {
    fn begin(&mut self, cancelled: &dyn Fn() -> bool) -> Result<bool, SaveError> {
        self.started.send(()).map_err(|_| SaveError::Io)?;
        self.proceed.recv_timeout(WAIT).map_err(|_| SaveError::Io)?;
        Ok(!cancelled())
    }

    fn finish(&mut self, status: &Status) -> Result<(), SaveError> {
        assert!(matches!(status, Status::Succeeded(_)));
        self.writes.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

#[test]
fn original_task_publishes_once_and_its_committed_receipt_is_not_redelivered() {
    let root = tempfile::tempdir().unwrap();
    let caller = SourceGeneration::prepare("caller", "caller", 1, None, root.path().join("a"), &[])
        .unwrap()
        .0;
    let provider =
        SourceGeneration::prepare("provider", "provider", 1, None, root.path().join("b"), &[])
            .unwrap()
            .0;
    let (caller, provider) = (caller.subject(), provider.subject());
    let mut exchange = Exchange::default();
    exchange.register(provider, Operation::Save, 1).unwrap();
    exchange
        .grant(caller, provider, Operation::Save, 1)
        .unwrap();
    let verify = authority(&exchange);
    let journal = root.path().join("tasks");
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    let destination = destination.canonicalize().unwrap();
    let input = |name, journal| AdmittedSave {
        directory: &destination,
        name,
        content: CONTENT.to_vec(),
        journal,
    };
    let mut tasks = Tasks::open(&journal).unwrap();
    let id = tasks.reserve_admission(caller, provider, &verify).unwrap();
    let cursor = tasks
        .admission_cursor(caller, &id, caller, provider, &verify)
        .unwrap();
    for absent in [&TaskId::new("missing"), &id] {
        assert!(tasks
            .save_admitted_with_journal(absent, caller, provider, &verify, input("early", None))
            .is_err());
    }
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 0);
    tasks
        .accept_admission(&id, caller, provider, CONTENT.len(), &verify)
        .unwrap();
    let writes = Arc::new(AtomicUsize::new(0));
    let (started, waiting) = mpsc::sync_channel(0);
    let (proceed, release) = mpsc::channel();
    tasks
        .save_admitted_with_journal(
            &id,
            caller,
            provider,
            &verify,
            input(
                "original.txt",
                Some(Box::new(CountPublication {
                    started,
                    proceed: release,
                    writes: writes.clone(),
                })),
            ),
        )
        .unwrap();
    waiting.recv_timeout(WAIT).unwrap();
    assert!(tasks
        .save_admitted_with_journal(&id, caller, provider, &verify, input("duplicate.txt", None))
        .is_err());
    assert_eq!(writes.load(Ordering::Relaxed), 0);
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 0);
    assert!(tasks
        .read_admission_result(caller, &id, &cursor, caller, provider, &verify)
        .unwrap()
        .is_none());
    proceed.send(()).unwrap();

    let (result, committed) = await_result(|| {
        tasks
            .read_admission_result(caller, &id, &cursor, caller, provider, &verify)
            .unwrap()
    });
    assert_eq!(result.id, id);
    let Status::Succeeded(ref outcome) = result.status else {
        panic!("original write did not succeed")
    };
    assert_eq!(outcome.name, "original.txt");
    assert_eq!(outcome.bytes, CONTENT.len() as u64);
    let file = destination.join(&outcome.name);
    let modified = fs::metadata(&file).unwrap().modified().unwrap();
    assert_eq!(fs::read(&file).unwrap(), CONTENT);
    assert_eq!(writes.load(Ordering::Relaxed), 1);
    assert!(tasks
        .save_admitted_with_journal(&id, caller, provider, &verify, input("after.txt", None))
        .is_err());
    let record = journal.join(format!("{}.json", id.as_str()));
    let stored = fs::read(&record).unwrap();
    drop(tasks);

    let mut tasks = Tasks::open(&journal).unwrap();
    assert_eq!(
        tasks
            .read_admission_result(caller, &id, &cursor, caller, provider, &verify)
            .unwrap(),
        Some((result, committed.clone())),
    );
    assert!(tasks
        .read_admission_result(caller, &id, &committed, caller, provider, &verify)
        .unwrap()
        .is_none());
    assert!(tasks
        .save_admitted_with_journal(&id, caller, provider, &verify, input("reopen.txt", None))
        .is_err());
    assert_eq!(fs::read(&record).unwrap(), stored);
    assert_eq!(
        fs::read_dir(&journal)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
            .count(),
        1
    );
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
    assert_eq!(fs::read(&file).unwrap(), CONTENT);
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), modified);
    assert_eq!(writes.load(Ordering::Relaxed), 1);
}

#[test]
fn owned_entry_preserves_picker_and_rejects_a_revoked_admission_after_regrant() {
    let root = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    let mut core = Core::open(root.path()).unwrap();
    let mut provider = Manifest::new("provider", "trusted", 1, 1);
    provider.provides.push(Feature::new(Operation::Save, 1));
    provider.capabilities.push("file.picker".into());
    let mut caller = Manifest::new("caller", "trusted", 1, 1);
    caller.dependencies.push(Dependency::new(
        "provider",
        Feature::new(Operation::Save, 1),
        Requirement::Optional,
        Phase::OnDemand,
    ));
    for manifest in [provider, caller] {
        let bytes = manifest.pack(manifest.app.as_bytes()).unwrap();
        core.import_package(&bytes, &format!("{:x}", Sha256::digest(&bytes)))
            .unwrap();
    }
    let caller = core.activate("caller", |_| Ok(())).unwrap();
    let provider = core.activate("provider", |_| Ok(())).unwrap();
    core.exchange()
        .grant(&caller, &provider, Operation::Save, 1)
        .unwrap();
    let epoch = core.exchange().save_epoch(&caller, &provider);
    let verify = |from: &Subject, to: &Subject| {
        if *from == caller && *to == provider {
            epoch
        } else {
            None
        }
    };
    let id = core
        .tasks()
        .reserve_admission(&caller, &provider, &verify)
        .unwrap();
    let cursor = core
        .tasks()
        .admission_cursor(&caller, &id, &caller, &provider, &verify)
        .unwrap();
    core.tasks()
        .accept_admission(&id, &caller, &provider, CONTENT.len(), &verify)
        .unwrap();
    let old = core
        .tasks()
        .reserve_admission(&caller, &provider, &verify)
        .unwrap();
    core.tasks()
        .accept_admission(&old, &caller, &provider, CONTENT.len(), &verify)
        .unwrap();
    let write = |core: &mut Core, id: &TaskId, name| {
        core.save_owned_admitted(
            id,
            &caller,
            &provider,
            destination.path(),
            name,
            CONTENT.to_vec(),
        )
    };
    assert!(write(&mut core, &id, "../escape").is_err());
    write(&mut core, &id, "owned.txt").unwrap();
    let (snapshot, _) = await_result(|| {
        core.tasks()
            .read_admission_result(&caller, &id, &cursor, &caller, &provider, &verify)
            .unwrap()
    });
    assert_eq!(snapshot.id, id);
    assert!(matches!(snapshot.status, Status::Succeeded(_)));
    core.exchange()
        .revoke(&caller, &provider, Operation::Save, 1);
    core.exchange()
        .grant(&caller, &provider, Operation::Save, 1)
        .unwrap();
    assert_eq!(
        write(&mut core, &old, "revoked.txt").unwrap_err(),
        "task admission denied"
    );
    let current_epoch = core.exchange().save_epoch(&caller, &provider);
    let current = |from: &Subject, to: &Subject| {
        if *from == caller && *to == provider {
            current_epoch
        } else {
            None
        }
    };
    let denied = core
        .tasks()
        .reserve_admission(&caller, &provider, &current)
        .unwrap();
    core.tasks()
        .accept_admission(&denied, &caller, &provider, CONTENT.len(), &current)
        .unwrap();
    core.gateway(&provider)
        .unwrap()
        .set_os_denied(provider.generation(), "file.picker", true)
        .unwrap();
    assert!(write(&mut core, &denied, "denied.txt")
        .unwrap_err()
        .contains("file.picker"));
    assert_eq!(
        fs::read(destination.path().join("owned.txt")).unwrap(),
        CONTENT
    );
    assert_eq!(fs::read_dir(destination.path()).unwrap().count(), 1);
}
