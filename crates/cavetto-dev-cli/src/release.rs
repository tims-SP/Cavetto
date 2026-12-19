//! Spec: docs/product/features/FTR-ECO-004-signed-install.md (FTR-ECO-004)
//! Local filesystem operations only. Neither signing keys nor paths go over RPC.
use cavetto_install::foundation as install;
use clap::Subcommand;
use serde_json::{json, Value};
use std::path::PathBuf;

#[derive(Subcommand)]
pub(super) enum Command {
    /// Create a local Ed25519 signing key and its public verification key.
    Keygen {
        #[arg(long)]
        secret: PathBuf,
        #[arg(long)]
        public: PathBuf,
    },
    /// Sign the Foundation release artifacts without executing them.
    Pack {
        #[arg(long)]
        secret: PathBuf,
        #[arg(long, default_value = "dist")]
        dist: PathBuf,
        #[arg(long)]
        version: u64,
        #[arg(long)]
        out: PathBuf,
    },
    /// Verify and stage a package for the next Host launch.
    Stage {
        #[arg(long)]
        installation: PathBuf,
        #[arg(long)]
        public: PathBuf,
        #[arg(long)]
        package: PathBuf,
    },
    /// Read the persisted selection, interrupted trial and recovery status.
    Status {
        #[arg(long)]
        installation: PathBuf,
    },
    /// Stage the previous compatible version, retaining current user data.
    Rollback {
        #[arg(long)]
        installation: PathBuf,
        #[arg(long)]
        public: PathBuf,
    },
    /// Remove managed versions after the Host exits. Choose retain or delete-app-data (Cavetto Home is always preserved).
    Uninstall {
        #[arg(long)]
        installation: PathBuf,
        #[arg(long)]
        public: PathBuf,
        #[arg(long, value_parser = ["retain", "delete-app-data"], default_value = "retain")]
        level: String,
    },
}

pub(super) fn run(cmd: &Command) -> Result<Value, String> {
    let data = match cmd {
        Command::Keygen { secret, public } => {
            json!({"publisher":install::generate_key(secret,public)?})
        }
        Command::Pack {
            dist,
            version,
            secret,
            out,
        } => json!({"digest":install::pack(dist,*version,secret,out)?, "version":version}),
        Command::Stage {
            installation,
            public,
            package,
        } => install::stage(installation, public, package)?,
        Command::Status { installation } => install::status(installation)?,
        Command::Rollback {
            installation,
            public,
        } => install::rollback(installation, public)?,
        Command::Uninstall {
            installation,
            public,
            level,
        } => {
            let policy = if level == "delete-app-data" {
                install::UninstallPolicy::DeleteAppData
            } else {
                install::UninstallPolicy::RetainAppData
            };
            install::uninstall_with_policy(installation, public, policy)?
        }
    };
    Ok(json!({"ok":true, "data":data}))
}
