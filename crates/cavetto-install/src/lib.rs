//! Trusted local installation policy. The Host supplies trust inputs,
//! never the archive. Neither verification nor selection executes code.
use std::fs::File;
use std::path::Path;

#[cfg(feature = "foundation")]
pub mod foundation;

pub enum Source<'a> {
    Sha256(&'a str),
    Ed25519 {
        publisher: &'a str,
        public_key: &'a [u8],
        signature: &'a [u8],
    },
}

impl<'a> Source<'a> {
    /// Verify the entire signed envelope before parsing. A detached key is
    /// trusted for one publisher only. Check that pin against any declared ID.
    #[must_use = "check the publisher binding against the decoded manifest"]
    pub fn verify(self, bytes: &[u8]) -> Result<Option<&'a str>, String> {
        match self {
            Self::Sha256(pin) => {
                if sha256(bytes) != pin {
                    return Err("untrusted package digest".into());
                }
                Ok(None)
            }
            Self::Ed25519 {
                publisher,
                public_key,
                signature,
            } => {
                if publisher.trim().is_empty() {
                    return Err("missing trusted publisher".into());
                }
                verify_signature(public_key, bytes, signature)?;
                Ok(Some(publisher))
            }
        }
    }
}

fn verify_signature(key: &[u8], bytes: &[u8], signature: &[u8]) -> Result<(), String> {
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
        .verify(bytes, signature)
        .map_err(|_| "untrusted publisher or invalid signature".into())
}

pub fn sha256(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut text = String::with_capacity(64);
    for byte in ring::digest::digest(&ring::digest::SHA256, bytes).as_ref() {
        write!(&mut text, "{byte:02x}").unwrap();
    }
    text
}

/// Ordinary selection never lowers the version pin. Only an exact restore
/// can reuse its version. Explicit rollback is a separate verified operation.
pub fn check_version(version: u64, highest: u64, exact_restore: bool) -> Result<(), String> {
    if version < highest || (version == highest && !exact_restore) {
        return Err("version downgrade or changed release identity".into());
    }
    Ok(())
}

/// The OS lease covers verification, publication and recovery. Explicit
/// unlock also releases the lock if a child briefly inherited the descriptor.
pub struct Lease(File);

impl Lease {
    pub fn acquire(path: &Path) -> Result<Self, String> {
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(|e| e.to_string())?;
        file.try_lock()
            .map_err(|_| "installation busy, close its host before modifying it")?;
        Ok(Self(file))
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}
