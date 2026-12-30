use super::DENIED;
use crate::{Action, HostEvent, Workspace, FILES};
use cavetto_core::Subject;
use cavetto_scene_mutation::contract::EventPhase;
use serde_json::Value;

#[derive(Clone, Eq, PartialEq)]
pub(super) enum Intent {
    Access(String),
    Confirm(String),
    Dismiss(String),
    Save(String),
    Check(String),
}

#[derive(Clone, Eq, PartialEq)]
pub struct RemoteRequest {
    pub(super) intent: Intent,
    owner: Subject,
    revision: u64,
}

impl std::fmt::Debug for RemoteRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let intent = match &self.intent {
            Intent::Access(_) => "Access",
            Intent::Confirm(_) => "Confirm",
            Intent::Dismiss(_) => "Dismiss",
            Intent::Save(_) => "Save",
            Intent::Check(_) => "Check",
        };
        formatter
            .debug_struct("RemoteRequest")
            .field("intent", &intent)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl Workspace {
    pub(crate) fn remote_request(
        &self,
        owner: usize,
        event: &HostEvent,
        action: &Action,
    ) -> Result<Option<RemoteRequest>, String> {
        let (intent, button) = match action {
            Action::WebdavAccess { id } => (Intent::Access(id.clone()), "file-webdav-access"),
            Action::RemoteConfirm { id } => (Intent::Confirm(id.clone()), "file-remote-confirm"),
            Action::RemoteDismiss { id } => (Intent::Dismiss(id.clone()), "file-remote-dismiss"),
            Action::SaveRemote { id } => (Intent::Save(id.clone()), "save-remote-confirm"),
            Action::CheckRemote { id } => (Intent::Check(id.clone()), "file-check-remote"),
            _ => return Ok(None),
        };
        let node = self.scene.node(event.target_node_id).ok_or(DENIED)?;
        if owner != FILES
            || event.event_type != "click"
            || event.phase != EventPhase::Target
            || event.origin_node_id.is_some()
            || !self.scene.matches_surface_control(
                event.target_node_id,
                button,
                event.scene_revision,
            )
            || node.name != "button"
            || node.attrs.get("disabled").and_then(Value::as_bool) == Some(true)
        {
            return Err(DENIED.into());
        }
        let app = self.apps.get(&FILES).ok_or(DENIED)?;
        if !app.subject.is_live() || !self.remote_permitted(&intent) {
            return Err(DENIED.into());
        }
        Ok(Some(RemoteRequest {
            intent,
            owner: app.subject.clone(),
            revision: self.scene.revision().checked_add(1).ok_or(DENIED)?,
        }))
    }
}

impl RemoteRequest {
    pub(super) fn current(&self, workspace: &Workspace) -> bool {
        workspace.scene.revision() == self.revision
            && self.owner.is_live()
            && workspace
                .apps
                .get(&FILES)
                .is_some_and(|app| app.subject == self.owner && app.subject.is_live())
            && workspace.remote_permitted(&self.intent)
    }
}
