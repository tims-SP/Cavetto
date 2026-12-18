//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md, docs/specs/capability-and-platform.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH, CON-FOUNDATION-SLICE)
mod net;
mod player;
mod remote;

pub use net::{public_client, public_endpoint};
pub use player::{Player, Status};
pub use remote::{CAPTION_LIMIT, Reply, captions, cast, fetch};

pub(crate) fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// External helpers never receive provider credentials or development settings.
pub(crate) fn child_command(program: &str) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    for (name, _) in std::env::vars_os() {
        if name.as_encoded_bytes().starts_with(b"CAVETTO_") {
            command.env_remove(name);
        }
    }
    command
}
