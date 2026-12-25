//! SDK build validation common to development, signing, installation and launch.
//! No module names are treated as paths and no package code is executed.
use super::{AppError, AppInfo, BuildInfo, Result, MAX_PACKAGE, MAX_PACKAGE_BYTES};
use crate::package::{Manifest, ResourceReview, Source};
use cavetto_install::{sha256, SIGNATURE_LEN};
use serde::Deserialize;
use std::{collections::BTreeSet, str};

const HEADER: &[u8] = b"Cavetto/App/v1\n";
const SCHEMA: u32 = 1;
const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;
pub(super) const MAX_SIDECAR: usize = 1 << 20;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Module {
    module_id: String,
    digest: String,
    #[serde(rename = "hmr_accepted")]
    _hmr_accepted: bool,
    state_policy: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sidecar {
    artifact_id: String,
    name: String,
    version: u64,
    capabilities: Vec<String>,
    #[serde(
        default,
        rename = "resourceReview",
        deserialize_with = "ResourceReview::deserialize_present"
    )]
    resource_review: Option<ResourceReview>,
    artifact_digest: String,
    code_revision: String,
    framework: String,
    build_profile: String,
    artifact_format: String,
    #[serde(deserialize_with = "Option::<String>::deserialize")]
    sourcemap_file: Option<String>,
    #[serde(deserialize_with = "Option::<String>::deserialize")]
    sourcemap_digest: Option<String>,
    modules: Vec<Module>,
}

/// Check an SDK application's identity before using it in a release URL,
/// selecting a local artifact or constructing a registry path.
///
/// # Errors
/// Requires a lowercase reverse-domain ID and a positive JS-safe version.
pub fn validate_release(id: &str, version: u64) -> Result<()> {
    if !valid_id(id) {
        return Err(AppError::Invalid("invalid application ID"));
    }
    if !(1..=MAX_SAFE_INTEGER).contains(&version) {
        return Err(AppError::Invalid(
            "version must be a positive JS safe integer",
        ));
    }
    Ok(())
}

/// Validate untrusted display and permission declarations from an SDK
/// build, a signed package or a discovery listing. This grants no authority.
///
/// # Errors
/// Rejects unsupported capabilities or a name unsafe for an installation prompt.
pub fn validate_declarations(name: &str, capabilities: &[String]) -> Result<()> {
    // Match the SDK's Unicode White_Space, Cc and Bidi_Control policy.
    // A joiner inside an emoji or natural right-to-left text is legitimate.
    let blank = |ch: char| {
        ch.is_whitespace() || matches!(ch, '\u{feff}' | '\u{200b}'..='\u{200d}' | '\u{2060}')
    };
    let forbidden = |ch: char| {
        ch.is_control()
            || matches!(ch, '\u{061c}' | '\u{200e}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    if name.chars().take(81).count() > 80 || name.chars().all(blank) || name.chars().any(forbidden)
    {
        return Err(AppError::Invalid("invalid application name"));
    }
    if capabilities.len() > 4
        || capabilities.iter().enumerate().any(|(index, capability)| {
            !matches!(
                capability.as_str(),
                "storage.app" | "file.picker" | "notifications" | "clipboard"
            ) || capabilities[..index].contains(capability)
        })
    {
        return Err(AppError::Invalid("unsupported or duplicate app capability"));
    }
    Ok(())
}

fn valid_id(id: &str) -> bool {
    id.len() <= 128
        && id.contains('.')
        && id.split('.').all(|part| {
            !part.is_empty()
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(super) fn inspect(manifest: &str, source: &str, profile: &str) -> Result<BuildInfo> {
    let metadata = Sidecar::parse(manifest.as_bytes(), source.as_bytes(), profile)?;
    Ok(BuildInfo {
        id: metadata.artifact_id,
        name: metadata.name,
        version: metadata.version,
        capabilities: metadata.capabilities,
    })
}

impl Sidecar {
    fn parse(json: &[u8], source: &[u8], profile: &str) -> Result<Self> {
        if json.len() > MAX_SIDECAR {
            return Err(AppError::Invalid("artifact manifest too large"));
        }
        if source.len() > MAX_PACKAGE {
            return Err(AppError::Invalid("application source too large"));
        }
        let sidecar: Self = serde_json::from_slice(json)?;
        if sidecar.framework != "solid"
            || sidecar.build_profile != profile
            || sidecar.artifact_format != "source_js"
        {
            return Err(AppError::Invalid(
                "expected a matching Solid JS build profile",
            ));
        }
        match (
            profile,
            sidecar.sourcemap_file.as_deref(),
            sidecar.sourcemap_digest.as_deref(),
        ) {
            ("release", None, None) => {}
            ("debug", Some("app.debug.js.map"), Some(digest)) if valid_digest(digest) => {}
            _ => {
                return Err(AppError::Invalid(
                    "unsupported profile or source map metadata",
                ))
            }
        }
        validate_release(&sidecar.artifact_id, sidecar.version)?;
        validate_declarations(&sidecar.name, &sidecar.capabilities)?;
        if str::from_utf8(source)?.trim().is_empty() || source.contains(&0) {
            return Err(AppError::Invalid("empty or invalid JS source"));
        }
        let digest = sha256(source);
        if sidecar.artifact_digest != digest
            || sidecar.code_revision != format!("rev-{}", &digest[..12])
        {
            return Err(AppError::Invalid(
                "source does not match the build manifest",
            ));
        }
        let mut ids = BTreeSet::new();
        for module in &sidecar.modules {
            let id = &module.module_id;
            if id.contains(['\\', ':'])
                || id.chars().any(char::is_control)
                || id.split('/').any(|s| matches!(s, "" | "." | ".."))
                || !ids.insert(id)
                || module.state_policy != "preserve"
                || !valid_digest(&module.digest)
            {
                return Err(AppError::Invalid("invalid module declaration"));
            }
        }
        Ok(sidecar)
    }

    fn manifest(&self, publisher: &str) -> Manifest {
        let mut manifest = Manifest::new(&self.artifact_id, publisher, self.version, SCHEMA);
        manifest.capabilities.clone_from(&self.capabilities);
        manifest.resource_review = self.resource_review;
        manifest
    }
}

#[cfg(any(test, not(target_os = "wasi")))]
pub(super) fn encode(sidecar: &[u8], source: &[u8], publisher: &str) -> Result<Vec<u8>> {
    let metadata = Sidecar::parse(sidecar, source, "release")?;
    let mut payload = Vec::with_capacity(HEADER.len() + 4 + sidecar.len() + source.len());
    payload.extend_from_slice(HEADER);
    payload.extend_from_slice(&(sidecar.len() as u32).to_be_bytes());
    payload.extend_from_slice(sidecar);
    payload.extend_from_slice(source);
    metadata
        .manifest(publisher)
        .pack(&payload)
        .map_err(AppError::Package)
}

pub(super) struct Verified<'a> {
    pub info: AppInfo,
    #[cfg(not(target_os = "wasi"))]
    pub manifest: Manifest,
    pub source: &'a str,
    pub source_digest: String,
    pub code_revision: String,
}

/// Verify the entire envelope against the operator's key before parsing any
/// package metadata. The Core and runtime identities must describe one app.
pub(super) fn parse<'a>(bytes: &'a [u8], public_key: &[u8]) -> Result<Verified<'a>> {
    if public_key.len() != 32 {
        return Err(AppError::Invalid("expected a 32-byte Ed25519 public key"));
    }
    if bytes.len() <= SIGNATURE_LEN || bytes.len() > MAX_PACKAGE_BYTES {
        return Err(AppError::Invalid("invalid app package length"));
    }
    let (envelope, signature) = bytes.split_at(bytes.len() - SIGNATURE_LEN);
    let publisher = sha256(public_key);
    let source = Source::Ed25519 {
        publisher: &publisher,
        public_key,
        signature,
    };
    let (manifest, payload) = Manifest::unpack(envelope, source).map_err(AppError::Package)?;
    let (length, rest) = payload
        .strip_prefix(HEADER)
        .and_then(|body| body.split_first_chunk::<4>())
        .ok_or(AppError::Invalid("unsupported app payload"))?;
    let (sidecar, source) = rest
        .split_at_checked(u32::from_be_bytes(*length) as usize)
        .ok_or(AppError::Invalid("truncated app payload"))?;
    let metadata = Sidecar::parse(sidecar, source, "release")?;
    if manifest != metadata.manifest(&publisher) {
        return Err(AppError::Invalid(
            "conflicting package and runtime identities",
        ));
    }
    Ok(Verified {
        info: AppInfo {
            id: metadata.artifact_id,
            name: metadata.name,
            version: metadata.version,
            publisher,
            capabilities: metadata.capabilities,
            digest: sha256(bytes),
        },
        #[cfg(not(target_os = "wasi"))]
        manifest,
        source: str::from_utf8(source)?,
        source_digest: metadata.artifact_digest,
        code_revision: metadata.code_revision,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{verify, verify_entry};
    use cavetto_install::SigningKey;
    use ring::{rand::SystemRandom, signature::Ed25519KeyPair};
    use serde_json::json;

    #[test]
    fn signed_resource_review_is_optional_and_bound_to_the_package() {
        let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let signer = SigningKey::from_pkcs8(key.as_ref()).unwrap();
        let pin = signer.public_key();
        let publisher = sha256(pin);
        let source = b"throw Error('verification must not run this');";
        let digest = sha256(source);
        let mut sidecar = json!({
            "artifact_id":"org.example.review","name":"Local review","version":2,
            "capabilities":["storage.app","file.picker","notifications","clipboard"],
            "artifact_digest":digest,"code_revision":format!("rev-{}", &digest[..12]),
            "framework":"solid","build_profile":"release","artifact_format":"source_js",
            "sourcemap_file":null,"sourcemap_digest":null,"modules":[]
        });
        let sign = |mut bytes: Vec<u8>| {
            bytes.extend_from_slice(&signer.sign(&bytes));
            bytes
        };

        let old = encode(&serde_json::to_vec(&sidecar).unwrap(), source, &publisher).unwrap();
        let (old_manifest, _) = Manifest::inspect(&old, Source::Sha256(&sha256(&old))).unwrap();
        assert!(old_manifest.resource_review.is_none());
        assert!(serde_json::to_value(&old_manifest).unwrap().get("resourceReview").is_none());
        let legacy = verify(&sign(old), pin).unwrap();

        sidecar["resourceReview"] = json!({"version":1});
        let new = encode(&serde_json::to_vec(&sidecar).unwrap(), source, &publisher).unwrap();
        let (new_manifest, payload) = Manifest::inspect(&new, Source::Sha256(&sha256(&new))).unwrap();
        assert_eq!(new_manifest.resource_review, Some(ResourceReview::V1));
        assert_eq!(verify(&sign(new.clone()), pin).unwrap().capabilities, legacy.capabilities);

        let mismatched = old_manifest.pack(payload).unwrap();
        assert!(matches!(
            verify(&sign(mismatched), pin),
            Err(AppError::Invalid("conflicting package and runtime identities"))
        ));

        for invalid in [
            json!(null),
            json!({}),
            json!([1]),
            json!({"version":2}),
            json!({"version":"1"}),
            json!({"version":1,"url":"https://example.invalid/a"}),
        ] {
            sidecar["resourceReview"] = invalid;
            assert!(encode(&serde_json::to_vec(&sidecar).unwrap(), source, &publisher).is_err());
        }

        sidecar["resourceReview"] = json!({"version":1});
        sidecar["capabilities"] = json!(["network.http"]);
        assert!(encode(&serde_json::to_vec(&sidecar).unwrap(), source, &publisher).is_err());
    }

    // Exercise the same in-memory release path on native and WASI without
    // opening a directory or running any of the supplied program.
    #[test]
    fn signed_review_requires_an_independent_pin_and_safe_declarations() {
        let key = || {
            let doc = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
            SigningKey::from_pkcs8(doc.as_ref()).unwrap()
        };
        let signer = key();
        let pin = signer.public_key();
        let publisher = sha256(pin);
        let source = b"throw Error('review must not run this');";
        let digest = sha256(source);
        let metadata = json!({
            "artifact_id":"org.example.book","name":"Book","version":2,
            "capabilities":["file.picker","notifications"],"artifact_digest":digest,
            "code_revision":format!("rev-{}", &digest[..12]),
            "framework":"solid","build_profile":"release","artifact_format":"source_js",
            "sourcemap_file":null,"sourcemap_digest":null,
            "modules":[{"module_id":"src/book.ts","digest":digest,
                "hmr_accepted":false,"state_policy":"preserve"}]
        });
        let envelope = encode(&serde_json::to_vec(&metadata).unwrap(), source, &publisher).unwrap();
        let sign = |mut bytes: Vec<u8>| {
            bytes.extend_from_slice(&signer.sign(&bytes));
            bytes
        };
        let signed = sign(envelope.clone());
        let info = verify(&signed, pin).unwrap();
        assert_eq!(info.id, "org.example.book");
        assert_eq!(info.version, 2);
        assert_eq!(info.capabilities, ["file.picker", "notifications"]);
        assert_eq!(info.publisher, publisher);
        assert_eq!(info.digest, sha256(&signed));
        let entry = verify_entry(&signed, pin, &info.digest).unwrap();
        assert_eq!(entry.info, info);
        assert_eq!(entry.entry, "app.js");
        assert_eq!(entry.source.as_bytes(), source);
        assert_eq!(entry.source_digest, digest);
        assert_eq!(entry.code_revision, format!("rev-{}", &digest[..12]));
        assert!(verify_entry(&signed, pin, &digest).is_err());
        assert!(verify_entry(&signed, key().public_key(), &info.digest).is_err());
        let mut tampered = signed.clone();
        tampered[envelope.len() - 1] ^= 1;
        assert!(verify_entry(&tampered, pin, &sha256(&tampered)).is_err());
        assert!(verify(&signed, key().public_key()).is_err());
        assert!(verify(&signed, &pin[..31]).is_err());
        assert!(verify(&signed[..signed.len() - 1], pin).is_err());
        assert!(verify(&vec![0; MAX_PACKAGE_BYTES + 1], pin).is_err());

        // Re-sign unsafe but well-formed inputs so signature checks alone
        // cannot make these rejection tests pass.
        for (old, new) in [
            ("src/book.ts", "../xbook.ts"),
            ("src/book.ts", r"src\\ook.ts"),
            ("file.picker", "file.secret"),
            ("org.example.book", "org.example/bad!"),
        ] {
            assert_eq!(old.len(), new.len());
            let mut changed = envelope.clone();
            let mut replacements = 0;
            while let Some(at) = changed.windows(old.len()).position(|v| v == old.as_bytes()) {
                changed[at..at + old.len()].copy_from_slice(new.as_bytes());
                replacements += 1;
            }
            assert!(replacements > 0);
            assert!(verify(&sign(changed), pin).is_err());
        }
    }
}
