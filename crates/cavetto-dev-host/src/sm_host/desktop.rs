//! Spec: docs/specs/runtime-and-core.md, docs/specs/rune-backend.md.
//! Only a desktop embedding the signed-in user's bundled shell may start
//! another copy of itself. The shell receives display metadata, never paths,
//! external commands, verification handles or launch authority.
mod access;
mod resource_confirmation;
mod resource_dialog;
use super::{BundleSource, Runtime, Target, Workspace};
use access::Selection;
use crate::desktop::managed::ManagedApp;
use cavetto_core::{
    execution::{ConfirmedReadError, HttpResponseData},
    install::AppCatalog,
    Core, Subject,
};
use resource_confirmation::{Registration, ResourceConfirmation, ResourceRead};
use uuid::Uuid;
use cavetto_foundation::{DesktopContext, DesktopRequest, FeedRequest, InstalledSummary};
use cavetto_scene_mutation::contract::HostEvent;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus},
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
    fn poll_exit(&mut self) -> io::Result<Option<ExitStatus>> {
        match self {
            Self::Manager(child) => child.try_wait(),
            Self::Installed(app) => app.poll_exit().map(|exit| exit.map(|exit| exit.status)),
        }
    }
}

/// An internal action whose IDs come from the Workspace's trusted request.
pub(super) enum ResourceAction {
    Review(Uuid),
    Confirm(Uuid),
    Dismiss(Uuid),
    Poll(Uuid),
    Cancel(Uuid),
}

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
                    // A transport error can retire the worker before its
                    // result reaches this window. The exact pending read
                    // was still owned here and its delivery has been dropped.
                    Ok(_) => Ok(ResourceReply::Closed(id)),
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

// A worker consumes the deadline when it starts. While it runs, another
// request may set a new deadline, which completion must leave intact.
struct ScanSchedule {
    next: Option<Instant>,
}

impl ScanSchedule {
    fn new(now: Instant) -> Self {
        Self { next: Some(now) }
    }

    fn request(&mut self, now: Instant) {
        self.next = Some(now);
    }

    fn start_if_due(&mut self, now: Instant) -> bool {
        if self.next.is_some_and(|due| now >= due) {
            self.next = None;
            true
        } else {
            false
        }
    }

    // A hidden Apps page or a newer request retires the running snapshot.
    fn can_publish(&self, apps_visible: bool) -> bool {
        apps_visible && self.next.is_none()
    }

    fn finished(&mut self, now: Instant) {
        self.next.get_or_insert(now + INDEX_INTERVAL);
    }

    fn wait(&self, now: Instant) -> Option<Duration> {
        self.next.map(|due| due.saturating_duration_since(now))
    }
}

pub(super) struct Desktop {
    profile: Option<PathBuf>,
    context: DesktopContext,
    resource_reads: ResourceReads,
    resource_target: Option<Target>,
    pending: Option<resource_dialog::Pending>,
    catalog: Arc<AppCatalog>,
    selection: Option<Selection>,
    scanning: Option<JoinHandle<Scan>>,
    scan_schedule: ScanSchedule,
    children: BTreeMap<Option<String>, DesktopChild>,
    next_poll: Instant,
    pending_exit_notice: bool,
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
            pending: None,
            catalog: Arc::default(),
            selection: None,
            scanning: None,
            scan_schedule: ScanSchedule::new(Instant::now()),
            children: BTreeMap::new(),
            next_poll: Instant::now(),
            pending_exit_notice: false,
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
        #[cfg(target_os = "linux")]
        workspace.set_home_text_available(self.profile.is_some());
        workspace.set_desktop_context(rt, self.context.clone())?;
        #[cfg(target_os = "linux")]
        if self.profile.is_some() {
            workspace.configure_remote(rt, std::env::var("CAVETTO_FILES_WEBDAV_URL").ok().as_deref())?;
        }
        workspace.set_resource_review_available(rt, self.has_review_control())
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

    pub(super) fn finish_dispatch(
        &mut self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
        result: Result<(), String>,
        user_click: bool,
    ) -> Result<(), String> {
        let request = workspace.take_desktop_request();
        // Navigation can leave and reopen Apps between two ticks. Retire
        // the previous visit before another gesture can reuse its snapshot.
        if !workspace.apps_visible() {
            let now = Instant::now();
            if self.scan_schedule.wait(now) != Some(Duration::ZERO) {
                self.scan_schedule.request(now);
            }
        }
        let request = match (result, request) {
            (Ok(()), Some(request)) => request,
            // Leaving Apps can succeed before the next frame fails. Retire
            // the old review even then, preserving the dispatch error.
            (outcome, _) if self.selection.is_some() && !workspace.installed_access_visible() => {
                return outcome.and(self.refresh(workspace, rt, None));
            }
            (outcome, _) => return outcome,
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
            #[cfg(target_os = "linux")]
            DesktopRequest::Remote(request) => workspace.apply_remote(rt, request),
            #[cfg(target_os = "linux")]
            DesktopRequest::HomeText(request) => workspace.apply_home_text(rt, request),
            #[cfg(target_os = "android")]
            DesktopRequest::AndroidImagesCamera(request) => workspace.apply_android_images_camera_update(rt, request),
            DesktopRequest::ProviderAccess(request) => workspace.apply_desktop_provider_access(rt, request),
        };
        if result.is_err() {
            self.scan_schedule.request(Instant::now());
            workspace.report_desktop_error(
                rt,
                "Could not complete this action. Check the current app and try again.",
            )?;
        }
        result
    }

    /// Disclosure for a trusted native confirmation control.
    pub(super) fn pending_resource_review(&self) -> Option<(Target, Uuid, &str)> {
        let target = self.resource_target?;
        let review = self.resource_reads.review.as_ref()?;
        let (id, owner, shown) = review.disclosure();
        let recipient = self.resource_reads.recipient.as_ref()?;
        (owner.is_live() && recipient.is_live()).then_some((target, id, shown.resource))
    }

    /// Only a fresh native action may approve, dismiss, or cancel. A poll
    /// takes an existing read from the exact same mounted target.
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
        self.poll_resource(workspace, rt)?;
        let now = Instant::now();
        let mut wait = None;
        if !self.children.is_empty() {
            if now >= self.next_poll {
                let previous = self.children.len();
                let mut failed = false;
                self.children.retain(|_, child| match child.poll_exit() {
                    Ok(None) => true,
                    result => {
                        self.scan_schedule.request(now);
                        failed |= !matches!(result, Ok(Some(status)) if status.success());
                        false
                    }
                });
                self.next_poll = now + APP_POLL;
                self.pending_exit_notice |= failed;
                if previous != self.children.len() {
                    self.refresh(workspace, rt, None)?;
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
            let result = worker.join();
            let current = self.scan_schedule.can_publish(workspace.apps_visible());
            self.scan_schedule.finished(now);
            if current {
                let (next, installed, incomplete) = match result {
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
                self.catalog = Arc::new(next);
            }
        }
        if workspace.apps_visible() {
            // Reap children immediately. A notice publishes a new frame, so
            // keep it for Apps instead of replacing another page's status.
            if self.pending_exit_notice {
                workspace.report_desktop_error(
                    rt,
                    "The app closed unexpectedly or could not start. Check the version in Apps or choose Manage packages.",
                )?;
                self.pending_exit_notice = false;
            }
            if self.scanning.is_none() && self.scan_schedule.start_if_due(now) {
                let path = self.profile.clone().expect("checked desktop profile");
                let previous = self.catalog.clone();
                let worker = Builder::new().name("app-catalog".into()).spawn(move || {
                    let next = AppCatalog::scan(&path, &previous)?;
                    let installed = summaries(&next);
                    Ok((next, installed))
                });
                match worker {
                    Ok(worker) => self.scanning = Some(worker),
                    Err(error) => {
                        self.scan_schedule.finished(now);
                        self.catalog = Arc::default();
                        self.refresh(workspace, rt, Some((Vec::new(), true)))?;
                        return Err(error.to_string());
                    }
                }
            }
            if let Some(scan) = self.scan_schedule.wait(now) {
                wait = Some(wait.map_or(scan, |other| other.min(scan)));
            }
        } else {
            self.scan_schedule.request(now);
        }
        if self.pending.is_some() || self.scanning.is_some() || self.selection.as_ref().is_some_and(Selection::pending) {
            return Ok(Some(WORKER_POLL));
        }
        Ok(wait)
    }
}

#[cfg(test)]
mod scan_schedule_tests {
    use super::*;

    #[test]
    fn leaving_apps_retires_the_scan_even_if_apps_reopens_before_completion() {
        let now = Instant::now();
        let mut schedule = ScanSchedule::new(now);
        assert!(schedule.start_if_due(now));
        assert!(schedule.can_publish(true));
        assert!(!schedule.can_publish(false));
        schedule.request(now);
        assert!(!schedule.can_publish(true));
        schedule.finished(now);
        assert!(schedule.start_if_due(now));
        assert!(schedule.can_publish(true));
    }

    #[test]
    fn requests_during_a_scan_trigger_one_follow_up() {
        let now = Instant::now();
        let mut schedule = ScanSchedule::new(now);
        assert!(schedule.start_if_due(now));
        schedule.request(now + Duration::from_millis(100));
        schedule.request(now + Duration::from_millis(150));
        let finished = now + Duration::from_millis(200);
        assert!(!schedule.can_publish(true));
        schedule.finished(finished);
        assert!(schedule.start_if_due(finished));
        schedule.finished(finished);
        assert_eq!(schedule.wait(finished), Some(INDEX_INTERVAL));
        assert!(!schedule.start_if_due(finished));
    }

    #[test]
    fn a_slow_scan_respects_the_full_interval_after_completion() {
        let now = Instant::now();
        let mut schedule = ScanSchedule::new(now);
        assert!(schedule.start_if_due(now));
        let finished = now + INDEX_INTERVAL * 3;
        schedule.finished(finished);
        assert_eq!(schedule.wait(finished), Some(INDEX_INTERVAL));
        assert!(!schedule.start_if_due(finished + INDEX_INTERVAL / 2));
        assert!(schedule.start_if_due(finished + INDEX_INTERVAL));
    }

    #[test]
    fn immediate_failure_backs_off_until_a_new_request() {
        let now = Instant::now();
        let mut schedule = ScanSchedule::new(now);
        assert!(schedule.start_if_due(now));
        schedule.finished(now);
        assert!(!schedule.start_if_due(now));
        schedule.request(now);
        assert!(schedule.start_if_due(now));
    }
}
