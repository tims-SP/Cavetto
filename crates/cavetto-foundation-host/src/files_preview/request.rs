use super::{images::ImageIntent, Removal, Workspace, BOARD, DENIED, FILES};
use crate::{Action, HostEvent, Subject};
use cavetto_scene_mutation::contract::EventPhase;
use serde_json::Value;

#[derive(Clone, Eq, PartialEq)]
pub(super) enum Intent {
    Preview(String),
    Close,
    Share(String),
    Open(String),
    Policy(u64),
    Confirm(String),
    Dismiss(String),
    Remove(Removal),
    Image(ImageIntent),
}

impl Intent {
    pub(super) fn role(&self) -> usize {
        match self {
            Self::Remove(_) => BOARD,
            Self::Image(image) => image.role(),
            _ => FILES,
        }
    }

    fn epoch<'a>(&self, workspace: &'a Workspace) -> Option<&'a str> {
        match self {
            Self::Remove(removal) => workspace.removal_epoch(removal),
            Self::Image(image) => workspace.image_epoch(image),
            _ if workspace.home_ready() => Some(&workspace.home_files.frame.as_ref()?.epoch),
            _ => None,
        }
    }
}

/// One action on a specific published frame. It cannot be constructed by JS.
#[derive(Clone, Eq, PartialEq)]
pub struct HomeTextRequest {
    pub(super) intent: Intent,
    owner: Subject,
    epoch: String,
    revision: u64,
}

impl std::fmt::Debug for HomeTextRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HomeTextRequest")
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl HomeTextRequest {
    pub(super) fn current(&self, workspace: &Workspace) -> bool {
        self.revision == workspace.scene.revision()
            && workspace.home_actor(self.intent.role()) == Some(&self.owner)
            && self.intent.epoch(workspace) == Some(self.epoch.as_str())
    }
}

impl Workspace {
    pub(crate) fn home_text_request(
        &self,
        owner: usize,
        event: &HostEvent,
        action: &Action,
    ) -> Result<Option<HomeTextRequest>, String> {
        let (intent, control) = match action {
            Action::PreviewHomeExport { id } => {
                (Intent::Preview(id.clone()), format!("file-preview-{id}"))
            }
            Action::CloseHomePreview {} => (Intent::Close, "file-preview-close".into()),
            Action::ShareHomeExport { id } => {
                (Intent::Share(id.clone()), format!("files-share-board-{id}"))
            }
            Action::OpenSharedText { id } => {
                (Intent::Open(id.clone()), format!("files-open-board-{id}"))
            }
            Action::SetFilesBoardSharing { generation } => (
                Intent::Policy(*generation),
                "files-board-sharing-policy".into(),
            ),
            Action::HomeConfirm { id } => (Intent::Confirm(id.clone()), "file-home-confirm".into()),
            Action::HomeDismiss { id } => (Intent::Dismiss(id.clone()), "file-home-dismiss".into()),
            Action::ReviewSharedTextRemoval { id, epoch } => (
                Intent::Remove(Removal::Review {
                    id: id.clone(),
                    epoch: epoch.clone(),
                }),
                "board-file-remove".into(),
            ),
            Action::ConfirmSharedTextRemoval { id, token } => (
                Intent::Remove(Removal::Confirm {
                    id: id.clone(),
                    token: token.clone(),
                }),
                "board-file-remove-confirm".into(),
            ),
            Action::CancelSharedTextRemoval { id, token } => (
                Intent::Remove(Removal::Cancel {
                    id: id.clone(),
                    token: token.clone(),
                }),
                "board-file-remove-cancel".into(),
            ),
            _ => match ImageIntent::from_action(action) {
                Some((intent, control)) => (Intent::Image(intent), control),
                None => return Ok(None),
            },
        };
        let node = self.scene.node(event.target_node_id).ok_or(DENIED)?;
        if owner != intent.role()
            || event.event_type != "click"
            || event.phase != EventPhase::Target
            || event.origin_node_id.is_some()
            || node.name != "button"
            || node.attrs.get("disabled") == Some(&Value::Bool(true))
            || !self.scene.matches_surface_control(
                event.target_node_id,
                &control,
                event.scene_revision,
            )
        {
            return Err(DENIED.into());
        }
        Ok(Some(HomeTextRequest {
            owner: self.home_actor(owner).ok_or(DENIED)?.clone(),
            epoch: intent.epoch(self).ok_or(DENIED)?.to_owned(),
            intent,
            revision: self.scene.revision().checked_add(1).ok_or(DENIED)?,
        }))
    }
}
