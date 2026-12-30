//! Spec: docs/specs/runtime-and-core.md (CON-INSTALL-TRUST).
//! Distribution metadata shared by native discovery and the static Web verifier.
//! A listing supplies neither a publisher pin nor an installation decision.

use super::{validate_declarations, validate_release, AppError, Result};
use serde::de::{value::MapAccessDeserializer, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use std::{collections::BTreeSet, fmt, marker::PhantomData};

/// Maximum size in bytes of the entire discovery response.
pub const CATALOG_LIMIT: usize = 512 * 1024;
/// Maximum number of distinct (application ID, version) pairs.
pub const MAX_RELEASES: usize = 256;

// Derived struct deserializers also accept positional arrays. Require a JSON
// object while streaming each key to Serde so it still sees duplicate fields.
#[derive(Serialize)]
#[serde(transparent)]
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(input: D) -> std::result::Result<Self, D::Error> {
        struct Named<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for Named<T> {
            type Value = Object<T>;

            fn expecting(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt.write_str("a registry object")
            }

            fn visit_map<M: MapAccess<'de>>(
                self,
                map: M,
            ) -> std::result::Result<Self::Value, M::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }

        input.deserialize_map(Named(PhantomData))
    }
}

/// The untrusted discovery envelope. Validate the original bytes with [`parse`].
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    applications: Vec<Object<Listing>>,
}

impl Catalog {
    /// Consume the catalog in the distributor's original order.
    pub fn into_listings(self) -> impl Iterator<Item = Listing> {
        self.applications.into_iter().map(|Object(entry)| entry)
    }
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
    let Object(catalog): Object<Catalog> = serde_json::from_slice(response)
        .map_err(|_| AppError::Invalid("Malformed registry catalog."))?;
    if catalog.applications.len() > MAX_RELEASES {
        return Err(AppError::Invalid("The registry catalog is too large."));
    }
    let mut seen = BTreeSet::new();
    for Object(entry) in &catalog.applications {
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
