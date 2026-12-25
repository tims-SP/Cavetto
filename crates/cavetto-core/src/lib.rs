//! Spec: docs/specs/runtime-and-core.md (CON-CORE-IDENTITY, CON-SOURCE-GENERATION, CON-THREE-SPACE-STORAGE, CTR-APP-ECOSYSTEM-ARCH, CTR-APP-UPDATE-0.1)
//! Trusted, in-process host for bundled Cavetto applications.
//!
//! Only the composition root owns Core. Bind a Subject when creating an execution
//! context. Never resolve a caller from application-supplied names or JSON.
// Keep the signed envelope and SDK verifier available in the production
// WASI worker without linking native storage, execution or host providers.
pub mod app;
pub mod exchange;
#[cfg(not(target_os = "wasi"))]
pub mod execution;
#[cfg(not(target_os = "wasi"))]
pub mod file_import;
#[cfg(not(target_os = "wasi"))]
pub mod install;
#[cfg(not(target_os = "wasi"))]
pub mod migration;
pub mod package;
#[cfg(not(target_os = "wasi"))]
pub mod presentation;
#[cfg(not(target_os = "wasi"))]
pub mod storage;
#[cfg(not(target_os = "wasi"))]
pub mod tasks;

#[cfg(not(target_os = "wasi"))]
use std::{
    cmp::Ordering,
    collections::BTreeMap,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::{Arc, Weak},
};
#[cfg(not(target_os = "wasi"))]
use uuid::Uuid;
#[cfg(not(target_os = "wasi"))]
use cavetto_capability_gateway::AppGateway;
#[cfg(not(target_os = "wasi"))]
use crate::{
    exchange::Exchange,
    install::{DataPolicy, InstallStore, Release},
    package::Manifest,
    presentation::Presentation,
    storage::{
        clear_directory_contents, dir_stats_no_follow, export_home_to_destination, list_home_entries,
        read_home_file, write_home_file, CavettoHomeUsage, CleanupReceipt, CleanupScope,
        ExportReceipt, HomeEntry, StorageSpaces, StorageUsageReport, UninstallLevel,
        UninstallReceipt, HOST_DIRECTORY_SYNC_NOTE, HOST_DIRECTORY_SYNC_SUPPORTED,
    },
    tasks::Tasks,
};

#[cfg(not(target_os = "wasi"))]
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
struct SignedReleaseIdentity {
    publisher: String,
    digest: String,
    version: u64,
}

#[cfg(not(target_os = "wasi"))]
#[derive(Clone, Debug)]
pub struct Subject {
    app: String,
    installation: String,
    instance: String,
    generation: String,
    version: u64,
    live: Weak<()>,
    signed_release: Option<SignedReleaseIdentity>,
    signed_launch_lease: Option<Weak<install::AppLease>>,
}

#[cfg(not(target_os = "wasi"))]
fn fresh_id() -> String {
    Uuid::new_v4().to_string()
}

#[cfg(not(target_os = "wasi"))]
impl Subject {
    fn bind(app: String, installation: String, instance: String, version: u64) -> (Self, Arc<()>) {
        let lifetime = Arc::new(());
        let subject = Self {
            app,
            installation,
            instance,
            generation: fresh_id(),
            version,
            live: Arc::downgrade(&lifetime),
            signed_release: None,
            signed_launch_lease: None,
        };
        (subject, lifetime)
    }

    pub fn app(&self) -> &str {
        &self.app
    }
    pub fn installation(&self) -> &str {
        &self.installation
    }
    pub fn instance(&self) -> &str {
        &self.instance
    }
    pub fn generation(&self) -> &str {
        &self.generation
    }
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Compare a manager's release receipt with this live signed generation.
    /// This checks identity only. A task still needs its own current approval.
    #[must_use]
    pub fn matches_signed_release(&self, publisher: &str, digest: &str) -> bool {
        self.is_live()
            && self.signed_release.as_ref().is_some_and(|release| {
                release.publisher == publisher
                    && release.digest == digest
                    && release.version == self.version
            })
    }

    /// Installed generations also expire when their host releases the launch
    /// lease, even if the VM has not finished shutting down.
    pub fn is_live(&self) -> bool {
        self.live.strong_count() != 0
            && self
                .signed_launch_lease
                .as_ref()
                .is_none_or(|lease| lease.strong_count() != 0)
    }

    #[cfg(test)]
    fn test(app: &str) -> Self {
        static LIVE: std::sync::LazyLock<Arc<()>> = std::sync::LazyLock::new(Arc::default);
        Self {
            app: app.into(),
            installation: app.into(),
            instance: fresh_id(),
            generation: fresh_id(),
            version: 1,
            live: Arc::downgrade(&LIVE),
            signed_release: None,
            signed_launch_lease: None,
        }
    }
}

// A host-generated UUID identifies a single incarnation globally. Liveness
// must never participate in a map key or change its ordering during cleanup.
#[cfg(not(target_os = "wasi"))]
impl PartialEq for Subject {
    fn eq(&self, other: &Self) -> bool {
        self.generation == other.generation
    }
}
#[cfg(not(target_os = "wasi"))]
impl Eq for Subject {}
#[cfg(not(target_os = "wasi"))]
impl Ord for Subject {
    fn cmp(&self, other: &Self) -> Ordering {
        self.generation.cmp(&other.generation)
    }
}
#[cfg(not(target_os = "wasi"))]
impl PartialOrd for Subject {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
#[cfg(not(target_os = "wasi"))]
impl Hash for Subject {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.generation.hash(state)
    }
}

#[cfg(not(target_os = "wasi"))]
struct Running {
    subject: Subject,
    origin: RunningOrigin,
    gateway: Arc<AppGateway>,
    manifest: Option<Manifest>,
    owner: execution::Owner,
}

#[cfg(not(target_os = "wasi"))]
enum RunningOrigin {
    Core(Arc<()>),
    Runtime(Arc<app::InstalledApp>),
}

/// Host control plane. This slice runs one live instance per installation.
/// Closing a presentation alone does not retire its provider.
#[cfg(not(target_os = "wasi"))]
pub struct Core {
    running: BTreeMap<String, Running>,
    exchange: Exchange,
    tasks: Tasks,
    presentation: Presentation,
    // Keep the exclusive installation lock until all execution owners are gone.
    store: InstallStore,
}

#[cfg(not(target_os = "wasi"))]
impl Core {
    pub fn open(root: &Path) -> Result<Self, String> {
        // Keep private data, grants and task receipts under one private
        // directory. The host owns the permissions of pre-existing paths.
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(root)
                .map_err(|e| e.to_string())?;
        }
        let spaces = StorageSpaces::legacy(root);
        let store = InstallStore::open(root)?;
        Ok(Self {
            running: BTreeMap::new(),
            exchange: Exchange::default(),
            tasks: Tasks::open(&spaces.system_root.join("tasks"))?,
            presentation: Presentation::open(&spaces.system_root.join("presentation"))?,
            store,
        })
    }

    /// Open Core with strict Three-Space isolation (`System`, `App Sandbox`, `Cavetto Home`).
    pub fn open_spaces(spaces: StorageSpaces) -> Result<Self, String> {
        let store = InstallStore::open_spaces(spaces)?;
        let sys_root = store.spaces().system_root.clone();
        Ok(Self {
            running: BTreeMap::new(),
            exchange: Exchange::default(),
            tasks: Tasks::open(&sys_root.join("tasks"))?,
            presentation: Presentation::open(&sys_root.join("presentation"))?,
            store,
        })
    }

    pub fn spaces(&self) -> &StorageSpaces {
        self.store.spaces()
    }

    pub fn home_root(&self) -> &Path {
        &self.store.spaces().home_root
    }

    /// Host-only diagnostics for entries isolated during startup. The original
    /// files are left in place for offline repair before the next open.
    pub fn recovery_issues(&self) -> Vec<&str> {
        self.store
            .recovery_issues()
            .chain(self.tasks.recovery_issues().iter().map(String::as_str))
            .collect()
    }

    /// The caller supplies an independently authenticated release tuple.
    /// No app code runs during installation. A successful update ends the old
    /// generation; the host must bind the new release before dispatch resumes.
    pub fn install(
        &mut self,
        app: &str,
        publisher: &str,
        version: u64,
        schema: u32,
        artifact: &[u8],
        expected_sha256: &str,
    ) -> Result<(), String> {
        let result = self
            .store
            .install(app, publisher, version, schema, artifact, expected_sha256);
        self.reconcile(app);
        result
    }

    pub fn rollback(&mut self, app: &str) -> Result<(), String> {
        let result = self.store.rollback(app);
        self.reconcile(app);
        result
    }

    // A disk error after rename may already have changed the selection.
    fn reconcile(&mut self, app: &str) {
        if let Some(active) = self.running.get(app) {
            if !self.store.active(app).is_ok_and(|r| {
                r.installation == active.subject.installation && r.version == active.subject.version
            }) {
                self.close(app);
            }
        }
    }

    pub fn uninstall(&mut self, app: &str, policy: DataPolicy) -> Result<(), String> {
        self.close(app);
        self.store.uninstall(app, policy)
    }

    /// Withdraw this installation and reject every known version on reimport.
    /// Newer releases still require the pinned publisher and an independent pin.
    pub fn revoke_package(&mut self, app: &str, policy: DataPolicy) -> Result<(), String> {
        self.close(app);
        self.store.remove(app, policy, true)
    }

    /// The trusted execution owner binds the verified bytes to its supported
    /// implementation. Unknown or incompatible releases never get a subject.
    /// Keep validation side-effect free until activation returns successfully.
    /// The installation lock or backend initialization can still fail.
    pub fn activate(
        &mut self,
        app: &str,
        bind: impl FnOnce(&install::Release) -> Result<(), String>,
    ) -> Result<Subject, String> {
        if self.running.contains_key(app) || self.store.has_live_launch(app) {
            return Err("app is already active".into());
        }
        let trial = self.store.begin_activation(app)?;
        let result = self.prepare(app, bind).and_then(|(release, manifest)| {
            let subject = self.launch(release, manifest, fresh_id())?;
            if trial {
                self.store.confirm_activation(app)?;
            }
            Ok(subject)
        });
        if trial {
            if let Err(failure) = result {
                self.close(app);
                return match self.rollback(app) {
                    Ok(()) => Err(format!(
                        "update failed ({failure}), previous release restored"
                    )),
                    Err(e) => Err(format!("update failed ({failure}), recovery required: {e}")),
                };
            }
        }
        result
    }

    fn prepare(
        &self,
        app: &str,
        bind: impl FnOnce(&Release) -> Result<(), String>,
    ) -> Result<(Release, Option<Manifest>), String> {
        let release = self.store.active(app)?;
        let manifest = self.store.manifest(app)?;
        if let Some(m) = &manifest {
            self.check_launch(m)?;
        }
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| bind(&release)))
            .map_err(|_| "application binding panicked")??;
        Ok((release, manifest))
    }

    pub fn reload(
        &mut self,
        who: &Subject,
        bind: impl FnOnce(&install::Release) -> Result<(), String>,
    ) -> Result<Subject, String> {
        self.gateway(who)?;
        if matches!(self.running[who.app()].origin, RunningOrigin::Runtime(_)) {
            return Err("registered runtime must reload through its host".into());
        }
        let (release, manifest) = self.prepare(who.app(), bind)?;
        self.close(who.app());
        self.launch(release, manifest, who.instance.clone())
    }

    fn launch(
        &mut self,
        release: Release,
        manifest: Option<Manifest>,
        instance: String,
    ) -> Result<Subject, String> {
        let (subject, lifetime) =
            Subject::bind(release.app, release.installation, instance, release.version);
        let gateway = Arc::new(AppGateway::open_declared(
            &self.store.data_dir(subject.app())?,
            subject.installation(),
            subject.generation(),
            manifest
                .as_ref()
                .map(|m| m.capabilities.as_slice())
                .unwrap_or_default(),
        )?);
        self.register_running(subject, gateway, manifest, RunningOrigin::Core(lifetime))
    }

    fn register_running(
        &mut self,
        subject: Subject,
        gateway: Arc<AppGateway>,
        manifest: Option<Manifest>,
        origin: RunningOrigin,
    ) -> Result<Subject, String> {
        let owner = execution::Owner::start(
            subject.clone(),
            gateway.clone(),
            manifest.as_ref().map(|m| m.capabilities.clone()),
        )?;
        if let Some(m) = &manifest {
            for feature in &m.provides {
                self.exchange
                    .register(&subject, feature.operation, feature.version)?;
            }
        }
        self.running.insert(
            subject.app.clone(),
            Running {
                subject: subject.clone(),
                origin,
                gateway,
                owner,
                manifest,
            },
        );
        Ok(subject)
    }

    pub fn subject(&self, app: &str) -> Result<Subject, String> {
        self.running
            .get(app)
            .filter(|a| a.subject.is_live())
            .map(|a| a.subject.clone())
            .ok_or_else(|| format!("{app} is not active"))
    }

    /// Trusted control path. App calls only receive the bound invoke operation.
    pub fn gateway(&self, subject: &Subject) -> Result<&AppGateway, String> {
        self.running
            .get(subject.app())
            .filter(|a| &a.subject == subject && a.subject.is_live())
            .map(|a| a.gateway.as_ref())
            .ok_or_else(|| "foreign or retired generation".into())
    }

    /// Host-only private provider storage. Do not send this path to clients.
    pub fn data_dir(&self, owner: &Subject) -> Result<PathBuf, String> {
        self.gateway(owner)?;
        self.store.business_dir(owner.app())
    }

    /// The Host supplies the confirmed destination and bytes already owned by
    /// the caller. A borrowed resource must follow the owner's delegation path.
    pub fn save_owned(
        &mut self,
        caller: &Subject,
        provider: &Subject,
        root: &Path,
        name: &str,
        bytes: Vec<u8>,
    ) -> Result<tasks::TaskId, String> {
        let directory = self.authorize_save(caller, provider, root, name)?;
        self.tasks.save(caller, provider, &directory, name, bytes)
    }

    /// Start an owned, Host-confirmed save under its already accepted ID.
    /// Observe the terminal result through `Tasks::read_admission_result`.
    ///
    /// # Errors
    /// Applies the same destination checks as `save_owned` and rejects an
    /// unknown, already executed, or no longer authorized admission.
    pub fn save_owned_admitted(
        &mut self,
        id: &tasks::TaskId,
        caller: &Subject,
        provider: &Subject,
        root: &Path,
        name: &str,
        bytes: Vec<u8>,
    ) -> Result<(), String> {
        let directory = self.authorize_save(caller, provider, root, name)?;
        let exchange = &self.exchange;
        let verify = |caller: &Subject, provider: &Subject| {
            exchange
                .authorize(caller, provider, exchange::Operation::Save)
                .ok()?;
            exchange.save_epoch(caller, provider)
        };
        self.tasks.save_admitted_with_journal(
            id,
            caller,
            provider,
            &verify,
            tasks::AdmittedSave {
                directory: &directory,
                name,
                content: bytes,
                journal: None,
            },
        )
    }

    /// Check a single Host-confirmed selection and return its canonical
    /// directory. Use it immediately for the named save. This does not transfer
    /// resource ownership or grant future access. For borrowed content the Host
    /// must also consume the owner's delegation through `Exchange::accept_save`.
    ///
    /// # Errors
    /// Rejects retired participants, missing dependencies, declarations or
    /// grants, invalid paths, and a denied or mismatched picker result.
    pub fn authorize_save(
        &self,
        caller: &Subject,
        provider: &Subject,
        root: &Path,
        name: &str,
    ) -> Result<PathBuf, String> {
        self.gateway(caller)?;
        self.gateway(provider)?;
        if self.running[caller.app()].manifest.is_some()
            && self.resolve_dependency(caller, exchange::Operation::Save, 1)? != *provider
        {
            return Err("caller selected another save provider".into());
        }
        self.authorize_save_destination(caller, provider, root, name)
    }

    /// Check the exact provider generation confirmed by the Host for this save.
    /// As with [`Self::authorize_save`], borrowed bytes still require the owner's
    /// delegation and [`Exchange::accept_save`] for this same provider.
    ///
    /// # Errors
    /// Rejects an unavailable or undeclared selection, missing authority, or
    /// an invalid destination. The default provider is never substituted.
    pub fn authorize_selected_save(
        &self,
        caller: &Subject,
        provider: &Subject,
        root: &Path,
        name: &str,
    ) -> Result<PathBuf, String> {
        self.resolve_selected_dependency(caller, exchange::Operation::Save, 1, provider)?;
        self.authorize_save_destination(caller, provider, root, name)
    }

    fn authorize_save_destination(
        &self,
        caller: &Subject,
        provider: &Subject,
        root: &Path,
        name: &str,
    ) -> Result<PathBuf, String> {
        if self.running[provider.app()]
            .manifest
            .as_ref()
            .is_some_and(|manifest| !manifest.capabilities.iter().any(|id| id == "file.picker"))
        {
            return Err("provider did not declare file.picker".into());
        }
        self.exchange
            .authorize(caller, provider, exchange::Operation::Save)?;
        if !tasks::valid_name(name) || !root.is_dir() {
            return Err("invalid save destination".into());
        }
        let directory = root.canonicalize().map_err(|e| e.to_string())?;
        self.gateway(provider)?
            .picked_file(provider.generation(), &directory.join(name))?;
        Ok(directory)
    }

    pub fn app_sandbox_dir(&self, app: &str) -> Result<PathBuf, String> {
        self.store.data_dir(app)
    }

    pub fn app_cache_dir(&self, app: &str) -> Result<PathBuf, String> {
        self.store.app_cache_dir(app)
    }

    pub fn uninstall_tiered(
        &mut self,
        app: &str,
        level: UninstallLevel,
    ) -> Result<UninstallReceipt, String> {
        let sandbox = self.store.data_dir(app).ok();
        let (before_bytes, before_files) = match &sandbox {
            Some(dir) => dir_stats_no_follow(dir)?,
            None => (0, 0),
        };
        let policy = match level {
            UninstallLevel::RetainAppData => DataPolicy::Retain,
            UninstallLevel::DeleteAppData => DataPolicy::Delete,
        };
        self.uninstall(app, policy)?;
        let (after_bytes, after_files) = match &sandbox {
            Some(dir) if level == UninstallLevel::RetainAppData => dir_stats_no_follow(dir)?,
            _ => (0, 0),
        };
        Ok(UninstallReceipt {
            app: app.to_string(),
            level,
            grants_revoked: true,
            reclaimed_bytes: before_bytes.saturating_sub(after_bytes),
            reclaimed_files: before_files.saturating_sub(after_files),
            sandbox_retained: level == UninstallLevel::RetainAppData,
            cavetto_home_preserved: true,
        })
    }

    pub fn storage_usage(&self) -> Result<StorageUsageReport, String> {
        let system = self.store.system_usage()?;
        let app_sandboxes = self.store.sandbox_inventory()?;
        let home_entries = list_home_entries(self.home_root())?;
        let home_total_bytes = home_entries.iter().map(|e| e.bytes).sum();
        let home_file_count = home_entries.len() as u64;
        let spaces_meta = self.spaces();
        Ok(StorageUsageReport {
            spaces: vec![
                format!("system:{}", spaces_meta.system_root.display()),
                format!("app_sandbox:{}", spaces_meta.sandbox_root.display()),
                format!("cavetto_home:{}", spaces_meta.home_root.display()),
            ],
            system,
            app_sandboxes,
            cavetto_home: CavettoHomeUsage {
                root: self.home_root().to_string_lossy().into_owned(),
                total_bytes: home_total_bytes,
                file_count: home_file_count,
                entries: home_entries,
            },
            host_directory_sync_supported: HOST_DIRECTORY_SYNC_SUPPORTED,
            host_directory_sync_note: HOST_DIRECTORY_SYNC_NOTE.to_string(),
        })
    }

    pub fn cleanup_storage(&mut self, scope: CleanupScope) -> Result<CleanupReceipt, String> {
        let mut reclaimed_bytes = 0u64;
        let mut reclaimed_files = 0u64;
        let mut cleared_paths = Vec::new();
        let (scope_label, directories) = match scope {
            CleanupScope::SystemCaches => (
                "system_caches".to_string(),
                self.spaces().system_cache_dirs()?,
            ),
            CleanupScope::AppCaches { app } => (
                format!("app_caches:{}", app.as_deref().unwrap_or("all")),
                self.store
                    .idle_cache_dirs(app.as_deref())
                    .map_err(install::err)?,
            ),
            CleanupScope::AllCaches => {
                let mut directories = self.store.idle_cache_dirs(None).map_err(install::err)?;
                directories.extend(self.spaces().system_cache_dirs()?);
                ("all_caches".to_string(), directories)
            }
            CleanupScope::RetainedAppSandbox { app } => {
                // Closing here would retire a live subject and its mounts
                // before the store rejected the attempted purge.
                let (b, f, path) = self.store.purge_retained_sandbox(&app)?;
                reclaimed_bytes = b;
                reclaimed_files = f;
                if b > 0 || f > 0 {
                    cleared_paths.push(path);
                }
                (format!("retained_app_sandbox:{app}"), Vec::new())
            }
        };
        for dir in directories {
            let (b, f) = clear_directory_contents(&dir)?;
            reclaimed_bytes = reclaimed_bytes.saturating_add(b);
            reclaimed_files = reclaimed_files.saturating_add(f);
            if b > 0 || f > 0 {
                cleared_paths.push(dir.to_string_lossy().into_owned());
            }
        }

        Ok(CleanupReceipt {
            scope: scope_label,
            reclaimed_bytes,
            reclaimed_files,
            cleared_paths,
            cavetto_home_untouched: true,
        })
    }

    pub fn write_home_file(&self, relative_path: &str, bytes: &[u8]) -> Result<HomeEntry, String> {
        write_home_file(self.home_root(), relative_path, bytes)
    }

    pub fn read_home_file(&self, relative_path: &str) -> Result<Vec<u8>, String> {
        read_home_file(self.home_root(), relative_path)
    }

    pub fn list_home_entries(&self) -> Result<Vec<HomeEntry>, String> {
        list_home_entries(self.home_root())
    }

    pub fn export_home(
        &self,
        relative_paths: Option<&[String]>,
        dest_dir: &Path,
    ) -> Result<ExportReceipt, String> {
        export_home_to_destination(self.spaces(), relative_paths, dest_dir)
    }

    pub fn exchange(&mut self) -> &mut Exchange {
        &mut self.exchange
    }
    pub fn presentation(&mut self) -> &mut Presentation {
        &mut self.presentation
    }
    pub fn presentation_state(&self) -> &Presentation {
        &self.presentation
    }
    pub fn tasks(&mut self) -> &mut Tasks {
        &mut self.tasks
    }

    pub fn close(&mut self, app: &str) -> bool {
        let Some(Running {
            subject,
            origin,
            gateway,
            owner,
            ..
        }) = self.running.remove(app)
        else {
            return false;
        };
        let runtime_launch = match origin {
            RunningOrigin::Core(lifetime) => {
                drop(lifetime);
                None
            }
            RunningOrigin::Runtime(launch) => Some(launch),
        };
        drop(owner);
        self.presentation.retire(&subject);
        self.exchange.retire(&subject);
        self.tasks.retire(&subject);
        gateway.shutdown();
        drop(runtime_launch);
        true
    }
}

#[cfg(not(target_os = "wasi"))]
impl Drop for Core {
    fn drop(&mut self) {
        while let Some(app) = self.running.keys().next().cloned() {
            self.close(&app);
        }
    }
}
