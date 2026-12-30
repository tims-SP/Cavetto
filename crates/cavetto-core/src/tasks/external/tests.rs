//! The provider never receives a local path or writes Core's task journal.
use super::*;
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

const WAIT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
enum Reply {
    Match,
    Short,
    Extra,
    Changed,
    Conflict,
    Ambiguous,
    Panic,
    Revoked,
    ReceiptFailure,
    RevokedDuringCommit,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Phase {
    Prepare,
    Create,
    Finish,
}

struct Provider {
    reply: Reply,
    writes: Arc<AtomicUsize>,
    live: bool,
    gate: Option<(Phase, Sender<()>, Receiver<()>)>,
}

impl Provider {
    fn new(reply: Reply) -> Self {
        Self {
            reply,
            writes: Arc::new(AtomicUsize::new(0)),
            live: true,
            gate: None,
        }
    }

    fn pause(&self, phase: Phase) {
        if let Some((when, ready, proceed)) = &self.gate {
            if *when == phase {
                ready.send(()).unwrap();
                proceed.recv_timeout(WAIT).unwrap();
            }
        }
    }

    fn request(self) -> ExternalSave {
        ExternalSave {
            content: vec![7_u8; CHUNK + 3],
            provider: Box::new(self),
        }
    }
}

impl ExternalSaveProvider for Provider {
    fn is_authorized(&self) -> bool {
        self.live
    }

    fn prepare(&mut self, cancel: &ExternalCancellation) -> Result<(), SaveError> {
        assert!(cancel.remaining() > Duration::ZERO);
        self.pause(Phase::Prepare);
        Ok(())
    }

    fn create_only(
        &mut self,
        _content: &[u8],
        _cancel: &ExternalCancellation,
    ) -> Result<ExternalCreate, SaveError> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        self.pause(Phase::Create);
        match self.reply {
            Reply::Conflict => Ok(ExternalCreate::Conflict),
            Reply::Ambiguous => Err(SaveError::Conflict),
            Reply::Panic => panic!("lost creation response"),
            _ => Ok(ExternalCreate::Created),
        }
    }

    fn read_back(&mut self, _cancel: &ExternalCancellation) -> Result<Box<dyn Read>, SaveError> {
        let mut bytes = vec![7_u8; CHUNK + 3];
        match self.reply {
            Reply::Short => bytes.truncate(CHUNK),
            Reply::Changed => bytes[CHUNK] = 9,
            Reply::Extra => bytes.push(0),
            Reply::Revoked => self.live = false,
            _ => {}
        }
        Ok(Box::new(Cursor::new(bytes)))
    }

    fn finish(&mut self, _status: &Status) -> Result<(), SaveError> {
        self.pause(Phase::Finish);
        if self.reply == Reply::RevokedDuringCommit {
            self.live = false;
        }
        if self.reply == Reply::ReceiptFailure {
            Err(SaveError::Io)
        } else {
            Ok(())
        }
    }
}

#[test]
fn only_an_exact_read_and_private_commit_certify_external_creation() {
    let caller = Subject::test("board");
    let files = Subject::test("files");
    for reply in [
        Reply::Match,
        Reply::Short,
        Reply::Extra,
        Reply::Changed,
        Reply::Conflict,
        Reply::Ambiguous,
        Reply::Panic,
        Reply::Revoked,
        Reply::ReceiptFailure,
        Reply::RevokedDuringCommit,
    ] {
        let root = tempfile::tempdir().unwrap();
        let mut tasks = Tasks::open(root.path()).unwrap();
        let provider = Provider::new(reply);
        let writes = provider.writes.clone();
        let id = tasks
            .save_external(&caller, &files, provider.request())
            .unwrap();
        let snapshot = tasks.watch(&files, &id).unwrap().wait(WAIT).unwrap();
        let expected = match reply {
            Reply::Match => Status::ExternalSucceeded(ExternalReceipt {
                bytes: (CHUNK + 3) as u64,
                sha256: format!("{:x}", Sha256::digest(vec![7_u8; CHUNK + 3])),
            }),
            Reply::Conflict => Status::Failed(SaveError::Conflict),
            _ => Status::Failed(SaveError::UnknownOutcome),
        };
        assert_eq!(snapshot.status, expected, "{reply:?}");
        drop(tasks);
        let mut tasks = Tasks::open(root.path()).unwrap();
        assert_eq!(tasks.snapshot(&caller, &id).unwrap(), snapshot);
        assert!(!tasks.has_local_save_history(&files).unwrap());
        assert!(tasks.local_save_snapshot(&files, &id).is_err());
        assert_eq!(writes.load(Ordering::SeqCst), 1);
        if reply == Reply::Match {
            let (local, job) = tasks.admit(&caller, &files, 1).unwrap();
            job.record.lock().unwrap().created = std::time::SystemTime::UNIX_EPOCH;
            job.complete(root.path(), Status::Failed(SaveError::Io));
            let legacy = serde_json::to_value(&*job.record.lock().unwrap()).unwrap();
            assert!(legacy.get("external").is_none());
            assert!(tasks.has_local_save_history(&files).unwrap());
            assert_eq!(tasks.retirement_candidate(true), Some(id));
            assert_eq!(tasks.retirement_candidate(false), Some(local));
        }
    }
}

#[test]
fn cancellation_is_definite_only_before_the_create_boundary() {
    let root = tempfile::tempdir().unwrap();
    let mut tasks = Tasks::open(root.path()).unwrap();
    let caller = Subject::test("board");
    let files = Subject::test("files");
    let mut denied = Provider::new(Reply::Match);
    denied.live = false;
    assert!(tasks
        .save_external(&caller, &files, denied.request())
        .is_err());
    assert!(tasks.history(&files).unwrap().is_empty());
    for phase in [Phase::Prepare, Phase::Create, Phase::Finish] {
        let (ready, entered) = mpsc::channel();
        let (release, proceed) = mpsc::channel();
        let mut provider = Provider::new(Reply::Match);
        provider.gate = Some((phase, ready, proceed));
        let writes = provider.writes.clone();
        let id = tasks
            .save_external(&caller, &files, provider.request())
            .unwrap();
        entered.recv_timeout(WAIT).unwrap();
        assert_eq!(tasks.cancel(&caller, &id).unwrap(), phase != Phase::Finish);
        release.send(()).unwrap();
        let result = tasks.watch(&files, &id).unwrap().wait(WAIT).unwrap();
        match phase {
            Phase::Prepare => assert_eq!(result.status, Status::Cancelled),
            Phase::Create => assert_eq!(result.status, Status::Failed(SaveError::UnknownOutcome)),
            Phase::Finish => assert!(matches!(result.status, Status::ExternalSucceeded(_))),
        }
        assert_eq!(
            writes.load(Ordering::SeqCst),
            usize::from(phase != Phase::Prepare)
        );
    }
}

#[test]
fn contradictory_destination_is_quarantined_instead_of_recovered_as_local() {
    let root = tempfile::tempdir().unwrap();
    let caller = Subject::test("board");
    let files = Subject::test("files");
    let mut tasks = Tasks::open(root.path()).unwrap();
    let id = tasks
        .save_external(&caller, &files, Provider::new(Reply::Match).request())
        .unwrap();
    let result = tasks.watch(&files, &id).unwrap().wait(WAIT).unwrap();
    assert!(matches!(result.status, Status::ExternalSucceeded(_)));
    drop(tasks);
    let path = root.path().join(format!("{}.json", id.as_str()));
    let mut row: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        row.as_object_mut().unwrap().remove("external"),
        Some(true.into())
    );
    let broken = serde_json::to_vec(&row).unwrap();
    std::fs::write(&path, &broken).unwrap();
    let tasks = Tasks::open(root.path()).unwrap();
    assert_eq!(tasks.recovery_issues().len(), 1);
    assert!(!tasks.has_local_save_history(&files).unwrap());
    assert!(tasks.local_save_snapshot(&files, &id).is_err());
    assert_eq!(std::fs::read(path).unwrap(), broken);
}
