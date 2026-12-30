//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
//! Prepare a complete trusted workspace before retiring live workers. Missing
//! optional applications keep their installation tombstone and no target,
//! subject, or mount.
use super::{
    activate_core_app, install_bundled,
    reading::{reader_state, Position},
    start_vm, Article, BooksState, Bundle, Core, ImagesState, MountId, Operation, ResourceRef,
    Runtime, Skin, Sources, Subject, Target, UninstallLevel, VideosState, Workspace, APPS, BOARD,
    BOOKS, FILES, HOME, IMAGES, READER, SELECTED, SHELL, VIDEO,
};
use cavetto_core::storage::AppStorageLease;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Clone)]
pub(super) struct Mounted {
    pub(super) target: Target,
    pub(super) subject: Subject,
    pub(super) mount: MountId,
}

impl Mounted {
    // Verified Board and Files register the exact VM generation in Core.
    // These app IDs lack the profile suffix used by bundled workers.
    pub(super) fn shares_verified_generation(&self, index: usize, vm: &Subject) -> bool {
        matches!(index, BOARD | FILES)
            && vm == &self.subject
            && vm.is_live()
            && vm.app() == self.subject.app()
    }
}

pub(super) type Applications = BTreeMap<usize, Mounted>;

#[derive(Default)]
pub(super) struct MediaState {
    pub(super) images: ImagesState,
    // An inaccessible index must never be mistaken for a new, empty library.
    pub(super) images_deferred: bool,
    pub(super) books: BooksState,
    pub(super) books_deferred: bool,
    pub(super) videos: VideosState,
    videos_lease: Option<AppStorageLease>,
}

impl MediaState {
    pub(super) fn defer_images(&mut self) {
        self.images = ImagesState::default();
        self.images_deferred = true;
    }

    pub(super) fn resume_images(
        &mut self,
        core: &Core,
        owner: &Subject,
        lease: &AppStorageLease,
    ) -> Result<(), String> {
        if self.images_deferred {
            if !lease.permits(owner) {
                return Err(super::provider_storage::DENIED.into());
            }
            let root = core.data_dir(owner)?;
            #[cfg(target_os = "linux")]
            let proof = crate::providers::ExportSlot::for_read(
                &root, owner.installation(), crate::providers::ExportLibrary::Images,
            );
            let images = ImagesState::load(&root)?;
            if !lease.permits(owner) {
                return Err(super::provider_storage::DENIED.into());
            }
            self.images = images;
            #[cfg(target_os = "linux")]
            {
                self.images.check_last_export(core, proof, || lease.permits(owner));
                if !lease.permits(owner) {
                    self.defer_images();
                    return Err(super::provider_storage::DENIED.into());
                }
            }
            self.images_deferred = false;
        }
        Ok(())
    }

    pub(super) fn defer_books(&mut self) {
        self.books = BooksState::default();
        self.books_deferred = true;
    }

    pub(super) fn resume_books(
        &mut self,
        core: &Core,
        owner: &Subject,
        lease: &AppStorageLease,
    ) -> Result<(), String> {
        if self.books_deferred {
            if !lease.permits(owner) {
                return Err(super::provider_storage::DENIED.into());
            }
            let root = core.data_dir(owner)?;
            #[cfg(target_os = "linux")]
            let proof = crate::providers::ExportSlot::for_read(
                &root, owner.installation(), crate::providers::ExportLibrary::Books,
            );
            let books = BooksState::load(&root)?;
            if !lease.permits(owner) {
                return Err(super::provider_storage::DENIED.into());
            }
            self.books = books;
            #[cfg(target_os = "linux")]
            {
                self.books.check_last_export(core, proof, || lease.permits(owner));
                if !lease.permits(owner) {
                    self.defer_books();
                    return Err(super::provider_storage::DENIED.into());
                }
            }
            self.books_deferred = false;
        }
        Ok(())
    }

    pub(super) fn videos_authorized(&self, owner: &Subject) -> bool {
        self.videos_lease.as_ref().is_some_and(|lease| lease.permits(owner))
    }

    pub(super) fn defer_videos(&mut self) {
        self.videos.stop();
        self.videos = VideosState::default();
        self.videos_lease = None;
    }

    pub(super) fn resume_videos(
        &mut self,
        core: &Core,
        owner: &Subject,
        lease: &AppStorageLease,
    ) -> Result<(), String> {
        if !lease.permits(owner) {
            return Err(super::provider_storage::DENIED.into());
        }
        if self.videos_authorized(owner) {
            return Ok(());
        }
        self.defer_videos();
        let cache = core.hold_app_storage(owner, ())?;
        if !cache.permits(owner) {
            return Err(super::provider_storage::DENIED.into());
        }
        let videos = VideosState::load(&core.data_dir(owner)?)?;
        if !lease.permits(owner) || !cache.permits(owner) {
            return Err(super::provider_storage::DENIED.into());
        }
        self.videos = videos;
        self.videos_lease = Some(cache);
        Ok(())
    }

    fn load(&mut self, index: usize, core: &Core, owner: &Subject) -> Result<(), String> {
        if index == IMAGES {
            self.defer_images();
            if let Ok(lease) = core.hold_app_storage(owner, ()) {
                self.resume_images(core, owner, &lease)?;
            }
            return Ok(());
        }
        if index == BOOKS {
            self.defer_books();
            if let Ok(lease) = core.hold_app_storage(owner, ()) {
                self.resume_books(core, owner, &lease)?;
            }
            return Ok(());
        }
        if index == VIDEO {
            self.defer_videos();
            if let Ok(lease) = core.hold_app_storage(owner, ()) {
                self.resume_videos(core, owner, &lease)?;
            }
            return Ok(());
        }
        Err("not an optional application".into())
    }
}

pub(super) enum Restore {
    Install,
    Enable,
    Retry,
}

pub(super) struct Staged {
    pub(super) feed: super::feed::Feed,
    pub(super) targets: BTreeMap<usize, Target>,
    pub(super) bundles: BTreeMap<String, Bundle>,
    pub(super) articles: Vec<Article>,
    pub(super) media: MediaState,
    pub(super) initial: usize,
    pub(super) fresh_links: bool,
    shell: &'static str,
    skin: Skin,
}

impl Staged {
    pub(super) fn prepare(
        core: &mut Core,
        runtime: &mut Runtime,
        sources: Sources,
    ) -> Result<Self, String> {
        Self::prepare_with_save(core, runtime, sources, false)
    }

    pub(super) fn prepare_with_save(
        core: &mut Core,
        runtime: &mut Runtime,
        sources: Sources,
        signed_save: bool,
    ) -> Result<Self, String> {
        let Sources {
            default_feed,
            bundles,
            skins,
            articles,
        } = sources;
        if bundles.len() != APPS.len() {
            return Err("incomplete Foundation release".into());
        }
        // A split layout is supported by the standard shell as well as by
        // the optional deck. Do not transfer a choice between installations.
        let (shell, skin) = if core.installed_skin("shell-deck")? == Some(Skin::deck()) {
            ("shell-deck", Skin::deck())
        } else {
            let skin = core
                .installed_skin("shell")?
                .filter(|skin| matches!(skin.as_str(), "columns" | "rows" | "deck"))
                .unwrap_or_else(Skin::columns);
            ("shell", skin)
        };
        let mut candidate = Self {
            feed: super::feed::Feed::new(default_feed),
            targets: BTreeMap::new(),
            bundles: skins,
            articles,
            shell,
            media: MediaState::default(),
            initial: READER,
            fresh_links: !signed_save,
            skin,
        };
        let prepared = (|| {
            for (index, bundle) in bundles.into_iter().enumerate() {
                if signed_save && matches!(index, BOARD | FILES) {
                    continue;
                }
                let app = APPS[index];
                if matches!(index, READER | BOARD | FILES)
                    && core
                        .install_status(app)
                        .map_err(|e| e.to_string())?
                        .is_some()
                {
                    candidate.fresh_links = false;
                }
                if index == SHELL || index >= IMAGES {
                    // Keep only replaceable or explicitly reinstallable sources.
                    candidate.bundles.insert(app.to_owned(), bundle.clone());
                }
                if index >= IMAGES
                    && core
                        .install_status(app)
                        .map_err(|e| e.to_string())?
                        .is_some_and(|status| !status.enabled)
                {
                    continue;
                }
                let target = if index == SHELL {
                    candidate.prepare_shell(core, runtime, bundle)?
                } else {
                    start_vm(core, runtime, app, bundle)?
                };
                candidate.targets.insert(index, target);
                if runtime.scene(target)?.root_id().is_none() {
                    return Err(format!("missing root for {app}"));
                }
            }
            runtime.message(
                candidate.targets[&READER],
                &reader_state(&candidate.articles, None),
            )?;
            candidate.initial = match candidate.prime_shell(runtime) {
                Ok(initial) => initial,
                Err(_) if candidate.shell == "shell-deck"
                    && core.presentation_state().shell().is_none() => {
                    // Boot can render both slots before the first state
                    // removes one or terminates the optional worker. Retry
                    // only the shell, before any providers are committed.
                    let target = candidate.targets.remove(&SHELL).ok_or("missing deck")?;
                    runtime.close(target)?;
                    let standard = candidate.bundles.get("shell").cloned().ok_or("missing shell")?;
                    candidate.shell = "shell";
                    candidate.skin = Skin::columns();
                    let target = start_vm(core, runtime, candidate.shell, standard)?;
                    candidate.targets.insert(SHELL, target);
                    candidate.prime_shell(runtime)?
                }
                Err(error) => return Err(error),
            };
            candidate.validate_live(runtime)
        })();
        if let Err(error) = prepared {
            close_targets(runtime, candidate.targets.into_values())?;
            return Err(error);
        }
        Ok(candidate)
    }

    // A Node process can emit a final frame before exiting. Only a live
    // generation can back a new provider or accept events after commit.
    pub(super) fn validate_live(&self, runtime: &Runtime) -> Result<(), String> {
        for target in self.targets.values() {
            runtime.subject(*target)?;
        }
        Ok(())
    }

    fn prime_shell(&self, runtime: &mut Runtime) -> Result<usize, String> {
        let shell = self.targets[&SHELL];
        let initial = super::workspace::initial_app(runtime, shell, self.targets[&HOME])?;
        runtime.message(
            shell,
            &json!({"type":"state","value":{
                "selected": SELECTED[initial],"rail":self.skin == Skin::rows(),
                "skin":self.skin.as_str(),"status":"Ready",
            }}),
        )?;
        runtime.subject(shell)?;
        let scene = runtime.scene(shell)?;
        if scene.find_by_public_id("app-surface").is_none()
            || ((self.skin == Skin::deck() || initial == HOME)
                && scene.find_by_public_id("aux-surface").is_none())
        {
            return Err("invalid workspace shell surface contract".to_owned());
        }
        Ok(initial)
    }

    fn prepare_shell(
        &mut self,
        core: &mut Core,
        runtime: &mut Runtime,
        standard: Bundle,
    ) -> Result<Target, String> {
        if self.shell == "shell-deck" {
            if let Some(bundle) = self.bundles.get(self.shell) {
                // An unavailable worker may fall back to standard. A denied
                // installation or sandbox must not be treated as a bad skin.
                let sandbox = super::bundled_sandbox(core, self.shell)?;
                if let Ok(target) = super::launch_vm(runtime, bundle.clone(), sandbox) {
                    if runtime.scene(target).is_ok_and(|scene| {
                        scene.find_by_public_id("app-surface").is_some()
                            && scene.find_by_public_id("aux-surface").is_some()
                    }) {
                        return Ok(target);
                    }
                    runtime.close(target)?;
                }
            }
            // A missing or broken optional bundle must not replace a live
            // workspace during reload. A cold start can use the default.
            if core.presentation_state().shell().is_some() {
                return Err("optional deck is unavailable".into());
            }
            self.shell = "shell";
            self.skin = Skin::columns();
        }
        start_vm(core, runtime, "shell", standard)
    }

    pub(super) fn mount(
        &mut self,
        core: &mut Core,
        runtime: &mut Runtime,
    ) -> Result<(Applications, Vec<ResourceRef>), String> {
        self.mount_with_save(core, runtime, None)
    }

    pub(super) fn mount_with_save(
        &mut self,
        core: &mut Core,
        runtime: &mut Runtime,
        signed_save: Option<&super::save_mounts::MountedSaveInputs>,
    ) -> Result<(Applications, Vec<ResourceRef>), String> {
        let mut apps = Applications::new();
        if let Some(mounts) = signed_save {
            let board = mounts.board(core, runtime)?;
            let files = mounts.candidates(core, runtime).into_iter()
                .find(|surface| surface.subject.app() == APPS[FILES])
                .ok_or("verified canonical Files mount unavailable")?;
            for (role, surface) in [(BOARD, board), (FILES, files)] {
                apps.insert(role, Mounted {
                    subject: surface.subject.clone(), target: surface.target, mount: surface.mount,
                });
            }
        }
        for (index, target) in self.targets.clone() {
            let role = if index == SHELL {
                self.shell
            } else {
                APPS[index]
            };
            let subject = activate_core_app(core, role)?;
            if index == READER {
                // Private checkpoints require an activated Reader subject.
                self.feed.restore(core, &subject, &mut self.articles);
                let dir = core.data_dir(&subject)?;
                if let Some(progress) = Position::load(&dir, &self.articles, self.feed.session_only()) {
                    runtime.message(target, &reader_state(&self.articles, Some(progress)))?;
                }
            }
            if index >= IMAGES && self.media.load(index, core, &subject).is_err() {
                // Never replace unreadable provider data with an empty index.
                // Release only this provider. The shell can retry its load.
                core.close(role);
                self.targets.remove(&index);
                runtime.close(target)?;
                continue;
            }
            let scene = runtime.scene(target)?.clone();
            let mount = if index == SHELL {
                core.presentation()
                    .switch_skin(&subject, self.skin.clone(), |_| Ok(()))?;
                core.presentation().mount_home(&subject, scene)?
            } else {
                core.presentation().mount(&subject, scene, true)?
            };
            apps.insert(
                index,
                Mounted {
                    target,
                    subject,
                    mount,
                },
            );
        }
        let reader = &apps[&READER].subject;
        let board = &apps[&BOARD].subject;
        if signed_save.is_none() {
            core.exchange().register(board, Operation::Collect, 1)?;
        }
        // Core activation registers the manifest's Save features. Occupying
        // the Files slot alone must never manufacture a Save v1 candidate.
        let resources = self
            .articles
            .iter_mut()
            .map(|article| {
                core.exchange()
                    .publish(reader, &article.id, std::mem::take(&mut article.bytes))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok((apps, resources))
    }
}

pub(super) fn close_targets(
    runtime: &mut Runtime,
    targets: impl IntoIterator<Item = Target>,
) -> Result<(), String> {
    let mut outcome = Ok(());
    for target in targets {
        if let Err(error) = runtime.close(target) {
            outcome = Err(error);
        }
    }
    outcome
}

impl Workspace {
    /// External disable, revocation or retirement must not invalidate unrelated
    /// input roots, lose media data or let the old worker keep running.
    pub(super) fn detached_optional(&self) -> Option<usize> {
        [IMAGES, BOOKS, VIDEO].into_iter().find(|index| {
            self.apps.get(index).is_some_and(|app| {
                !app.subject.is_live() || self.core.presentation_state().scene(app.mount).is_err()
            })
        })
    }

    pub(super) fn release_optional(
        &mut self,
        runtime: &mut Runtime,
        index: usize,
    ) -> Result<(), String> {
        match index {
            IMAGES => self.media.images = ImagesState::default(),
            BOOKS => self.media.defer_books(),
            VIDEO => self.media.defer_videos(),
            _ => return Err("not an optional application".into()),
        }
        let retired = self
            .apps
            .remove(&index)
            .ok_or("missing retired application")?;
        if retired.subject.is_live() {
            self.core.close(retired.subject.app());
        }
        if self.active == index {
            self.active = READER;
        }
        runtime.close(retired.target)
    }

    /// Only the trusted shell can explicitly restore an optional bundled
    /// provider. Never convert a disabled release into a new installation.
    pub(super) fn restore_optional(
        &mut self,
        runtime: &mut Runtime,
        app: &str,
        mode: Restore,
    ) -> Result<(), String> {
        let index = APPS
            .iter()
            .position(|&role| role == app)
            .filter(|idx| matches!(*idx, IMAGES | BOOKS | VIDEO))
            .ok_or("not an optional application")?;
        let before = self
            .core
            .install_status(app)
            .map_err(|e| e.to_string())?
            .ok_or("missing installation record")?;
        let eligible = match mode {
            Restore::Install => !before.installed,
            Restore::Enable => before.installed && !before.enabled,
            Restore::Retry => before.enabled,
        };
        if self.apps.contains_key(&index) || !eligible || before.publisher != "cavetto" {
            return Err("application is not eligible for that operation".into());
        }
        let bundle = self
            .bundled_sources
            .get(app)
            .cloned()
            .ok_or("missing bundled application")?;
        self.stop_playback()?;
        match mode {
            Restore::Enable => {
                self.core
                    .set_app_enabled(app, true)
                    .map_err(|e| e.to_string())?;
            }
            Restore::Install => install_bundled(&mut self.core, app)?,
            Restore::Retry => {}
        }
        let mut candidate = None;
        let restored = (|| -> Result<Mounted, String> {
            let target = start_vm(&mut self.core, runtime, app, bundle)?;
            candidate = Some(target);
            let subject = activate_core_app(&mut self.core, app)?;
            let mount =
                self.core
                    .presentation()
                    .mount(&subject, runtime.scene(target)?.clone(), true)?;
            self.media.load(index, &self.core, &subject)?;
            Ok(Mounted {
                target,
                subject,
                mount,
            })
        })();
        match restored {
            Ok(mounted) => {
                self.apps.insert(index, mounted);
                if self.picker.is_some() {
                    self.cancel();
                }
                self.active = index;
                self.dashboard.reset_navigation();
                self.status = match mode {
                    Restore::Enable => format!("Enabled {app}"),
                    Restore::Install => format!("Installed {app}"),
                    Restore::Retry => format!("Opened {app}"),
                };
            }
            Err(error) => {
                self.core.close(app);
                if let Some(target) = candidate {
                    runtime.close(target)?;
                }
                match mode {
                    Restore::Enable => {
                        self.core
                            .set_app_enabled(app, false)
                            .map_err(|e| e.to_string())?;
                    }
                    Restore::Install => {
                        let level = if before.sandbox_retained {
                            UninstallLevel::RetainAppData
                        } else {
                            UninstallLevel::DeleteAppData
                        };
                        self.core.uninstall_tiered(app, level)?;
                    }
                    Restore::Retry => {}
                }
                return Err(error);
            }
        }
        Ok(())
    }
}
