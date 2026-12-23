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
        let committed = checkpoint.read::<[u8; 32]>("terminal")?;
        if !record.snapshot.is_terminal() {
            return if committed.is_none() {
                Ok(None)
            } else {
                Err(UNAVAILABLE.into())
            };
        }
        if let Some(committed) = committed {
            if committed != receipt_digest(&record.snapshot)? {
                return Err(UNAVAILABLE.into());
            }
            return Ok(None);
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

    fn directory_exists(path: &Path) -> io::Result<bool> {
        match path.symlink_metadata() {
            Ok(metadata) if metadata.is_dir() => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
            Ok(_) => Err(io::Error::other(UNAVAILABLE)),
        }
    }

    fn read<T: serde::de::DeserializeOwned>(&self, phase: &str) -> Result<Option<T>, String> {
        let exists = |path: &Path| Self::directory_exists(path).map_err(|error| error.to_string());
        if !exists(&self.root)? || !exists(&self.task)? {
            return Ok(None);
        }
        let path = self.path(phase);
        match path.symlink_metadata() {
            Ok(meta) if meta.is_file() && meta.len() <= MAX_CHECKPOINT_BYTES => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            _ => return Err(UNAVAILABLE.into()),
        }
        let file = fs::File::open(path).map_err(|error| error.to_string())?;
        serde_json::from_reader(file)
            .map(Some)
            .map_err(|_| UNAVAILABLE.into())
    }

    fn require_initial(&self, original: &Binding) -> Result<(), String> {
        if self.read::<Binding>("initial")?.as_ref() != Some(original) {
            return Err(DENIED.into());
        }
        Ok(())
    }

    fn publish<T>(&self, phase: &str, record: &T) -> Result<(), String>
    where
        T: Serialize + serde::de::DeserializeOwned + PartialEq,
    {
        if let Some(previous) = self.read::<T>(phase)? {
            return if &previous == record {
                Ok(())
            } else {
                Err(DENIED.into())
            };
        }
        self.write(phase, record, sync_directory)
            .map_err(|error| error.to_string())
    }

    fn write(
        &self,
        phase: &str,
        record: &impl Serialize,
        sync_published: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<()> {
        for dir in [&self.root, &self.task] {
            if !Self::directory_exists(dir)? {
                fs::create_dir(dir)?;
            }
            sync_directory(dir.parent().ok_or_else(|| io::Error::other(UNAVAILABLE))?)?;
        }
        if phase == "initial" {
            let mut subscriptions = fs::read_dir(&self.task)?.filter(|entry| {
                entry.as_ref().map_or(true, |entry| {
                    entry
                        .path()
                        .extension()
                        .is_some_and(|extension| extension == "initial")
                })
            });
            if subscriptions.nth(MAX_TASKS - 1).is_some() {
                return Err(io::Error::other("task consumer subscriptions full"));
            }
        }
        let mut temporary = NamedTempFile::new_in(&self.task)?;
        serde_json::to_writer(&mut temporary, record)?;
        if temporary.as_file().metadata()?.len() > MAX_CHECKPOINT_BYTES {
            return Err(io::Error::other("task consumer checkpoint too large"));
        }
        temporary.as_file().sync_all()?;
        let path = self.path(phase);
        temporary.persist_noclobber(&path)?;
        if let Err(error) = sync_published(&self.task) {
            // Each phase is immutable. This attempt owns the newly published
            // file and can roll back that phase without touching an earlier one.
            fs::remove_file(path)
                .and_then(|()| sync_directory(&self.task))
                .map_err(|_| {
                    io::Error::other("task consumer checkpoint publication requires recovery")
                })?;
            return Err(error);
        }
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
                assert_eq!(paths.read::<[u8; 32]>("terminal").unwrap(), Some(digest));
                Err(io::Error::other("fixture directory sync failure"))
            })
            .unwrap_err();
        assert_eq!(error.to_string(), "fixture directory sync failure");
        let reopened = CheckpointFiles::new(root.path(), &id, subscription).unwrap();
        assert_eq!(reopened.read::<[u8; 32]>("terminal").unwrap(), None);
        assert_eq!(fs::read(reopened.path("initial")).unwrap(), initial_bytes);
        reopened.publish("terminal", &digest).unwrap();
        assert_eq!(paths.read::<[u8; 32]>("terminal").unwrap(), Some(digest));
    }
}
