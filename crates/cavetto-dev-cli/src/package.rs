//! Spec: docs/specs/runtime-and-core.md (CON-INSTALL-TRUST, CON-THREE-SPACE-STORAGE)
//! Local SDK package operations. No signing material, paths or source go to RPC.
use anyhow::{ensure, Context, Result};
use cavetto_core::{
    app,
    execution::SourceGeneration,
    install::InstallStatus,
    storage::{CleanupScope, UninstallLevel},
    Core,
};
use clap::{Args, Subcommand, ValueEnum};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Args)]
pub(super) struct Selection {
    /// Application ID, such as org.example.notes.
    #[arg(long)]
    id: String,
    /// Override the production host's user data root.
    #[arg(long)]
    data_dir: Option<PathBuf>,
}

#[derive(Args)]
pub(super) struct SignedInput {
    #[arg(long)]
    package: PathBuf,
    /// A trusted publisher public key, obtained independently of the package.
    #[arg(long)]
    public: PathBuf,
    #[arg(long)]
    data_dir: Option<PathBuf>,
}

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum Level {
    Retain,
    DeleteAppData,
}

#[derive(Subcommand)]
pub(super) enum Command {
    /// Generate a local Ed25519 publisher key pair. Protect the secret file.
    Keygen {
        #[arg(long)]
        secret: PathBuf,
        #[arg(long)]
        public: PathBuf,
    },
    /// Sign the SDK's app.js and release manifest without running the app.
    Pack {
        #[arg(long, default_value = "dist")]
        dist: PathBuf,
        #[arg(long)]
        secret: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Verify this file with a public key obtained independently of the download.
    Verify {
        #[arg(long)]
        package: PathBuf,
        #[arg(long)]
        public: PathBuf,
    },
    /// Install or update an app. First launch must confirm a usable frame.
    Install(SignedInput),
    /// Restore the exact missing or damaged confirmed archive. Never change versions.
    Repair(SignedInput),
    /// List selected apps and retained installation records without executing code.
    List {
        #[arg(long)]
        data_dir: Option<PathBuf>,
    },
    /// Inspect the selected version, availability and rollback state.
    Status(Selection),
    /// Review one declared permission of an idle, confirmed installation.
    Access {
        #[command(flatten)]
        selection: Selection,
        /// Private storage or the right to ask for one feed at a time.
        #[arg(long, value_parser = ["storage.app", "file.picker"])]
        capability: String,
        /// Block this capability after reviewing its current policy.
        #[arg(long, value_name = "REVIEW_ID", conflicts_with = "restore")]
        block: Option<String>,
        /// Restore private storage or prompt-per-file policy after review.
        #[arg(long, value_name = "REVIEW_ID")]
        restore: Option<String>,
        /// Read the last 50 decision events for this installation and capability.
        #[arg(long, conflicts_with_all = ["block", "restore"])]
        history: bool,
    },
    /// Permit future launches without automatically executing the app.
    Enable(Selection),
    /// Stop future launches while retaining application data.
    Disable(Selection),
    /// Restore the previous compatible release. Keeps confirmed user edits.
    Rollback(Selection),
    /// Permanently delete private data retained by a previous uninstall.
    Purge(Selection),
    /// Uninstall after closing the host. Cavetto Home is always preserved.
    Uninstall {
        #[command(flatten)]
        selection: Selection,
        #[arg(long, value_enum, default_value = "retain")]
        level: Level,
    },
}

pub(super) fn profile(path: Option<&Path>) -> Result<Core> {
    let root = match path {
        Some(path) => path.to_path_buf(),
        None => app::default_data_dir()?,
    };
    Ok(Core::open_apps(&root)?)
}

// Match the desktop manager for both local and registry installs. Keep the
// profile lease through selection and revocation. Never start the candidate.
pub(super) fn install(core: &mut Core, bytes: &[u8], key: &[u8]) -> Result<app::AppInfo> {
    let next = app::verify(bytes, key)?;
    let Some(status) = core.install_status(&next.id)?.filter(|s| s.installed) else {
        // Fresh and retained reinstalls get a new installation identity in Core.
        return Ok(core.import_app(bytes, key)?);
    };
    ensure!(
        status.publisher == next.publisher,
        "publisher identity mismatch"
    );
    if status.previous.is_none() && status.version == Some(status.highest) {
        return Ok(core.import_app(bytes, key)?);
    }

    let previous = core.trusted_app_info(&next.id)?;
    let mut added = next
        .capabilities
        .iter()
        .filter(|id| {
            !matches!(id.as_str(), "storage.app" | "file.picker")
                && !previous.capabilities.contains(id)
        })
        .peekable();
    if added.peek().is_none() {
        return Ok(core.import_app(bytes, key)?);
    }
    ensure!(
        status.enabled && !status.needs_confirmation,
        "enable the current app and finish its first launch before adding new permissions"
    );
    let current = core.begin_trusted_app(&next.id)?;
    let (owner, _) = SourceGeneration::prepare_installed(&current)?;
    // Release the VM lease for selection, retaining the verified authority lock.
    drop(current);
    let gateway = owner.gateway();
    let selected = core.import_app(bytes, key);
    // A failed snapshot or rejected release must not touch any decisions.
    // An error after the atomic rename can still mean the new release won.
    if selected.is_err() && core.trusted_app_info(&next.id)? != next {
        return selected.map_err(Into::into);
    }
    // A provider outage can mask a durable decision as unsupported.
    for id in added.filter(|id| gateway.permissions().decision_time(id).is_some()) {
        if let Err(error) = gateway.revoke(owner.subject().generation(), id) {
            core.rollback(&next.id)
                .map_err(anyhow::Error::msg)
                .with_context(|| {
                    format!("could not reset {id} ({error}) or roll back the update")
                })?;
            return Err(anyhow::Error::msg(error))
                .context("permission reset failed, update rolled back");
        }
    }
    selected.map_err(Into::into)
}

fn status(core: &Core, state: InstallStatus) -> Result<Value> {
    let mut value = serde_json::to_value(&state)?;
    if state.installed {
        let info = core.trusted_app_info(&state.id)?;
        value["name"] = info.name.into();
        value["capabilities"] = info.capabilities.into();
        value["digest"] = info.digest.into();
    }
    Ok(value)
}

pub(super) fn run(command: &Command) -> Result<Value> {
    let data = match command {
        Command::Keygen { secret, public } => {
            let publisher = cavetto_install::foundation::generate_key(secret, public)
                .map_err(anyhow::Error::msg)?;
            json!({ "publisher": publisher })
        }
        Command::Pack { dist, secret, out } => serde_json::to_value(app::pack(dist, secret, out)?)?,
        Command::Verify { package, public } => serde_json::to_value(app::verify(
            &app::read_package(package)?,
            &app::read_public_key(public)?,
        )?)?,
        Command::Install(input) | Command::Repair(input) => {
            let bytes = app::read_package(&input.package)?;
            let key = app::read_public_key(&input.public)?;
            let mut core = profile(input.data_dir.as_deref())?;
            let info = if matches!(command, Command::Repair(_)) {
                let review = core.review_app_repair(&bytes, &key)?;
                core.repair_app(review, &bytes, &key)?
            } else {
                install(&mut core, &bytes, &key)?
            };
            serde_json::to_value(info)?
        }
        Command::List { data_dir } => {
            let core = profile(data_dir.as_deref())?;
            let applications = core
                .installations()?
                .into_iter()
                .map(|state| status(&core, state))
                .collect::<Result<Vec<_>>>()?;
            json!({ "applications": applications })
        }
        Command::Access {
            selection,
            capability,
            block,
            restore,
            history,
        } => {
            let mut core = profile(selection.data_dir.as_deref())?;
            let mut review = core.review_app_access(&selection.id, capability)?;
            let decision = block
                .as_ref()
                .map(|id| (id, app::AccessChange::Block))
                .or_else(|| restore.as_ref().map(|id| (id, app::AccessChange::Restore)));
            if let Some((id, change)) = decision {
                ensure!(
                    id == review.review_id() && review.change() == Some(change),
                    "application access changed or decision mismatched, review it again"
                );
                review = core.apply_app_access_from(review, change, app::AccessOrigin::Cli)?;
            }
            let mut data = json!({
                "permission_target": "installed_app",
                "changed": decision.is_some(),
                "review": review,
            });
            if *history {
                data["history"] = core.app_access_history(&selection.id, capability)?;
            }
            data
        }
        Command::Status(selection)
        | Command::Enable(selection)
        | Command::Disable(selection)
        | Command::Rollback(selection) => {
            let mut core = profile(selection.data_dir.as_deref())?;
            let id = &selection.id;
            if matches!(command, Command::Rollback(_)) {
                core.rollback(id).map_err(anyhow::Error::msg)?;
            }
            let state = match command {
                Command::Enable(_) => core.set_app_enabled(id, true)?,
                Command::Disable(_) => core.set_app_enabled(id, false)?,
                _ => core
                    .install_status(id)?
                    .context("application has no installation record")?,
            };
            status(&core, state)?
        }
        Command::Purge(selection) => {
            let mut core = profile(selection.data_dir.as_deref())?;
            let id = &selection.id;
            ensure!(
                core.install_status(id)?
                    .is_some_and(|state| state.sandbox_retained),
                "expected an uninstalled app with retained data"
            );
            let receipt = core
                .cleanup_storage(CleanupScope::RetainedAppSandbox { app: id.clone() })
                .map_err(anyhow::Error::msg)?;
            json!({
                "app":id, "reclaimed_bytes":receipt.reclaimed_bytes,
                "reclaimed_files":receipt.reclaimed_files,
                "cavetto_home_preserved":receipt.cavetto_home_untouched,
            })
        }
        Command::Uninstall { selection, level } => {
            let level = match level {
                Level::Retain => UninstallLevel::RetainAppData,
                Level::DeleteAppData => UninstallLevel::DeleteAppData,
            };
            let mut core = profile(selection.data_dir.as_deref())?;
            serde_json::to_value(
                core.uninstall_tiered(&selection.id, level)
                    .map_err(anyhow::Error::msg)?,
            )?
        }
    };
    Ok(json!({ "ok": true, "data": data }))
}
