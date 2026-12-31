//! Spec: docs/specs/runtime-and-core.md, docs/specs/rune-backend.md.
//! Only a desktop embedding the signed-in user's bundled shell may start
//! another copy of itself. The shell receives display metadata, never paths,
//! external commands, verification handles or launch authority.
mod access;
use super::{BundleSource, Runtime, Workspace};
use access::Selection;
use crate::package_inbox;
use crate::package_registry::{self, Release};
use crate::package_source::PackageSource;
use crate::packages::{Change, Draft, Entry, Permission};
use cavetto_core::app::AccessChange;
use cavetto_foundation::{PackageReview, SourceRelease};
use cavetto_core::install::AppCatalog;
use cavetto_core::storage::UninstallLevel;
use cavetto_foundation::{DesktopContext, DesktopRequest, InstalledSummary};
use cavetto_scene_mutation::contract::HostEvent;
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

pub(super) struct Desktop {
    profile: Option<PathBuf>,
    context: DesktopContext,
    catalog: Arc<AppCatalog>,
    selection: Option<Selection>,
    scanning: Option<JoinHandle<Scan>>,
    next_scan: Instant,
    children: BTreeMap<Option<String>, Child>,
    next_poll: Instant,
    package_draft: Option<(String, Draft)>,
    source_releases: Vec<Release>,
}

impl Desktop {
    pub(super) fn new(source: Option<&BundleSource>, root: &Path) -> Self {
        let profile = match source {
            #[cfg(feature = "bundled-desktop")]
            Some(BundleSource::Bundled { .. }) if DESKTOP => Some(root.to_path_buf()),
            Some(BundleSource::Foundation { .. }) => Some(root.to_path_buf()),
            Some(BundleSource::EmbeddedFramework { framework }) if framework == "foundation" => {
                Some(root.to_path_buf())
            }
            _ => None,
        };
        let _ = root;
        let context = DesktopContext {
            platform: std::env::consts::OS.to_owned(),
            manager_available: profile.is_some(),
            catalog_loading: profile.is_some(),
            provider_access_available: DESKTOP && source.is_some(),
            file_picker_available: DESKTOP
                && source.is_some()
                && cavetto_capability_gateway::FileDialog::system_support().select_file,
            ..DesktopContext::default()
        };
        Self {
            profile,
            context,
            catalog: Arc::default(),
            selection: None,
            scanning: None,
            next_scan: Instant::now(),
            children: BTreeMap::new(),
            next_poll: Instant::now(),
            package_draft: None,
            source_releases: Vec::new(),
        }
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
            DesktopRequest::ApplyInstalledAccess { id, capability, allow } => {
                self.apply_installed_access(workspace, rt, &id, &capability, allow)
            }
            DesktopRequest::Launch { id } => self
                .launch(Some(id))
                .and_then(|()| self.refresh(workspace, rt, None)),
            DesktopRequest::SetAppEnabled { id, enabled } => {
                self.package_change(workspace, rt, &id, |entry| {
                    if entry.status.enabled == enabled {
                        return Err(anyhow::anyhow!("The application is already in that state."));
                    }
                    Ok(Change::Availability)
                })
            }
            DesktopRequest::RollbackApp { id } => self.package_change(workspace, rt, &id, |entry| {
                if entry.status.previous.is_none() {
                    return Err(anyhow::anyhow!("No previous version is available for rollback."));
                }
                Ok(Change::Rollback)
            }),
            DesktopRequest::UninstallApp { id, delete_data } => {
                self.package_change(workspace, rt, &id, |_| {
                    Ok(Change::Remove(if delete_data {
                        UninstallLevel::DeleteAppData
                    } else {
                        UninstallLevel::RetainAppData
                    }))
                })
            }
            DesktopRequest::ReviewPackage { name } => self.review_package(workspace, rt, &name),
            DesktopRequest::ConfirmPackage { name } => self.confirm_package(workspace, rt, &name),
            DesktopRequest::CancelPackage => {
                self.package_draft = None;
                self.refresh(workspace, rt, None)
            }
            DesktopRequest::LoadSource { input } => self.load_source(workspace, rt, &input),
            DesktopRequest::FetchRelease { release } => self.fetch_release(workspace, rt, release),
            DesktopRequest::Reader(request) => workspace.apply_feed_request(rt, request),
            DesktopRequest::ProviderAccess(request) => workspace.apply_provider_access(rt, request),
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
        let package_imports = self.profile.as_ref().map_or_else(Vec::new, |root| {
            package_inbox::scan(&root.join("imports")).unwrap_or_default()
        });
        let source_releases = self
            .source_releases
            .iter()
            .map(|release| SourceRelease {
                tag: release.tag.clone(),
                name: release.name.clone(),
                assets: release.assets.iter().map(|asset| asset.name.clone()).collect(),
            })
            .collect::<Vec<_>>();
        let package_review = self.package_draft.as_ref().and_then(|(name, draft)| {
            let review = draft.review()?;
            let app = review.app();
            Some(PackageReview {
                name: name.clone(),
                id: app.id.clone(),
                label: app.name.clone(),
                version: app.version,
                publisher: app.publisher.clone(),
                capabilities: app.capabilities.clone(),
                previous_version: review.previous_version(),
                repair: review.is_repair(),
            })
        });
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
            || self.context.package_imports != package_imports
            || self.context.package_review != package_review
            || self.context.source_releases != source_releases
        {
            let next = DesktopContext {
                installed,
                catalog_incomplete,
                catalog_loading,
                manager_open,
                package_imports,
                package_review,
                source_releases,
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
                crate::desktop::launch_app(root, id, digest)
            }
            None => Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
                .arg("--data-dir")
                .arg(root)
                .arg("--apps")
                .spawn(),
        }
        .map_err(|e| e.to_string())?;
        self.children.insert(id, child);
        self.next_poll = Instant::now() + APP_POLL;
        Ok(())
    }

    fn review_package(
        &mut self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
        name: &str,
    ) -> Result<(), String> {
        let root = self.profile.clone().ok_or("package manager unavailable")?;
        let (package, key) = package_inbox::read(&root.join("imports"), name)
            .map_err(|e| e.to_string())?;
        let mut draft = Draft::from_bytes(
            &format!("{name}.cavetto"),
            package,
            &format!("{name}.pub"),
            key,
        );
        draft.verify(&root).map_err(|e| e.to_string())?;
        self.package_draft = Some((name.to_string(), draft));
        self.refresh(workspace, rt, None)
    }

    fn confirm_package(
        &mut self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
        name: &str,
    ) -> Result<(), String> {
        let root = self.profile.clone().ok_or("package manager unavailable")?;
        let Some((draft_name, mut draft)) = self.package_draft.take() else {
            return Err("No verified package is waiting for confirmation.".into());
        };
        if draft_name != name {
            self.package_draft = Some((draft_name, draft));
            return Err("The reviewed package changed. Review it again.".into());
        }
        let message = draft.commit(&root).map_err(|e| e.to_string())?;
        let previous = self.catalog.clone();
        let catalog = AppCatalog::scan(&root, &previous).map_err(|e| e.to_string())?;
        let installed = summaries(&catalog);
        let incomplete = catalog.incomplete();
        self.catalog = Arc::new(catalog);
        self.next_scan = Instant::now();
        self.refresh(workspace, rt, Some((installed, incomplete)))?;
        workspace.report_desktop_error(rt, message)
    }

    fn load_source(
        &mut self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
        input: &str,
    ) -> Result<(), String> {
        let source = PackageSource::parse(input).map_err(|e| e.to_string())?;
        let releases = package_registry::list_releases(&source).map_err(|e| e.to_string())?;
        let count = releases.len();
        self.source_releases = releases;
        self.package_draft = None;
        self.refresh(workspace, rt, None)?;
        workspace.report_desktop_error(rt, &format!("Loaded {count} releases."))
    }

    fn fetch_release(
        &mut self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
        index: usize,
    ) -> Result<(), String> {
        let root = self.profile.clone().ok_or("package manager unavailable")?;
        let release = self.source_releases.get(index).cloned().ok_or("Release is no longer available.")?;
        let mut draft = if let (Some(package), Some(key)) = (
            release.assets.iter().find(|asset| asset.name.ends_with(".cavetto")),
            release.assets.iter().find(|asset| asset.name.ends_with(".pub")),
        ) {
            let package_bytes = package_registry::download(&package.url).map_err(|e| e.to_string())?;
            let key_bytes = package_registry::download(&key.url).map_err(|e| e.to_string())?;
            Draft::from_bytes(&package.name, package_bytes, &key.name, key_bytes)
        } else if let Some(tarball) = release.assets.iter().find(|asset| asset.name.ends_with(".tgz")) {
            let bytes = package_registry::download(&tarball.url).map_err(|e| e.to_string())?;
            let (package_name, package_bytes, key_name, key_bytes) =
                package_registry::extract_tarball_pair(&bytes).map_err(|e| e.to_string())?;
            Draft::from_bytes(&package_name, package_bytes, &key_name, key_bytes)
        } else {
            return Err("This release has no importable package and publisher key.".into());
        };
        draft.verify(&root).map_err(|e| e.to_string())?;
        let name = format!("release:{}", release.tag);
        self.package_draft = Some((name, draft));
        self.refresh(workspace, rt, None)
    }

    fn apply_installed_access(
        &mut self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
        id: &str,
        capability: &str,
        allow: bool,
    ) -> Result<(), String> {
        let root = self.profile.clone().ok_or("package manager unavailable")?;
        let (entries, _) = Entry::list(&root).map_err(|e| e.to_string())?;
        let entry = entries
            .into_iter()
            .find(|entry| entry.status.id == id && entry.status.installed)
            .ok_or("installed application not found")?;
        let permission = match capability {
            "storage.app" => Permission::Storage,
            "file.picker" => Permission::Feed,
            _ => return Err("permission is unavailable".into()),
        };
        let pending = entry.review_access(&root, permission).map_err(|e| e.to_string())?;
        let restoring = matches!(pending.change, Change::Access(_, AccessChange::Restore));
        if restoring != allow {
            return Err("The permission state changed. Review access again.".into());
        }
        let message = entry.apply(&root, pending).map_err(|e| e.to_string())?;
        let info = entry.info.ok_or("application manifest is unavailable")?;
        self.selection = Some(Selection::new(&info, capability.to_string()));
        self.refresh(workspace, rt, None)?;
        workspace.report_desktop_error(rt, message)
    }

    fn package_change(
        &mut self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
        id: &str,
        change: impl FnOnce(&Entry) -> anyhow::Result<Change>,
    ) -> Result<(), String> {
        let root = self.profile.as_ref().ok_or("package manager unavailable")?;
        let (entries, _) = Entry::list(root).map_err(|e| e.to_string())?;
        let entry = entries
            .into_iter()
            .find(|entry| entry.status.id == id && entry.status.installed)
            .ok_or("installed application not found")?;
        let change = change(&entry).map_err(|e| e.to_string())?;
        let pending = entry.request(root, change).map_err(|e| e.to_string())?;
        let message = entry.apply(root, pending).map_err(|e| e.to_string())?;
        let previous = self.catalog.clone();
        let catalog = AppCatalog::scan(root, &previous).map_err(|e| e.to_string())?;
        let installed = summaries(&catalog);
        let incomplete = catalog.incomplete();
        self.catalog = Arc::new(catalog);
        self.next_scan = Instant::now();
        self.refresh(workspace, rt, Some((installed, incomplete)))?;
        workspace.report_desktop_error(rt, message)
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
                let mut failed = false;
                self.children.retain(|_, child| match child.try_wait() {
                    Ok(None) => true,
                    result => {
                        self.next_scan = now;
                        failed |= !matches!(result, Ok(Some(status)) if status.success());
                        false
                    }
                });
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
