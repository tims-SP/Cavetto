//! Exercises the public Core task watch in one process with reopened journals.
use cavetto_core::{
    execution::SourceGeneration,
    tasks::{SaveError, SaveJournal, Status, TaskCursor, Tasks, Watch},
    Subject,
};
use std::{
    fs,
    path::Path,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver},
        Arc,
    },
    time::Duration,
};

const WAIT: Duration = Duration::from_secs(5);

struct Publication {
    proceed: Receiver<()>,
    count: Arc<AtomicUsize>,
    fail_after_publication: bool,
}

impl SaveJournal for Publication {
    fn begin(&mut self, cancelled: &dyn Fn() -> bool) -> Result<bool, SaveError> {
        self.proceed.recv_timeout(WAIT).map_err(|_| SaveError::Io)?;
        Ok(!cancelled())
    }

    fn finish(&mut self, status: &Status) -> Result<(), SaveError> {
        assert!(matches!(status, Status::Succeeded(_)));
        self.count.fetch_add(1, Ordering::Relaxed);
        if self.fail_after_publication {
            Err(SaveError::Io)
        } else {
            Ok(())
        }
    }
}

fn participant(
    root: &Path,
    app: &str,
    installation: &str,
    previous: Option<&Subject>,
) -> SourceGeneration {
    SourceGeneration::prepare(app, installation, 1, previous, root.join(installation), &[])
        .unwrap()
        .0
}

fn commit_cursor(path: &Path, watch: &Watch) -> TaskCursor {
    let cursor = watch.cursor().unwrap();
    let file = fs::File::create(path).unwrap();
    serde_json::to_writer(&file, &cursor).unwrap();
    file.sync_all().unwrap();
    cursor
}

fn load_cursor(path: &Path) -> TaskCursor {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn resume_original(fail_after_publication: bool) {
    let root = tempfile::tempdir().unwrap();
    let journal = root.path().join("tasks");
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    let destination = destination.canonicalize().unwrap();
    let cursor_file = root.path().join("checkpoint.json");
    let original_file = destination.join("original.txt");
    let count = Arc::new(AtomicUsize::new(0));
    let mut caller = participant(root.path(), "caller", "caller-install", None);
    let provider = participant(root.path(), "provider", "provider-install", None);
    let mut tasks = Tasks::open(&journal).unwrap();
    let (proceed, waiting) = mpsc::channel();
    let id = tasks
        .save_with_journal(
            caller.subject(),
            provider.subject(),
            &destination,
            "original.txt",
            b"original payload".to_vec(),
            Some(Box::new(Publication {
                proceed: waiting,
                count: count.clone(),
                fail_after_publication,
            })),
        )
        .unwrap();

    let mut observer = tasks.watch(caller.subject(), &id).unwrap();
    let initial = observer.recv_timeout(Duration::ZERO).unwrap();
    assert_eq!(initial.id, id);
    assert!(!initial.is_terminal());
    let accepted = commit_cursor(&cursor_file, &observer);
    assert_eq!(count.load(Ordering::Relaxed), 0);
    drop(observer);
    proceed.send(()).unwrap();
    let terminal = tasks
        .watch(provider.subject(), &id)
        .unwrap()
        .wait(WAIT)
        .unwrap();
    if fail_after_publication {
        assert_eq!(terminal.status, Status::Failed(SaveError::UnknownOutcome));
    } else {
        assert!(matches!(terminal.status, Status::Succeeded(_)));
    }
    drop(tasks);
    let record = journal.join(format!("{}.json", id.as_str()));
    let recorded = fs::read(&record).unwrap();
    let modified = fs::metadata(&original_file).unwrap().modified().unwrap();
    assert_eq!(count.load(Ordering::Relaxed), 1);

    let current = participant(
        root.path(),
        "caller",
        "caller-install",
        Some(caller.subject()),
    );
    assert_ne!(
        current.subject().generation(),
        caller.subject().generation()
    );
    caller.retire();
    let tasks = Tasks::open(&journal).unwrap();
    let checkpoint = load_cursor(&cursor_file);
    assert_eq!(checkpoint, accepted);
    assert!(tasks.resume(caller.subject(), &id, &checkpoint).is_err());
    assert!(tasks.resume(provider.subject(), &id, &checkpoint).is_err());
    let mut resumed = tasks.resume(current.subject(), &id, &checkpoint).unwrap();
    assert_eq!(resumed.recv_timeout(Duration::ZERO).unwrap(), terminal);
    assert!(resumed.take_initial().unwrap().is_none());
    let committed = commit_cursor(&cursor_file, &resumed);
    assert_ne!(committed, accepted);
    drop(resumed);
    drop(tasks);

    let mut tasks = Tasks::open(&journal).unwrap();
    let mut resumed = tasks
        .resume(current.subject(), &id, &load_cursor(&cursor_file))
        .unwrap();
    assert!(resumed.take_initial().unwrap().is_none());
    assert_eq!(resumed.latest().unwrap(), terminal);
    assert_eq!(
        resumed.recv_timeout(Duration::ZERO).unwrap_err(),
        "task stream closed"
    );
    assert_eq!(tasks.history(current.subject()).unwrap(), vec![terminal]);
    assert_eq!(count.load(Ordering::Relaxed), 1);
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
    assert_eq!(fs::read(&original_file).unwrap(), b"original payload");
    assert_eq!(
        fs::metadata(&original_file).unwrap().modified().unwrap(),
        modified
    );
    assert_eq!(fs::read(&record).unwrap(), recorded);

    if fail_after_publication {
        let (proceed, waiting) = mpsc::channel();
        proceed.send(()).unwrap();
        let fresh = tasks
            .save_with_journal(
                current.subject(),
                provider.subject(),
                &destination,
                "new.txt",
                b"new payload".to_vec(),
                Some(Box::new(Publication {
                    proceed: waiting,
                    count: count.clone(),
                    fail_after_publication: false,
                })),
            )
            .unwrap();
        assert_ne!(fresh, id);
        let result = tasks
            .watch(current.subject(), &fresh)
            .unwrap()
            .wait(WAIT)
            .unwrap();
        assert!(matches!(result.status, Status::Succeeded(_)));
        assert_eq!(count.load(Ordering::Relaxed), 2);
        assert_eq!(fs::read_dir(&destination).unwrap().count(), 2);
        assert_eq!(
            fs::read(destination.join("new.txt")).unwrap(),
            b"new payload"
        );
        assert_eq!(fs::read(&original_file).unwrap(), b"original payload");
        assert_eq!(
            fs::metadata(&original_file).unwrap().modified().unwrap(),
            modified
        );
        assert_eq!(fs::read(&record).unwrap(), recorded);
    }
}

#[test]
fn committed_terminal_cursor_does_not_redeliver_after_reopen() {
    resume_original(false);
}

#[test]
fn unknown_outcome_is_observed_without_replay_before_one_explicit_new_action() {
    resume_original(true);
}
