//! Durable checkpoints for a task subscription owned by an authenticated consumer.
use super::{
    admission::{current_authority, ReconnectChecks, VerifyAuthority},
    sync_directory, Owner, Record, Snapshot, TaskId, Tasks, MAX_TASKS,
};
use crate::Subject;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use uuid::Uuid;

const DENIED: &str = "task consumer checkpoint denied";
const UNAVAILABLE: &str = "task consumer checkpoint unavailable: RESYNC_REQUIRED";
const MAX_CHECKPOINT_BYTES: u64 = 16_384;
const RECOVERY_REQUIRED: &str = "task consumer checkpoint publication requires recovery";

/// Trusted host evidence for the consumer's current task access.
#[derive(Clone, Copy)]
pub enum ConsumerAuthority<'a> {
    /// The existing live admission grant for the exact participants.
    Live(&'a VerifyAuthority<'a>),
    /// Existing checks for the established successor of an original participant.
    Rebound(ReconnectChecks<'a>),
}

/// Resolve these subjects and checks on the host. Serialize calls with grant
/// changes and retirement, as for the existing task admission methods.
pub struct TaskConsumer<'a> {
    pub requester: &'a Subject,
    pub caller: &'a Subject,
    pub provider: &'a Subject,
    pub authority: ConsumerAuthority<'a>,
}

/// One delivery from an authenticated subscription. Its opaque binding is
/// required when the live consumer explicitly acknowledges this delivery.
pub struct TaskDelivery {
    id: TaskId,
    subscription: Uuid,
    requester: Owner,
    original: Binding,
    snapshot: Option<Snapshot>,
}

impl std::fmt::Debug for TaskDelivery {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TaskDelivery")
            .finish_non_exhaustive()
    }
}

impl TaskDelivery {
    /// Retain this identifier with the original task ID for this subscription.
    pub fn subscription(&self) -> Uuid {
        self.subscription
    }

    /// Initial delivery establishes the position before the terminal result.
    pub fn snapshot(&self) -> Option<&Snapshot> {
        self.snapshot.as_ref()
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct Binding {
    consumer: Owner,
    admission: [u8; 16],
}

impl Binding {
    fn for_record(consumer: &TaskConsumer<'_>, record: &Record) -> Result<Self, String> {
        let owner = if consumer.requester == consumer.caller {
            &record.caller
        } else if consumer.requester == consumer.provider {
            &record.provider
        } else {
            return Err(DENIED.into());
        };
        Ok(Self {
            consumer: owner.clone(),
            admission: record.admission_authority.ok_or(DENIED)?,
        })
    }
}

impl Tasks {
    /// Prepare an initial checkpoint for a new subscription on the original
    /// reservation or accepted task. No checkpoint is written by preparation.
    ///
    /// # Errors
    /// Rejects other participants, unknown tasks, and inactive admission grants.
    pub fn prepare_consumer_initial(
        &self,
        consumer: &TaskConsumer<'_>,
        id: &TaskId,
    ) -> Result<TaskDelivery, String> {
        let original = self.initial_consumer_binding(consumer, id)?;
        Ok(Self::consumer_delivery(
            consumer,
            id,
            Uuid::new_v4(),
            original,
            None,
        ))
    }

    /// Read an unacknowledged terminal delivery from this subscription.
    /// The subscription's initial checkpoint must already be durable.
    ///
    /// # Errors
    /// Rejects unknown or foreign subscriptions, retired subjects, changed
    /// authority, and invalid checkpoint records.
    pub fn read_consumer_result(
        &self,
        consumer: &TaskConsumer<'_>,
        id: &TaskId,
        subscription: Uuid,
    ) -> Result<Option<TaskDelivery>, String> {
        let checkpoint = CheckpointFiles::new(&self.root, id, subscription)?;
        if !self.jobs.contains_key(id) {
            checkpoint.require_initial(&self.initial_consumer_binding(consumer, id)?)?;
            return Ok(None);
        }
        let record = self.consumer_record(consumer, id)?;
        let original = Binding::for_record(consumer, &record)?;
        checkpoint.require_initial(&original)?;
        let committed = checkpoint
            .read::<[u8; 32]>("terminal")
            .map_err(|error| error.to_string())?;
        if !record.snapshot.is_terminal() {
            return match committed {
                Checkpoint::Missing => Ok(None),
                _ => Err(UNAVAILABLE.into()),
            };
        }
        match committed {
            Checkpoint::Missing => {}
            Checkpoint::Pending(digest) if digest == receipt_digest(&record.snapshot)? => {}
            Checkpoint::Committed(digest) if digest == receipt_digest(&record.snapshot)? => {
                return Ok(None);
            }
            _ => return Err(UNAVAILABLE.into()),
        }
        Ok(Some(Self::consumer_delivery(
            consumer,
            id,
            subscription,
            original,
            Some(record.snapshot),
        )))
    }

    /// Persist the authenticated consumer's explicit acknowledgement of this
    /// exact delivery. Repeating a successful acknowledgement is idempotent.
    /// A pending publication leaves the prior checkpoint in effect. A verified
    /// consumer can explicitly retry the same delivery after storage recovers.
    ///
    /// # Errors
    /// Rejects a different subscription, task, consumer, expired delivery,
    /// missing initial checkpoint, changed authority or failed journal write.
    pub fn commit_consumer_checkpoint(
        &mut self,
        consumer: &TaskConsumer<'_>,
        id: &TaskId,
        subscription: Uuid,
        delivery: &TaskDelivery,
    ) -> Result<(), String> {
        if delivery.id != *id
            || delivery.subscription != subscription
            || !delivery.requester.matches(consumer.requester, false)
            || !consumer.requester.is_live()
        {
            return Err(DENIED.into());
        }

        let checkpoint = CheckpointFiles::new(&self.root, id, subscription)?;
        match &delivery.snapshot {
            None => {
                let original = self.initial_consumer_binding(consumer, id)?;
                if original != delivery.original {
                    return Err(DENIED.into());
                }
                checkpoint.publish("initial", &original)
            }
            Some(delivered) => {
                let record = self.consumer_record(consumer, id)?;
                let original = Binding::for_record(consumer, &record)?;
                if original != delivery.original || record.snapshot != *delivered {
                    return Err(DENIED.into());
                }
                checkpoint.require_initial(&original)?;
                checkpoint.publish("terminal", &receipt_digest(delivered)?)
            }
        }
    }

    fn consumer_delivery(
        consumer: &TaskConsumer<'_>,
        id: &TaskId,
        subscription: Uuid,
        original: Binding,
        snapshot: Option<Snapshot>,
    ) -> TaskDelivery {
        TaskDelivery {
            id: id.clone(),
            subscription,
            requester: Owner::new(consumer.requester),
            original,
            snapshot,
        }
    }

    fn initial_consumer_binding(
        &self,
        consumer: &TaskConsumer<'_>,
        id: &TaskId,
    ) -> Result<Binding, String> {
        let ConsumerAuthority::Live(verify) = consumer.authority else {
            return Err(DENIED.into());
        };
        if self.jobs.contains_key(id) {
            return Binding::for_record(consumer, &self.consumer_record(consumer, id)?);
        }
        let admission = current_authority(consumer.caller, consumer.provider, verify)?;
        self.admission_cursor(
            consumer.requester,
            id,
            consumer.caller,
            consumer.provider,
            &|_, _| Some(admission),
        )?;
        Ok(Binding {
            consumer: Owner::new(consumer.requester),
            admission,
        })
    }

    fn consumer_record(&self, consumer: &TaskConsumer<'_>, id: &TaskId) -> Result<Record, String> {
        let job = match consumer.authority {
            ConsumerAuthority::Live(verify) => self.admitted_participant(
                consumer.requester,
                id,
                consumer.caller,
                consumer.provider,
                verify,
            )?,
            ConsumerAuthority::Rebound(checks) => self.rebound_admission_job(
                consumer.requester,
                id,
                consumer.caller,
                consumer.provider,
                checks,
            )?,
        };
        Ok(job.record.lock().unwrap().clone())
    }
}

fn receipt_digest(snapshot: &Snapshot) -> Result<[u8; 32], String> {
    Ok(Sha256::digest(serde_json::to_vec(snapshot).map_err(|error| error.to_string())?).into())
}

enum Checkpoint<T> {
    Missing,
    Pending(T),
    Committed(T),
}

struct CheckpointFiles {
    root: PathBuf,
    task: PathBuf,
    subscription: Uuid,
}

impl CheckpointFiles {
    fn new(root: &Path, id: &TaskId, subscription: Uuid) -> Result<Self, String> {
        if !Uuid::parse_str(id.as_str()).is_ok_and(|uuid| uuid.to_string() == id.as_str()) {
            return Err(UNAVAILABLE.into());
        }
        let root = root.join("consumer-checkpoints");
        let task = root.join(id.as_str());
        Ok(Self {
            root,
            task,
            subscription,
        })
    }

    fn path(&self, phase: &str) -> PathBuf {
        self.task.join(format!("{}.{phase}", self.subscription))
    }

    fn pending_path(&self, phase: &str) -> PathBuf {
        self.path(&format!("{phase}-pending"))
    }

    fn directory_exists(path: &Path) -> io::Result<bool> {
        match path.symlink_metadata() {
            Ok(metadata) if metadata.is_dir() => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
            Ok(_) => Err(io::Error::other(UNAVAILABLE)),
        }
    }

    fn read<T: serde::de::DeserializeOwned + PartialEq>(
        &self,
        phase: &str,
    ) -> io::Result<Checkpoint<T>> {
        if !Self::directory_exists(&self.root)? || !Self::directory_exists(&self.task)? {
            return Ok(Checkpoint::Missing);
        }
        let pending = Self::read_file(&self.pending_path(phase))?;
        let published = Self::read_file(&self.path(phase))?;
        match (pending, published) {
            (Some(pending), Some(published)) if pending != published => {
                Err(io::Error::other(UNAVAILABLE))
            }
            (Some(pending), _) => Ok(Checkpoint::Pending(pending)),
            (None, Some(published)) => Ok(Checkpoint::Committed(published)),
            (None, None) => Ok(Checkpoint::Missing),
        }
    }

    fn read_file<T: serde::de::DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
        match path.symlink_metadata() {
            Ok(meta) if meta.is_file() && meta.len() <= MAX_CHECKPOINT_BYTES => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            _ => return Err(io::Error::other(UNAVAILABLE)),
        }
        serde_json::from_reader(fs::File::open(path)?)
            .map(Some)
            .map_err(|_| io::Error::other(UNAVAILABLE))
    }

    fn require_initial(&self, original: &Binding) -> Result<(), String> {
        let initial = self
            .read::<Binding>("initial")
            .map_err(|error| error.to_string())?;
        if !matches!(initial, Checkpoint::Committed(binding) if &binding == original) {
            return Err(DENIED.into());
        }
        Ok(())
    }

    fn publish<T>(&self, phase: &str, record: &T) -> Result<(), String>
    where
        T: Serialize + serde::de::DeserializeOwned + PartialEq,
    {
        self.write(phase, record, sync_directory, |path| fs::remove_file(path))
            .map_err(|error| error.to_string())
    }

    fn write<T>(
        &self,
        phase: &str,
        record: &T,
        sync_published: impl FnOnce(&Path) -> io::Result<()>,
        remove_published: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<()>
    where
        T: Serialize + serde::de::DeserializeOwned + PartialEq,
    {
        let retry = match self.read::<T>(phase)? {
            Checkpoint::Committed(previous) if &previous == record => {
                // Keep successful acknowledgements idempotent without replacing
                // the existing checkpoint.
                return sync_directory(&self.task);
            }
            Checkpoint::Pending(previous) if &previous == record => true,
            Checkpoint::Missing => false,
            _ => return Err(io::Error::other(DENIED)),
        };
        let path = self.path(phase);
        let pending = self.pending_path(phase);
        if retry {
            // The journal lock excludes other writers. Discard the old candidate
            // before trying again, even when its bytes match the new delivery.
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(_) => return Err(io::Error::other(RECOVERY_REQUIRED)),
            }
        } else {
            for dir in [&self.root, &self.task] {
                if !Self::directory_exists(dir)? {
                    fs::create_dir(dir)?;
                }
                sync_directory(dir.parent().ok_or_else(|| io::Error::other(UNAVAILABLE))?)?;
            }
            if phase == "initial" {
                self.check_subscription_limit()?;
            }
            self.store(&pending, record)?;
        }
        // Make the pending marker durable before publishing a candidate. A failed
        // rollback can leave both files, and the reader must still see the old state.
        sync_directory(&self.task)?;
        self.store(&path, record)?;
        if let Err(error) = sync_published(&self.task) {
            remove_published(&path)
                .and_then(|()| sync_directory(&self.task))
                .and_then(|()| self.clear_pending(&pending))
                .map_err(|_| io::Error::other(RECOVERY_REQUIRED))?;
            return Err(error);
        }
        if self.clear_pending(&pending).is_ok() {
            return Ok(());
        }
        // The unlink can be visible even when its directory sync failed. With
        // no pending name the candidate would otherwise look like a valid ack.
        if remove_published(&path)
            .and_then(|()| sync_directory(&self.task))
            .is_err()
        {
            self.store(&pending, record)
                .and_then(|()| sync_directory(&self.task))
                .map_err(|_| io::Error::other(RECOVERY_REQUIRED))?;
        }
        Err(io::Error::other(RECOVERY_REQUIRED))
    }

    fn clear_pending(&self, pending: &Path) -> io::Result<()> {
        fs::remove_file(pending)?;
        sync_directory(&self.task)
    }

    fn check_subscription_limit(&self) -> io::Result<()> {
        let mut subscriptions = fs::read_dir(&self.task)?.filter(|entry| {
            entry.as_ref().map_or(true, |entry| {
                let path = entry.path();
                match path.extension().and_then(|extension| extension.to_str()) {
                    Some("initial") => true,
                    Some("initial-pending") => !path.with_extension("initial").exists(),
                    _ => false,
                }
            })
        });
        if subscriptions.nth(MAX_TASKS - 1).is_some() {
            return Err(io::Error::other("task consumer subscriptions full"));
        }
        Ok(())
    }

    fn store(&self, path: &Path, record: &impl Serialize) -> io::Result<()> {
        let mut temporary = NamedTempFile::new_in(&self.task)?;
        serde_json::to_writer(&mut temporary, record)?;
        if temporary.as_file().metadata()?.len() > MAX_CHECKPOINT_BYTES {
            return Err(io::Error::other("task consumer checkpoint too large"));
        }
        temporary.as_file().sync_all()?;
        temporary.persist_noclobber(path)?;
        Ok(())
    }
}

/// Task history owns the retention of checkpoints. Orphan checkpoint files
/// cannot recreate a task or authorize any read.
pub(super) fn forget(root: &Path, id: &TaskId) {
    if let Ok(paths) = CheckpointFiles::new(root, id, Uuid::nil()) {
        if CheckpointFiles::directory_exists(&paths.root).unwrap_or(false) {
            let _ = fs::remove_dir_all(paths.task);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_directory_sync_does_not_acknowledge_the_terminal_delivery() {
        let root = tempfile::tempdir().unwrap();
        let id = TaskId::new(Uuid::new_v4().to_string());
        let subscription = Uuid::new_v4();
        let paths = CheckpointFiles::new(root.path(), &id, subscription).unwrap();
        let initial = Binding {
            consumer: Owner::new(&Subject::test("consumer")),
            admission: [17; 16],
        };
        paths.publish("initial", &initial).unwrap();
        let initial_bytes = fs::read(paths.path("initial")).unwrap();
        let digest = [19_u8; 32];
        let error = paths
            .write("terminal", &digest, |_| {
                assert!(matches!(paths.read::<[u8; 32]>("terminal").unwrap(), Checkpoint::Pending(value) if digest == value));
                Err(io::Error::other("fixture directory sync failure"))
            }, |path| fs::remove_file(path))
            .unwrap_err();
        assert_eq!(error.to_string(), "fixture directory sync failure");
        let reopened = CheckpointFiles::new(root.path(), &id, subscription).unwrap();
        assert!(matches!(
            reopened.read::<[u8; 32]>("terminal").unwrap(),
            Checkpoint::Missing
        ));
        assert_eq!(fs::read(reopened.path("initial")).unwrap(), initial_bytes);
        reopened.publish("terminal", &digest).unwrap();
        assert!(
            matches!(paths.read::<[u8; 32]>("terminal").unwrap(), Checkpoint::Committed(value) if digest == value)
        );
    }
    #[test]
    fn pending_initial_never_establishes_a_subscription() {
        let root = tempfile::tempdir().unwrap();
        let id = TaskId::new(Uuid::new_v4().to_string());
        let subscription = Uuid::new_v4();
        let paths = CheckpointFiles::new(root.path(), &id, subscription).unwrap();
        let initial = Binding {
            consumer: Owner::new(&Subject::test("consumer")),
            admission: [17; 16],
        };
        let error = paths
            .write(
                "initial",
                &initial,
                |_| Err(io::Error::other("fixture directory sync failure")),
                |_| Err(io::Error::other("fixture rollback delete failure")),
            )
            .unwrap_err();
        assert_eq!(error.to_string(), RECOVERY_REQUIRED);
        assert!(paths.require_initial(&initial).is_err());
        let reopened = CheckpointFiles::new(root.path(), &id, subscription).unwrap();
        assert!(reopened.require_initial(&initial).is_err());
        let wrong_binding = Binding {
            admission: [18; 16],
            ..initial.clone()
        };
        assert_eq!(
            reopened.publish("initial", &wrong_binding).unwrap_err(),
            DENIED
        );

        // Contradictory records are neither an acknowledgement nor a recoverable
        // retry. Reject them while preserving both files for inspection.
        let pending = paths.pending_path("initial");
        let candidate = paths.path("initial");
        let original_pending = fs::read(&pending).unwrap();
        let original_candidate = fs::read(&candidate).unwrap();
        let conflicting_pending = serde_json::to_vec(&wrong_binding).unwrap();
        fs::write(&pending, &conflicting_pending).unwrap();
        assert_eq!(reopened.require_initial(&initial).unwrap_err(), UNAVAILABLE);
        assert_eq!(
            reopened.publish("initial", &initial).unwrap_err(),
            UNAVAILABLE
        );
        assert_eq!(fs::read(&candidate).unwrap(), original_candidate);
        assert_eq!(fs::read(&pending).unwrap(), conflicting_pending);
        fs::write(&pending, original_pending).unwrap();

        reopened.publish("initial", &initial).unwrap();
        assert!(!pending.exists());
        paths.require_initial(&initial).unwrap();
    }

    #[test]
    fn failed_sync_and_rollback_leave_the_same_terminal_result_unread() {
        use crate::{
            execution::SourceGeneration,
            tasks::{AdmittedSave, SaveError, SaveJournal, Status},
        };
        use std::{
            cell::Cell,
            sync::{
                atomic::{AtomicUsize, Ordering},
                Arc,
            },
            time::{Duration, Instant},
        };

        struct PublicationCounter(Arc<AtomicUsize>);

        impl SaveJournal for PublicationCounter {
            fn begin(&mut self, cancelled: &dyn Fn() -> bool) -> Result<bool, SaveError> {
                Ok(!cancelled())
            }

            fn finish(&mut self, status: &Status) -> Result<(), SaveError> {
                assert!(matches!(status, Status::Succeeded(_)));
                self.0.fetch_add(1, Ordering::Relaxed);
                Ok(())
            }
        }

        let root = tempfile::tempdir().unwrap();
        let caller =
            SourceGeneration::prepare("caller", "caller", 1, None, root.path().join("caller"), &[])
                .unwrap()
                .0;
        let provider = SourceGeneration::prepare(
            "provider",
            "provider",
            1,
            None,
            root.path().join("provider"),
            &[],
        )
        .unwrap()
        .0;
        let (caller, provider) = (caller.subject(), provider.subject());
        let grant = Cell::new(Some([17; 16]));
        let verify = |c: &Subject, p: &Subject| {
            (c == caller && p == provider)
                .then(|| grant.get())
                .flatten()
        };
        let consumer = TaskConsumer {
            requester: caller,
            caller,
            provider,
            authority: ConsumerAuthority::Live(&verify),
        };
        let journal = root.path().join("tasks");
        let destination = root.path().canonicalize().unwrap().join("destination");
        fs::create_dir(&destination).unwrap();
        let publications = Arc::new(AtomicUsize::new(0));
        let mut tasks = Tasks::open(&journal).unwrap();
        let id = tasks.reserve_admission(caller, provider, &verify).unwrap();
        let initial = tasks.prepare_consumer_initial(&consumer, &id).unwrap();
        let subscription = initial.subscription();
        tasks
            .commit_consumer_checkpoint(&consumer, &id, subscription, &initial)
            .unwrap();
        tasks
            .accept_admission(&id, caller, provider, 4, &verify)
            .unwrap();
        tasks
            .save_admitted_with_journal(
                &id,
                caller,
                provider,
                &verify,
                AdmittedSave {
                    directory: &destination,
                    name: "result",
                    content: b"once".to_vec(),
                    journal: Some(Box::new(PublicationCounter(Arc::clone(&publications)))),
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
            assert!(Instant::now() < deadline, "expected terminal result");
            std::thread::yield_now();
        };
        let snapshot = delivery.snapshot().unwrap();
        assert!(matches!(snapshot.status, Status::Succeeded(_)));
        assert_eq!(publications.load(Ordering::Relaxed), 1);
        let paths = CheckpointFiles::new(&journal, &id, subscription).unwrap();
        let before = fs::read(paths.path("initial")).unwrap();
        let producer = journal.join(format!("{}.json", id.as_str()));
        let producer_before = fs::read(&producer).unwrap();
        let result = destination.join("result");
        let published_at = fs::metadata(&result).unwrap().modified().unwrap();
        let error = paths
            .write(
                "terminal",
                &receipt_digest(snapshot).unwrap(),
                |_| Err(io::Error::other("fixture directory sync failure")),
                |_| Err(io::Error::other("fixture rollback delete failure")),
            )
            .unwrap_err();
        assert!(error.to_string().contains("requires recovery"));
        assert!(
            paths.path("terminal").is_file(),
            "failed rollback must leave the candidate behind"
        );
        assert_eq!(
            tasks
                .read_consumer_result(&consumer, &id, subscription)
                .unwrap()
                .as_ref()
                .and_then(TaskDelivery::snapshot),
            Some(snapshot),
            "a residual candidate cannot acknowledge the result"
        );
        drop(tasks);

        let mut reopened = Tasks::open(&journal).unwrap();
        let redelivery = reopened
            .read_consumer_result(&consumer, &id, subscription)
            .unwrap()
            .unwrap();
        assert_eq!(redelivery.snapshot(), Some(snapshot));
        grant.set(None);
        assert!(reopened
            .commit_consumer_checkpoint(&consumer, &id, subscription, &redelivery)
            .is_err());
        grant.set(Some([17; 16]));
        let retry_error = paths
            .write(
                "terminal",
                &receipt_digest(snapshot).unwrap(),
                |_| Err(io::Error::other("retry also failed to sync")),
                |path| fs::remove_file(path),
            )
            .unwrap_err();
        assert_eq!(retry_error.to_string(), "retry also failed to sync");
        reopened
            .commit_consumer_checkpoint(&consumer, &id, subscription, &redelivery)
            .unwrap();
        reopened
            .commit_consumer_checkpoint(&consumer, &id, subscription, &redelivery)
            .unwrap();
        drop(reopened);
        let reopened = Tasks::open(&journal).unwrap();
        assert!(reopened
            .read_consumer_result(&consumer, &id, subscription)
            .unwrap()
            .is_none());
        assert_eq!(fs::read(paths.path("initial")).unwrap(), before);
        assert_eq!(fs::read(producer).unwrap(), producer_before);
        assert_eq!(fs::read(&result).unwrap(), b"once");
        assert_eq!(
            fs::metadata(result).unwrap().modified().unwrap(),
            published_at
        );
        assert_eq!(fs::read_dir(destination).unwrap().count(), 1);
        assert_eq!(publications.load(Ordering::Relaxed), 1);
    }
}
