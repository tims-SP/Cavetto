//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md, docs/specs/capability-and-platform.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH, CON-FOUNDATION-SLICE)
mod captions;
#[cfg(not(target_arch = "wasm32"))]
mod audio;
#[cfg(not(target_arch = "wasm32"))]
mod decoder;
#[cfg(not(target_arch = "wasm32"))]
mod net;
#[cfg(not(target_arch = "wasm32"))]
mod player;
#[cfg(not(target_arch = "wasm32"))]
mod remote;

pub use captions::{captions, TimedCaptions, CAPTION_LIMIT};
#[cfg(not(target_arch = "wasm32"))]
pub use net::{public_client, public_endpoint};
#[cfg(not(target_arch = "wasm32"))]
pub use player::{Player, Status};
#[cfg(not(target_arch = "wasm32"))]
pub use remote::{cast, fetch, Reply};

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// External helpers never receive provider credentials or development settings.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn child_command(program: &str) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    for (name, _) in std::env::vars_os() {
        if name.as_encoded_bytes().starts_with(b"CAVETTO_") {
            command.env_remove(name);
        }
    }
    command
}
