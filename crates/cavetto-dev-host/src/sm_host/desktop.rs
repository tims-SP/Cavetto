//! Spec: docs/specs/runtime-and-core.md, docs/specs/rune-backend.md.
//! Only a desktop embedding the signed-in user's bundled shell may start
//! another copy of itself. The shell receives display metadata, never paths,
//! external commands, verification handles or launch authority.
use super::{BundleSource, Runtime, Workspace};
use cavetto_core::{install::InstallStatus, Core};
use cavetto_foundation::{DesktopContext, DesktopRequest, InstalledSummary};
use cavetto_scene_mutation::contract::HostEvent;
use std::{
    collections::BTreeMap,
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

#[derive(Default)]
struct Catalog {
    records: Vec<InstallStatus>,
    installed: Vec<InstalledSummary>,
    digests: BTreeMap<String, String>,
}

impl Catalog {
    // Verification may read multiple large archives. Never do that on the
    // JS owner or on the rendering thread. The process lease is short-lived.
    fn read(root: &Path, previous: Arc<Self>) -> Result<Arc<Self>, String> {
        let core = Core::open_apps(root).map_err(|e| e.to_string())?;
        let records = core.installations().map_err(|e| e.to_string())?;
        if records == previous.records {
            return Ok(previous);
        }
        let mut installed = Vec::new();
        let mut digests = BTreeMap::new();
        for record in records.iter().filter(|r| r.installed) {
            let Ok(info) = core.trusted_app_info(&record.id) else {
                // An unverified row may be removed with the trusted manager.
                // Never expose it to the shell as a launchable application.
                continue;
            };
            if info.publisher != record.publisher || Some(info.version) != record.version {
                continue;
            }
            digests.insert(info.id.clone(), info.digest.clone());
            installed.push(InstalledSummary {
                id: info.id,
                label: info.name,
                version: info.version,
                enabled: record.enabled,
                publisher: Some(info.publisher),
                capabilities: info.capabilities,
                digest: Some(info.digest),
            });
        }
        Ok(Arc::new(Self {
            records,
            digests,
            installed,
        }))
    }
}

pub(super) struct Desktop {
    profile: Option<PathBuf>,
    context: DesktopContext,
    catalog: Arc<Catalog>,
    scanning: Option<JoinHandle<Result<Arc<Catalog>, String>>>,
    next_scan: Instant,
    children: BTreeMap<Option<String>, Child>,
    next_poll: Instant,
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
            provider_access_available: DESKTOP && source.is_some(),
            ..DesktopContext::default()
        };
        Self {
            profile,
            context,
            catalog: Arc::default(),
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
            DesktopRequest::ManageApps => self.launch(None),
            DesktopRequest::Launch { id } => self.launch(Some(id)),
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

    fn launch(&mut self, id: Option<String>) -> Result<(), String> {
        let root = self.profile.as_ref().ok_or("not a bundled desktop")?;
        if self.children.contains_key(&id) {
            return Err("application already open".into());
        }
        let child = match id.as_deref() {
            Some(id) => {
                let digest = self.catalog.digests.get(id).ok_or("unknown application")?;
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

    // Return the time until the next pending job. A workspace with no open
    // child and a hidden Apps tab sleeps on its command queue indefinitely.
    pub(super) fn tick(
        &mut self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
    ) -> Result<Option<Duration>, String> {
        let Some(root) = self.profile.as_ref() else {
            return Ok(None);
        };
        let now = Instant::now();
        let mut wait = None;
        if !self.children.is_empty() {
            if now >= self.next_poll {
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
                if failed {
                    workspace.report_desktop_error(rt, "The app closed unexpectedly or could not start. Check its installation in Manage apps.")?;
                }
            }
            wait = Some(self.next_poll.saturating_duration_since(now));
        }
        if self.scanning.as_ref().is_some_and(JoinHandle::is_finished) {
            let worker = self.scanning.take().expect("checked scanning task");
            self.next_scan = now + INDEX_INTERVAL;
            let next = worker.join().map_err(|_| "catalog worker stopped")??;
            if self.context.installed != next.installed {
                self.context.installed = next.installed.clone();
                self.project(workspace, rt)?;
            }
            self.catalog = next;
        }
        if workspace.apps_visible() {
            if self.scanning.is_none() && now >= self.next_scan {
                let path = root.clone();
                let previous = self.catalog.clone();
                self.next_scan = now + INDEX_INTERVAL;
                self.scanning = Some(
                    Builder::new()
                        .name("app-catalog".into())
                        .spawn(move || Catalog::read(&path, previous))
                        .map_err(|e| e.to_string())?,
                );
            }
            let scan = self.next_scan.saturating_duration_since(now);
            wait = Some(wait.map_or(scan, |other| other.min(scan)));
        } else {
            self.next_scan = now;
        }
        if self.scanning.is_some() {
            return Ok(Some(WORKER_POLL));
        }
        Ok(wait)
    }
}
