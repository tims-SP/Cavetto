//! Supervise one approved workspace. The owner keeps its child handle and
//! both launch identities in memory. A replacement VM never accepts prior
//! generation IDs from command-line input, script messages or profile data.
use super::{
    manager_channel, send_pair, LaunchIdentity, ManagedApp, ManagedAppExit, RetiredLaunch,
};
use crate::desktop::save_mounts::{DesktopSaveMounts, MountOwner};
use cavetto_core::{
    package::{Manifest, Source},
    Subject,
};
use cavetto_foundation::{save_mounts::SignedRelease, Workspace};
use cavetto_spidermonkey::Runtime;
use sha2::{Digest, Sha256};
use std::{io, os::unix::net::UnixDatagram, path::Path, process::Command};

struct ReleasePin {
    app: String,
    publisher: String,
    digest: String,
}

impl ReleasePin {
    fn read(release: SignedRelease<'_>) -> Result<Self, String> {
        let Source::Ed25519 {
            public_key,
            signature,
            ..
        } = release.trust
        else {
            return Err("Missing signed workspace publisher".into());
        };
        let (manifest, _) = Manifest::inspect(release.bytes, release.trust)?;
        let digest = Sha256::new()
            .chain_update(release.bytes)
            .chain_update(signature)
            .finalize();
        Ok(Self {
            app: manifest.app,
            publisher: cavetto_install::sha256(public_key),
            digest: format!("{digest:x}"),
        })
    }

    fn bind(&self, subject: &Subject) -> Option<LaunchIdentity> {
        (subject.app() == self.app && subject.matches_signed_release(&self.publisher, &self.digest))
            .then(|| LaunchIdentity {
                app: self.app.clone(),
                installation: subject.installation().to_owned(),
                version: subject.version(),
                publisher: self.publisher.clone(),
                digest: self.digest.clone(),
                generation: subject.generation().to_owned(),
            })
    }

    fn matches(&self, launch: &LaunchIdentity) -> bool {
        launch.app == self.app && launch.digest == self.digest && launch.publisher == self.publisher
    }
}

struct Pins {
    board: ReleasePin,
    receivers: Vec<ReleasePin>,
}

impl Pins {
    fn read(mounts: &DesktopSaveMounts) -> Result<Self, String> {
        let mut releases = mounts.signed_inputs();
        Ok(Self {
            board: ReleasePin::read(releases.next().ok_or("Missing signed Board")?)?,
            receivers: releases.map(ReleasePin::read).collect::<Result<_, _>>()?,
        })
    }

    fn digest(&self) -> String {
        // The two fields have fixed width. The signed archive covers the
        // exact manifest, which includes the publisher name and role.
        let mut hash = Sha256::new();
        for pin in std::iter::once(&self.board).chain(&self.receivers) {
            hash.update(&pin.publisher);
            hash.update(&pin.digest);
        }
        format!("{:x}", hash.finalize())
    }
}

fn publish_registration(
    socket: &UnixDatagram,
    last: &mut Option<[LaunchIdentity; 2]>,
    pair: [LaunchIdentity; 2],
) {
    // Either application can be replaced while its peer stays live.
    // Remember only a pair delivered to this launch's private channel.
    if last.as_ref() != Some(&pair) && send_pair(socket, &pair).is_ok() {
        *last = Some(pair);
    }
}

impl DesktopSaveMounts {
    /// Attach the manager's private output channel to this exact policy.
    ///
    /// # Errors
    /// Rejects a changed release set or missing manager channel.
    pub fn managed(mut self, expected: &str) -> Result<Self, String> {
        if Pins::read(&self)?.digest() != expected {
            return Err("Signed workspace releases changed before launch".into());
        }
        let channel = manager_channel().ok_or("No workspace manager channel")?;
        channel.set_nonblocking(true).map_err(|e| e.to_string())?;
        self.owner = MountOwner::Managed(channel);
        Ok(self)
    }

    /// Recheck the operator policy before using this manager's exit proof.
    ///
    /// # Errors
    /// Rejects release or key changes during the managed session.
    pub fn after_exit(self, policy: &Path, proof: RetiredLaunch) -> anyhow::Result<Self> {
        let mut fresh = Self::read(policy)?;
        let digest = |value| {
            Pins::read(value)
                .map(|pins| pins.digest())
                .map_err(anyhow::Error::msg)
        };
        if digest(&self)? != digest(&fresh)? {
            anyhow::bail!("Signed workspace policy changed. Review it before reopening.");
        }
        fresh.owner = MountOwner::Reopen(proof);
        Ok(fresh)
    }

    pub(crate) fn bind_owner(
        self,
        workspace: &mut Workspace,
        runtime: &mut Runtime,
    ) -> Result<(), String> {
        match self.owner {
            MountOwner::Standalone => {}
            MountOwner::Reopen(proof) => {
                // A missing, expired or changed result stays unconfirmed.
                // Do not turn a failed read into a retry of the user's write.
                let _ = workspace
                    .recover_registered_save(runtime, |a, b| proof.save_predecessors(a, b));
            }
            MountOwner::Managed(ref socket) => {
                let pins = Pins::read(&self)?;
                let socket = socket.try_clone().map_err(|e| e.to_string())?;
                let mut last = None;
                workspace.observe_save_registration(move |caller, provider| {
                    let Some(board) = pins.board.bind(caller) else {
                        return;
                    };
                    let Some(files) = pins.receivers.iter().find_map(|pin| pin.bind(provider))
                    else {
                        return;
                    };
                    publish_registration(&socket, &mut last, [board, files]);
                });
            }
        }
        Ok(())
    }

    /// Launch the same desktop executable and wait for this specific child.
    /// Only the owner of the handle can obtain a retirement proof.
    ///
    /// # Errors
    /// Fails if spawning or waiting for the owned process fails.
    pub fn supervise(
        &self,
        root: &Path,
        policy: &Path,
        feed: Option<&Path>,
    ) -> io::Result<ManagedAppExit> {
        let pins = Pins::read(self).map_err(io::Error::other)?;
        let mut command = Command::new(std::env::current_exe()?);
        command
            .arg("--data-dir")
            .arg(root)
            .arg("--trusted-save-mounts")
            .arg(policy)
            .arg("--expect-save-digest")
            .arg(pins.digest());
        if let Some(feed) = feed {
            command.arg("--feed").arg(feed);
        }
        let mut child = ManagedApp::spawn(&mut command, &pins.board.app, &pins.board.digest)?;
        let status = child.child.wait()?;
        let mut retired = None;
        // The child may have changed its selected receiver. Do not reuse the
        // first pair when a later registration belongs to a different peer.
        while child.receipt.is_some() {
            child.receive_binding();
            let Some(pair) = child.binding.take() else {
                break;
            };
            if !pins.board.matches(&pair.primary)
                || !pair
                    .provider
                    .as_ref()
                    .is_some_and(|peer| pins.receivers.iter().any(|pin| pin.matches(peer)))
            {
                retired = None;
                break;
            }
            retired = Some(RetiredLaunch(pair));
        }
        if child.receipt.is_none() {
            retired = None;
        }
        Ok(ManagedAppExit { status, retired })
    }
}

#[test]
fn registration_tracks_both_generations_and_retries_an_unsent_pair() -> io::Result<()> {
    let identity = |id: &str, generation: &str| LaunchIdentity {
        app: id.to_owned(),
        installation: format!("{id}-install"),
        version: 1,
        publisher: "1".repeat(64),
        digest: "2".repeat(64),
        generation: generation.to_owned(),
    };
    let pair = |a: &str, b: &str| {
        [
            identity("org.example.board", a),
            identity("org.example.files", b),
        ]
    };
    let (rx, tx) = UnixDatagram::pair()?;
    rx.set_nonblocking(true)?;
    let mut last = None;
    publish_registration(&UnixDatagram::unbound()?, &mut last, pair("a1", "b1"));
    assert!(last.is_none());
    let mut bytes = [0_u8; super::MAX_RECEIPT_BYTES];
    for (caller, receiver) in [("a1", "b1"), ("a2", "b1"), ("a2", "b2")] {
        publish_registration(&tx, &mut last, pair(caller, receiver));
        let len = rx.recv(&mut bytes)?;
        let [a, b]: [LaunchIdentity; 2] = serde_json::from_slice(&bytes[..len])?;
        assert_eq!(a.generation, caller);
        assert_eq!(b.generation, receiver);
        publish_registration(&tx, &mut last, pair(caller, receiver));
        assert_eq!(
            rx.recv(&mut bytes).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
    }
    Ok(())
}
