#![cfg(target_os = "linux")]

use cavetto_core::{
    exchange::{Exchange, Operation},
    execution::SourceGeneration,
    tasks::{AdmittedSave, ConsumerAuthority, SaveError, SaveJournal, Status, TaskConsumer, Tasks},
};
use std::{
    env, fs,
    os::unix::ffi::OsStrExt,
    path::Path,
    process::Command,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

const TARGET: &str = "CAVETTO_TEST_CHECKPOINT_FINAL_SYNC";
const TEST: &str = "failed_final_directory_sync_leaves_original_delivery_unread";
const CONTENT: &[u8] = b"one isolated publication";

struct Publications(Arc<AtomicUsize>);

impl SaveJournal for Publications {
    fn begin(&mut self, cancelled: &dyn Fn() -> bool) -> Result<bool, SaveError> {
        Ok(!cancelled())
    }

    fn finish(&mut self, status: &Status) -> Result<(), SaveError> {
        if matches!(status, Status::Succeeded(_)) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires Linux /proc, cc and a process-local LD_PRELOAD fixture"]
fn failed_final_directory_sync_leaves_original_delivery_unread() {
    if let Some(root) = env::var_os(TARGET) {
        check(Path::new(&root));
        return;
    }

    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().canonicalize().unwrap();
    let shim = root.join("fsync-fault.so");
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/checkpoint_final_sync.c");
    let compiler = Command::new("cc")
        .args([
            "-std=gnu11",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-shared",
            "-fPIC",
        ])
        .arg(source)
        .arg("-o")
        .arg(&shim)
        .arg("-ldl")
        .output()
        .unwrap();
    assert!(
        compiler.status.success(),
        "{}",
        String::from_utf8_lossy(&compiler.stderr)
    );

    // The child contains the filesystem fault. Both task reads use the
    // original live participants; reopening exercises the persisted journal.
    let run = Command::new(env::current_exe().unwrap())
        .args(["--ignored", "--exact", TEST, "--nocapture"])
        .env(TARGET, &root)
        .env("LD_PRELOAD", shim)
        .output()
        .unwrap();
    print!("{}", String::from_utf8_lossy(&run.stdout));
    eprint!("{}", String::from_utf8_lossy(&run.stderr));
    assert!(run.status.success(), "isolated checkpoint probe failed");
}

fn check(root: &Path) {
    let caller = SourceGeneration::prepare("caller", "caller", 1, None, root.join("caller"), &[])
        .unwrap()
        .0;
    let provider =
        SourceGeneration::prepare("provider", "provider", 1, None, root.join("provider"), &[])
            .unwrap()
            .0;
    let (caller, provider) = (caller.subject(), provider.subject());
    let mut exchange = Exchange::default();
    exchange.register(provider, Operation::Save, 1).unwrap();
    exchange
        .grant(caller, provider, Operation::Save, 1)
        .unwrap();
    let verify = |caller: &_, provider: &_| {
        exchange
            .has_grant(caller, provider, Operation::Save, 1)
            .then(|| exchange.save_epoch(caller, provider))
            .flatten()
    };
    let consumer = TaskConsumer {
        requester: caller,
        caller,
        provider,
        authority: ConsumerAuthority::Live(&verify),
    };

    let journal = root.join("tasks");
    let destination = root.join("destination");
    fs::create_dir(&journal).unwrap();
    fs::create_dir(&destination).unwrap();
    let mut tasks = Tasks::open(&journal).unwrap();
    let id = tasks.reserve_admission(caller, provider, &verify).unwrap();
    let cursor = tasks
        .admission_cursor(caller, &id, caller, provider, &verify)
        .unwrap();
    let initial = tasks.prepare_consumer_initial(&consumer, &id).unwrap();
    let subscription = initial.subscription();
    tasks
        .commit_consumer_checkpoint(&consumer, &id, subscription, &initial)
        .unwrap();
    let neighbor = tasks.prepare_consumer_initial(&consumer, &id).unwrap();
    let neighbor_subscription = neighbor.subscription();
    tasks
        .commit_consumer_checkpoint(&consumer, &id, neighbor_subscription, &neighbor)
        .unwrap();
    tasks
        .accept_admission(&id, caller, provider, CONTENT.len(), &verify)
        .unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    tasks
        .save_admitted_with_journal(
            &id,
            caller,
            provider,
            &verify,
            AdmittedSave {
                directory: &destination,
                name: "original",
                content: CONTENT.to_vec(),
                journal: Some(Box::new(Publications(Arc::clone(&count)))),
            },
        )
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let delivery = loop {
        if let Some(delivery) = tasks
            .read_consumer_result(&consumer, &id, subscription)
            .unwrap()
        {
            break delivery;
        }
        assert!(
            Instant::now() < deadline,
            "expected the original terminal result"
        );
        std::thread::yield_now();
    };
    let original = delivery.snapshot().unwrap();
    assert_eq!(original.id, id);
    assert!(matches!(original.status, Status::Succeeded(_)));
    let output = destination.join("original");
    let task_record = journal.join(format!("{}.json", id.as_str()));
    let paths = journal.join("consumer-checkpoints").join(id.as_str());
    let initial_marker = paths.join(format!("{subscription}.initial"));
    let terminal = paths.join(format!("{subscription}.terminal"));
    let neighbor_initial = paths.join(format!("{neighbor_subscription}.initial"));
    let protected_paths = [&initial_marker, &neighbor_initial, &task_record, &output];
    let protected = protected_paths.map(|path| {
        (
            fs::read(path).unwrap(),
            fs::metadata(path).unwrap().modified().unwrap(),
        )
    });

    assert!(!terminal.exists());
    fs::write(root.join("armed"), terminal.as_os_str().as_bytes()).unwrap();
    let failure = tasks.commit_consumer_checkpoint(&consumer, &id, subscription, &delivery);
    assert!(
        root.join("fault-hit").is_file(),
        "the last directory sync was not injected"
    );
    assert!(
        failure.is_err(),
        "the failed sync was reported as a successful acknowledgement"
    );
    fs::remove_file(root.join("armed")).unwrap();

    let current = tasks
        .read_consumer_result(&consumer, &id, subscription)
        .map(|next| next.and_then(|delivery| delivery.snapshot().cloned()));
    drop(tasks);
    let mut reopened = Tasks::open(&journal).unwrap();
    let after_reopen = reopened
        .read_consumer_result(&consumer, &id, subscription)
        .map(|next| next.and_then(|delivery| delivery.snapshot().cloned()));
    let (producer, _) = reopened
        .read_admission_result(caller, &id, &cursor, caller, provider, &verify)
        .unwrap()
        .unwrap();
    assert_eq!(&producer, original);
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
    assert_eq!(count.load(Ordering::Relaxed), 1);
    for (path, (bytes, modified)) in protected_paths.iter().zip(&protected) {
        assert_eq!(&fs::read(path).unwrap(), bytes);
        assert_eq!(&fs::metadata(path).unwrap().modified().unwrap(), modified);
    }

    // Record both observations before checking the invariant, so a failing
    // immediate read does not hide what the reopened journal returns.
    let visible = |result: &Result<Option<_>, String>| match result {
        Ok(None) => "empty",
        Ok(Some(_)) => "delivered",
        Err(_) => "rejected",
    };
    println!(
        "final fsync: {failure:?}; immediate = {}; reopened = {}; producer receipt unchanged; publications = 1",
        visible(&current),
        visible(&after_reopen)
    );
    assert_eq!(
        (current, after_reopen),
        (Ok(Some(original.clone())), Ok(Some(original.clone()))),
        "the final sync error must preserve the unread original result in both views"
    );
    let retry = reopened
        .read_consumer_result(&consumer, &id, subscription)
        .unwrap()
        .unwrap();
    assert_eq!(retry.snapshot(), Some(original));
    reopened
        .commit_consumer_checkpoint(&consumer, &id, subscription, &retry)
        .unwrap();
    assert!(reopened
        .read_consumer_result(&consumer, &id, subscription)
        .unwrap()
        .is_none());
    drop(reopened);
    let reopened = Tasks::open(&journal).unwrap();
    assert!(reopened
        .read_consumer_result(&consumer, &id, subscription)
        .unwrap()
        .is_none());
    let neighbor = reopened
        .read_consumer_result(&consumer, &id, neighbor_subscription)
        .unwrap()
        .unwrap();
    assert_eq!(neighbor.snapshot(), Some(original));
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
    assert_eq!(count.load(Ordering::Relaxed), 1);
    for (path, (bytes, modified)) in protected_paths.into_iter().zip(protected) {
        assert_eq!(fs::read(path).unwrap(), bytes);
        assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), modified);
    }
    println!(
        "explicit retry acknowledged after durable sync; neighbor still unread; publications = 1"
    );
}
