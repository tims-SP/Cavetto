//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md.
//! One explicit Files observation. Only the host can resolve a visible
//! Activity summary to a task. This never authorizes a save or a retry.

use super::{storage, TaskId, MAX_RECORD_BYTES};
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
        self.dashboard.activity = ActivityWatch::default();
        match self.take_activity_completion() {
            Ok(result) => self.dashboard.activity.updated = result.is_some(),
            Err(_) => self.dashboard.activity.error = true,
        }
    }

    fn activity_index(&self) -> Result<PathBuf, String> {
        let files = self.apps.get(&FILES).ok_or(INVALID)?;
        if self.dashboard.section != Section::Activity || files.subject.app() != APPS[FILES] {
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
        save(&path, row.id, &watch)?;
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
