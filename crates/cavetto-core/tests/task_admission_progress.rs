use cavetto_core::{
    exchange::{Exchange, Operation},
    execution::SourceGeneration,
    tasks::{AdmittedSave, SaveError, SaveJournal, Status, TaskId, Tasks},
    Subject,
};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver, SyncSender},
    time::Duration,
};

const WAIT: Duration = Duration::from_secs(5);

fn participant(root: &Path, name: &str) -> SourceGeneration {
    SourceGeneration::prepare(name, name, 1, None, root.join(name), &[])
        .unwrap()
        .0
}

fn authority(exchange: &Exchange) -> impl Fn(&Subject, &Subject) -> Option<[u8; 16]> + Copy + '_ {
    |caller, provider| {
        exchange
            .has_grant(caller, provider, Operation::Save, 1)
            .then(|| exchange.save_epoch(caller, provider))
            .flatten()
    }
}

fn accept(tasks: &mut Tasks, exchange: &Exchange, caller: &Subject, provider: &Subject) -> TaskId {
    let verify = authority(exchange);
    let id = tasks.reserve_admission(caller, provider, &verify).unwrap();
    tasks
        .accept_admission(&id, caller, provider, 1, &verify)
        .unwrap();
    id
}

struct HoldBeforeWrite {
    entered: SyncSender<()>,
    release: Receiver<()>,
}

impl SaveJournal for HoldBeforeWrite {
    fn begin(&mut self, cancelled: &dyn Fn() -> bool) -> Result<bool, SaveError> {
        self.entered.send(()).map_err(|_| SaveError::Io)?;
        self.release.recv_timeout(WAIT).map_err(|_| SaveError::Io)?;
        Ok(!cancelled())
    }

    fn finish(&mut self, _: &Status) -> Result<(), SaveError> {
        Ok(())
    }
}

#[test]
fn admitted_progress_rechecks_original_authority_and_only_host_can_cancel_after_revoke() {
    let root = tempfile::tempdir().unwrap();
    let c = participant(root.path(), "caller");
    let p = participant(root.path(), "provider");
    let other = participant(root.path(), "other");
    let (caller, provider) = (c.subject(), p.subject());
    let mut exchange = Exchange::default();
    exchange.register(provider, Operation::Save, 1).unwrap();
    exchange
        .grant(caller, provider, Operation::Save, 1)
        .unwrap();
    let journal = root.path().join("tasks");
    let mut tasks = Tasks::open(&journal).unwrap();
    let id = accept(&mut tasks, &exchange, caller, provider);
    let verify = authority(&exchange);
    assert!(tasks.snapshot(caller, &id).is_err());
    assert!(tasks.watch(provider, &id).is_err());
    assert!(tasks.cancel(provider, &id).is_err());
    assert!(tasks
        .snapshot_admitted(other.subject(), &id, caller, provider, &verify)
        .is_err());
    assert!(tasks
        .watch_admitted(caller, &id, other.subject(), provider, &verify)
        .is_err());
    assert!(tasks
        .cancel_revoked_admission(&id, caller, provider, &verify)
        .is_err());
    let mut watch = tasks
        .watch_admitted(caller, &id, caller, provider, &verify)
        .unwrap();
    assert!(watch.try_next(other.subject(), &verify).is_err());
    let initial = watch.try_next(caller, &verify).unwrap().unwrap();
    assert_eq!(initial.id, id);
    assert_eq!(initial.status, Status::Accepted);
    assert!(watch.try_next(caller, &verify).unwrap().is_none());

    let destination = root.path().join("destination");
    std::fs::create_dir(&destination).unwrap();
    let destination = destination.canonicalize().unwrap();
    let (entered, hold) = mpsc::sync_channel(0);
    let (release, wait) = mpsc::channel();
    tasks
        .save_admitted_with_journal(
            &id,
            caller,
            provider,
            &verify,
            AdmittedSave {
                directory: &destination,
                name: "original",
                content: vec![1],
                journal: Some(Box::new(HoldBeforeWrite {
                    entered,
                    release: wait,
                })),
            },
        )
        .unwrap();
    hold.recv_timeout(WAIT).unwrap();
    assert_eq!(
        watch.try_next(caller, &verify).unwrap().unwrap().status,
        Status::Running
    );
    assert_eq!(
        tasks
            .snapshot_admitted(provider, &id, caller, provider, &verify)
            .unwrap()
            .unwrap()
            .status,
        Status::Running
    );

    exchange.revoke(caller, provider, Operation::Save, 1);
    let verify = authority(&exchange);
    assert!(watch.try_next(caller, &verify).is_err());
    assert!(tasks
        .cancel_admitted(provider, &id, caller, provider, &verify)
        .is_err());
    assert!(tasks
        .cancel_revoked_admission(&id, caller, other.subject(), &verify)
        .is_err());
    assert!(tasks
        .cancel_revoked_admission(&id, caller, provider, &verify)
        .unwrap());
    exchange
        .grant(caller, provider, Operation::Save, 1)
        .unwrap();
    let verify = authority(&exchange);
    assert!(watch.try_next(caller, &verify).is_err());
    assert!(tasks
        .snapshot_admitted(provider, &id, caller, provider, &verify)
        .is_err());
    assert!(tasks
        .cancel_admitted(caller, &id, caller, provider, &verify)
        .is_err());
    release.send(()).unwrap();
    drop(tasks);
    assert_eq!(std::fs::read_dir(&destination).unwrap().count(), 0);
}

#[test]
fn same_grant_cancel_before_start_is_terminal_on_the_original_id_after_reopen() {
    let root = tempfile::tempdir().unwrap();
    let c = participant(root.path(), "caller");
    let p = participant(root.path(), "provider");
    let (caller, provider) = (c.subject(), p.subject());
    let mut exchange = Exchange::default();
    exchange.register(provider, Operation::Save, 1).unwrap();
    exchange
        .grant(caller, provider, Operation::Save, 1)
        .unwrap();
    let verify = authority(&exchange);
    let journal = root.path().join("tasks");
    let mut tasks = Tasks::open(&journal).unwrap();
    let id = tasks.reserve_admission(caller, provider, &verify).unwrap();
    let cursor = tasks
        .admission_cursor(caller, &id, caller, provider, &verify)
        .unwrap();
    tasks
        .accept_admission(&id, caller, provider, 1, &verify)
        .unwrap();
    let mut watch = tasks
        .watch_admitted(provider, &id, caller, provider, &verify)
        .unwrap();
    assert!(tasks
        .cancel_admitted(provider, &id, caller, provider, &verify)
        .unwrap());
    assert!(!tasks
        .cancel_admitted(caller, &id, caller, provider, &verify)
        .unwrap());
    assert!(watch.try_next(provider, &verify).unwrap().is_none());
    assert!(tasks
        .snapshot_admitted(caller, &id, caller, provider, &verify)
        .unwrap()
        .is_none());
    drop(tasks);

    let mut tasks = Tasks::open(&journal).unwrap();
    let (terminal, committed) = tasks
        .read_admission_result(caller, &id, &cursor, caller, provider, &verify)
        .unwrap()
        .unwrap();
    assert_eq!(terminal.id, id);
    assert_eq!(terminal.status, Status::Cancelled);
    assert!(tasks
        .read_admission_result(caller, &id, &committed, caller, provider, &verify)
        .unwrap()
        .is_none());
    assert!(tasks
        .save_admitted_with_journal(
            &id,
            caller,
            provider,
            &verify,
            AdmittedSave {
                directory: root.path(),
                name: "late",
                content: vec![1],
                journal: None
            },
        )
        .is_err());
    assert!(!root.path().join("late").exists());
}
