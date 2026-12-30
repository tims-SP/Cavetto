//! Spec: docs/specs/runtime-and-core.md (CON-INSTALL-TRUST).
//! Distribution metadata shared by native discovery and the static Web verifier.
//! A listing supplies neither a publisher pin nor an installation decision.

use super::{validate_declarations, validate_release, AppError, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Maximum size in bytes of the entire discovery response.
pub const CATALOG_LIMIT: usize = 512 * 1024;
/// Maximum number of distinct (application ID, version) pairs.
pub const MAX_RELEASES: usize = 256;

/// The untrusted discovery envelope. Validate the original bytes with [`parse`].
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    /// Releases in the order offered by the distributor.
    pub applications: Vec<Listing>,
}

/// Claims to compare with independently verified [`super::AppInfo`] before review.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Listing {
    /// Application ID in canonical reverse-domain form.
    pub id: String,
    /// Positive JavaScript-safe release version.
    pub version: u64,
    /// Display name, never an identifier.
    pub name: String,
    /// Claimed publisher key fingerprint.
    pub publisher: String,
    /// Ordered permission requests.
    pub capabilities: Vec<String>,
    /// Claimed digest of the complete signed package.
    pub digest: String,
}

fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

/// Check the complete response before exposing any choice to the host.
///
/// # Errors
/// Rejects malformed or excessive input, repeated releases and invalid declarations.
pub fn parse(response: &[u8]) -> Result<Catalog> {
    if response.len() > CATALOG_LIMIT {
        return Err(AppError::Invalid("The registry catalog is too large."));
    }
    let catalog: Catalog = serde_json::from_slice(response)
        .map_err(|_| AppError::Invalid("Malformed registry catalog."))?;
    if catalog.applications.len() > MAX_RELEASES {
        return Err(AppError::Invalid("The registry catalog is too large."));
    }
    let mut seen = BTreeSet::new();
    for entry in &catalog.applications {
        validate_release(&entry.id, entry.version)?;
        validate_declarations(&entry.name, &entry.capabilities)?;
        if !seen.insert((entry.id.as_str(), entry.version))
            || !valid_digest(&entry.publisher)
            || !valid_digest(&entry.digest)
        {
            return Err(AppError::Invalid("Invalid registry catalog entry."));
        }
    }
    Ok(catalog)
}
