//! Spec: docs/specs/runtime-and-core.md (CON-INSTALL-TRUST).
//! The desktop credential authorizes a single listening session. It cannot
//! be substituted for a publisher credential or a CLI token.
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use std::{fs::File, io::Read, net::SocketAddr, path::Path};

/// Separate namespace for temporary read-only invitations.
pub const DESKTOP_PREFIX: &str = "cvdesk1_";
const ACCESS_LIMIT: u64 = 512;

pub(super) fn address(input: &str) -> Result<SocketAddr> {
    let address = input
        .strip_suffix('/')
        .unwrap_or(input)
        .strip_prefix("http://")
        .and_then(|raw| raw.parse::<SocketAddr>().ok())
        .filter(|addr| addr.ip().is_loopback() && addr.port() != 0)
        .filter(|addr| !matches!(addr, SocketAddr::V6(v6) if v6.scope_id() != 0))
        .context("Expected an HTTP address with a numeric loopback host and a port.")?;
    Ok(address)
}

fn token_shape(input: &str, prefix: &str) -> bool {
    input.strip_prefix(prefix).is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    })
}

fn private(file: &File) -> Result<u64> {
    let meta = file
        .metadata()
        .context("Cannot inspect the registry credential.")?;
    ensure!(meta.is_file(), "Choose a regular registry credential file.");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            meta.uid() == rustix::process::geteuid().as_raw()
                && meta.mode() & 0o077 == 0
                && meta.nlink() == 1,
            "Choose a private file owned by your account without links (chmod 600)."
        );
    }
    Ok(meta.len())
}

/// Read a CLI credential. An installation key or desktop invitation cannot be used here.
///
/// # Errors
/// Rejects linked, shared, unreadable, malformed or oversized files.
pub fn token(path: &Path) -> Result<String> {
    #[cfg(unix)]
    let file = {
        use rustix::fs::{open, Mode, OFlags};
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        File::from(open(path, flags, Mode::empty()).context("Cannot open the registry token.")?)
    };
    #[cfg(not(unix))]
    let file = {
        ensure!(
            path.symlink_metadata()?.is_file(),
            "Expected a regular registry token."
        );
        File::open(path).context("Cannot open the registry token.")?
    };
    ensure!(private(&file)? < 80, "Invalid registry token.");
    let mut raw = String::new();
    file.take(80).read_to_string(&mut raw)?;
    let value = raw.strip_suffix('\n').unwrap_or(&raw);
    ensure!(
        token_shape(value, "cvreg1_"),
        "Expected a credential from 'registry token'."
    );
    Ok(value.to_owned())
}

// Neither Debug nor Serialize. Never include a path, address supplied as
// text, token, input bytes or serde error in a message to the desktop.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Invitation {
    url: String,
    read: String,
}

pub(super) fn invitation(file: File) -> Result<(SocketAddr, String)> {
    ensure!(
        private(&file)? <= ACCESS_LIMIT,
        "The registry access file is too large."
    );
    let mut raw = Vec::new();
    file.take(ACCESS_LIMIT + 1)
        .read_to_end(&mut raw)
        .context("Cannot read registry access.")?;
    ensure!(
        raw.len() <= ACCESS_LIMIT as usize,
        "The registry access file is too large."
    );
    let message = "Choose a desktop access file from the registry operator.";
    let access: Invitation = serde_json::from_slice(&raw).map_err(|_| anyhow::anyhow!(message))?;
    ensure!(token_shape(&access.read, DESKTOP_PREFIX), message);
    Ok((address(&access.url)?, access.read))
}
