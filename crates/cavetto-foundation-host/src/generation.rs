//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH)
//! Prepare a complete trusted workspace before retiring live workers. Missing
//! optional applications keep their installation tombstone and no target,
//! subject, or mount.
use super::{
    activate_core_app, install_bundled, reader_article, start_vm, Article, BooksState, Bundle,
    Core, ImagesState, MountId, Operation, ResourceRef, Runtime, Skin, Sources, Subject, Target,
    UninstallLevel, VideosState, Workspace, APPS, BOARD, BOOKS, FILES, IMAGES, READER, SHELL,
    VIDEO,
};
use serde_json::json;
use std::collections::BTreeMap;

pub(super) struct Mounted {
    pub(super) target: Target,
    pub(super) subject: Subject,
    pub(super) mount: MountId,
}

pub(super) type Applications = BTreeMap<usize, Mounted>;

pub(super) struct Staged {
    pub(super) targets: BTreeMap<usize, Target>,
    pub(super) bundles: BTreeMap<String, Bundle>,
    pub(super) articles: Vec<Article>,
    pub(super) shell: &'static str,
    skin: Skin,
}

impl Staged {
    pub(super) fn prepare(
        core: &mut Core,
        runtime: &mut Runtime,
        sources: Sources,
    ) -> Result<Self, String> {
        let Sources {
            bundles,
            skins,
            articles,
        } = sources;
        if bundles.len() != APPS.len() {
            return Err("incomplete Foundation release".into());
        }
        let skin = core
            .presentation_state()
            .preferred()
            .map(|(_, skin)| skin.clone())
            .filter(|skin| matches!(skin.as_str(), "columns" | "rows" | "deck"))
            .unwrap_or_else(Skin::columns);
        let mut candidate = Self {
            targets: BTreeMap::new(),
            bundles: skins,
            articles,
            shell: "shell",
            skin,
        };
        let prepared = (|| {
            for (index, bundle) in bundles.into_iter().enumerate() {
                let app = APPS[index];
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
            let articles: Vec<_> = candidate.articles.iter().map(reader_article).collect();
            runtime.message(
                candidate.targets[&READER],
                &json!({
                    "type":"state","value":{"articles":articles}
                }),
            )?;
            let shell = candidate.targets[&SHELL];
            runtime.message(
                shell,
                &json!({"type":"state","value":{
                    "selected":"reader","rail":candidate.skin == Skin::rows(),
                    "skin":candidate.skin.as_str(),"status":"Ready",
                }}),
            )?;
            let scene = runtime.scene(shell)?;
            if scene.find_by_public_id("app-surface").is_none()
                || (candidate.skin == Skin::deck()
                    && scene.find_by_public_id("aux-surface").is_none())
            {
                return Err("invalid workspace shell surface contract".to_owned());
            }
            Ok(())
        })();
        if let Err(error) = prepared {
            close_targets(runtime, candidate.targets.into_values())?;
            return Err(error);
        }
        Ok(candidate)
    }

    fn prepare_shell(
        &mut self,
        core: &mut Core,
        runtime: &mut Runtime,
        standard: Bundle,
    ) -> Result<Target, String> {
        if self.skin == Skin::deck() {
            if let Some(bundle) = self.bundles.get("shell-deck") {
                if let Ok(target) = start_vm(core, runtime, "shell-deck", bundle.clone()) {
                    if runtime.scene(target).is_ok_and(|scene| {
                        scene.find_by_public_id("app-surface").is_some()
                            && scene.find_by_public_id("aux-surface").is_some()
                    }) {
                        self.shell = "shell-deck";
                        return Ok(target);
                    }
                    runtime.close(target)?;
                }
                // A bad optional skin cannot prevent startup with the standard shell.
                self.skin = Skin::columns();
            }
        }
        start_vm(core, runtime, "shell", standard)
    }

    pub(super) fn mount(
        &mut self,
        core: &mut Core,
        runtime: &Runtime,
    ) -> Result<(Applications, Vec<ResourceRef>), String> {
        let mut apps = Applications::new();
        for (&index, &target) in &self.targets {
            let role = if index == SHELL {
                self.shell
            } else {
                APPS[index]
            };
            let subject = activate_core_app(core, role)?;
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
        let files = &apps[&FILES].subject;
        core.exchange().register(board, Operation::Collect, 1)?;
        core.exchange().register(files, Operation::Save, 1)?;
        let board_provider = core.resolve_dependency(reader, Operation::Collect, 1)?;
        let files_provider = core.resolve_dependency(&board_provider, Operation::Save, 1)?;
        core.exchange()
            .grant(reader, &board_provider, Operation::Collect, 1)?;
        core.exchange()
            .grant(&board_provider, &files_provider, Operation::Save, 1)?;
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
    /// Only the trusted shell can explicitly restore an optional bundled
    /// provider. Never convert a disabled release into a new installation.
    pub(super) fn restore_optional(
        &mut self,
        runtime: &mut Runtime,
        app: &str,
        enable: bool,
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
        if self.apps.contains_key(&index)
            || before.enabled
            || before.installed != enable
            || before.publisher != "cavetto"
        {
            return Err("application is not eligible for that operation".into());
        }
        let bundle = self
            .bundled_sources
            .get(app)
            .cloned()
            .ok_or("missing bundled application")?;
        self.stop_playback()?;
        if enable {
            self.core
                .set_app_enabled(app, true)
                .map_err(|e| e.to_string())?;
        } else {
            install_bundled(&mut self.core, app)?;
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
            let dir = self.core.data_dir(&subject)?;
            match index {
                IMAGES => self.images = ImagesState::load(&dir)?,
                BOOKS => self.books = BooksState::load(&dir)?,
                VIDEO => self.videos = VideosState::load(&dir)?,
                _ => return Err("not an optional application".into()),
            }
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
                self.status = if enable {
                    format!("Enabled {app}")
                } else {
                    format!("Installed {app}")
                };
            }
            Err(_) => {
                if let Some(target) = candidate {
                    runtime.close(target)?;
                }
                self.core.close(app);
                if enable {
                    self.core
                        .set_app_enabled(app, false)
                        .map_err(|e| e.to_string())?;
                } else {
                    let level = if before.sandbox_retained {
                        UninstallLevel::RetainAppData
                    } else {
                        UninstallLevel::DeleteAppData
                    };
                    self.core.uninstall_tiered(app, level)?;
                }
                self.status = format!("Could not start {app}. Previous selection restored.");
            }
        }
        Ok(())
    }
}
