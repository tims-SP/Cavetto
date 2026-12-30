use super::{Workspace, DENIED, FILES};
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
            && workspace.home_ready()
            && workspace.home_actor(FILES) == Some(&self.owner)
            && workspace
                .home_files
                .frame
                .as_ref()
                .is_some_and(|frame| frame.epoch == self.epoch)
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
            _ => return Ok(None),
        };
        let node = self.scene.node(event.target_node_id).ok_or(DENIED)?;
        if owner != FILES
            || !self.home_ready()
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
            intent,
            owner: self.home_actor(FILES).ok_or(DENIED)?.clone(),
            epoch: self.home_files.frame.as_ref().ok_or(DENIED)?.epoch.clone(),
            revision: self.scene.revision().checked_add(1).ok_or(DENIED)?,
        }))
    }
}
