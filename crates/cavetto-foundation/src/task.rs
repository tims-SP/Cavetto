//! One active Files operation per Workspace. Observers receive the latest
//! snapshot and its revision together. Progress is coalesced, never queued.
use crate::storage::{self, Folder, Receipt};
use serde::Serialize;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
};

#[derive(Clone, Copy, Debug, Serialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Waiting,
    Preparing,
    Cancelling,
    Committing,
    Verifying,
    Finished,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub id: u64,
    pub revision: u64,
    pub phase: Phase,
    pub prepared_bytes: usize,
    pub total_bytes: usize,
}

pub struct Progress(Mutex<Snapshot>);

impl Progress {
    pub fn new(id: u64, total_bytes: usize) -> Self {
        Self(Mutex::new(Snapshot {
            id,
            revision: 1,
            phase: Phase::Waiting,
            prepared_bytes: 0,
            total_bytes,
        }))
    }

    pub fn snapshot(&self) -> Snapshot {
        *self.0.lock().unwrap()
    }

    pub fn request_cancel(&self, id: u64) -> bool {
        let mut state = self.0.lock().unwrap();
        if id != state.id || !matches!(state.phase, Phase::Waiting | Phase::Preparing) {
            return false;
        }
        state.phase = Phase::Cancelling;
        state.revision += 1;
        true
    }

    // Cancellation and the decision to publish the file have a single
    // ordering. No lock is held during filesystem I/O.
    pub fn advance(&self, phase: Phase, prepared: usize) -> bool {
        let mut state = self.0.lock().unwrap();
        if state.phase == Phase::Cancelling {
            return false;
        }
        debug_assert!(matches!(
            (state.phase, phase),
            (Phase::Waiting, Phase::Preparing)
                | (Phase::Preparing, Phase::Preparing | Phase::Committing)
                | (Phase::Committing, Phase::Verifying)
        ));
        debug_assert!(prepared >= state.prepared_bytes && prepared <= state.total_bytes);
        state.phase = phase;
        state.prepared_bytes = prepared;
        state.revision += 1;
        true
    }
}

pub struct SaveTask {
    pub progress: Arc<Progress>,
    thread: JoinHandle<Receipt>,
}

impl SaveTask {
    pub fn start(id: u64, root: PathBuf, folder: Folder, data: Vec<u8>) -> std::io::Result<Self> {
        let progress = Arc::new(Progress::new(id, data.len()));
        let worker = progress.clone();
        let thread = thread::Builder::new()
            .name("cavetto-file-save".into())
            .spawn(move || {
                storage::save_tracked(&root, folder, &data, &worker).unwrap_or_else(|e| {
                    Receipt::Failed {
                        reason: e.to_string(),
                    }
                })
            })?;
        Ok(Self { progress, thread })
    }

    pub fn is_finished(&self) -> bool {
        self.thread.is_finished()
    }

    pub fn join(self) -> (Snapshot, Receipt) {
        let result = self.thread.join().unwrap_or(Receipt::Unknown);
        let mut snapshot = self.progress.snapshot();
        snapshot.phase = Phase::Finished;
        snapshot.revision += 1;
        (snapshot, result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, File};

    #[test]
    fn cancel_and_commit_are_mutually_exclusive() {
        for _ in 0..64 {
            let progress = Progress::new(43, 17);
            assert!(progress.advance(Phase::Preparing, 17));
            assert!(!progress.request_cancel(42));
            thread::scope(|scope| {
                let request = scope.spawn(|| progress.request_cancel(43));
                let committed = progress.advance(Phase::Committing, 17);
                assert_ne!(request.join().unwrap(), committed);
                assert!(!progress.request_cancel(43));
                assert_eq!(progress.snapshot().revision, 3);
                if committed {
                    assert!(progress.advance(Phase::Verifying, 17));
                    assert!(!progress.request_cancel(43));
                }
            });
        }
    }

    #[test]
    fn cancelling_a_waiter_preserves_the_other_writers_journal() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let guard = File::create(root.join(".save.lock")).unwrap();
        guard.lock().unwrap();
        fs::write(root.join("last-save.json"), b"other writer").unwrap();
        let task =
            SaveTask::start(7, root.into(), Folder::Documents, b"cancel me".to_vec()).unwrap();
        assert!(task.progress.request_cancel(7));
        let (end, receipt) = task.join();
        assert!(matches!(receipt, Receipt::Cancelled));
        assert_eq!(end.phase, Phase::Finished);
        assert_eq!(end.prepared_bytes, 0);
        assert!(storage::files(root).unwrap().is_empty());
        assert_eq!(
            fs::read(root.join("last-save.json")).unwrap(),
            b"other writer"
        );
    }

    #[test]
    fn late_observer_sees_final_state_without_draining_progress() {
        let temp = tempfile::tempdir().unwrap();
        let data = vec![b'p'; 256 * 1024];
        let task = SaveTask::start(2, temp.path().into(), Folder::Documents, data.clone()).unwrap();
        let (end, receipt) = task.join();
        assert_eq!(end.phase, Phase::Finished);
        assert_eq!(end.prepared_bytes, data.len());
        assert!(end.revision > 5);
        let Receipt::Saved { file, .. } = receipt else {
            panic!()
        };
        assert_eq!(fs::read(temp.path().join(file)).unwrap(), data);
    }
}
