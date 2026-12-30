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
}

struct Provider {
    reply: Reply,
    writes: Arc<AtomicUsize>,
    live: bool,
    gate: Option<(bool, Sender<()>, Receiver<()>)>,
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

    fn pause(&self, issued: bool) {
        if let Some((after_send, ready, proceed)) = &self.gate {
            if *after_send == issued {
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
        self.pause(false);
        Ok(())
    }

    fn create_only(
        &mut self,
        _content: &[u8],
        _cancel: &ExternalCancellation,
    ) -> Result<ExternalCreate, SaveError> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        self.pause(true);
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
            _ => UNKNOWN,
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
    for sent in [false, true] {
        let (ready, entered) = mpsc::channel();
        let (release, proceed) = mpsc::channel();
        let mut provider = Provider::new(Reply::Match);
        provider.gate = Some((sent, ready, proceed));
        let writes = provider.writes.clone();
        let id = tasks
            .save_external(&caller, &files, provider.request())
            .unwrap();
        entered.recv_timeout(WAIT).unwrap();
        assert!(tasks.cancel(&caller, &id).unwrap());
        release.send(()).unwrap();
        let result = tasks.watch(&files, &id).unwrap().wait(WAIT).unwrap();
        assert_eq!(
            result.status,
            if sent { UNKNOWN } else { Status::Cancelled }
        );
        assert_eq!(writes.load(Ordering::SeqCst), sent as usize);
    }
}
