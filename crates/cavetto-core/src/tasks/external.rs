//! Trusted Host adapter for a single previously approved external creation.
//! Spec: docs/specs/runtime-and-core.md (CON-PROVIDER-TASK).
//! No destination, transport, credential or opaque provider error enters Core.
use super::{Admission, Job, SaveError, Status, Subject, TaskId, Tasks, CHUNK, MAX_BYTES};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

const BUDGET: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalReceipt {
    pub bytes: u64,
    pub sha256: String,
}

pub struct ExternalSave {
    pub content: Vec<u8>,
    pub provider: Box<dyn ExternalSaveProvider>,
}

/// Only a definite rejection of this create-only request proves a conflict.
/// An error, timeout or lost response does not constitute such evidence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExternalCreate {
    Created,
    Conflict,
}

/// Cooperative cancellation for the provider's bounded waits and I/O.
/// Cloning the token neither keeps a participant alive nor permits a retry.
#[derive(Clone)]
pub struct ExternalCancellation {
    job: Weak<Job>,
    caller: Subject,
    provider: Subject,
    deadline: Instant,
}

impl ExternalCancellation {
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.remaining().is_zero()
    }

    /// Maximum time left for the entire operation, including read-back.
    #[must_use]
    pub fn remaining(&self) -> Duration {
        if !self.caller.is_live()
            || !self.provider.is_live()
            || !self.job.upgrade().is_some_and(|job| {
                let record = job.record.lock().unwrap();
                !record.deciding && record.snapshot.status == Status::Running
            })
        {
            return Duration::ZERO;
        }
        self.deadline.saturating_duration_since(Instant::now())
    }
}

/// A trusted, destination-bound Host object, never an application callback.
/// All waits and blocking reads must honor the token's deadline and cancellation.
/// Revalidate the exact grant at each request. Do not redirect, retry or return
/// a cached copy. Hold the single-writer lease until Core drops this object.
pub trait ExternalSaveProvider: Send + 'static {
    /// Live, nonblocking check of the original approval and producer lease.
    fn is_authorized(&self) -> bool;

    /// Acquire the lease and persist the intent. No publication is allowed.
    ///
    /// # Errors
    /// A failure must leave the destination untouched.
    fn prepare(&mut self, cancel: &ExternalCancellation) -> Result<(), SaveError>;

    /// Issue one conditional creation under the original approval.
    ///
    /// # Errors
    /// This call hands off the content. Its return cannot establish whether
    /// an error occurred before or after transmission. Only a confirmed
    /// refusal may return `Ok(ExternalCreate::Conflict)`.
    fn create_only(
        &mut self,
        content: &[u8],
        cancel: &ExternalCancellation,
    ) -> Result<ExternalCreate, SaveError>;

    /// Open a fresh, independent read of exactly the approved destination.
    ///
    /// # Errors
    /// Failure to obtain a bounded reader leaves the outcome unknown.
    fn read_back(&mut self, cancel: &ExternalCancellation) -> Result<Box<dyn Read>, SaveError>;

    /// Record the result locally while holding the lease. No external I/O.
    /// The cancellation token has closed by now. Keep the original authorization
    /// observable until Core drops the provider. A provider record on its own
    /// cannot certify the Core outcome after an interruption.
    ///
    /// # Errors
    /// A failed receipt write cannot confirm publication.
    fn finish(&mut self, status: &Status) -> Result<(), SaveError>;
}

impl Tasks {
    /// Start a trusted Host provider on the same bounded workers as local saves.
    /// The Host resolves both participants and the independent approval first.
    ///
    /// # Errors
    /// Rejects expired authority, oversized payloads, capacity or journal errors.
    pub fn save_external(
        &mut self,
        caller: &Subject,
        provider: &Subject,
        save: ExternalSave,
    ) -> Result<TaskId, String> {
        let ExternalSave {
            content,
            provider: mut writer,
        } = save;
        if content.len() > MAX_BYTES
            || !caller.is_live()
            || !provider.is_live()
            || !catch_unwind(AssertUnwindSafe(|| writer.is_authorized())).unwrap_or(false)
        {
            return Err("external save not authorized or payload too large".into());
        }
        let (id, job) = self.admit_direct(caller, provider, content.len(), Admission::External)?;
        let cancel = ExternalCancellation {
            job: Arc::downgrade(&job),
            caller: caller.clone(),
            provider: provider.clone(),
            deadline: Instant::now() + BUDGET,
        };
        let content = content.into_boxed_slice();
        self.spawn_save_worker(&id, job, move |task| {
            task.run_external(&content, writer.as_mut(), &cancel)
        });
        Ok(id)
    }
}

const UNKNOWN: Status = Status::Failed(SaveError::UnknownOutcome);

impl Job {
    fn run_external(
        &self,
        content: &[u8],
        writer: &mut dyn ExternalSaveProvider,
        cancel: &ExternalCancellation,
    ) -> Status {
        let mut prepared = false;
        let mut attempted = false;
        let result = catch_unwind(AssertUnwindSafe(|| {
            if cancel.is_cancelled() || !writer.is_authorized() {
                return Status::Cancelled;
            }
            if writer.prepare(cancel).is_err() {
                return if cancel.is_cancelled() {
                    Status::Cancelled
                } else {
                    Status::Failed(SaveError::Io)
                };
            }
            prepared = true;
            if !writer.is_authorized() || cancel.is_cancelled() {
                return Status::Cancelled;
            }
            attempted = true;
            match writer.create_only(content, cancel) {
                Ok(ExternalCreate::Conflict) => Status::Failed(SaveError::Conflict),
                Ok(ExternalCreate::Created) => self
                    .verify_external(content, writer, cancel)
                    .map_or(UNKNOWN, Status::ExternalSucceeded),
                Err(_) => UNKNOWN,
            }
        }));
        let mut status = result.unwrap_or_else(|_| {
            if attempted {
                UNKNOWN
            } else {
                Status::Failed(SaveError::Io)
            }
        });
        let verified = matches!(status, Status::ExternalSucceeded(_));
        let authorized =
            verified && catch_unwind(AssertUnwindSafe(|| writer.is_authorized())).unwrap_or(false);
        {
            // Serialize the decision with cancel() only. Never call a
            // provider or access storage under the task publication lock.
            let mut record = self.record.lock().unwrap();
            let cancelled = record.snapshot.status == Status::CancellationRequested
                || !cancel.caller.is_live()
                || !cancel.provider.is_live()
                || Instant::now() >= cancel.deadline;
            if verified && (!authorized || cancelled) {
                status = UNKNOWN;
            } else if !attempted && cancelled {
                status = Status::Cancelled;
            }
            record.deciding = true;
        }
        if !prepared {
            return status;
        }
        let confirmed =
            catch_unwind(AssertUnwindSafe(|| writer.finish(&status).is_ok())).unwrap_or(false);
        // An accepted cancellation is settled above. Revocation or timeout
        // during the provider's local commit still invalidates a success.
        if verified
            && (!confirmed
                || !catch_unwind(AssertUnwindSafe(|| writer.is_authorized())).unwrap_or(false)
                || !cancel.caller.is_live()
                || !cancel.provider.is_live()
                || Instant::now() >= cancel.deadline)
        {
            return UNKNOWN;
        }
        if confirmed
            || matches!(
                status,
                Status::Failed(SaveError::Conflict) | Status::Cancelled
            )
        {
            status
        } else {
            UNKNOWN
        }
    }

    fn verify_external(
        &self,
        content: &[u8],
        writer: &mut dyn ExternalSaveProvider,
        cancel: &ExternalCancellation,
    ) -> Option<ExternalReceipt> {
        if cancel.is_cancelled() || !writer.is_authorized() {
            return None;
        }
        let mut reader = writer.read_back(cancel).ok()?;
        let mut hash = Sha256::new();
        let mut buffer = [0_u8; CHUNK];
        let mut verified = 0;
        // Consume at most the accepted size plus one byte. Coalesce fragmented
        // reads so progress never exceeds the existing terminal revision budget.
        for expected in content.chunks(CHUNK) {
            let mut filled = 0;
            while filled < expected.len() {
                if cancel.is_cancelled() || !writer.is_authorized() {
                    return None;
                }
                let count = reader.read(&mut buffer[filled..expected.len()]).ok()?;
                if count == 0 || count > expected.len() - filled {
                    return None;
                }
                filled += count;
            }
            let actual = &buffer[..filled];
            if actual != expected || cancel.is_cancelled() || !writer.is_authorized() {
                return None;
            }
            hash.update(actual);
            verified += filled as u64;
            if !self.advance(verified) {
                return None;
            }
        }
        if cancel.is_cancelled()
            || !writer.is_authorized()
            || reader.read(&mut buffer[..1]).ok()? != 0
            || !writer.is_authorized()
            || cancel.is_cancelled()
        {
            return None;
        }
        Some(ExternalReceipt {
            bytes: verified,
            sha256: format!("{:x}", hash.finalize()),
        })
    }
}

#[cfg(test)]
mod tests;
