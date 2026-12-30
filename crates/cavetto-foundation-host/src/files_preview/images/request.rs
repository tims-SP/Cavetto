//! Map application intents to the exact controls in the authenticated scene.
use super::*;
use crate::Action;

#[derive(Clone, Eq, PartialEq)]
pub(in crate::files_preview) enum ImageIntent {
    Share {
        selection: String,
        generation: u64,
        reply: Option<(String, bool)>,
    },
    Locate(String),
    Copy(String),
    Open(String),
    Close,
    Remove(Removal),
}

impl ImageIntent {
    pub(in crate::files_preview) fn role(&self) -> usize {
        if matches!(self, Self::Share { .. } | Self::Locate(_) | Self::Copy(_)) {
            IMAGES
        } else {
            BOARD
        }
    }

    pub(in crate::files_preview) fn from_action(action: &Action) -> Option<(Self, String)> {
        let (intent, control) = match action {
            Action::ImagesShareItem {
                selection,
                generation,
            } => (
                Self::Share {
                    selection: selection.clone(),
                    generation: *generation,
                    reply: None,
                },
                format!("image-share-board-{generation}-{selection}"),
            ),
            Action::ImagesConfirmShare {
                selection,
                generation,
                request,
            }
            | Action::ImagesCancelShare {
                selection,
                generation,
                request,
            } => {
                let confirm = matches!(action, Action::ImagesConfirmShare { .. });
                let operation = if confirm { "confirm" } else { "cancel" };
                (
                    Self::Share {
                        selection: selection.clone(),
                        generation: *generation,
                        reply: Some((request.clone(), confirm)),
                    },
                    format!("image-share-board-{operation}-{generation}-{selection}-{request}"),
                )
            }
            Action::ImagesExport { id, copy: true } => {
                (Self::Copy(id.clone()), "image-export-copy".into())
            }
            Action::ImagesOpenShared { id } => {
                (Self::Locate(id.clone()), format!("image-open-board-{id}"))
            }
            Action::BoardOpenSnapshot { kind, id } if kind == "image-item" => (
                Self::Open(id.clone()),
                format!("board-snapshot-image-item-{id}"),
            ),
            Action::BoardCloseSnapshot {} => (Self::Close, "board-close-snapshot".into()),
            Action::ReviewBoardItemRemoval { kind, id, epoch } if kind == "image-item" => (
                Self::Remove(Removal::Review {
                    id: id.clone(),
                    epoch: epoch.clone(),
                }),
                "board-item-remove".into(),
            ),
            Action::ConfirmBoardItemRemoval { kind, id, token } if kind == "image-item" => (
                Self::Remove(Removal::Confirm {
                    id: id.clone(),
                    token: token.clone(),
                }),
                "board-item-remove-confirm".into(),
            ),
            Action::CancelBoardItemRemoval { kind, id, token } if kind == "image-item" => (
                Self::Remove(Removal::Cancel {
                    id: id.clone(),
                    token: token.clone(),
                }),
                "board-item-remove-cancel".into(),
            ),
            _ => return None,
        };
        Some((intent, control))
    }
}

impl Workspace {
    // A stale file is rejected before a desktop request is created. Publish
    // its retirement so the user can close a changed preview or retry.
    pub(crate) fn image_action_changed(&self, owner: usize, action: &Action) -> bool {
        match (owner, action) {
            (IMAGES, Action::ImagesConfirmShare { .. } | Action::ImagesCancelShare { .. }) => {
                self.image_approval_expired()
            }
            (IMAGES, Action::ImagesOpenShared { id }) => self.shortcut_changed(id),
            (
                BOARD,
                Action::BoardCloseSnapshot {}
                | Action::ReviewBoardItemRemoval { .. }
                | Action::ConfirmBoardItemRemoval { .. }
                | Action::CancelBoardItemRemoval { .. },
            ) => self.image_removal_expired() || self.open_preview_changed(),
            _ => false,
        }
    }

    pub(in crate::files_preview) fn image_epoch(&self, intent: &ImageIntent) -> Option<&str> {
        // An export to Home does not read or require Board.
        if let ImageIntent::Copy(id) = intent {
            return if self.image_role_ready(IMAGES) && !self.storage_expired() {
                self.media.images.copy_digest(id)
            } else {
                None
            };
        }
        if !self.image_controls_ready(intent.role()) {
            return None;
        }
        match intent {
            ImageIntent::Share {
                selection,
                generation,
                reply,
            } => self.sender_epoch(
                selection,
                *generation,
                reply.as_ref().map(|(token, _)| token.as_str()),
            ),
            ImageIntent::Locate(id) => self.image_shortcut_epoch(id),
            _ => self.gallery_epoch(intent),
        }
    }

    pub(in crate::files_preview) fn apply_image_intent(
        &mut self,
        runtime: &mut Runtime,
        intent: ImageIntent,
    ) {
        match intent {
            ImageIntent::Share { reply, .. } => self.apply_image_share(runtime, reply),
            ImageIntent::Locate(_) => self.locate_image(runtime),
            ImageIntent::Copy(id) => {
                self.retire_image_selection();
                let result = self
                    .provider_storage(IMAGES, ())
                    .and_then(|lease| self.export_image(runtime, &id, true, lease));
                if result.is_err() {
                    self.media.images.retire_copy_offer();
                    self.media.images.status =
                        "Could not confirm this copy. Check Files before exporting again.".into();
                    self.status = self.media.images.status.clone();
                }
            }
            other => self.apply_image_view(runtime, other),
        }
    }
}
