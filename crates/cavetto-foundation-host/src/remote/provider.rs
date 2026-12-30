use super::{
    journal::{Journal, Record},
    Plan,
};
use crate::{sha256_hex, storage::ARTICLE_LIMIT, AppStorageLease, Subject};
use cavetto_core::{
    execution::{ConfirmedHttpCreate, ConfirmedHttpReadback},
    tasks::{ExternalCancellation, ExternalCreate, ExternalSaveProvider, SaveError, Status},
};
use std::{
    io::{Cursor, Read},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock,
    },
    time::Duration,
};

pub(super) const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

pub(super) struct Provider {
    pub(super) caller: Subject,
    pub(super) provider: Subject,
    pub(super) storage: AppStorageLease,
    pub(super) source_storage: Option<(Subject, AppStorageLease)>,
    pub(super) authorized: Arc<AtomicBool>,
    pub(super) create: Arc<ConfirmedHttpCreate>,
    pub(super) readback: Arc<ConfirmedHttpReadback>,
    pub(super) create_plan: Plan,
    pub(super) readback_plan: Plan,
    pub(super) root: PathBuf,
    pub(super) collection: String,
    pub(super) sha256: String,
    pub(super) bytes: usize,
    pub(super) journal: Option<Journal>,
    pub(super) created: bool,
    // Dropped after journal, so the host sees exclusive ownership only
    // once the provider's private writer lease has been released.
    pub(super) checkpoint: Arc<OnceLock<Record>>,
}

impl Provider {
    fn active(&self, cancel: &ExternalCancellation) -> bool {
        !cancel.is_cancelled() && self.is_authorized()
    }

    fn request_ready(&self, cancel: &ExternalCancellation) -> bool {
        self.journal.as_ref().is_some_and(Journal::is_current)
            && cancel.remaining() >= REQUEST_TIMEOUT
            && self.is_authorized()
    }
}

impl ExternalSaveProvider for Provider {
    fn is_authorized(&self) -> bool {
        self.authorized.load(Ordering::Acquire)
            && self.caller.is_live()
            && self.provider.is_live()
            && self.storage.permits(&self.caller)
            && self
                .source_storage
                .as_ref()
                .is_none_or(|(subject, lease)| subject.is_live() && lease.permits(subject))
            && self.create.check_authority().is_ok()
            && self.readback.check_authority().is_ok()
    }

    fn prepare(&mut self, cancel: &ExternalCancellation) -> Result<(), SaveError> {
        if self.journal.is_some()
            || self.created
            || !self.active(cancel)
            || !(1..=ARTICLE_LIMIT).contains(&self.bytes)
            || self.create_plan.name != self.readback_plan.name
        {
            return Err(SaveError::Io);
        }
        self.journal = Some(Journal::begin(
            &self.root,
            self.collection.clone(),
            self.sha256.clone(),
            self.bytes,
        )?);
        // Once pending is durable, Core must call finish even on cancellation.
        Ok(())
    }

    fn create_only(
        &mut self,
        content: &[u8],
        cancel: &ExternalCancellation,
    ) -> Result<ExternalCreate, SaveError> {
        if self.created
            || content.len() != self.bytes
            || std::str::from_utf8(content).is_err()
            || sha256_hex(content) != self.sha256
            || !self.request_ready(cancel)
        {
            return Err(SaveError::UnknownOutcome);
        }
        let status = self
            .create
            .execute()
            .map_err(|_| SaveError::UnknownOutcome)?;
        if self.create_plan.conflict_statuses.contains(&status) {
            return Ok(ExternalCreate::Conflict);
        }
        if status != self.create_plan.success_status || !self.active(cancel) {
            return Err(SaveError::UnknownOutcome);
        }
        self.created = true;
        Ok(ExternalCreate::Created)
    }

    fn read_back(&mut self, cancel: &ExternalCancellation) -> Result<Box<dyn Read>, SaveError> {
        if !self.created || !self.request_ready(cancel) {
            return Err(SaveError::UnknownOutcome);
        }
        let response = self
            .readback
            .execute()
            .map_err(|_| SaveError::UnknownOutcome)?;
        if !self.active(cancel)
            || response.status != self.readback_plan.success_status
            || response.truncated
            || response.bytes_read != self.bytes
            || response.body.len() != self.bytes
        {
            return Err(SaveError::UnknownOutcome);
        }
        Ok(Box::new(Cursor::new(response.body.into_bytes())))
    }

    fn finish(&mut self, status: &Status) -> Result<(), SaveError> {
        // Core has frozen the decision. Only persist and identify this commit.
        let journal = self.journal.as_mut().ok_or(SaveError::Io)?;
        journal.finish(status)?;
        let record = journal.record().ok_or(SaveError::UnknownOutcome)?;
        self.checkpoint
            .set(record)
            .map_err(|_| SaveError::UnknownOutcome)
    }
}
