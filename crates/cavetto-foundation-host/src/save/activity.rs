//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md.
//! One explicit Files observation. Only the host can resolve a visible
//! Activity summary to a task. This never authorizes a save or a retry.

use super::{
    read_record, reconcile,
    storage::{self, Receipt},
    SaveError, Status, TaskId, MAX_RECORD_BYTES,
};
use crate::{
    workspace::{ActivityWatch, Section},
    Workspace, APPS, FILES,
};
use cavetto_core::tasks::{Snapshot, TaskCursor, Watch};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const INDEX: &str = "activity-save.json";
const INVALID: &str = "Refresh Activity and select a current save.";
const UNAVAILABLE: &str = "Files could not access the Activity selection.";

#[cfg(test)]
std::thread_local! {
    pub(super) static AFTER_BOUND_VERIFICATION: std::cell::Cell<Option<fn()>> = const {
        std::cell::Cell::new(None)
    };
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    task: TaskId,
    cursor: TaskCursor,
}

fn save(path: &Path, task: TaskId, watch: &Watch) -> Result<(), String> {
    let cursor = watch.cursor().map_err(|_| INVALID)?;
    let data = serde_json::to_vec(&Selection { task, cursor }).map_err(|_| UNAVAILABLE)?;
    storage::write_private(path, &data).map_err(|_| UNAVAILABLE.into())
}

impl Workspace {
    pub(crate) fn select_activity_row(&mut self, label: &str, revision: u64) {
        if self.follow_activity_task(label, revision).is_err() {
            self.dashboard.activity.error = true;
        }
    }

    pub(crate) fn restore_activity_row(&mut self) {
        self.recheck_activity_receipt();
        self.dashboard.activity = ActivityWatch::default();
        match self.take_activity_completion() {
            Ok(result) => self.dashboard.activity.updated = result.is_some(),
            Err(_) => self.dashboard.activity.error = true,
        }
    }

    // A terminal row records publication. Only the mounted Files journal
    // and the current content can attest to the latest saved copy today.
    // Interrupted writes have a separate recovery path below.
    fn recheck_activity_receipt(&mut self) {
        if self.reconnected_save.is_some() {
            self.recheck_registered_save();
            return;
        }
        let (file, sha256, bytes, recovered) = match &self.receipt {
            Some(Receipt::Saved {
                file,
                sha256,
                bytes,
            }) => (file, sha256, bytes, false),
            Some(Receipt::Recovered {
                file,
                sha256,
                bytes,
            }) => (file, sha256, bytes, true),
            _ => return,
        };
        if self.saving() {
            return;
        }
        let provider = &self.apps[&FILES].subject;
        let current = self
            .core
            .data_dir(provider)
            .ok()
            .and_then(|dir| read_record(&dir).ok().flatten());
        let valid = current.is_some_and(|record| {
            if record.file != *file
                || record.sha256 != *sha256
                || !self.root.symlink_metadata().is_ok_and(|m| m.is_dir())
            {
                return false;
            }
            // A bound recovery also requires a live grant and the original
            // task. Only reconcile_followed_save can perform that read.
            if recovered && record.binding.is_some() {
                return true;
            }
            // Legacy Workspace::start uses its explicit library root. For
            // bound records, bound_status checks the canonical root and both
            // installation identities against the exact signed-off journal.
            if record.binding.is_some()
                && !matches!(
                    record.bound_status(&mut self.core, &self.root, provider),
                    Some(Status::Succeeded(_))
                )
            {
                return false;
            }
            match reconcile(&self.root, record) {
                Receipt::Saved { bytes: n, .. } => !recovered && n == *bytes,
                Receipt::Recovered { bytes: n, .. } => recovered && n == *bytes,
                _ => false,
            }
        });
        if !valid {
            self.receipt = Some(Receipt::Unknown);
            self.status = "Save result unknown. Check Files.".into();
        }
    }

    // Only recheck the private local library already owned by this Files
    // provider. A picker decision, a task cursor or a Save grant alone is
    // never a read capability for an arbitrary destination.
    fn reconcile_followed_save(&mut self, row: &Snapshot, index: &Path) {
        if self.saving()
            || !matches!(
                self.receipt,
                Some(Receipt::Unknown | Receipt::Recovered { .. })
            )
        {
            return;
        }
        let Some(dir) = index.parent() else { return };
        let Ok(Some(record)) = read_record(dir) else {
            self.receipt = Some(Receipt::Unknown);
            return;
        };
        let Some(binding) = &record.binding else {
            return;
        };
        // History selection and the latest Files result are independent.
        // Another row cannot initiate recovery. It may only preserve the
        // same previously verified receipt after all checks below pass again.
        let followed = row.id == binding.task
            && matches!(row.status, Status::Failed(SaveError::UnknownOutcome));
        let rechecking = matches!(
            &self.receipt,
            Some(Receipt::Recovered { file, sha256, bytes })
                if file == &record.file && sha256 == &record.sha256 && Some(*bytes) == record.bytes
        );
        self.receipt = Some(Receipt::Unknown);
        if !(followed || rechecking)
            || self.root != self.core.home_root()
            || !self.root.symlink_metadata().is_ok_and(|m| m.is_dir())
        {
            return;
        }
        let provider = &self.apps[&FILES].subject;
        if !matches!(
            record.bound_status(&mut self.core, &self.root, provider),
            Some(Status::Failed(SaveError::UnknownOutcome))
        ) {
            return;
        }
        let Some(expected) = binding.access.clone() else {
            return;
        };
        if self.save_recovery_access().as_ref() != Some(&expected) {
            return;
        }
        let verified = reconcile(&self.root, record);
        if let Receipt::Saved {
            file,
            sha256,
            bytes,
        } = verified
        {
            if self.save_recovery_access().as_ref() == Some(&expected) {
                #[cfg(test)]
                AFTER_BOUND_VERIFICATION.with(|hook| {
                    if let Some(exit) = hook.take() {
                        exit();
                    }
                });
                self.receipt = Some(Receipt::Recovered {
                    file,
                    sha256,
                    bytes,
                });
            }
        }
    }

    fn activity_index(&self) -> Result<PathBuf, String> {
        let files = self.apps.get(&FILES).ok_or(INVALID)?;
        if self.dashboard.section != Section::Activity {
            return Err(INVALID.into());
        }
        if self.signed_save.is_some() {
            if self.save_provider().as_ref() != Ok(&files.subject) {
                return Err(INVALID.into());
            }
        } else if files.subject.app() != APPS[FILES] {
            return Err(INVALID.into());
        }
        self.core
            .data_dir(&files.subject)
            .map(|dir| dir.join(INDEX))
            .map_err(|_| UNAVAILABLE.into())
    }

    // Match the existing Activity view's 50-row limit and eight-character
    // display labels. Never treat a prefix or a stale row as authority.
    fn activity_row(&mut self, label: &str) -> Result<Snapshot, String> {
        let history = self
            .core
            .tasks()
            .history(&self.apps[&FILES].subject)
            .map_err(|_| INVALID)?;
        let mut rows = history
            .into_iter()
            .take(50)
            .filter(|row| row.id.as_str().get(..8) == Some(label));
        let row = rows.next().ok_or(INVALID)?;
        if rows.next().is_some() {
            return Err(INVALID.into());
        }
        Ok(row)
    }

    /// Follow a row chosen in the current Activity view. A selection
    /// replaces the previous one. Already displayed results count as seen.
    ///
    /// # Errors
    /// The view or task changed, or the private checkpoint cannot be saved.
    pub fn follow_activity_task(&mut self, label: &str, revision: u64) -> Result<(), String> {
        let path = self.activity_index()?;
        let row = self.activity_row(label)?;
        let mut watch = self
            .core
            .tasks()
            .watch(&self.apps[&FILES].subject, &row.id)
            .map_err(|_| INVALID)?;
        let delivered = watch.take_initial()?.ok_or(INVALID)?;
        if delivered.revision != revision {
            return Err(INVALID.into());
        }
        storage::check_index(&path, MAX_RECORD_BYTES).map_err(|_| UNAVAILABLE)?;
        save(&path, row.id.clone(), &watch)?;
        self.recheck_activity_receipt();
        self.reconcile_followed_save(&row, &path);
        self.dashboard.activity = ActivityWatch {
            selected: Some(label.to_owned()),
            pending: !delivered.is_terminal(),
            ..ActivityWatch::default()
        };
        Ok(())
    }

    /// On entering Activity or receiving a save update, consume a missed
    /// completion once. The returned label identifies the existing summary.
    /// Its phase remains authoritative, including an unknown outcome.
    ///
    /// # Errors
    /// Unavailable storage, a stale selection or an inactive Activity view.
    pub fn take_activity_completion(&mut self) -> Result<Option<String>, String> {
        let path = self.activity_index()?;
        let Some(data) = storage::read_index(&path, MAX_RECORD_BYTES).map_err(|_| UNAVAILABLE)?
        else {
            return Ok(None);
        };
        let selected: Selection = serde_json::from_slice(&data).map_err(|_| UNAVAILABLE)?;
        let label = selected.task.as_str().get(..8).ok_or(INVALID)?.to_owned();
        let row = self.activity_row(&label)?;
        if row.id != selected.task {
            return Err(INVALID.into());
        }
        let mut watch = self
            .core
            .tasks()
            .resume(&self.apps[&FILES].subject, &selected.task, &selected.cursor)
            .map_err(|_| INVALID)?;
        self.reconcile_followed_save(&row, &path);
        self.dashboard.activity.selected = Some(label.clone());
        self.dashboard.activity.pending = !row.is_terminal();
        let Some(completion) = watch.take_initial()? else {
            return Ok(None);
        };
        if !completion.is_terminal() {
            return Err(INVALID.into());
        }
        // Commit consumption before handing the label to the host.
        save(&path, selected.task, &watch)?;
        self.dashboard.activity.pending = false;
        Ok(Some(label))
    }
}
