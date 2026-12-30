//! All presentation data is derived from the active bundled generations.
//! Names, relative paths and display IDs do not authorize content access.
use super::*;
use crate::{bundled_manifest, APPS};

impl Workspace {
    pub(super) fn home_role_current(&self, role: usize) -> bool {
        let Some(app) = self.apps.get(&role) else {
            return false;
        };
        match role {
            FILES => crate::remote::current_files_role(self, app.subject.version()),
            IMAGES => bundled_manifest(APPS[IMAGES]).is_ok_and(|manifest| {
                self.core.matches_active_package(
                    &app.subject,
                    &manifest,
                    b"images:images:foundation",
                ) == Ok(true)
            }),
            BOARD => bundled_manifest(APPS[BOARD]).is_ok_and(|manifest| {
                self.core.matches_active_package(
                    &app.subject,
                    &manifest,
                    b"staging-board:staging-board:foundation",
                ) == Ok(true)
            }),
            _ => false,
        }
    }

    pub(super) fn home_worker_current(&self, runtime: &Runtime, role: usize) -> bool {
        let binding = match role {
            FILES => &self.home_files.files,
            IMAGES => &self.home_files.images,
            BOARD => &self.home_files.board,
            _ => return false,
        };
        binding.as_ref().is_some_and(|binding| {
            self.apps.get(&role).is_some_and(|app| binding.current(app))
                && runtime
                    .subject(binding.target)
                    .is_ok_and(|worker| worker == &binding.worker)
        })
    }

    fn bind_home_actor(&self, runtime: &mut Runtime, role: usize) -> Option<Binding> {
        let app = self.apps.get(&role)?;
        let worker = runtime.subject(app.target).ok()?.clone();
        if !worker.is_live()
            || !app.subject.is_live()
            || !worker
                .app()
                .split_once(':')
                .is_some_and(|(name, _)| name == APPS[role])
        {
            return None;
        }
        if !self.home_role_current(role) {
            return None;
        }
        let (message, expected) = if role == FILES {
            ("files_home_protocol", json!({"version":1}))
        } else if role == IMAGES {
            ("images_share_protocol", json!({"version":1,"review":true}))
        } else {
            (
                "board_file_text_protocol",
                json!({"version":1,"openShared":true,"document":true}),
            )
        };
        let reply = runtime.message(app.target, &json!({"type":message})).ok()?;
        let remove = role == BOARD
            && reply == json!({"version":1,"openShared":true,"document":true,"remove":true});
        let supported = reply == expected || remove;
        let image_copies = role == BOARD
            && supported
            && runtime
                .message(app.target, &json!({"type":"board_item_protocol"}))
                .is_ok_and(|value| value == json!({"version":1,"remove":true}))
            && runtime
                .message(
                    app.target,
                    &json!({"type":"board_image_index","value":{"ids":[]}}),
                )
                .is_ok_and(|value| value == json!({"status":"ready","ids":[]}));
        Some(Binding {
            target: app.target,
            owner: app.subject.clone(),
            worker,
            supported,
            remove,
            image_copies,
        })
    }

    pub(crate) fn refresh_home_actors(&mut self, runtime: &mut Runtime, visible: &[usize]) {
        if !visible.contains(&IMAGES)
            || !self.image_role_ready(IMAGES)
            || !self.home_worker_current(runtime, IMAGES)
        {
            self.media.images.retire_copy_offer();
        }
        if !self.home_files.enabled
            || !self.dashboard.provider_management()
            || self.signed_save.is_some()
            || (!visible.contains(&FILES)
                && !visible.contains(&BOARD)
                && !visible.contains(&IMAGES))
        {
            self.home_files.leave();
            self.home_files.focus = None;
            self.home_files.removals = Removals::default();
            self.retire_image_selection();
            self.home_files.gallery = images::Gallery::default();
            return;
        }
        if !visible.contains(&IMAGES) {
            self.retire_image_selection();
        } else if !self.home_worker_current(runtime, IMAGES) {
            self.home_files.sender = images::Sender::default();
            self.home_files.images = self.bind_home_actor(runtime, IMAGES);
        }
        if !self.home_worker_current(runtime, FILES)
            && (visible.contains(&FILES) || visible.contains(&BOARD))
        {
            self.home_files.leave();
            self.home_files.focus = None;
            self.home_files.files = self.bind_home_actor(runtime, FILES);
        }
        if !self.home_worker_current(runtime, BOARD) {
            self.retire_image_selection();
            self.home_files.gallery = images::Gallery::default();
            self.home_files.removals = Removals::default();
            if self.home_files.board.take().is_some() {
                self.home_files.leave();
                self.home_files.focus = None;
            }
            self.home_files.board = self.bind_home_actor(runtime, BOARD);
        }
        if !visible.contains(&FILES) {
            self.home_files.leave();
        }
        if !visible.contains(&BOARD) {
            self.home_files.gallery = images::Gallery::default();
            self.home_files.removals = Removals::default();
            self.home_files.focus = None;
        }
    }

    pub(crate) fn home_files_payload(&mut self, payload: &mut Value) {
        if !self.home_ready()
            || !payload["listError"].is_null()
            || !payload["remoteReview"].is_null()
        {
            self.home_files.leave();
            return;
        }
        let Some(names) = payload["files"].as_array() else {
            self.home_files.leave();
            return;
        };
        if !self.home_files.frame.as_ref().is_some_and(|frame| {
            frame.names.len() == names.len() && frame.names.iter().zip(names).all(|(a, b)| b == a)
        }) {
            self.home_files.leave();
            let Ok(epoch) = self.home_files.next_id() else {
                return;
            };
            let Some(names) = names
                .iter()
                .map(|name| name.as_str().map(str::to_owned))
                .collect()
            else {
                return;
            };
            self.home_files.frame = Some(Frame { epoch, names });
        }
        let Some(owner) = self.home_actor(FILES).cloned() else {
            return;
        };
        let policy = self
            .home_actor(BOARD)
            .and_then(|_| self.core.data_dir(&owner).ok())
            .and_then(|root| Policy::read(&root).ok());
        if self.home_files.policy != policy {
            self.home_files.receipt = None;
            if let Some(selection) = &mut self.home_files.selected {
                selection.shared = None;
            }
            self.home_files.policy = policy;
        }
        if self
            .home_files
            .selected
            .as_ref()
            .is_some_and(|s| !s.text.is_current(&owner))
        {
            self.home_files.clear_selection();
            self.home_files.notice = Some("The selected file changed. Preview it again.".into());
        }
        if self
            .home_files
            .selected
            .as_ref()
            .and_then(|s| s.recipient.as_ref())
            .is_some_and(|recipient| !recipient.current(self))
        {
            if let Some(selection) = &mut self.home_files.selected {
                selection.recipient = None;
                selection.shared = None;
            }
            self.home_files.receipt = None;
        }
        if self.home_files.pending.as_ref().is_some_and(|review| {
            Instant::now() >= review.expires
                || match &review.decision {
                    Decision::Read(source) => !source.is_current(&owner),
                    Decision::Share {
                        selection,
                        policy: expected,
                    } => {
                        policy != Some(*expected)
                            || !self.home_files.selected.as_ref().is_some_and(|s| {
                                s.id == *selection && self.share_current(s, *expected)
                            })
                    }
                }
        }) {
            self.home_files.pending = None;
            self.home_files.notice = Some("This request expired. Select the file again.".into());
        }

        if let Some(frame) = &self.home_files.frame {
            payload["filePreviewEpoch"] = json!(frame.epoch);
        }
        if let Some(selected) = &self.home_files.selected {
            if let Some(text) = selected.text.text(&owner) {
                payload["filePreview"] = json!({"file":selected.file,"text":text});
            }
        }
        if let Some(policy) = policy {
            let mut sharing = json!({"generation":policy.generation,"blocked":policy.blocked});
            if let Some(selected) = self
                .home_files
                .selected
                .as_ref()
                .filter(|s| self.share_current(s, policy))
            {
                sharing["selection"] = json!(selected.id);
                if let Some((id, original)) = &selected.shared {
                    if *original == policy {
                        sharing["shared"] = json!(id);
                    }
                }
                if let Some(receipt) = &self.home_files.receipt {
                    sharing["receipt"] = receipt.clone();
                }
            }
            payload["fileSharing"] = sharing;
        }
        if let Some(review) = &self.home_files.pending {
            let step = match review.decision {
                Decision::Read(_) => "read",
                Decision::Share { .. } => "share",
            };
            payload["fileHomeReview"] = json!({"id":review.id,"step":step,"file":review.file});
        }
        if let Some(notice) = &self.home_files.notice {
            payload["filePreviewStatus"] = json!(notice);
        }
    }

    pub(crate) fn home_board_payload(&mut self, runtime: &mut Runtime, payload: &mut Value) {
        let focus = self.home_files.focus.take();
        if focus.is_some() {
            self.home_files.removals = Removals::default();
        }
        if self.home_actor(BOARD).is_none()
            || payload["storageDenied"] == true
            || payload["unavailable"] == true
        {
            self.home_files.removals = Removals::default();
            return;
        }
        let Ok(rows) = self.read_home_snapshots(runtime) else {
            self.home_files.removals = Removals::default();
            payload["fileSnapshotError"] = json!("Could not read shared texts. Reopen Board.");
            return;
        };
        if let Some(selected) = focus {
            if let Some((id, policy)) = &selected.shared {
                let policy_current = self
                    .home_actor(FILES)
                    .and_then(|owner| self.core.data_dir(owner).ok())
                    .and_then(|root| Policy::read(&root).ok())
                    == Some(*policy);
                if policy_current && self.share_current(&selected, *policy) {
                    let mut matches = rows
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|row| row["snapshotId"] == *id);
                    if matches.next().is_some_and(|row| {
                        self.home_actor(FILES)
                            .and_then(|owner| selected.text.text(owner))
                            .is_some_and(|text| row["text"] == text)
                    }) && matches.next().is_none()
                    {
                        payload["fileSnapshotFocus"] = json!(id);
                    }
                }
            }
        }
        self.home_files.removals.project(payload);
        payload["fileSnapshots"] = rows;
    }

    fn read_home_snapshots(&mut self, runtime: &mut Runtime) -> Result<Value, String> {
        let board = self.home_actor(BOARD).ok_or(DENIED)?.clone();
        let recipient = Recipient {
            board,
            lease: self.provider_storage(BOARD, ())?,
        };
        let root = self.core.data_dir(&recipient.board)?;
        let index = Index::snapshots(&root, false).map_err(|_| DENIED)?;
        let rows = if index.bytes().is_none() {
            json!([])
        } else {
            board::rows(runtime, self.apps[&BOARD].target, &index, |runtime| {
                self.home_worker_current(runtime, BOARD) && recipient.current(self)
            })?
        };
        self.display_removals(
            recipient,
            index,
            rows.as_array().is_some_and(|r| !r.is_empty()),
        )?;
        Ok(rows)
    }
}
