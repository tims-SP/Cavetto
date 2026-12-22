//! Spec: docs/specs/runtime-and-core.md, docs/specs/rune-backend.md.
//! Only a desktop embedding the signed-in user's bundled shell may start
//! another copy of itself. The shell receives display metadata, never paths,
//! external commands, verification handles or launch authority.
mod access;
use super::{BundleSource, Runtime, Workspace};
use access::Selection;
use cavetto_core::install::AppCatalog;
#[cfg(target_os = "android")]
use cavetto_foundation::AndroidInstalledProfile;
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

struct CatalogRows {
    installed: Vec<InstalledSummary>,
    incomplete: bool,
    #[cfg(target_os = "android")]
    profile: AndroidInstalledProfile,
}

impl CatalogRows {
    fn unavailable() -> Self {
        Self {
            installed: Vec::new(),
            incomplete: true,
            #[cfg(target_os = "android")]
            profile: AndroidInstalledProfile::Unavailable,
        }
    }
}

type Scan = io::Result<(AppCatalog, CatalogRows)>;

#[cfg(target_os = "android")]
fn android_registry_identity(root: &Path) -> io::Result<Option<[(u64, u64); 4]>> {
    use std::os::unix::fs::MetadataExt;

    let installed_apps = root.join("installed-apps");
    let spaces = cavetto_core::storage::StorageSpaces::unified(&installed_apps);
    let installs = spaces.system_root.join("installs");
    let mut identity = [(0, 0); 4];
    for (index, path) in [
        root,
        installed_apps.as_path(),
        spaces.system_root.as_path(),
        installs.as_path(),
    ]
    .into_iter()
    .enumerate()
    {
        match path.symlink_metadata() {
            Ok(meta) if meta.is_dir() => identity[index] = (meta.dev(), meta.ino()),
            Err(error) if index == 1 && error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "installed app profile contains a redirected directory",
                ));
            }
            Err(error) => return Err(error),
        }
    }
    Ok(Some(identity))
}

pub(super) struct Desktop {
    profile: Option<PathBuf>,
    #[cfg(target_os = "android")]
    android_catalog_root: Option<PathBuf>,
    context: DesktopContext,
    catalog: Arc<AppCatalog>,
    selection: Option<Selection>,
    scanning: Option<JoinHandle<Scan>>,
    next_scan: Instant,
    children: BTreeMap<Option<String>, Child>,
    next_poll: Instant,
}

impl Desktop {
    pub(super) fn new(
        source: Option<&BundleSource>,
        root: &Path,
        #[cfg(target_os = "android")] android_catalog_root: Option<PathBuf>,
    ) -> Self {
        let profile = match source {
            #[cfg(feature = "bundled-desktop")]
            Some(BundleSource::Bundled { .. }) if DESKTOP => Some(root.to_path_buf()),
            _ => None,
        };
        let _ = root;
        let catalog_loading = profile.is_some();
        #[cfg(target_os = "android")]
        let catalog_loading = catalog_loading || android_catalog_root.is_some();
        let context = DesktopContext {
            platform: std::env::consts::OS.to_owned(),
            manager_available: profile.is_some(),
            catalog_loading,
            #[cfg(target_os = "android")]
            android_installed_profile: if android_catalog_root.is_some() {
                AndroidInstalledProfile::Checking
            } else {
                AndroidInstalledProfile::Unselected
            },
            provider_access_available: DESKTOP && source.is_some(),
            android_connections_available: cfg!(target_os = "android")
                && matches!(source, Some(BundleSource::EmbeddedFramework { framework }) if framework == "foundation"),
            file_picker_available: DESKTOP
                && source.is_some()
                && cavetto_capability_gateway::FileDialog::system_support().select_file,
            ..DesktopContext::default()
        };
        Self {
            profile,
            #[cfg(target_os = "android")]
            android_catalog_root,
            context,
            catalog: Arc::default(),
            selection: None,
            scanning: None,
            next_scan: Instant::now(),
            children: BTreeMap::new(),
            next_poll: Instant::now(),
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
            DesktopRequest::Launch { id } => self
                .launch(Some(id))
                .and_then(|()| self.refresh(workspace, rt, None)),
            DesktopRequest::Reader(request) => workspace.apply_feed_request(rt, request),
            DesktopRequest::Books(request) => workspace.apply_books_update_request(rt, request),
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
        scan: Option<CatalogRows>,
    ) -> Result<(), String> {
        #[cfg(target_os = "android")]
        let profile_status = scan
            .as_ref()
            .map_or(self.context.android_installed_profile, |rows| rows.profile);
        let (mut installed, catalog_incomplete, catalog_loading) = match scan {
            Some(rows) => (rows.installed, rows.incomplete, false),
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
        #[cfg(not(target_os = "android"))]
        let profile_changed = false;
        #[cfg(target_os = "android")]
        let profile_changed = self.context.android_installed_profile != profile_status;
        if profile_changed
            || self.context.installed != installed
            || self.context.catalog_incomplete != catalog_incomplete
            || self.context.catalog_loading != catalog_loading
            || self.context.manager_open != manager_open
        {
            let next = DesktopContext {
                installed,
                catalog_incomplete,
                catalog_loading,
                manager_open,
                #[cfg(target_os = "android")]
                android_installed_profile: profile_status,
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

    // Android displays the same verified catalog without acquiring the
    // desktop manager or process-launch capabilities of a desktop profile.
    fn catalog_root(&self) -> Option<&Path> {
        #[cfg(target_os = "android")]
        if let Some(root) = &self.android_catalog_root {
            return Some(root);
        }
        self.profile.as_deref()
    }

    // Return the time until the next pending job. A workspace with no open
    // child and a hidden Apps tab sleeps on its command queue indefinitely.
    pub(super) fn tick(
        &mut self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
    ) -> Result<Option<Duration>, String> {
        if self.catalog_root().is_none() {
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
            let (next, rows) = match worker.join() {
                Ok(Ok(result)) => result,
                _ => (AppCatalog::default(), CatalogRows::unavailable()),
            };
            // Never authorize a launch from a stale or partially published
            // view. Retry a failed publication with the next read-only scan.
            self.catalog = Arc::default();
            self.refresh(workspace, rt, Some(rows))?;
            self.catalog = Arc::new(next);
        }
        if workspace.apps_visible() {
            if self.scanning.is_none() && now >= self.next_scan {
                let path = self
                    .catalog_root()
                    .expect("checked catalog root")
                    .to_path_buf();
                let previous = self.catalog.clone();
                self.next_scan = now + INDEX_INTERVAL;
                let worker = Builder::new().name("app-catalog".into()).spawn(move || {
                    #[cfg(target_os = "android")]
                    let identity = match android_registry_identity(&path)? {
                        Some(identity) => identity,
                        None => {
                            return Ok((
                                AppCatalog::default(),
                                CatalogRows {
                                    installed: Vec::new(),
                                    incomplete: false,
                                    profile: AndroidInstalledProfile::Missing,
                                },
                            ));
                        }
                    };
                    let next = AppCatalog::scan(&path, &previous)?;
                    #[cfg(target_os = "android")]
                    if android_registry_identity(&path)? != Some(identity) {
                        return Err(io::Error::new(
                            io::ErrorKind::Interrupted,
                            "installed app profile changed while scanning",
                        ));
                    }
                    let rows = CatalogRows {
                        installed: summaries(&next),
                        incomplete: next.incomplete(),
                        #[cfg(target_os = "android")]
                        profile: AndroidInstalledProfile::Readable,
                    };
                    Ok((next, rows))
                });
                match worker {
                    Ok(worker) => self.scanning = Some(worker),
                    Err(error) => {
                        self.catalog = Arc::default();
                        self.refresh(workspace, rt, Some(CatalogRows::unavailable()))?;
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
