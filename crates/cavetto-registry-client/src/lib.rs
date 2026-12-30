//! Spec: docs/specs/runtime-and-core.md (CON-INSTALL-TRUST).
//! Bounded loopback distribution shared by desktop and CLI. A catalog is
//! untrusted. A candidate has no public bytes until an independent key,
//! the requested identity and the exact version have all been checked.
mod credential;
#[cfg(test)]
mod tests;
mod transport;

use anyhow::{ensure, Result};
use cavetto_core::app;
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub use cavetto_core::app::registry::{CATALOG_LIMIT, MAX_RELEASES};
pub use credential::{token, DESKTOP_PREFIX};
#[cfg(feature = "publisher")]
pub use transport::PublishRejection;
pub use transport::{Client, Interrupted};

/// The same protocol limits and routes are used by the service and client.
pub const CATALOG: &str = "/v1/apps";
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
pub const BINARY: &str = "application/octet-stream";
pub const JSON: &str = "application/json";

/// A canonical, validated application ID and positive version.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Release {
    id: String,
    version: u64,
}

impl Release {
    /// # Errors
    /// Rejects any ID or version that cannot identify an SDK release.
    pub fn new(id: &str, version: u64) -> Result<Self> {
        app::validate_release(id, version)?;
        Ok(Self {
            id: id.into(),
            version,
        })
    }

    /// Parse the canonical decimal form used in registry requests.
    #[must_use]
    pub fn parse(id: &str, version: &str) -> Option<Self> {
        let number = version.parse::<u64>().ok()?;
        if version != number.to_string() {
            return None;
        }
        Self::new(id, number).ok()
    }

    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    #[must_use]
    pub fn version(&self) -> u64 {
        self.version
    }

    fn route(&self) -> String {
        format!("{CATALOG}/{}/{}", self.id, self.version)
    }

    /// # Errors
    /// Rejects mismatched identities even when the signature is valid.
    pub fn verify(&self, bytes: &[u8], public: &[u8]) -> Result<app::AppInfo> {
        let info = app::verify(bytes, public)?;
        ensure!(
            info.id == self.id && info.version == self.version,
            "Package identity does not match the requested release."
        );
        Ok(info)
    }
}

/// Untrusted discovery metadata, never an installable AppInfo.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub version: u64,
    pub name: String,
    pub publisher: String,
    pub capabilities: Vec<String>,
    pub digest: String,
}

impl Entry {
    /// # Errors
    /// Rejects an entry with an invalid release identity.
    pub fn release(&self) -> Result<Release> {
        Release::new(&self.id, self.version)
    }

    /// The release reviewed on screen must still be the one returned.
    #[must_use]
    pub fn matches(&self, app: &app::AppInfo) -> bool {
        self.id == app.id
            && self.version == app.version
            && self.name == app.name
            && self.publisher == app.publisher
            && self.capabilities == app.capabilities
            && self.digest == app.digest
    }
}

fn catalog(response: &[u8]) -> Result<Vec<Entry>> {
    // Keep the native public fields and Release API while sharing the wire parser.
    Ok(app::registry::parse(response)?
        .applications
        .into_iter()
        .map(|row| Entry {
            id: row.id,
            version: row.version,
            name: row.name,
            publisher: row.publisher,
            capabilities: row.capabilities,
            digest: row.digest,
        })
        .collect())
}

/// Downloaded bytes tied to the original request. Verify away from the UI thread.
pub struct Candidate {
    release: Release,
    bytes: Vec<u8>,
}

impl Candidate {
    /// # Errors
    /// Rejects the wrong publisher, a damaged package or another release.
    pub fn verify(self, public: &[u8]) -> Result<Download> {
        let info = self.release.verify(&self.bytes, public)?;
        Ok(Download {
            bytes: self.bytes,
            info,
        })
    }
}

/// A verified package still requires local review and installation checks.
pub struct Download {
    pub bytes: Vec<u8>,
    pub info: app::AppInfo,
}
