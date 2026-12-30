//! Spec: docs/specs/runtime-and-core.md (CTR-APP-ECOSYSTEM-ARCH).
//! Operator input only. Freeze the policy, publisher keys and signed bytes
//! before starting the Runtime. No package controls a filesystem lookup.
use anyhow::{ensure, Context, Result};
use cavetto_core::{app, package::Source};
use cavetto_foundation::save_mounts::{SaveMountInputs, SignedRelease, MAX_RECEIVERS};
use cavetto_install::SIGNATURE_LEN;
use serde::Deserialize;
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

const POLICY_LIMIT: u64 = 64 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    board: Pin,
    receivers: Vec<Pin>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pin {
    archive: PathBuf,
    publisher: String,
    public_key: PathBuf,
}

struct Release {
    publisher: String,
    key: Vec<u8>,
    envelope: Vec<u8>,
    signature: Vec<u8>,
}

impl Pin {
    fn load(self, root: &Path) -> Result<Release> {
        ensure!(
            !self.publisher.trim().is_empty(),
            "Missing trusted publisher"
        );
        let key = app::read_public_key(&root.join(self.public_key))?;
        let mut envelope = app::read_package(&root.join(self.archive))?;
        ensure!(envelope.len() > SIGNATURE_LEN, "Incomplete Save release");
        let signature = envelope.split_off(envelope.len() - SIGNATURE_LEN);
        Ok(Release {
            publisher: self.publisher,
            key,
            envelope,
            signature,
        })
    }
}

impl Release {
    fn signed(&self) -> SignedRelease<'_> {
        SignedRelease {
            bytes: &self.envelope,
            trust: Source::Ed25519 {
                publisher: &self.publisher,
                public_key: &self.key,
                signature: &self.signature,
            },
        }
    }
}

fn policy(path: &Path) -> Result<Policy> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        meta.is_file() && meta.len() <= POLICY_LIMIT,
        "Expected a regular policy file up to 64 KiB"
    );
    let input = File::open(path)?;
    let opened = input.metadata()?;
    ensure!(
        opened.is_file() && opened.len() == meta.len(),
        "Policy changed while opening"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            opened.dev() == meta.dev() && opened.ino() == meta.ino(),
            "Policy was replaced"
        );
    }
    let mut bytes = Vec::new();
    input.take(meta.len() + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == meta.len(),
        "Policy size changed while reading"
    );
    Ok(serde_json::from_slice(&bytes)?)
}

/// A snapshot of a trusted desktop policy and its verified local releases.
/// Does not install, start, or authorize any application.
pub struct DesktopSaveMounts {
    board: Release,
    receivers: Vec<Release>,
    #[cfg(unix)]
    pub(super) owner: MountOwner,
}

#[cfg(unix)]
pub(super) enum MountOwner {
    Standalone,
    Managed(std::os::unix::net::UnixDatagram),
    Reopen(super::managed::RetiredLaunch),
}

impl DesktopSaveMounts {
    /// Resolve relative paths against an independently selected policy.
    ///
    /// # Errors
    /// Rejects invalid files, signatures or declarations before opening a profile.
    pub fn read(path: &Path) -> Result<Self> {
        let parent = path.parent().context("Missing policy directory")?;
        let root = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        }
        .canonicalize()?;
        let pins = policy(&root.join(path.file_name().context("Missing policy name")?))?;
        ensure!(
            (1..=MAX_RECEIVERS).contains(&pins.receivers.len()),
            "Invalid receiver count"
        );
        let board = pins
            .board
            .load(&root)
            .context("Could not read signed Board")?;
        let receivers = pins
            .receivers
            .into_iter()
            .map(|pin| pin.load(&root).context("Could not read signed receiver"))
            .collect::<Result<Vec<_>>>()?;
        let mounts = Self {
            board,
            receivers,
            #[cfg(unix)]
            owner: MountOwner::Standalone,
        };
        mounts.verified().map_err(anyhow::Error::msg)?;
        Ok(mounts)
    }

    pub(crate) fn verified(&self) -> Result<SaveMountInputs<'_>, String> {
        SaveMountInputs::verify(
            self.board.signed(),
            self.receivers.iter().map(Release::signed).collect(),
        )
    }

    #[cfg(unix)]
    pub(super) fn signed_inputs(&self) -> impl Iterator<Item = SignedRelease<'_>> {
        std::iter::once(self.board.signed()).chain(self.receivers.iter().map(Release::signed))
    }
}

#[cfg(test)]
mod tests;
