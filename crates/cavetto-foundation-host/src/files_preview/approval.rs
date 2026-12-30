//! Consume one action authenticated by the desktop window. Neither previous
//! save approvals nor the system file picker grant access to this selection.
use super::*;
use std::time::Duration;

pub(super) const REVIEW_TIME: Duration = Duration::from_secs(65);

impl Frame {
    fn name(&self, id: &str) -> Option<&str> {
        let (epoch, position) = id.split_once(':')?;
        let index: usize = position.parse().ok()?;
        if self.epoch != epoch || position != index.to_string() {
            return None;
        }
        let name = self.names.get(index)?;
        crate::storage::home_text_export(name).then_some(name)
    }
}

impl Workspace {
    /// Consume a request delivered by the trusted native input dispatcher.
    ///
    /// # Errors
    /// Rejects a stale control or a failed state publication.
    pub fn apply_home_text(
        &mut self,
        runtime: &mut Runtime,
        request: HomeTextRequest,
    ) -> Result<(), String> {
        let role = request.intent.role();
        if !request.current(self)
            || !self.home_worker_current(runtime, role)
            || !self.home_role_current(role)
        {
            return Err(DENIED.into());
        }
        if self.handle_home_text(runtime, request.intent).is_err() {
            self.home_files.clear_selection();
            self.home_files.notice = Some("Could not use this file. Select it again.".into());
        }
        let result = self.publish(runtime);
        // A shortcut belongs only to the attempted navigation. Never retain
        // it through a failed publication for a different Board visit.
        self.home_files.focus = None;
        self.finish_image_focus(result.is_ok());
        result
    }

    fn handle_home_text(&mut self, runtime: &mut Runtime, intent: Intent) -> Result<(), String> {
        let owner = self.home_actor(intent.role()).ok_or(DENIED)?.clone();
        let needs_board = matches!(
            intent,
            Intent::Share(_) | Intent::Open(_) | Intent::Policy(_)
        ) || (matches!(intent, Intent::Confirm(_))
            && self
                .home_files
                .pending
                .as_ref()
                .is_some_and(|review| matches!(review.decision, Decision::Share { .. })));
        if needs_board
            && (!self.home_worker_current(runtime, BOARD) || !self.home_role_current(BOARD))
        {
            return Err(DENIED.into());
        }
        match intent {
            Intent::Remove(action) => self.apply_removal(runtime, action),
            Intent::Image(action) => self.apply_image_intent(runtime, action),
            Intent::Close => self.home_files.clear_selection(),
            Intent::Preview(id) => {
                self.home_files.clear_selection();
                let file = self
                    .home_files
                    .frame
                    .as_ref()
                    .and_then(|frame| frame.name(&id))
                    .ok_or(DENIED)?
                    .to_owned();
                let source = self.core.review_home_text(&owner, &file)?;
                self.home_files.pending = Some(Review {
                    id: self.home_files.next_id()?,
                    file,
                    decision: Decision::Read(source),
                    expires: Instant::now() + REVIEW_TIME,
                });
            }
            Intent::Share(id) => {
                let policy = self.home_files.policy.ok_or(DENIED)?;
                let selected = self.home_files.selected.as_ref().ok_or(DENIED)?;
                if selected.id != id
                    || !self.share_current(selected, policy)
                    || Policy::read(&self.core.data_dir(&owner)?).ok() != Some(policy)
                {
                    return Err(DENIED.into());
                }
                let file = selected.file.clone();
                self.home_files.receipt = None;
                self.home_files.notice = None;
                self.home_files.selected.as_mut().ok_or(DENIED)?.shared = None;
                self.home_files.pending = Some(Review {
                    id: self.home_files.next_id()?,
                    file,
                    decision: Decision::Share {
                        selection: id,
                        policy,
                    },
                    expires: Instant::now() + REVIEW_TIME,
                });
            }
            Intent::Dismiss(id) => {
                let pending = self.home_files.pending.take().ok_or(DENIED)?;
                if pending.id != id {
                    return Err(DENIED.into());
                }
                match pending.decision {
                    Decision::Read(_) => {
                        self.home_files.notice = Some("File preview cancelled.".into())
                    }
                    Decision::Share { .. } => {
                        self.home_files.receipt = Some(json!({"status":"denied"}))
                    }
                }
            }
            Intent::Confirm(id) => {
                let pending = self.home_files.pending.take().ok_or(DENIED)?;
                if pending.id != id || Instant::now() >= pending.expires {
                    return Err(DENIED.into());
                }
                match pending.decision {
                    Decision::Read(source) => {
                        let text = source.confirm(&owner)?;
                        let recipient = self.home_actor(BOARD).and_then(|board| {
                            Some(Recipient {
                                board: board.clone(),
                                lease: self.provider_storage(BOARD, ()).ok()?,
                            })
                        });
                        self.home_files.selected = Some(Selection {
                            id,
                            file: pending.file,
                            text,
                            recipient,
                            shared: None,
                        });
                    }
                    Decision::Share { selection, policy } => {
                        let snapshot = self.home_files.snapshot_id(&id)?;
                        let receipt = self
                            .append_home_text(runtime, &selection, policy, &snapshot)
                            .unwrap_or_else(|_| json!({"status":"failed"}));
                        if receipt["status"] == "received" {
                            self.home_files.selected.as_mut().ok_or(DENIED)?.shared =
                                Some((snapshot, policy));
                        }
                        self.home_files.receipt = Some(receipt);
                    }
                }
            }
            Intent::Policy(generation) => {
                let policy = self
                    .home_files
                    .policy
                    .filter(|p| p.generation == generation)
                    .ok_or(DENIED)?;
                self.home_files.pending = None;
                self.home_files.receipt = None;
                if let Some(selected) = &mut self.home_files.selected {
                    selected.shared = None;
                }
                let board = self.home_actor(BOARD).ok_or(DENIED)?;
                policy
                    .toggle(&self.core.data_dir(&owner)?, || {
                        self.home_ready() && self.home_actor(BOARD) == Some(board)
                    })
                    .map_err(|_| DENIED)?;
                self.home_files.notice = Some(
                    if policy.blocked {
                        "Files can request permission to share with Board."
                    } else {
                        "Files sharing with Board blocked."
                    }
                    .into(),
                );
            }
            Intent::Open(id) => {
                let selected = self.home_files.selected.as_ref().ok_or(DENIED)?;
                let (expected, policy) = selected.shared.as_ref().ok_or(DENIED)?;
                if *expected != id
                    || !self.share_current(selected, *policy)
                    || Policy::read(&self.core.data_dir(&owner)?).ok() != Some(*policy)
                {
                    return Err(DENIED.into());
                }
                self.open_app(BOARD)?;
                self.home_files.focus = self.home_files.selected.take();
                self.home_files.clear_selection();
            }
        }
        Ok(())
    }

    fn append_home_text(
        &self,
        runtime: &mut Runtime,
        id: &str,
        policy: Policy,
        snapshot: &str,
    ) -> Result<Value, String> {
        let owner = self.home_actor(FILES).ok_or(DENIED)?;
        let selected = self.home_files.selected.as_ref().ok_or(DENIED)?;
        if selected.id != id || !self.share_current(selected, policy) {
            return Err(DENIED.into());
        }
        let recipient = selected.recipient.as_ref().ok_or(DENIED)?;
        let guard = policy
            .guard(&self.core.data_dir(owner)?)
            .map_err(|_| DENIED)?;
        let root = self.core.data_dir(&recipient.board)?;
        let index = Index::snapshots(&root, true).map_err(|_| DENIED)?;
        let active = |runtime: &Runtime| {
            self.home_ready()
                && self.home_worker_current(runtime, FILES)
                && self.home_worker_current(runtime, BOARD)
                && guard.current()
                && self.share_current(selected, policy)
        };
        board::append(
            runtime,
            self.apps[&BOARD].target,
            &index,
            snapshot,
            selected.text.text(owner).ok_or(DENIED)?,
            active,
        )
    }
}
