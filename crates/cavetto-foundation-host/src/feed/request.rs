//! Turn the current painted Reader action into one typed request.
//! Repeat admission checks when the native dispatcher consumes it. The
//! dedicated installation and resource adapters retain their own decisions.
use super::{
    resources, upgrade, Action, EventPhase, HostEvent, LibraryError, Runtime, Selection, Status,
    Subject, Value, Workspace, DENIED, READER,
};
use cavetto_core::file_import::{feed_limit, opml_limit, LibraryAction};

#[derive(Clone, Eq, PartialEq)]
pub(super) enum Intent {
    Install(upgrade::Gesture),
    Resource(resources::Request),
    Open,
    OpenOpml,
    ConfirmOpml { token: String, catalog: Value },
    #[cfg(target_os = "linux")]
    RemoveOpml { token: String, index: usize },
    CancelOpml,
    ExportOpml { name: String },
}

// A selection can contain a private document. Keep the same diagnostic
// names as the data-free variants without printing the associated values.
impl std::fmt::Debug for Intent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Install(gesture) => f.debug_tuple("Install").field(gesture).finish(),
            Self::Resource(request) => f.debug_tuple("Resource").field(request).finish(),
            Self::Open => f.write_str("Open"),
            Self::OpenOpml => f.write_str("OpenOpml"),
            Self::ConfirmOpml { .. } => f.write_str("ConfirmOpml"),
            #[cfg(target_os = "linux")]
            Self::RemoveOpml { .. } => f.write_str("RemoveOpml"),
            Self::CancelOpml => f.write_str("CancelOpml"),
            Self::ExportOpml { .. } => f.write_str("ExportOpml"),
        }
    }
}

/// A one-use intent bound to one live Reader and one painted revision. Only
/// the native input dispatcher can complete it after checking OS provenance.
#[derive(Clone, Eq, PartialEq)]
pub struct FeedRequest {
    pub(super) intent: Intent,
    pub(super) caller: Subject,
    pub(super) revision: u64,
}

impl std::fmt::Debug for FeedRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FeedRequest")
            .field("intent", &self.intent)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl Workspace {
    pub(super) fn accepts_feed_intent(&self, intent: &Intent) -> bool {
        self.reader_active()
            && !self.saving()
            && self.picker.is_none()
            && self.library.request.is_none()
            && !self.feed.selecting()
            && !self.access.reviewing()
            && self.apps[&READER].subject.is_live()
            && (!self.feed.resources.busy()
                || matches!(intent, Intent::Resource(r) if r.cancels_read()))
            && match intent {
                Intent::Open => self.feed.review.is_none() && self.can_open_feed(),
                Intent::Resource(_) => !self.feed.session_only() && self.feed.review.is_none(),
                Intent::OpenOpml
                | Intent::ConfirmOpml { .. }
                | Intent::CancelOpml
                | Intent::ExportOpml { .. } => self.feed.review.is_none() && self.can_select_feed(),
                #[cfg(target_os = "linux")]
                Intent::RemoveOpml { token, index } => {
                    self.feed.review.is_none()
                        && self.can_select_feed()
                        && self.feed.opml.can_remove(&self.apps[&READER].subject, token, *index)
                }
                Intent::Install(gesture) => self.accepts_upgrade(*gesture),
            }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn sync_opml_removal(&mut self, runtime: &Runtime) -> bool {
        if self.feed.opml.removable() && self.accepts_feed_intent(&Intent::OpenOpml) {
            let reader = &self.apps[&READER];
            if let Ok(vm) = runtime.subject(reader.target) {
                return self.feed.opml.bind_removal(&reader.subject, vm);
            }
        }
        self.feed.opml.retire_removal()
    }

    pub(crate) fn reader_request(
        &self,
        owner: usize,
        event: &HostEvent,
        action: &Action,
    ) -> Result<Option<FeedRequest>, String> {
        let resource_button;
        let (intent, button) =
            if let Some((request, id)) = self.resource_request(owner, event, action)? {
                resource_button = id;
                (Intent::Resource(request), resource_button.as_str())
            } else if let Some((gesture, button)) = upgrade::Gesture::binding(action) {
                (Intent::Install(gesture), button)
            } else {
                match action {
                    Action::OpenFeed {} => (Intent::Open, "reader-open-feed"),
                    Action::OpenOpml {} => (Intent::OpenOpml, "reader-open-opml"),
                    Action::ConfirmOpml { token, catalog } => (
                        Intent::ConfirmOpml {
                            token: token.clone(),
                            catalog: catalog.clone(),
                        },
                        "reader-confirm-opml",
                    ),
                    #[cfg(target_os = "linux")]
                    Action::RemoveOpml { token, index } => {
                        resource_button = format!("reader-directory-remove-confirm-{index}");
                        (
                            Intent::RemoveOpml { token: token.clone(), index: *index },
                            resource_button.as_str(),
                        )
                    }
                    Action::CancelOpml {} => (Intent::CancelOpml, "reader-cancel-opml"),
                    Action::ExportOpml { name } => (
                        Intent::ExportOpml { name: name.clone() },
                        "reader-export-opml",
                    ),
                    _ => return Ok(None),
                }
            };
        let node = self.scene.node(event.target_node_id).ok_or(DENIED)?;
        if owner != READER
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
            || !self.accepts_feed_intent(&intent)
        {
            return Err(DENIED.into());
        }
        Ok(Some(FeedRequest {
            caller: self.apps[&READER].subject.clone(),
            intent,
            revision: self.scene.revision().checked_add(1).ok_or(DENIED)?,
        }))
    }

    fn begin_feed_selection(&self, request: &FeedRequest) -> Result<Selection, LibraryError> {
        #[cfg(any(target_os = "ios", test))]
        if let (Intent::Open, Some(begin)) = (&request.intent, &self.feed.ios_picker) {
            // Dispatch advanced the Workspace once. Rune still owns the clicked frame.
            let painted = request
                .revision
                .checked_sub(1)
                .ok_or(LibraryError::Denied)?;
            return begin(&self.core, &request.caller, painted).map(Selection::Reader);
        }
        let action = LibraryAction::ReadOnly(if request.intent == Intent::OpenOpml {
            opml_limit
        } else {
            feed_limit
        });
        self.core
            .begin_library_request(&request.caller, action)
            .map(Selection::System)
    }

    /// Consume one authenticated native gesture. Reviewing an update does
    /// not open a file or ask the OS for access to any directory.
    ///
    /// # Errors
    /// Rejects stale, foreign or unavailable requests and failed transitions.
    pub fn apply_feed_request(
        &mut self,
        runtime: &mut Runtime,
        request: FeedRequest,
    ) -> Result<(), String> {
        if request.revision != self.scene.revision()
            || request.caller != self.apps[&READER].subject
            || !self.accepts_feed_intent(&request.intent)
        {
            return Err(DENIED.into());
        }
        match request.intent {
            Intent::Open | Intent::OpenOpml => {
                self.feed.opening_opml = request.intent == Intent::OpenOpml;
                if self.feed.opening_opml {
                    self.feed.opml.cancel();
                    self.feed
                        .opml
                        .restore(&self.core.data_dir(&request.caller)?);
                }
                self.feed.status = Some(match self.begin_feed_selection(&request) {
                    Ok(dialog) => {
                        self.feed.request = Some(dialog);
                        "Select one file in the system dialog.".into()
                    }
                    Err(error) => Status::SelectionError(error),
                });
            }
            Intent::ConfirmOpml { token, catalog } => {
                let dir = self.core.data_dir(&request.caller)?;
                if let Err(error) = self.feed.opml.confirm(&dir, &token, catalog) {
                    self.feed.opml.fail(error);
                }
            }
            #[cfg(target_os = "linux")]
            Intent::RemoveOpml { token, index } => {
                let reader = &self.apps[&READER];
                let vm = runtime.subject(reader.target)?;
                let dir = self.core.data_dir(&request.caller)?;
                if let Err(error) = self.feed.opml.remove(&dir, &request.caller, vm, &token, index) {
                    self.feed.opml.fail(error);
                }
            }
            Intent::CancelOpml => self.feed.opml.cancel(),
            Intent::ExportOpml { name } => {
                let dir = self.core.data_dir(&request.caller)?;
                if let Err(error) = self.feed.opml.export(&dir, &self.core, &name) {
                    self.feed.opml.fail(error);
                }
            }
            Intent::Install(gesture) => self.apply_upgrade(runtime, gesture)?,
            Intent::Resource(_) => return Err(DENIED.into()),
        }
        self.refresh_reader_appearance(runtime)?;
        self.publish(runtime)
    }
}
