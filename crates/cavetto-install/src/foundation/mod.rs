//! Local, signed Foundation installs. The publisher key comes from the operator,
//! never from the archive. This crate neither links nor executes a JS engine.
mod cleanup;
mod registry;
use crate::{SigningKey, SIGNATURE_LEN};
pub use registry::{
    rollback, stage, status, uninstall, uninstall_with_policy, Session, UninstallPolicy,
};
use ring::{rand::SystemRandom, signature::Ed25519KeyPair};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
};
use tempfile::NamedTempFile;

type Result<T> = std::result::Result<T, String>;
const HEADER: &[u8] = b"Cavetto/Foundation/v1\n";
const MAX_PACKAGE: u64 = 16 << 20;
const MAX_SOURCE: u64 = 3 << 20;
const ROLES: [&str; 8] = [
    "shell",
    "feed-reader",
    "staging-board",
    "file-manager",
    "home",
    "images",
    "books",
    "video",
];
const CONTRACTS: [&str; 8] = [
    "shell.mount@1",
    "article.read@1",
    "board.collect@1",
    "files.save@1",
    "home.layout@1",
    "images.library@1",
    "books.library@1",
    "video.playback@1",
];

use crate::sha256 as hash;

fn read(path: &Path, max: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err(format!("expected a file at {}", path.display()));
    }
    file.take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > max {
        return Err(format!("file too large: {}", path.display()));
    }
    Ok(bytes)
}

fn write(path: &Path, bytes: &[u8], replace: bool) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    file.write_all(bytes)
        .and_then(|_| file.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    if replace {
        file.persist(path)
    } else {
        file.persist_noclobber(path)
    }
    .map_err(|e| format!("publish {}: {e}", path.display()))?;
    #[cfg(unix)]
    File::open(parent)
        .and_then(|dir| dir.sync_all())
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn generate_key(secret: &Path, public: &Path) -> Result<String> {
    if public.try_exists().map_err(|e| e.to_string())? || secret == public {
        return Err("select two new key paths".into());
    }
    let document = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
        .map_err(|_| "key generation failed")?;
    let pair = SigningKey::from_pkcs8(document.as_ref()).map_err(|error| error.to_string())?;
    write(secret, document.as_ref(), false)?;
    write(public, pair.public_key(), false)?;
    Ok(hash(pair.public_key()))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    format: String,
    engine: String,
    data_schema: u32,
    version: u64,
    apps: [App; 8],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    skins: Vec<App>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct App {
    role: String,
    provides: String,
    requires: Vec<String>,
    sha256: String,
    source: String,
}

impl Package {
    fn validate(&self) -> Result<()> {
        if self.format != "cavetto.foundation/1"
            || self.engine != "spidermonkey"
            || self.version == 0
        {
            return Err("unsupported package format, engine or version".into());
        }
        if self.data_schema != 1 {
            return Err("incompatible data schema, migration required".into());
        }
        for (index, app) in self.apps.iter().enumerate() {
            if app.role != ROLES[index]
                || app.provides != CONTRACTS[index]
                || app.requires != dependencies(index)
            {
                return Err(format!(
                    "incompatible provider or Feature dependencies for {}",
                    ROLES[index]
                ));
            }
            if app.source.is_empty()
                || app.source.len() as u64 > MAX_SOURCE
                || hash(app.source.as_bytes()) != app.sha256
            {
                return Err(format!("invalid source for {}", app.role));
            }
        }
        for skin in &self.skins {
            if skin.role.is_empty()
                || ROLES.contains(&skin.role.as_str())
                || skin.provides != CONTRACTS[0]
                || skin.source.is_empty()
                || skin.source.len() as u64 > MAX_SOURCE
                || hash(skin.source.as_bytes()) != skin.sha256
            {
                return Err(format!("invalid optional skin '{}'", skin.role));
            }
        }
        Ok(())
    }
}

fn dependencies(index: usize) -> Vec<String> {
    match index {
        0 => CONTRACTS[1..]
            .iter()
            .map(|contract| (*contract).into())
            .collect(),
        1 => vec![CONTRACTS[2].into()],
        2 => vec![CONTRACTS[3].into()],
        _ => vec![],
    }
}

fn sign(pair: &SigningKey, package: &Package) -> Result<Vec<u8>> {
    let mut bytes = HEADER.to_vec();
    serde_json::to_writer(&mut bytes, package).map_err(|e| e.to_string())?;
    bytes.extend_from_slice(&pair.sign(&bytes));
    if bytes.len() as u64 > MAX_PACKAGE {
        return Err("package too large".into());
    }
    Ok(bytes)
}

fn verify(public: &[u8], bytes: &[u8]) -> Result<Package> {
    let boundary = bytes
        .len()
        .checked_sub(SIGNATURE_LEN)
        .ok_or("truncated package")?;
    let (signed, signature) = bytes.split_at(boundary);
    crate::verify_signature(public, signed, signature).map_err(|error| error.to_string())?;
    let payload = signed
        .strip_prefix(HEADER)
        .ok_or("invalid package header")?;
    let package: Package = serde_json::from_slice(payload).map_err(|e| e.to_string())?;
    package.validate()?;
    Ok(package)
}

// The v1 signed contract has no Node authority field. Never silently
// discard a runtime requirement while converting a development manifest.
fn check_runtime(manifest: &serde_json::Value, role: &str) -> Result<()> {
    if manifest.get("node_compat").is_some_and(|value| value != false) {
        return Err(format!("signed Foundation v1 cannot declare Node for {role}"));
    }
    Ok(())
}

/// Only release JS is distributable. Sign source and named contracts together,
/// independently of the Dev Host's hot-reload metadata.
pub fn pack(dist: &Path, version: u64, secret: &Path, output: &Path) -> Result<String> {
    let pair = SigningKey::from_pkcs8(&read(secret, 4096)?).map_err(|error| error.to_string())?;
    let mut apps = Vec::new();
    for (i, role) in ROLES.iter().enumerate() {
        let path = dist.join(format!("{role}.js"));
        let source = String::from_utf8(read(&path, MAX_SOURCE)?).map_err(|e| e.to_string())?;
        let manifest: serde_json::Value =
            serde_json::from_slice(&read(&path.with_extension("js.manifest.json"), 1 << 20)?)
                .map_err(|e| e.to_string())?;
        let sha256 = hash(source.as_bytes());
        check_runtime(&manifest, role)?;
        if manifest["artifact_id"] != format!("{role}:release")
            || manifest["artifact_digest"] != sha256
            || manifest["build_profile"] != "release"
        {
            return Err(format!("invalid release manifest for {role}"));
        }
        apps.push(App {
            role: role.to_string(),
            provides: CONTRACTS[i].into(),
            requires: dependencies(i),
            sha256,
            source,
        });
    }
    let mut skins = Vec::new();
    let deck_path = dist.join("shell-deck.js");
    if deck_path.is_file() {
        let source = String::from_utf8(read(&deck_path, MAX_SOURCE)?).map_err(|e| e.to_string())?;
        let manifest: serde_json::Value = serde_json::from_slice(&read(
            &deck_path.with_extension("js.manifest.json"),
            1 << 20,
        )?)
        .map_err(|e| e.to_string())?;
        let sha256 = hash(source.as_bytes());
        check_runtime(&manifest, "shell-deck")?;
        if manifest["artifact_id"] != "shell-deck:release"
            || manifest["artifact_digest"] != sha256
            || manifest["build_profile"] != "release"
        {
            return Err("invalid release manifest for shell-deck".into());
        }
        skins.push(App {
            role: "shell-deck".to_string(),
            provides: CONTRACTS[0].into(),
            requires: dependencies(0),
            sha256,
            source,
        });
    }
    let package = Package {
        format: "cavetto.foundation/1".into(),
        engine: "spidermonkey".into(),
        data_schema: 1,
        version,
        apps: apps.try_into().map_err(|_| "missing required provider")?,
        skins,
    };
    package.validate()?;
    let bytes = sign(&pair, &package)?;
    write(output, &bytes, false)?;
    Ok(hash(&bytes))
}

#[cfg(test)]
mod tests;
