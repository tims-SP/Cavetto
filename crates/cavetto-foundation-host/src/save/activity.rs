//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md.
//! One explicit Files observation. Only the host can resolve a visible
//! Activity summary to a task. This never authorizes a save or a retry.

use super::{
    reconcile,
    storage::{self, PrivateSnapshot, Receipt},
    LastSave, SaveError, Status, TaskId, MAX_RECORD_BYTES,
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

// A custom profile may share the Files sandbox with another system root.
// The directory inode stays stable across atomic index replacements.
// Acquisition is nonblocking and leaves no lock file in private data.
#[cfg(target_os = "linux")]
fn lock_selection(index: &Path) -> Result<storage::LockedFile, String> {
    let directory =
        std::fs::File::open(index.parent().ok_or(UNAVAILABLE)?).map_err(|_| UNAVAILABLE)?;
    directory.try_lock().map_err(|_| UNAVAILABLE)?;
    Ok(storage::LockedFile::acquired(directory))
}

fn save(
    path: &Path,
    task: TaskId,
    watch: &Watch,
    previous: Option<&PrivateSnapshot>,
) -> Result<PrivateSnapshot, String> {
    let cursor = watch.cursor().map_err(|_| INVALID)?;
    let data = serde_json::to_vec(&Selection { task, cursor }).map_err(|_| UNAVAILABLE)?;
    let file = storage::write_private_checked_file(path, &data, || {
        // A resumed notification must not consume a different selection.
        if let Some(previous) = previous {
            previous.check()?;
        } else {
            storage::check_index(path, MAX_RECORD_BYTES)?;
        }
        Ok(())
    })
    .map_err(|_| UNAVAILABLE)?;
    PrivateSnapshot::published(path, file, data).map_err(|_| UNAVAILABLE.into())
}

struct Recovery {
    receipt: Receipt,
    approval: String,
    journal: PrivateSnapshot,
}

fn pinned_record(dir: &Path) -> Option<(LastSave, PrivateSnapshot)> {
    let journal = PrivateSnapshot::read(&dir.join(super::LAST_SAVE), MAX_RECORD_BYTES).ok()??;
    let record = serde_json::from_slice(journal.bytes()).ok()?;
    Some((record, journal))
}

impl Workspace {
    pub(crate) fn select_activity_row(&mut self, label: &str, revision: u64) {
        if self.follow_activity_task(label, revision).is_err() {
            self.dashboard.activity.error = true;
        }
    }

    pub(crate) fn restore_activity_row(&mut self) {
        // Entering Activity explicitly adopts the current private selection.
        self.dashboard.activity = ActivityWatch::default();
        self.refresh_activity_row();
    }

    pub(crate) fn refresh_activity_row(&mut self) {
        match self.take_activity_completion() {
            Ok(result) => {
                self.dashboard.activity.updated = result.is_some();
                self.dashboard.activity.error = false;
            }
            Err(_) => {
                self.dashboard.activity = ActivityWatch {
                    error: true,
                    ..ActivityWatch::default()
                };
            }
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
        let current = self.apps.get(&FILES).and_then(|files| {
            let dir = self.core.data_dir(&files.subject).ok()?;
            let (record, journal) = pinned_record(&dir)?;
            (record.file == *file && record.sha256 == *sha256).then_some((
                &files.subject,
                record,
                journal,
            ))
        });
        let valid = match current {
            // The selected history row can disappear or change independently
            // of the latest Files result. Recheck the original publication
            // before looking at the selection, even if its cursor is invalid.
            Some((_, record, journal))
                if recovered && (record.binding.is_some() || self.recovered_task.is_some()) =>
            {
                let task = self.recovered_task.clone();
                record.bytes == Some(*bytes)
                    && self
                        .verified_recovery(record, task.as_ref())
                        .is_some_and(|(_, approval)| {
                            journal.check().is_ok() && self.save_recovery_access() == Some(approval)
                        })
            }
            Some((provider, record, journal))
                if self.root.symlink_metadata().is_ok_and(|m| m.is_dir()) =>
            {
                // Legacy Workspace::start has its own explicit library root.
                let authorized = record.binding.is_none()
                    || matches!(
                        record.bound_status(&mut self.core, &self.root, provider),
                        Some(Status::Succeeded(_))
                    );
                authorized
                    && match reconcile(&self.root, record) {
                        Receipt::Saved { bytes: n, .. } => !recovered && n == *bytes,
                        Receipt::Recovered { bytes: n, .. } => recovered && n == *bytes,
                        _ => false,
                    }
                    && journal.check().is_ok()
            }
            _ => false,
        };
        if !valid {
            // Losing confirmation does not transfer ownership to another row.
            self.receipt = Some(Receipt::Unknown);
            self.status = "Save result unknown. Check Files.".into();
        }
    }

    // Only a current selection of the original task can initiate recovery.
    fn followed_save_candidate(&mut self, row: &Snapshot, index: &Path) -> Option<Recovery> {
        if self.saving()
            || self.reconnected_save.is_some()
            || self.recovered_task.as_ref().is_some_and(|id| id != &row.id)
            || !matches!(self.receipt, Some(Receipt::Unknown))
            || !matches!(row.status, Status::Failed(SaveError::UnknownOutcome))
        {
            return None;
        }
        let (record, journal) = pinned_record(index.parent()?)?;
        let (receipt, approval) = self.verified_recovery(record, Some(&row.id))?;
        Some(Recovery {
            receipt,
            approval,
            journal,
        })
    }

    fn publish_recovery(&mut self, row: &Snapshot, candidate: Option<Recovery>) {
        let Some(Recovery {
            receipt,
            approval,
            journal,
        }) = candidate
        else {
            return;
        };
        if journal.check().is_err() || self.save_recovery_access() != Some(approval) {
            return;
        }
        self.receipt = Some(receipt);
        self.recovered_task = Some(row.id.clone());
        if cfg!(target_os = "linux") && self.status == "Save result unknown. Check Files." {
            self.status = "Recovered file. Check Files.".into();
        }
    }

    // Reading the local copy requires both the original binding and the
    // live decision. A history cursor or picker result cannot grant access.
    fn verified_recovery(
        &mut self,
        record: LastSave,
        task: Option<&TaskId>,
    ) -> Option<(Receipt, String)> {
        if self.root != self.core.home_root()
            || !self.root.symlink_metadata().is_ok_and(|m| m.is_dir())
        {
            return None;
        }
        let binding = record.binding.as_ref()?;
        if task.is_some_and(|id| id != &binding.task) {
            return None;
        }
        // Core reports an explicit unknown after publication if sync or
        // read-back fails. An intent alone could precede an ordinary conflict.
        let explicit_unknown = cfg!(target_os = "linux")
            && task.is_some()
            && matches!(record.result, Some(Receipt::Unknown));
        let provider = &self.apps[&FILES].subject;
        let status = if explicit_unknown {
            record.check_binding(&mut self.core, &self.root, provider, None)
        } else {
            record.bound_status(&mut self.core, &self.root, provider)
        };
        if !matches!(status, Some(Status::Failed(SaveError::UnknownOutcome))) {
            return None;
        }
        let expected = binding.access.as_ref()?;
        let access = self.save_recovery_access()?;
        if &access != expected {
            return None;
        }
        let receipt = match reconcile(&self.root, record) {
            Receipt::Saved {
                file,
                sha256,
                bytes,
            } if !explicit_unknown => Receipt::Recovered {
                file,
                sha256,
                bytes,
            },
            verified @ Receipt::Recovered { .. } if explicit_unknown => verified,
            _ => return None,
        };
        if self.save_recovery_access()? != access {
            return None;
        }
        #[cfg(test)]
        AFTER_BOUND_VERIFICATION.with(|hook| {
            if let Some(exit) = hook.take() {
                exit();
            }
        });
        Some((receipt, access))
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

    fn activity_checkpoint(&mut self) -> Result<(PathBuf, Option<storage::LockedFile>), String> {
        let checkpoint = self.activity_index().and_then(|path| {
            #[cfg(target_os = "linux")]
            let guard = Some(lock_selection(&path)?);
            #[cfg(not(target_os = "linux"))]
            let guard = None;
            Ok((path, guard))
        });
        // Validate an earlier confirmation even for an invalid selection.
        // A successful guard covers both the old receipt and any replacement.
        self.recheck_activity_receipt();
        checkpoint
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
        let (path, _guard) = self.activity_checkpoint()?;
        let row = self.activity_row(label)?;
        let mut watch = self
            .core
            .tasks()
            .watch(&self.apps[&FILES].subject, &row.id)
            .map_err(|_| INVALID)?;
        let delivered = watch.take_initial()?.ok_or(INVALID)?;
        if delivered.id != row.id || delivered.revision != revision {
            return Err(INVALID.into());
        }
        let cursor = save(&path, row.id, &watch, None)?;
        let candidate = self.followed_save_candidate(&delivered, &path);
        cursor.check().map_err(|_| INVALID)?;
        self.publish_recovery(&delivered, candidate);
        self.dashboard.activity = ActivityWatch {
            selected: Some(label.to_owned()),
            pending: (!delivered.is_terminal()).then_some(delivered.id),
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
        let (path, _guard) = self.activity_checkpoint()?;
        let pending = self.dashboard.activity.pending.as_ref();
        let Some(cursor) =
            PrivateSnapshot::read(&path, MAX_RECORD_BYTES).map_err(|_| UNAVAILABLE)?
        else {
            return if pending.is_some() {
                Err(INVALID.into())
            } else {
                Ok(None)
            };
        };
        let selected: Selection =
            serde_json::from_slice(cursor.bytes()).map_err(|_| UNAVAILABLE)?;
        // The directory lock cannot detect a selection replaced before this
        // refresh. Never spend another row's cursor on the pending delivery.
        if pending.is_some_and(|id| id != &selected.task) {
            return Err(INVALID.into());
        }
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
        // History can predate a completion delivered at the watch boundary.
        let completion = watch.take_initial()?;
        let observed = completion.as_ref().unwrap_or(&row);
        if observed.id != selected.task || (completion.is_some() && !observed.is_terminal()) {
            return Err(INVALID.into());
        }
        // Keep verification before the crash boundary. Until consumption
        // commits, neither a recovered receipt nor a new selection is visible.
        let candidate = self.followed_save_candidate(observed, &path);
        let cursor = if completion.is_some() {
            save(&path, selected.task, &watch, Some(&cursor))?
        } else {
            cursor
        };
        cursor.check().map_err(|_| INVALID)?;
        self.publish_recovery(observed, candidate);
        self.dashboard.activity.selected = Some(label.clone());
        self.dashboard.activity.pending = (!observed.is_terminal()).then(|| observed.id.clone());
        Ok(completion.map(|_| label))
    }
}
