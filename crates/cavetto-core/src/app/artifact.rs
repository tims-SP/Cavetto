//! SDK build validation common to development, signing, installation and launch.
//! No module names are treated as paths and no package code is executed.
use super::{AppError, AppInfo, BuildInfo, Result, MAX_PACKAGE, MAX_PACKAGE_BYTES};
use crate::package::{Manifest, Source};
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
    if capabilities.len() > 2
        || capabilities.iter().enumerate().any(|(index, capability)| {
            !matches!(capability.as_str(), "storage.app" | "file.picker")
                || capabilities[..index].contains(capability)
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
        manifest
    }
}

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
        manifest,
        source: str::from_utf8(source)?,
        source_digest: metadata.artifact_digest,
        code_revision: metadata.code_revision,
    })
}
