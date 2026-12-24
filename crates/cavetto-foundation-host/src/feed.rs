//! Spec: docs/product/features/FTR-ECO-003-article-save.md (FTR-ECO-003)
//! Only the bundled Reader may change its default source. A session
//! override has its own position and never reads the saved feed into its VM.
mod upgrade;
mod opml;
mod resources;
pub use resources::ResourceEvent;
#[cfg(target_os = "linux")]
mod persistence;

use super::{
    sha256_hex, storage, workspace::Section, Action, Article, Core, HostEvent, Runtime, Subject,
    Target, Workspace, READER,
};
use cavetto_core::{
    file_import::{feed_limit, opml_limit, LibraryAction, LibraryError, LibraryRequest, LibraryResult},
    install::InstallReview,
};
use cavetto_scene_mutation::contract::EventPhase;
use serde_json::{json, Value};
use std::{io::Write, path::Path};

const FILE: &str = "reader-feed.xml";
const DENIED: &str = "reader request expired or unavailable";
const ONLINE_UNAVAILABLE: &str = "Online subscriptions are unavailable in this Host build.";
const STORAGE: &str = "Could not save this feed. Check your profile and available space.";
const CHANGED: &str = "The saved feed changed. Reopen Cavetto before choosing another file.";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Source {
    Session,
    Legacy,
    Welcome,
    Local,
    Unavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Intent {
    Review,
    Confirm,
    ReviewUpdate,
    ConfirmUpdate,
    Cancel,
    Open,
    OpenOpml,
    ConfirmOpml,
    CancelOpml,
    ExportOpml,
    ReviewHttp(Target),
    Site(Target, bool),
    StopRead(Target),
}

/// A one-use intent bound to one live Reader and one painted revision. Only
/// the native input dispatcher can complete it after checking OS provenance.
#[derive(Clone, Eq, PartialEq)]
pub struct FeedRequest {
    intent: Intent,
    caller: Subject,
    revision: u64,
    payload: Value,
}

impl FeedRequest {
    /// Requested change to display in the native site's own confirmation UI.
    pub fn site_change(&self) -> Option<bool> {
        if let Intent::Site(_, allow) = self.intent { Some(allow) } else { None }
    }

    /// The currently displayed read to cancel. Cannot approve a read.
    pub fn cancel_read(&self) -> Option<&str> {
        if matches!(self.intent, Intent::StopRead(_)) {
            return self.payload["request"].as_str();
        }
        None
    }

    pub(super) fn http_review(&self) -> Option<(Target, &Subject, u64, &str)> {
        let (target, id) = match self.intent {
            Intent::ReviewHttp(target) | Intent::Site(target, _) => (target, self.payload.as_str()?),
            Intent::StopRead(target) => (target, self.payload["source"].as_str()?),
            _ => return None,
        };
        Some((target, &self.caller, self.revision, id))
    }
}

impl std::fmt::Debug for FeedRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("FeedRequest").field("intent", &self.intent)
            .field("revision", &self.revision).finish_non_exhaustive()
    }
}

enum Status {
    Message(String),
    SelectionError(LibraryError),
}

impl From<&str> for Status {
    fn from(message: &str) -> Self {
        Self::Message(message.into())
    }
}

// The host owns UIKit and its cancellation handle. Dropping the poll closure
// retires that handle, including while the main queue is acquiring a presenter.
#[cfg(any(target_os = "ios", test))]
pub type ReaderPoll = Box<dyn FnMut(&Core) -> Result<Option<LibraryResult>, LibraryError> + Send>;

#[cfg(any(target_os = "ios", test))]
type ReaderPicker = Box<dyn Fn(&Core, &Subject, u64) -> Result<ReaderPoll, LibraryError> + Send + Sync>;

enum Selection {
    System(LibraryRequest),
    #[cfg(any(target_os = "ios", test))]
    Reader(ReaderPoll),
}

pub(super) struct Feed {
    pub(super) pending_title: Option<String>,
    source: Source,
    revision: u32,
    digest: Option<String>,
    request: Option<Selection>,
    #[cfg(any(target_os = "ios", test))]
    ios_picker: Option<ReaderPicker>,
    #[cfg(all(test, target_os = "linux"))]
    android_picker_ready: Option<bool>,
    review: Option<InstallReview>,
    native_review: bool,
    registrations: Option<Vec<cavetto_core::execution::RegisteredHttpResource>>,
    transfer: resources::Transfer,
    status: Option<Status>,
    opml: opml::Opml,
    opening_opml: bool,
}

impl Feed {
    pub(super) fn revision(&self) -> u32 {
        self.revision
    }

    pub(super) fn new(default_feed: bool) -> Self {
        Self {
            pending_title: None,
            source: if default_feed {
                Source::Welcome
            } else {
                Source::Session
            },
            revision: 0,
            digest: None,
            request: None,
            #[cfg(any(target_os = "ios", test))]
            ios_picker: None,
            #[cfg(all(test, target_os = "linux"))]
            android_picker_ready: None,
            review: None,
            native_review: false,
            registrations: None,
            transfer: resources::Transfer::default(),
            status: None,
            opml: opml::Opml::default(),
            opening_opml: false,
        }
    }

    pub(super) fn session_only(&self) -> bool {
        self.source == Source::Session
    }

    pub(super) fn selecting(&self) -> bool {
        self.request.is_some()
    }

    pub(super) fn busy(&self) -> bool {
        self.selecting() || self.review.is_some() || self.transfer.busy()
    }

    pub(super) fn dismiss(&mut self) {
        if self.transfer.busy() {
            self.transfer.reset();
            return;
        }
        self.request = None;
        self.review = None;
        self.opml.cancel();
        self.status = Some("Selection cancelled. Your reading list is unchanged.".into());
    }

    pub(super) fn restore(&mut self, core: &Core, owner: &Subject, articles: &mut Vec<Article>) {
        if self.session_only() {
            return;
        }
        if upgrade::matches_role(core, owner, 1) {
            self.source = Source::Legacy;
            return;
        }
        if !upgrade::local_files(core, owner) {
            self.source = Source::Unavailable;
            return;
        }
        if let Ok(dir) = core.data_dir(owner) { self.opml.restore(&dir); }
        const READ: &str = "Cannot read your saved feed. Check Reader storage access.";
        let saved = core.data_dir(owner).map_err(|_| READ).and_then(|dir| {
            #[cfg(target_os = "linux")]
            {
                persistence::FeedFile::new(&dir).load()
            }
            #[cfg(not(target_os = "linux"))]
            {
                storage::read_index(&dir.join(FILE), storage::LIMIT)
                    .map(|bytes| (bytes, None::<&'static str>))
                    .map_err(|_| READ)
            }
        });
        match saved {
            Err(error) => {
                self.source = Source::Unavailable;
                self.status = Some(error.into());
            }
            Ok((bytes, notice)) => {
                if let Some(bytes) = bytes {
                    self.digest = Some(sha256_hex(&bytes));
                    match storage::parse_selected_feed(&bytes) {
                        Ok(selected) => {
                            *articles = selected;
                            self.source = Source::Local;
                        }
                        Err(_) => {
                            self.status = Some("The saved feed is damaged. Opening a valid file keeps a recovery copy.".into());
                        }
                    }
                }
                if let Some(notice) = notice {
                    self.status = Some(notice.into());
                }
            }
        }
    }

    // Check the exact bytes seen at load time. Preserve an unreadable XML
    // document in the same private directory before a user replaces it.
    fn commit(&mut self, dir: &Path, bytes: &[u8]) -> Result<Option<&'static str>, &'static str> {
        // Session-local marker only. Never expose source paths, content
        // fingerprints or the filename to a provider.
        #[cfg(target_os = "linux")]
        let source = persistence::FeedFile::new(dir);
        #[cfg(target_os = "linux")]
        let last = source.prepare()?;
        #[cfg(not(target_os = "linux"))]
        let last = storage::read_index(&dir.join(FILE), storage::LIMIT).map_err(|_| STORAGE)?;
        if last.as_deref().map(sha256_hex) != self.digest {
            return Err(CHANGED);
        }
        // A retry of the verified local copy must not replace the file or
        // reset the Reader cursor. Always check for external edits first.
        if self.source == Source::Local && last.as_deref() == Some(bytes) {
            return Ok(None);
        }
        let revision = self.revision.checked_add(1).ok_or(STORAGE)?;
        if self.source == Source::Welcome {
            if let Some(previous) = last.as_deref() {
                let backup = dir.join(format!("reader-recovery-{}.xml", sha256_hex(previous)));
                let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|_| STORAGE)?;
                tmp.write_all(previous).map_err(|_| STORAGE)?;
                tmp.as_file().sync_all().map_err(|_| STORAGE)?;
                if tmp.persist_noclobber(&backup).is_err()
                    && storage::read_index(&backup, storage::LIMIT)
                        .map_err(|_| STORAGE)?
                        .as_deref()
                        != Some(previous)
                {
                    return Err(STORAGE);
                }
            }
        }
        #[cfg(target_os = "linux")]
        let notice = source.replace(last.as_deref(), bytes)?;
        #[cfg(not(target_os = "linux"))]
        let notice = {
            storage::write_private(&dir.join(FILE), bytes).map_err(|_| STORAGE)?;
            None
        };
        self.source = Source::Local;
        self.revision = revision;
        self.digest = Some(sha256_hex(bytes));
        Ok(notice)
    }
}

impl Workspace {
    pub(super) fn reader_active(&self) -> bool {
        self.active == READER && self.dashboard.section == Section::Home
    }

    fn can_select_feed(&self) -> bool {
        (self.dashboard.has_native_picker() || cfg!(target_os = "android"))
            && matches!(self.feed.source, Source::Welcome | Source::Local)
            && self
                .core
                .library_support(&self.apps[&READER].subject)
                .is_ok_and(|support| support.select_file)
    }

    /// Install the product window's Reader-only route before the first frame.
    /// Explicit feed overrides, developer hosts and other apps never opt in.
    #[cfg(any(target_os = "ios", test))]
    pub fn bind_ios_reader(
        &mut self,
        runtime: &mut Runtime,
        begin: impl Fn(&Core, &Subject, u64) -> Result<ReaderPoll, LibraryError> + Send + Sync + 'static,
    ) -> Result<(), String> {
        if self.feed.session_only() || self.feed.ios_picker.is_some() {
            return Err(DENIED.into());
        }
        let owner = &self.apps[&READER].subject;
        if !upgrade::local_files(&self.core, owner) {
            return Ok(());
        }
        #[cfg(target_os = "ios")]
        if self.core.bind_coordinated_picker(owner).is_err() {
            return Ok(());
        }
        self.feed.ios_picker = Some(Box::new(begin));
        self.refresh_reader_appearance(runtime)?;
        self.publish(runtime)
    }

    fn can_open_feed(&self) -> bool {
        #[cfg(any(target_os = "ios", test))]
        if self.feed.ios_picker.is_some() {
            let owner = &self.apps[&READER].subject;
            return matches!(self.feed.source, Source::Welcome | Source::Local)
                && upgrade::local_files(&self.core, owner)
                && self.core.library_support(owner).is_ok();
        }
        self.can_select_feed()
    }

    /// Advertise an independent, native one-read confirmation control.
    /// This grants no access. When the control goes away, retire any
    /// outstanding review of the optional installation immediately.
    ///
    /// # Errors
    /// Propagates failures publishing the change to the mounted generation.
    pub fn set_resource_review_available(
        &mut self,
        runtime: &mut Runtime,
        available: bool,
    ) -> Result<(), String> {
        if self.feed.native_review == available {
            return Ok(());
        }
        self.feed.native_review = available;
        if !available && self.feed.review.as_ref().is_some_and(|r| r.status().version == Some(2)) {
            self.feed.review = None;
        }
        self.refresh_reader_appearance(runtime)?;
        self.publish(runtime)
    }

    fn can_update_resources(&self) -> bool {
        self.feed.native_review && self.dashboard.provider_management()
            && matches!(self.feed.source, Source::Welcome | Source::Local)
            && self.apps[&READER].subject.version() == 2
            && self.reader_installation().is_some()
    }

    fn can_upgrade_reader(&self) -> bool {
        if self.feed.source != Source::Legacy {
            return false;
        }
        if self.dashboard.android_connections() {
            // v1 doesn't declare file.picker. Check the Android host route
            // without consulting v1's capability grant or opening a dialog.
            #[cfg(target_os = "android")]
            return cavetto_capability_gateway::FileDialog::system_support().select_file;
            #[cfg(all(test, target_os = "linux"))]
            return self.feed.android_picker_ready.unwrap_or(false);
        }
        self.dashboard.provider_management() && self.dashboard.has_native_picker()
    }

    pub(super) fn feed_state(&self) -> Value {
        let can_open = self.can_open_feed();
        let resources = self.can_update_resources();
        let upgrade = if resources || self.can_upgrade_reader() {
            Some(if self.feed.review.is_some() {
                "confirm"
            } else {
                "available"
            })
        } else {
            None
        };
        let source = match self.feed.source {
            Source::Session => "override",
            Source::Local => "local",
            _ => "welcome",
        };
        let notice = if self.feed.session_only() {
            "This launch uses the specified feed. It won’t change your saved reading list."
        } else if upgrade.is_some() && !resources {
            "Local files require a Reader update. Review the change before enabling file selection."
        } else if can_open {
            "Choose one RSS or Atom file (.xml, .rss, .atom) up to 2 MiB. Reader keeps a private copy. Reopen a file to refresh it."
        } else if cfg!(target_os = "ios") {
            "File selection is unavailable. You can still read your current articles."
        } else {
            "File selection is unavailable. Check desktop permissions and your system file chooser."
        };
        let (status, selection_error) = match &self.feed.status {
            Some(Status::Message(text)) => (Some(text), None),
            Some(Status::SelectionError(error)) => (None, Some(selection_code(*error))),
            None => (None, None),
        };
        let mut state = json!({"source":source, "revision":self.feed.revision, "canOpen":can_open, "notice":notice,
            "titleAnchor":self.title_anchor(), "opml":self.feed.opml.state(self.can_select_feed()),
            "pending":self.feed.selecting(), "saveBusy":self.saving(), "status":status, "selectionError":selection_error,
            "upgrade":upgrade, "upgradeTo":upgrade.map(|_| if resources { 3 } else { 2 })});
        self.project_resource_review(&mut state);
        state
    }

    fn accepts_feed_intent(&self, intent: Intent) -> bool {
        self.reader_active()
            && !self.saving()
            && self.picker.is_none()
            && self.library.request.is_none()
            && !self.feed.selecting()
            && !self.access.reviewing()
            && self.apps[&READER].subject.is_live()
            && (!self.feed.transfer.busy() || matches!(intent, Intent::StopRead(_)))
            && match intent {
                Intent::Open => self.feed.review.is_none() && self.can_open_feed(),
                Intent::ReviewHttp(_) | Intent::Site(..) | Intent::StopRead(_) =>
                    !self.feed.session_only() && self.feed.review.is_none(),
                Intent::OpenOpml | Intent::ConfirmOpml | Intent::CancelOpml | Intent::ExportOpml =>
                    self.feed.review.is_none() && self.can_select_feed(),
                Intent::Review => self.feed.review.is_none() && self.can_upgrade_reader(),
                Intent::ReviewUpdate => self.feed.review.is_none() && self.can_update_resources(),
                Intent::ConfirmUpdate => self.feed.review.as_ref().is_some_and(|r| r.status().version == Some(2))
                    && self.can_update_resources(),
                Intent::Cancel => self.feed.review.is_some(),
                Intent::Confirm => {
                    self.feed.review.as_ref().is_some_and(|r| r.status().version == Some(1))
                        && (self.can_upgrade_reader() || self.dashboard.android_connections())
                }
            }
    }

    pub(super) fn reader_request(
        &self,
        owner: usize,
        event: &HostEvent,
        action: &Action,
    ) -> Result<Option<FeedRequest>, String> {
        let online = match action {
            Action::ReviewSubscription { source_id }
            | Action::ReviewSubscriptionSite { source_id, .. }
            | Action::RefreshSubscription { source_id }
            | Action::RevokeSubscription { source_id } => Some((source_id, None)),
            Action::ConfirmSubscription { source_id, review_id } => {
                Some((source_id, Some(review_id)))
            }
            Action::CancelSubscriptionRefresh { source_id, request_id } => {
                Some((source_id, Some(request_id)))
            }
            _ => None,
        };
        let resource_button;
        let (intent, button) = if let Some((source_id, operation_id)) = online {
            if owner != READER
                || !self.reader_active()
                || self.feed.session_only()
                || !self.apps[&READER].subject.is_live()
                || source_id.is_empty()
                || operation_id.is_some_and(String::is_empty)
                || event.event_type != "click"
                || event.phase != EventPhase::Target
                || event.origin_node_id.is_some()
            {
                return Err(DENIED.into());
            }
            // The VM can ask for a prompt. Follow-up IDs and their actions
            // belong to the trusted receiver, even if JS knows a review ID.
            if !matches!(action, Action::ReviewSubscription { .. }
                | Action::ReviewSubscriptionSite { .. } | Action::CancelSubscriptionRefresh { .. }) {
                return Err(ONLINE_UNAVAILABLE.into());
            }
            let reader = &self.apps[&READER];
            let registered = self
                .core
                .registered_http_resource(
                    &reader.subject,
                    source_id.parse().map_err(|_| ONLINE_UNAVAILABLE)?,
                )
                .map_err(|_| ONLINE_UNAVAILABLE)?;
            if registered.id().to_string() != *source_id {
                return Err(DENIED.into());
            }
            let (intent, suffix) = match action {
                Action::ReviewSubscriptionSite { allow, .. }
                    if self.directory_resource(source_id) => {
                    let site = self.core.gateway(&reader.subject)?
                        .review_http_site(reader.subject.generation(), registered.exact_url())
                        .map_err(|_| ONLINE_UNAVAILABLE)?;
                    if site.allowed() == *allow { return Err(DENIED.into()); }
                    (Intent::Site(reader.target, *allow), "site")
                }
                Action::CancelSubscriptionRefresh { request_id, .. }
                    if self.feed.transfer.reading(source_id, request_id) =>
                        (Intent::StopRead(reader.target), "cancel"),
                Action::ReviewSubscription { .. } => {
                    // A read always needs an existing site grant and a separate
                    // native confirmation. Preflight never submits a request.
                    drop(self.core.review_http_read(&reader.subject, registered.exact_url())
                        .map_err(|_| ONLINE_UNAVAILABLE)?);
                    (Intent::ReviewHttp(reader.target), "review")
                }
                _ => return Err(ONLINE_UNAVAILABLE.into()),
            };
            resource_button = format!("reader-online-{source_id}-{suffix}");
            (intent, resource_button.as_str())
        } else {
            match action {
                Action::OpenFeed {} => (Intent::Open, "reader-open-feed"),
                Action::OpenOpml {} => (Intent::OpenOpml, "reader-open-opml"),
                Action::ConfirmOpml { .. } => (Intent::ConfirmOpml, "reader-confirm-opml"),
                Action::CancelOpml {} => (Intent::CancelOpml, "reader-cancel-opml"),
                Action::ExportOpml { .. } => (Intent::ExportOpml, "reader-export-opml"),
                Action::ReviewFeedUpdate {} => (Intent::Review, "reader-feed-upgrade"),
                Action::ConfirmFeedUpdate {} => (Intent::Confirm, "reader-feed-confirm"),
                Action::ReviewSubscriptionUpdate {} => (Intent::ReviewUpdate, "reader-subscriptions-upgrade"),
                Action::ConfirmSubscriptionUpdate {} => (Intent::ConfirmUpdate, "reader-subscriptions-confirm"),
                Action::CancelFeedUpdate {} => (Intent::Cancel, "reader-feed-cancel"),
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
            || !self.accepts_feed_intent(intent)
        {
            return Err(DENIED.into());
        }
        Ok(Some(FeedRequest {
            caller: self.apps[&READER].subject.clone(),
            payload:match action {
                Action::ConfirmOpml {token,catalog} => json!({"token":token,"catalog":catalog}),
                Action::ExportOpml {name} => json!({"name":name}),
                Action::ReviewSubscription { source_id } | Action::ReviewSubscriptionSite { source_id, .. } => json!(source_id),
                Action::CancelSubscriptionRefresh { source_id, request_id } => json!({"source":source_id,"request":request_id}),
                _ => Value::Null,
            },
            intent,
            revision: self.scene.revision().checked_add(1).ok_or(DENIED)?,
        }))
    }

    fn begin_feed_selection(&self, request: &FeedRequest) -> Result<Selection, LibraryError> {
        #[cfg(any(target_os = "ios", test))]
        if let (Intent::Open, Some(begin)) = (request.intent, &self.feed.ios_picker) {
            // Dispatch advanced the Workspace once. Rune still owns the clicked frame.
            let painted = request.revision.checked_sub(1).ok_or(LibraryError::Denied)?;
            return begin(&self.core, &request.caller, painted).map(Selection::Reader);
        }
        let action = LibraryAction::ReadOnly(if request.intent == Intent::OpenOpml {
            opml_limit
        } else {
            feed_limit
        });
        self.core.begin_library_request(&request.caller, action).map(Selection::System)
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
            || !self.accepts_feed_intent(request.intent)
        {
            return Err(DENIED.into());
        }
        match request.intent {
            Intent::Open | Intent::OpenOpml => {
                self.feed.opening_opml = request.intent == Intent::OpenOpml;
                if self.feed.opening_opml {
                    self.feed.opml.cancel();
                    self.feed.opml.restore(&self.core.data_dir(&request.caller)?);
                }
                self.feed.status = Some(
                    match self.begin_feed_selection(&request) {
                        Ok(dialog) => {
                            self.feed.request = Some(dialog);
                            "Select one file in the system dialog.".into()
                        }
                        Err(error) => Status::SelectionError(error),
                    },
                );
            }
            Intent::ConfirmOpml => {
                let dir=self.core.data_dir(&request.caller)?;
                if let Err(error)=self.feed.opml.confirm(&dir,request.payload["token"].as_str().ok_or(DENIED)?,request.payload["catalog"].clone()) {
                    self.feed.opml.fail(error);
                }
            }
            Intent::CancelOpml => self.feed.opml.cancel(),
            Intent::ExportOpml => {
                let dir=self.core.data_dir(&request.caller)?;
                if let Err(error)=self.feed.opml.export(&dir,&self.core,request.payload["name"].as_str().ok_or(DENIED)?) {self.feed.opml.fail(error);}
            }
            Intent::Review | Intent::ReviewUpdate => self.review_reader(),
            Intent::ConfirmUpdate => self.upgrade_reader(runtime)?,
            Intent::Confirm => {
                if !self.can_upgrade_reader() {
                    self.feed.review = None;
                    self.feed.status =
                        Some("File selection is unavailable. Review the update again later.".into());
                    self.refresh_reader_appearance(runtime)?;
                    self.publish(runtime)?;
                    return Err(DENIED.into());
                }
                self.upgrade_reader(runtime)?;
            }
            Intent::Cancel => self.feed.dismiss(),
            Intent::ReviewHttp(_) | Intent::Site(..) | Intent::StopRead(_) => return Err(DENIED.into()),
        }
        self.refresh_reader_appearance(runtime)?;
        self.publish(runtime)
    }

    pub(super) fn poll_feed(&mut self, runtime: &mut Runtime) -> Result<bool, String> {
        let Some(request) = self.feed.request.as_mut() else {
            return Ok(false);
        };
        let outcome = match request {
            Selection::System(dialog) => self.core.poll_library_request(dialog),
            #[cfg(any(target_os = "ios", test))]
            Selection::Reader(poll) => poll(&self.core),
        };
        if matches!(outcome, Ok(None)) {
            return Ok(false);
        }
        self.feed.request = None;
        if self.feed.opening_opml {
            match outcome {
                Ok(Some(LibraryResult::Selected(document))) if self.reader_active() && self.can_select_feed() => {
                    if let Err(error)=self.feed.opml.preview(document.as_bytes()) {self.feed.opml.fail(error);}
                }
                Ok(Some(LibraryResult::Cancelled)) => self.feed.opml.cancel(),
                _ => self.feed.opml.fail("Could not open OPML. Choose a UTF-8 .opml file up to 2 MiB and retry.".into()),
            }
            self.feed.status=None;
            self.refresh_reader_appearance(runtime)?;
            return Ok(true);
        }
        let status = match outcome {
            Ok(Some(LibraryResult::Selected(document)))
                if self.reader_active() && self.can_open_feed() =>
            {
                Status::Message(
                    self.replace_feed(document.as_bytes())
                        .unwrap_or_else(|message| message),
                )
            }
            Ok(Some(LibraryResult::Cancelled)) => {
                "Selection cancelled. Reading list unchanged.".into()
            }
            Err(error) => Status::SelectionError(error),
            _ => Status::SelectionError(LibraryError::Denied),
        };
        self.feed.status = Some(status);
        self.refresh_connections(runtime)?;
        Ok(true)
    }

    fn replace_feed(&mut self, bytes: &[u8]) -> Result<String, String> {
        if self.feed.session_only() || self.saving() || self.picker.is_some() {
            return Err(DENIED.into());
        }
        let owner = &self.apps[&READER].subject;
        if !upgrade::local_files(&self.core, owner) {
            return Err(DENIED.into());
        }
        let dir = self.core.data_dir(owner).map_err(|_| STORAGE)?;
        let mut next = storage::parse_selected_feed(bytes)?;
        // Stage only new digest keys. Equal digests keep the old resource
        // and its revision. A failed copy cannot invalidate its predecessor.
        let mut staged = Vec::new();
        let selected = (|| {
            for article in &mut next {
                let resource = self
                    .core
                    .exchange()
                    .publish(owner, &article.id, std::mem::take(&mut article.bytes))
                    .map_err(|_| STORAGE)?;
                staged.push(resource);
            }
            self.feed.commit(&dir, bytes)
        })();
        let notice = match selected {
            Ok(notice) => notice,
            Err(error) => {
                for resource in &staged {
                    if !self.resources.contains(resource) {
                        let _ = self.core.exchange().unpublish(owner, resource);
                    }
                }
                return Err(error.into());
            }
        };
        // Core exclusively owns this generation throughout the transition.
        // Old Board references remain stored, but no stale bytes or leases do.
        for old in &self.resources {
            if !staged.contains(old) {
                self.core.exchange().unpublish(owner, old)?;
            }
        }
        self.articles = next;
        self.resources = staged;
        Ok(if let Some(notice) = notice {
            notice.into()
        } else if self.articles.len() == 1 {
            "Opened one article. A private copy is saved.".into()
        } else {
            format!(
                "Opened {} articles. A private copy is saved.",
                self.articles.len()
            )
        })
    }
}

fn selection_code(error: LibraryError) -> &'static str {
    match error {
        LibraryError::NoPicker => "noPicker",
        LibraryError::InvalidEncoding => "invalidEncoding",
        LibraryError::InvalidContent => "invalidContent",
        LibraryError::Denied => "denied",
        LibraryError::Unavailable => "unavailable",
        LibraryError::InvalidFile => "invalidFile",
        LibraryError::SizeLimit => "sizeLimit",
        LibraryError::Unsupported => "unsupported",
        _ => "readFailed",
    }
}

#[cfg(test)]
mod tests;
