//! Spec: docs/specs/runtime-and-core.md, docs/specs/rune-backend.md.
//! Only a desktop embedding the signed-in user's bundled shell may start
//! another copy of itself. The shell receives display metadata, never paths,
//! external commands, verification handles or launch authority.
mod access;
mod resource_confirmation;
use super::{BundleSource, Runtime, Target, Workspace};
use access::Selection;
use crate::desktop::managed::{ManagedApp, ManagedAppExit, ManagedLaunch, RetiredLaunch};
#[cfg(unix)]
use cavetto_core::tasks::{TaskCursor, TaskDelivery, TaskId};
use cavetto_core::{
    execution::{ConfirmedReadError, HttpResponseData},
    install::AppCatalog,
    Core, Subject,
};
use resource_confirmation::{Registration, ResourceConfirmation, ResourceRead};
use uuid::Uuid;
use cavetto_foundation::{
    DesktopContext, DesktopRequest, FeedRequest, InstalledSummary, ProviderAccessRequest,
};
#[cfg(unix)]
use cavetto_foundation::{RegisteredSave, RegisteredSaveActivity};
use cavetto_scene_mutation::contract::HostEvent;
#[cfg(unix)]
use cavetto_spidermonkey::MessagePort;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::Arc,
    thread::{Builder, JoinHandle},
    time::{Duration, Instant},
};

const DESKTOP: bool = cfg!(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "windows"
));
const INDEX_INTERVAL: Duration = Duration::from_secs(2);
const WORKER_POLL: Duration = Duration::from_millis(100);
const APP_POLL: Duration = Duration::from_millis(750);

/// Build only public data on the background thread. A malformed entry cannot
/// hide healthy neighbors or leave an old release marked launchable.
fn summaries(catalog: &AppCatalog) -> Vec<InstalledSummary> {
    catalog
        .entries()
        .map(|(info, enabled)| InstalledSummary {
            id: info.id.clone(),
            label: info.name.clone(),
            version: info.version,
            enabled,
            running: false,
            publisher: Some(info.publisher.clone()),
            capabilities: info.capabilities.clone(),
            digest: Some(info.digest.clone()),
            access: None,
        })
        .collect()
}

type Scan = io::Result<(AppCatalog, Vec<InstalledSummary>)>;

enum DesktopChild {
    Manager(Child),
    Installed(ManagedApp),
}

impl DesktopChild {
    fn poll_exit(&mut self) -> io::Result<Option<ManagedAppExit>> {
        match self {
            Self::Manager(child) => child.try_wait().map(|status| {
                status.map(|status| ManagedAppExit { status, retired: None })
            }),
            Self::Installed(app) => app.poll_exit(),
        }
    }
}

/// An internal action whose IDs come from the Workspace's trusted request.
#[allow(dead_code, reason = "The Workspace confirmation route is wired separately.")]
pub(super) enum ResourceAction {
    Review(Uuid),
    Confirm(Uuid),
    Dismiss(Uuid),
    Poll(Uuid),
    Cancel(Uuid),
}

#[allow(dead_code, reason = "The Workspace confirmation route is wired separately.")]
pub(super) enum ResourceReply {
    Review { id: Uuid, resource: String },
    Pending(Uuid),
    Complete { id: Uuid, response: HttpResponseData },
    Closed(Uuid),
}

#[derive(Default)]
struct ResourceReads {
    review: Option<ResourceConfirmation>,
    active: Option<(Subject, ResourceRead)>,
    recipient: Option<Subject>,
    registration_id: Option<Uuid>,
}

impl ResourceReads {
    fn dispatch(
        &mut self,
        core: &Core,
        owner: &Subject,
        recipient: &Subject,
        native_click: bool,
        action: ResourceAction,
    ) -> Result<ResourceReply, String> {
        if !matches!(action, ResourceAction::Poll(_)) && !native_click {
            return Err(ConfirmedReadError::Denied.to_string());
        }
        if !matches!(action, ResourceAction::Review(_)) && self.recipient.as_ref() != Some(recipient) {
            return Err(ConfirmedReadError::Denied.to_string());
        }
        if !recipient.is_live() {
            if self.recipient.as_ref() == Some(recipient) {
                *self = Self::default();
            }
            return Err(ConfirmedReadError::Retired.to_string());
        }
        let registration_id = match action {
            ResourceAction::Review(id) => Some(id),
            _ => self.registration_id,
        };
        let registered = registration_id.and_then(|id| core.registered_http_resource(owner, id).ok());
        let key = registered.map(|entry| entry.id().to_string());
        let current = registered.zip(key.as_deref()).map(|(entry, id)| Registration {
            id,
            resource: entry.exact_url(),
        });
        match action {
            ResourceAction::Review(registration_id) => {
                if self.recipient.as_ref().is_some_and(|receiver| !receiver.is_live()) {
                    *self = Self::default();
                }
                if self.review.as_ref().is_some_and(|review| !review.disclosure().1.is_live()) {
                    self.review = None;
                }
                if self.active.as_ref().is_some_and(|(subject, _)| !subject.is_live()) {
                    self.active = None;
                }
                if self.review.is_some() || self.active.is_some() {
                    return Err(ConfirmedReadError::Denied.to_string());
                }
                let registration = current.ok_or_else(|| ConfirmedReadError::Denied.to_string())?;
                let review = ResourceConfirmation::open(core, owner, registration)
                    .map_err(|error| error.to_string())?;
                let (id, _, shown) = review.disclosure();
                let resource = shown.resource.to_owned();
                self.review = Some(review);
                self.recipient = Some(recipient.clone());
                self.registration_id = Some(registration_id);
                Ok(ResourceReply::Review { id, resource })
            }
            ResourceAction::Confirm(id) => {
                let read = ResourceConfirmation::confirm(
                    &mut self.review, core, native_click, id, owner, current,
                )?;
                let request = read.request_id();
                self.active = Some((owner.clone(), read));
                Ok(ResourceReply::Pending(request))
            }
            ResourceAction::Dismiss(id) => {
                if !ResourceConfirmation::dismiss(&mut self.review, id, owner) {
                    return Err(ConfirmedReadError::Denied.to_string());
                }
                *self = Self::default();
                Ok(ResourceReply::Closed(id))
            }
            ResourceAction::Poll(id) => {
                let result = self.active_read(owner, id)?.take(id, owner, current);
                match result {
                    Ok(None) => Ok(ResourceReply::Pending(id)),
                    Ok(Some(response)) => {
                        *self = Self::default();
                        Ok(ResourceReply::Complete { id, response })
                    }
                    Err(error) => {
                        *self = Self::default();
                        Err(error.to_string())
                    }
                }
            }
            ResourceAction::Cancel(id) => {
                let result = self.active_read(owner, id)?.cancel(id, owner);
                *self = Self::default();
                match result {
                    Ok(true) => Ok(ResourceReply::Closed(id)),
                    Ok(false) => Err(ConfirmedReadError::Retired.to_string()),
                    Err(error) => Err(error.to_string()),
                }
            }
        }
    }

    fn active_read(&mut self, owner: &Subject, id: Uuid) -> Result<&mut ResourceRead, String> {
        self.active
            .as_mut()
            .filter(|(subject, read)| subject == owner && read.request_id() == id)
            .map(|(_, read)| read)
            .ok_or_else(|| ConfirmedReadError::Denied.to_string())
    }
}

#[cfg(test)]
mod resource_request_tests {
    use super::*;
    use cavetto_capability_gateway::{GrantScope, CAP_NET_HTTP};
    use cavetto_core::execution::SourceGeneration;
    use std::sync::mpsc;

    const URL: &str = "https://example.invalid/resource";

    #[test]
    fn native_resource_receiver_checks_registration_and_consumes_confirmation_once() {
        use ResourceAction::{Confirm, Poll, Review};

        let (dir, mut core, owner) = resource_confirmation::tests::fixture();
        let registered = core
            .replace_http_resource_registrations(&owner, &[("fixture", URL)])
            .unwrap()[0].id();

        // Hold execution while testing a confirmed read, then withdraw the
        // registration before releasing the queue. No HTTP traffic starts.
        let (release, wait) = mpsc::channel::<()>();
        let blocked = core.dispatch(&owner, move |_| {
            let _ = wait.recv();
            Ok(())
        }).unwrap();
        let mut receiver = ResourceReads::default();
        let send = |receiver: &mut ResourceReads, core: &Core, click, action| {
            receiver.dispatch(core, &owner, &owner, click, action)
        };

        assert!(send(&mut receiver, &core, true, Review(registered)).is_err());
        core.gateway(&owner).unwrap().grant(
            owner.generation(), CAP_NET_HTTP,
            GrantScope::HostLocked { hosts: vec!["example.invalid".into()] },
        ).unwrap();
        assert!(send(&mut receiver, &core, true, Review(Uuid::new_v4())).is_err());
        let ResourceReply::Review { id: withdrawn, .. } =
            send(&mut receiver, &core, true, Review(registered)).unwrap()
        else {
            panic!("review disclosure missing");
        };
        core.replace_http_resource_registrations(&owner, &[]).unwrap();
        assert!(send(&mut receiver, &core, true, Confirm(withdrawn)).is_err());

        let replacement = core
            .replace_http_resource_registrations(&owner, &[("fixture", URL)])
            .unwrap()[0].id();
        assert_ne!(registered, replacement);
        let ResourceReply::Review { id: review, resource } =
            send(&mut receiver, &core, true, Review(replacement)).unwrap()
        else {
            panic!("review disclosure missing");
        };
        assert_eq!(resource, URL);
        assert!(send(&mut receiver, &core, false, Confirm(review)).is_err());
        let ResourceReply::Pending(request) = send(&mut receiver, &core, true, Confirm(review)).unwrap()
        else {
            panic!("confirmed read missing");
        };
        assert_ne!(review, request);
        assert!(send(&mut receiver, &core, true, Confirm(review)).is_err());
        assert!(send(&mut receiver, &core, false, Poll(review)).is_err());

        let (next, _) = SourceGeneration::prepare(
            owner.app(), owner.installation(), owner.version(), None, dir.0.join("next"), &[],
        ).unwrap();
        assert!(receiver.dispatch(&core, &owner, next.subject(), false, Poll(request)).is_err());
        assert!(matches!(
            send(&mut receiver, &core, false, Poll(request)).unwrap(),
            ResourceReply::Pending(id) if id == request
        ));
        core.replace_http_resource_registrations(&owner, &[]).unwrap();
        assert!(send(&mut receiver, &core, false, Poll(request)).is_err());
        assert!(send(&mut receiver, &core, false, Poll(request)).is_err());
        drop(release);
        blocked.wait(std::time::Duration::from_secs(5)).unwrap();
    }
}

#[derive(Clone)]
struct ManagedSaveReview {
    caller_app: String,
    caller: ManagedLaunch,
    provider_app: String,
    provider: ManagedLaunch,
}

pub(super) struct Desktop {
    profile: Option<PathBuf>,
    context: DesktopContext,
    resource_reads: ResourceReads,
    resource_target: Option<Target>,
    catalog: Arc<AppCatalog>,
    selection: Option<Selection>,
    scanning: Option<JoinHandle<Scan>>,
    next_scan: Instant,
    children: BTreeMap<Option<String>, DesktopChild>,
    retired_children: BTreeMap<String, RetiredLaunch>,
    managed_save_review: Option<ManagedSaveReview>,
    #[cfg(unix)]
    #[allow(dead_code, reason = "The original Save request owner is wired separately.")]
    pending_registered_save: Option<PendingRegisteredSave>,
    #[cfg(unix)]
    #[allow(dead_code, reason = "The registered Save activity dispatcher is wired separately.")]
    registered_save_activity: Option<RegisteredSaveActivity>,
    next_poll: Instant,
}

#[cfg(unix)]
#[allow(dead_code, reason = "The managed task request owner is wired separately.")]
impl Desktop {
    /// Obtain the current child identity for registration by the trusted owner.
    pub(super) fn managed_task_launch(&mut self, app: &str) -> io::Result<Option<ManagedLaunch>> {
        match self.children.get_mut(&Some(app.to_owned())) {
            Some(DesktopChild::Installed(child)) => child.live_launch(),
            _ => Ok(None),
        }
    }

    /// Start a private round on the already registered child for the original task.
    pub(super) fn begin_managed_task_binding(
        &mut self,
        app: &str,
        registered: &ManagedLaunch,
        task: &TaskId,
        current_approval: impl FnOnce(&ManagedLaunch, &TaskId) -> Option<[u8; 32]>,
    ) -> io::Result<()> {
        self.registered_child(app, registered)?
            .begin_task_binding(task, current_approval)
    }

    /// Recheck the same child and current approval before accepting its reply.
    /// The caller still needs Core's original-task and successor checks.
    pub(super) fn poll_managed_task_binding(
        &mut self,
        app: &str,
        registered: &ManagedLaunch,
        task: &TaskId,
        current_approval: impl FnOnce(&ManagedLaunch, &TaskId) -> Option<[u8; 32]>,
    ) -> io::Result<Option<()>> {
        self.registered_child(app, registered)?
            .poll_task_binding(task, current_approval)
    }

    /// Look up only the exact retired launch registered for this task. The
    /// retained proof alone confers no permission to read a checkpoint.
    pub(super) fn retired_task_launch(
        &self,
        app: &str,
        original: &ManagedLaunch,
        task: &TaskId,
        current_approval: impl FnOnce(&ManagedLaunch, &TaskId) -> Option<[u8; 32]>,
    ) -> Option<&RetiredLaunch> {
        let proof = self.retired_children.get(app)?;
        if !proof.retired_launch(original) {
            return None;
        }
        current_approval(original, task)?;
        Some(proof)
    }

}

#[cfg(unix)]
struct PendingRegisteredSave {
    app: String,
    launch: ManagedLaunch,
    binding: RegisteredSave<ManagedLaunch>,
}

#[cfg(unix)]
impl PendingRegisteredSave {
    fn matches(&self, launch: &ManagedLaunch, task: &TaskId) -> bool {
        self.launch.same_launch(launch) && self.binding.task_id() == task
    }

    fn abandon_after_error(&self, workspace: &mut Workspace, cause: io::Error) -> io::Error {
        match workspace.abandon_registered_save(&self.binding) {
            Ok(()) => cause,
            Err(cleanup) => io::Error::new(
                cause.kind(),
                format!("{cause}; could not abandon the registered Save reservation: {cleanup}"),
            ),
        }
    }

    fn read_approval(
        &self,
        workspace: &mut Workspace,
        launch: &ManagedLaunch,
        task: &TaskId,
        verify_live: impl FnOnce(&ManagedLaunch, &Subject, &Subject) -> io::Result<()>,
    ) -> Option<[u8; 32]> {
        if !self.matches(launch, task) {
            return None;
        }
        workspace.read_registered_save_approval(&self.binding, task, |registered, caller, provider| {
            if !registered.same_launch(launch) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            verify_live(registered, caller, provider)
        })
    }
}

#[cfg(unix)]
#[allow(dead_code, reason = "The original Save request owner is wired separately.")]
impl Desktop {
    /// Reserve the current Workspace offer and start the proof on the same host turn.
    /// The task ID comes exclusively from the Workspace's binding.
    pub(super) fn begin_registered_save(
        &mut self,
        workspace: &mut Workspace,
        app: &str,
        launch: &ManagedLaunch,
        verify_live: impl Fn(&ManagedLaunch, &Subject, &Subject) -> io::Result<()>,
    ) -> io::Result<TaskId> {
        if self.pending_registered_save.is_some() || self.registered_save_activity.is_some() || workspace.saving() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        // Workspace marks the offer as managed before running this check.
        let binding = workspace.reserve_registered_save(launch.clone(), |registered, caller, provider| {
            self.registered_child(app, registered)?;
            verify_live(registered, caller, provider)
        }).map_err(io::Error::other)?;
        let task = binding.task_id().clone();
        let pending = PendingRegisteredSave { app: app.to_owned(), launch: launch.clone(), binding };
        if let Err(error) = self.begin_managed_task_binding(app, launch, &task, |live, original| {
            pending.read_approval(workspace, live, original, &verify_live)
        }) {
            return Err(pending.abandon_after_error(workspace, error));
        }
        self.pending_registered_save = Some(pending);
        Ok(task)
    }

    /// Use the mounted consumer port on the original binding for either turn.
    /// The caller must validate the app's explicit reply in the exchange callback.
    pub(super) fn with_registered_save_consumer_choice(
        &mut self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
        launch: &ManagedLaunch,
        task: &TaskId,
        verify_live: impl FnOnce(&ManagedLaunch, &Subject, &Subject) -> io::Result<()>,
        exchange: impl FnOnce(&TaskId, &TaskDelivery, Option<&'static str>, &mut MessagePort<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        let pending = self.pending_registered_save.as_mut()
            .filter(|pending| pending.matches(launch, task))
            .ok_or("stale registered Save consumer turn")?;
        workspace.with_registered_save_consumer_choice(rt, &mut pending.binding, verify_live, exchange)
    }

    /// Abandon the exact pending proof, before the task owner's consumer is invoked.
    pub(super) fn abandon_pending_registered_save(
        &mut self,
        workspace: &mut Workspace,
        launch: &ManagedLaunch,
        task: &TaskId,
    ) -> io::Result<()> {
        let pending = self.take_pending_registered_save(launch, task)?;
        workspace.abandon_registered_save(&pending.binding).map_err(io::Error::other)
    }

    fn take_pending_registered_save(
        &mut self,
        launch: &ManagedLaunch,
        task: &TaskId,
    ) -> io::Result<PendingRegisteredSave> {
        if !self.pending_registered_save.as_ref().is_some_and(|pending| pending.matches(launch, task)) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.pending_registered_save.take().ok_or(io::ErrorKind::PermissionDenied.into())
    }

    /// Poll the exact in-flight Save. Invoke the task owner's consumer on the
    /// verified reply's Workspace turn, after checking the original offer again.
    pub(super) fn poll_registered_save<T>(
        &mut self,
        workspace: &mut Workspace,
        launch: &ManagedLaunch,
        task: &TaskId,
        verify_live: impl Fn(&ManagedLaunch, &Subject, &Subject) -> io::Result<()>,
        consume: impl FnOnce(&mut Workspace, &mut RegisteredSave<ManagedLaunch>, &TaskId) -> io::Result<T>,
    ) -> io::Result<Option<T>> {
        let mut pending = self.take_pending_registered_save(launch, task)?;
        match self.poll_managed_task_binding(&pending.app, launch, task, |live, original| {
            pending.read_approval(workspace, live, original, &verify_live)
        }) {
            Ok(None) => {
                self.pending_registered_save = Some(pending);
                Ok(None)
            }
            Ok(Some(())) => {
                let verified = self.registered_child(&pending.app, launch).and_then(|_| {
                    pending.read_approval(workspace, launch, task, &verify_live)
                        .ok_or(io::ErrorKind::PermissionDenied.into())
                });
                if let Err(error) = verified {
                    return Err(pending.abandon_after_error(workspace, error));
                }
                // The callback can fail after admission. It owns reconciliation
                // of that original ID; the pending-proof cleanup stops here.
                let original_task = pending.binding.task_id().clone();
                consume(workspace, &mut pending.binding, &original_task).map(Some)
            }
            Err(error) => Err(pending.abandon_after_error(workspace, error)),
        }
    }
}

#[cfg(unix)]
#[allow(dead_code, reason = "The registered Save activity dispatcher is wired separately.")]
impl Desktop {
    /// Retain an activity only after the registered executor returns it.
    /// Check the slot before invoking the one-use executor.
    pub(super) fn hold_registered_save_activity(
        &mut self,
        execute: impl FnOnce(&mut Self) -> Result<RegisteredSaveActivity, String>,
    ) -> Result<(), String> {
        if self.registered_save_activity.is_some() {
            return Err("A registered Save is already active".into());
        }
        self.registered_save_activity = Some(execute(self)?);
        Ok(())
    }

    pub(super) fn registered_save_activity_task(&self) -> Option<&TaskId> {
        self.registered_save_activity.as_ref().map(RegisteredSaveActivity::task_id)
    }

    /// The host dispatcher routes a held activity here instead of polling the
    /// ordinary Save. A failed consumer commit leaves the activity in place.
    pub(super) fn poll_registered_save_activity(
        &mut self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
        task: &TaskId,
        commit_cursor: impl FnOnce(&TaskId, &TaskCursor) -> Result<(), String>,
    ) -> Result<bool, String> {
        let activity = self.registered_save_activity.as_mut()
            .filter(|activity| activity.task_id() == task)
            .ok_or("stale registered Save task")?;
        let changed = workspace.poll_registered_save_activity(rt, activity, commit_cursor)?;
        if !workspace.saving() {
            self.registered_save_activity = None;
        }
        Ok(changed)
    }

    /// Only a trusted native Stop for the held ID reaches the registered
    /// executor. Keep the activity until its outcome is polled and committed.
    pub(super) fn stop_registered_save_activity(
        &mut self,
        workspace: &mut Workspace,
        task: &str,
        user_click: bool,
    ) -> Result<bool, String> {
        if !user_click {
            return Err("Registered Save Stop requires a native user action".into());
        }
        let activity = self.registered_save_activity.as_ref()
            .filter(|activity| activity.task_id().as_str() == task)
            .ok_or("stale registered Save task")?;
        workspace.stop_registered_save_activity(activity, task)
    }
}

impl Desktop {
    pub(super) fn new(source: Option<&BundleSource>, root: &Path) -> Self {
        let profile = match source {
            #[cfg(feature = "bundled-desktop")]
            Some(BundleSource::Bundled { .. }) if DESKTOP => Some(root.to_path_buf()),
            _ => None,
        };
        let _ = root;
        let context = DesktopContext {
            platform: std::env::consts::OS.to_owned(),
            manager_available: profile.is_some(),
            catalog_loading: profile.is_some(),
            provider_access_available: DESKTOP && source.is_some(),
            android_connections_available: cfg!(target_os = "android")
                && matches!(source, Some(BundleSource::EmbeddedFramework { framework }) if framework == "foundation"),
            #[cfg(all(
                target_os = "ios",
                feature = "bundled-desktop",
                not(feature = "control-server")
            ))]
            ios_connections_available: matches!(source, Some(BundleSource::Bundled { feed: None })),
            file_picker_available: DESKTOP
                && source.is_some()
                && cavetto_capability_gateway::FileDialog::system_support().select_file,
            ..DesktopContext::default()
        };
        Self {
            profile,
            context,
            resource_reads: ResourceReads::default(),
            resource_target: None,
            catalog: Arc::default(),
            selection: None,
            scanning: None,
            next_scan: Instant::now(),
            children: BTreeMap::new(),
            retired_children: BTreeMap::new(),
            managed_save_review: None,
            #[cfg(unix)]
            pending_registered_save: None,
            #[cfg(unix)]
            registered_save_activity: None,
            next_poll: Instant::now(),
        }
    }

    /// Use the verified native gesture, resource owner, and destination VM
    /// from the current Workspace. The action carries only opaque identities.
    /// Resolve the resource again in Core before approval or delivery.
    fn resource_action(
        &mut self,
        core: &Core,
        owner: &Subject,
        recipient: &Subject,
        native_click: bool,
        action: ResourceAction,
    ) -> Result<ResourceReply, String> {
        self.resource_reads
            .dispatch(core, owner, recipient, native_click, action)
    }

    pub(super) fn project(
        &self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
    ) -> Result<(), String> {
        workspace.set_desktop_context(rt, self.context.clone())
    }

    #[cfg(feature = "devtools")]
    pub(super) fn control_attached(&self) -> bool {
        self.context.control_available
    }

    pub(super) fn control(
        &mut self,
        attached: bool,
        workspace: &mut Workspace,
        rt: &mut Runtime,
    ) -> Result<(), String> {
        self.context.control_available = attached;
        self.project(workspace, rt)
    }

    pub(super) fn dispatch(
        &mut self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
        events: &[HostEvent],
        user_click: bool,
    ) -> Result<(), String> {
        let result = workspace.dispatch(rt, events);
        self.finish_dispatch(workspace, rt, result, user_click)
    }

    /// Run the host's registered-save turn after the native action applies and
    /// leave publication to Workspace after that turn succeeds. A confirmation
    /// must return any checkpoint or admission error from this callback.
    #[cfg(unix)]
    #[allow(dead_code, reason = "The Files consumer handler is wired separately.")]
    pub(super) fn dispatch_with_before_publish(
        &mut self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
        events: &[HostEvent],
        user_click: bool,
        before_publish: impl FnOnce(&mut Self, &mut Workspace, &mut Runtime) -> Result<(), String>,
    ) -> Result<(), String> {
        if !user_click {
            return Err("desktop request requires a native user action".into());
        }
        let result = workspace.dispatch_with_before_publish(rt, events, |workspace, rt| {
            before_publish(self, workspace, rt)
        });
        self.finish_dispatch(workspace, rt, result, user_click)
    }

    pub(super) fn finish_dispatch(
        &mut self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
        result: Result<(), String>,
        user_click: bool,
    ) -> Result<(), String> {
        let request = workspace.take_desktop_request();
        result?;
        let Some(request) = request else {
            return Ok(());
        };
        if !user_click {
            workspace.report_desktop_error(
                rt,
                "Use the visible control in the desktop window to confirm this action.",
            )?;
            return Err("desktop request requires a native user action".into());
        }
        let result = match request {
            DesktopRequest::ManageApps => self
                .launch(None)
                .and_then(|()| self.refresh(workspace, rt, None)),
            DesktopRequest::ReviewInstalledAccess { id, capability } => {
                let (app, _) = self
                    .catalog
                    .entries()
                    .find(|(info, enabled)| {
                        *enabled && info.id == id && info.capabilities.contains(&capability)
                    })
                    .ok_or("unavailable application")?;
                self.selection = Some(Selection::new(app, capability));
                self.refresh(workspace, rt, None)
            }
            DesktopRequest::Launch { id } => self
                .launch(Some(id))
                .and_then(|()| self.refresh(workspace, rt, None)),
            DesktopRequest::Reader(request) => self.dispatch_feed_request(workspace, rt, request, user_click),
            DesktopRequest::Books(request) => workspace.apply_books_update_request(rt, request),
            #[cfg(target_os = "android")]
            DesktopRequest::AndroidImagesCamera(request) => workspace.apply_android_images_camera_update(rt, request),
            DesktopRequest::ProviderAccess(request) => {
                self.dispatch_provider_access(workspace, rt, request)
            }
        };
        if result.is_err() {
            self.next_scan = Instant::now();
            workspace.report_desktop_error(
                rt,
                "Could not complete this action. Check the current app and try again.",
            )?;
        }
        result
    }

    fn dispatch_feed_request(
        &mut self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
        request: FeedRequest,
        user_click: bool,
    ) -> Result<(), String> {
        let reviewed = workspace.with_feed_resource_review(
            rt,
            &request,
            |target, core, owner, recipient, registered| {
                if !DESKTOP {
                    return Err(ConfirmedReadError::Denied.to_string());
                }
                self.resource_action(
                    core, owner, recipient, user_click, ResourceAction::Review(registered.id()),
                )?;
                self.resource_target = Some(target);
                Ok(())
            },
        )?;
        if reviewed.is_none() {
            workspace.apply_feed_request(rt, request)?;
        }
        Ok(())
    }

    /// Disclosure for a trusted native confirmation control.
    #[allow(dead_code, reason = "The native confirmation control is wired separately.")]
    pub(super) fn pending_resource_review(&self) -> Option<(Target, Uuid, &str)> {
        let target = self.resource_target?;
        let review = self.resource_reads.review.as_ref()?;
        let (id, owner, shown) = review.disclosure();
        let recipient = self.resource_reads.recipient.as_ref()?;
        (owner.is_live() && recipient.is_live()).then_some((target, id, shown.resource))
    }

    /// Only a fresh native action may approve, dismiss, or cancel. A poll
    /// takes an existing read from the exact same mounted target.
    #[allow(dead_code, reason = "The native confirmation control is wired separately.")]
    pub(super) fn finish_resource_action(
        &mut self,
        workspace: &Workspace,
        rt: &Runtime,
        target: Target,
        user_click: bool,
        action: ResourceAction,
    ) -> Result<ResourceReply, String> {
        if self.resource_target != Some(target) || matches!(action, ResourceAction::Review(_)) {
            return Err(ConfirmedReadError::Denied.to_string());
        }
        let result = workspace.with_mounted_http_resource_context(rt, target, |core, owner, recipient| {
            self.resource_action(core, owner, recipient, user_click, action)
        });
        if self.resource_reads.review.is_none() && self.resource_reads.active.is_none() {
            self.resource_target = None;
        }
        result
    }

    fn dispatch_provider_access(
        &mut self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
        request: ProviderAccessRequest,
    ) -> Result<(), String> {
        if request.capability() != "save" {
            return workspace.apply_provider_access(rt, request);
        }
        if !request.allow() {
            workspace.apply_provider_access(rt, request)?;
            self.managed_save_review = None;
            return Ok(());
        }

        let managed = [request.caller(), request.provider()].iter().any(|app| {
            matches!(self.children.get(&Some((*app).to_owned())), Some(DesktopChild::Installed(_)))
        });
        if !request.confirms_save() {
            let review = if managed {
                Some(ManagedSaveReview {
                    caller_app: request.caller().to_owned(),
                    caller: self.managed_review_launch(request.caller())?,
                    provider_app: request.provider().to_owned(),
                    provider: self.managed_review_launch(request.provider())?,
                })
            } else {
                None
            };
            workspace.apply_provider_access(rt, request)?;
            self.managed_save_review = review;
            return Ok(());
        }

        let Some(review) = self.managed_save_review.clone() else {
            if managed {
                return Err("Review the Save connection with its current managed launches.".into());
            }
            return workspace.apply_provider_access(rt, request);
        };
        workspace.confirm_save_with_live_subjects(rt, request, |caller, provider| {
            self.registered_child(&review.caller_app, &review.caller)?
                .require_live_subject(caller)?;
            self.registered_child(&review.provider_app, &review.provider)?
                .require_live_subject(provider)
        })?;
        self.managed_save_review = None;
        Ok(())
    }

    fn managed_review_launch(&mut self, app: &str) -> Result<ManagedLaunch, String> {
        let Some(DesktopChild::Installed(child)) = self.children.get_mut(&Some(app.to_owned())) else {
            return Err("No matching live managed launch for this Save review.".into());
        };
        child
            .live_launch()
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "No matching live managed launch for this Save review.".into())
    }

    fn registered_child(
        &mut self,
        app: &str,
        registered: &ManagedLaunch,
    ) -> io::Result<&mut ManagedApp> {
        let denied = || {
            io::Error::new(io::ErrorKind::PermissionDenied, "managed launch changed")
        };
        let Some(DesktopChild::Installed(child)) = self.children.get_mut(&Some(app.to_owned())) else {
            return Err(denied());
        };
        if !child.live_launch()?.is_some_and(|live| live.same_launch(registered)) {
            return Err(denied());
        }
        Ok(child)
    }

    /// Merge public verified rows with this host's own child handles. Nothing
    /// from the OS process table or a hidden app is exposed to the shell.
    fn refresh(
        &mut self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
        scan: Option<(Vec<InstalledSummary>, bool)>,
    ) -> Result<(), String> {
        let (mut installed, catalog_incomplete, catalog_loading) = match scan {
            Some((rows, incomplete)) => (rows, incomplete, false),
            None => (
                self.context.installed.clone(),
                self.context.catalog_incomplete,
                self.context.catalog_loading,
            ),
        };
        let manager_open = self.children.contains_key(&None);
        let active: BTreeSet<&str> = self.children.keys().flatten().map(String::as_str).collect();
        for row in &mut installed {
            row.running = active.contains(row.id.as_str());
            row.access = None;
        }
        if let Some(selection) = &mut self.selection {
            if !workspace.installed_access_visible()
                || !self
                    .profile
                    .as_deref()
                    .is_some_and(|root| selection.project(root, &mut installed, manager_open))
            {
                self.selection = None;
            }
        }
        if self.context.installed != installed
            || self.context.catalog_incomplete != catalog_incomplete
            || self.context.catalog_loading != catalog_loading
            || self.context.manager_open != manager_open
        {
            let next = DesktopContext {
                installed,
                catalog_incomplete,
                catalog_loading,
                manager_open,
                ..self.context.clone()
            };
            workspace.set_desktop_context(rt, next.clone())?;
            self.context = next;
        }
        Ok(())
    }

    fn launch(&mut self, id: Option<String>) -> Result<(), String> {
        let root = self.profile.as_ref().ok_or("not a bundled desktop")?;
        if self.children.contains_key(&id) {
            return Err("application already open".into());
        }
        let child = match id.as_deref() {
            Some(id) => {
                let digest = self
                    .catalog
                    .enabled_digest(id)
                    .ok_or("unknown or disabled application")?;
                ManagedApp::open(root, id, digest).map(DesktopChild::Installed)
            }
            None => Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
                .arg("--data-dir")
                .arg(root)
                .arg("--apps")
                .spawn()
                .map(DesktopChild::Manager),
        }
        .map_err(|e| e.to_string())?;
        self.children.insert(id, child);
        self.next_poll = Instant::now() + APP_POLL;
        Ok(())
    }

    fn poll_children(&mut self, now: Instant) -> bool {
        let mut failed = false;
        self.children.retain(|id, child| {
            match child.poll_exit() {
                Ok(None) => return true,
                Ok(Some(exit)) if exit.status.success() => {
                    if let (Some(id), Some(proof)) = (id, exit.retired) {
                        self.retired_children.insert(id.clone(), proof);
                    }
                }
                Ok(Some(_)) | Err(_) => failed = true,
            }
            self.next_scan = now;
            false
        });
        failed
    }

    // Return the time until the next pending job. A workspace with no open
    // child and a hidden Apps tab sleeps on its command queue indefinitely.
    pub(super) fn tick(
        &mut self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
    ) -> Result<Option<Duration>, String> {
        if self.profile.is_none() {
            return Ok(None);
        }
        let now = Instant::now();
        let mut wait = None;
        if !self.children.is_empty() {
            if now >= self.next_poll {
                let previous = self.children.len();
                let failed = self.poll_children(now);
                self.next_poll = now + APP_POLL;
                if previous != self.children.len() {
                    self.refresh(workspace, rt, None)?;
                }
                if failed {
                    workspace.report_desktop_error(
                        rt,
                        "The app closed unexpectedly or could not start. Check the version in Apps or choose Manage packages.",
                    )?;
                }
            }
            if !self.children.is_empty() {
                wait = Some(self.next_poll.saturating_duration_since(now));
            }
        }
        if self
            .selection
            .as_ref()
            .is_some_and(|selection| selection.finished() || !workspace.installed_access_visible())
        {
            self.refresh(workspace, rt, None)?;
        }
        if self.scanning.as_ref().is_some_and(JoinHandle::is_finished) {
            let worker = self.scanning.take().expect("checked scanning task");
            self.next_scan = now + INDEX_INTERVAL;
            let (next, installed, incomplete) = match worker.join() {
                Ok(Ok((catalog, installed))) => {
                    let incomplete = catalog.incomplete();
                    (catalog, installed, incomplete)
                }
                _ => (AppCatalog::default(), Vec::new(), true),
            };
            // Never authorize a launch from a stale or partially published
            // view. Retry a failed publication with the next read-only scan.
            self.catalog = Arc::default();
            self.refresh(workspace, rt, Some((installed, incomplete)))?;
            if !incomplete {
                let installed: BTreeSet<&str> = next.entries().map(|(app, _)| app.id.as_str()).collect();
                self.retired_children.retain(|id, _| installed.contains(id.as_str()));
            }
            self.catalog = Arc::new(next);
        }
        if workspace.apps_visible() {
            if self.scanning.is_none() && now >= self.next_scan {
                let path = self.profile.clone().expect("checked desktop profile");
                let previous = self.catalog.clone();
                self.next_scan = now + INDEX_INTERVAL;
                let worker = Builder::new().name("app-catalog".into()).spawn(move || {
                    let next = AppCatalog::scan(&path, &previous)?;
                    let installed = summaries(&next);
                    Ok((next, installed))
                });
                match worker {
                    Ok(worker) => self.scanning = Some(worker),
                    Err(error) => {
                        self.catalog = Arc::default();
                        self.refresh(workspace, rt, Some((Vec::new(), true)))?;
                        return Err(error.to_string());
                    }
                }
            }
            let scan = self.next_scan.saturating_duration_since(now);
            wait = Some(wait.map_or(scan, |other| other.min(scan)));
        } else {
            self.next_scan = now;
        }
        if self.scanning.is_some() || self.selection.as_ref().is_some_and(Selection::pending) {
            return Ok(Some(WORKER_POLL));
        }
        Ok(wait)
    }
}
