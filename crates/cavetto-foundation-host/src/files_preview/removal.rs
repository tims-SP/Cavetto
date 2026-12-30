//! A removal belongs to Board's own document and storage grant. Files'
//! preview and transfer grants cannot authorize removal or be required for it.
use super::*;

#[derive(Clone, Eq, PartialEq)]
pub(super) enum Removal {
    Review { id: String, epoch: String },
    Confirm { id: String, token: String },
    Cancel { id: String, token: String },
}

#[derive(Default)]
pub(super) struct Removals {
    view: Option<View>,
    status: Option<&'static str>,
}

struct View {
    epoch: String,
    recipient: Recipient,
    document: Index,
    pending: Option<Pending>,
}

struct Pending {
    id: String,
    text: String,
    token: String,
    expires: Instant,
}

impl Removals {
    pub(super) fn project(&self, payload: &mut Value) {
        if let Some(view) = &self.view {
            payload["fileSnapshotEpoch"] = json!(view.epoch);
            if let Some(pending) = &view.pending {
                payload["fileSnapshotRemoval"] = json!({"id":pending.id,"token":pending.token});
            }
        }
        if let Some(status) = self.status {
            payload["fileSnapshotRemovalStatus"] = json!(status);
        }
    }
}

impl Workspace {
    fn removal_ready(&self) -> bool {
        self.dashboard.section == crate::workspace::Section::Home
            && (self.active == BOARD || self.companion() == Some(BOARD))
            && self.picker.is_none()
            && self.library.request.is_none()
            && !self.saving()
            && !self.remote.checking()
            && self
                .home_files
                .board
                .as_ref()
                .is_some_and(|binding| binding.remove)
            && self.home_actor(BOARD).is_some()
    }

    pub(super) fn display_removals(
        &mut self,
        recipient: Recipient,
        index: Index,
        nonempty: bool,
    ) -> Result<(), String> {
        if !self.removal_ready() || !recipient.current(self) {
            self.home_files.removals = Removals::default();
            return Ok(());
        }
        if let Some(view) = self.home_files.removals.view.as_ref() {
            if nonempty
                && view.recipient.current(self)
                && view
                    .pending
                    .as_ref()
                    .is_none_or(|pending| Instant::now() < pending.expires)
                && view.document.same_revision(&index)
            {
                return Ok(());
            }
            self.home_files.removals.status = view.pending.is_some().then_some("changed");
            self.home_files.removals.view = None;
        }
        if nonempty {
            self.home_files.removals.view = Some(View {
                epoch: self.home_files.next_id()?,
                recipient,
                document: index.displayed().map_err(|_| DENIED)?,
                pending: None,
            });
        }
        Ok(())
    }

    pub(super) fn removal_epoch(&self, action: &Removal) -> Option<&str> {
        let view = self.home_files.removals.view.as_ref()?;
        if !self.removal_ready() || !view.recipient.current(self) || !view.document.current() {
            return None;
        }
        let matches = match action {
            Removal::Review { epoch, .. } => epoch == &view.epoch,
            Removal::Confirm { id, token } | Removal::Cancel { id, token } => {
                view.pending.as_ref().is_some_and(|pending| {
                    id == &pending.id && token == &pending.token && Instant::now() < pending.expires
                })
            }
        };
        matches.then_some(view.epoch.as_str())
    }

    // Called only after authenticating the exact frame, action, and owner.
    pub(super) fn apply_removal(&mut self, runtime: &mut Runtime, action: Removal) {
        let Some(mut view) = self.home_files.removals.view.take() else {
            return;
        };
        self.home_files.removals.status = None;
        match action {
            Removal::Review { id, .. } => {
                let Ok(text) = board::selected_text(&view.document, &id) else {
                    self.home_files.removals.status = Some("changed");
                    return;
                };
                let Ok(token) = self.home_files.next_id() else {
                    self.home_files.removals.status = Some("failed");
                    return;
                };
                view.pending = Some(Pending {
                    id,
                    text,
                    token,
                    expires: Instant::now() + approval::REVIEW_TIME,
                });
                self.home_files.removals.view = Some(view);
            }
            Removal::Cancel { .. } => {
                view.pending = None;
                self.home_files.removals.view = Some(view);
            }
            Removal::Confirm { .. } => {
                // Even an unconfirmed publication may have shifted ordinals.
                self.home_files.receipt = None;
                if let Some(selection) = &mut self.home_files.selected {
                    selection.shared = None;
                }
                self.home_files.removals.status = Some(match self.remove_copy(runtime, &view) {
                    Ok(()) => "removed",
                    Err(status) => status,
                });
            }
        }
    }

    fn remove_copy(&self, runtime: &mut Runtime, view: &View) -> Result<(), &'static str> {
        let pending = view.pending.as_ref().ok_or("changed")?;
        let root = self
            .core
            .data_dir(&view.recipient.board)
            .map_err(|_| "changed")?;
        let index = Index::snapshots(&root, true).map_err(|_| "failed")?;
        if !view.document.same_revision(&index) {
            return Err("changed");
        }
        board::remove(
            runtime,
            self.apps[&BOARD].target,
            &index,
            &pending.id,
            &pending.text,
            |runtime| {
                Instant::now() < pending.expires
                    && self.removal_ready()
                    && view.recipient.current(self)
                    && self.home_worker_current(runtime, BOARD)
                    && self.home_role_current(BOARD)
            },
        )
        .map_err(|_| "failed")
    }
}
