//! Spec: docs/specs/dev-runtime-control-plane.md, docs/specs/runtime-and-core.md.
//! Read one developer-selected SDK build. No filename comes from JS or the manifest.

pub mod watch;

use anyhow::{ensure, Context, Result};
use cavetto_core::app::{inspect_build, BuildInfo};
use cavetto_runtime::sourcemap::ParsedSourceMap;
use serde::Deserialize;
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

const SOURCE_LIMIT: u64 = 32 << 20;
const MAP_LIMIT: u64 = cavetto_runtime::sourcemap::MAP_BYTES as u64;
const SIDECAR_LIMIT: u64 = 1 << 20;

/// A complete build verified against the selected local project configuration.
/// This is a development input only. It carries no installation authority.
pub struct ProjectBuild {
    /// Exact JavaScript covered by the sidecar.
    pub source: String,
    /// Verified SDK build metadata, never a caller-supplied installation ID.
    pub manifest: String,
    /// Release identity and declarations checked by Core.
    pub info: BuildInfo,
    /// Pre-parsed map of the same revision, absent in release mode.
    pub source_map: Option<ParsedSourceMap>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    id: String,
    name: String,
    version: u64,
    permissions: Vec<String>,
}

#[derive(Deserialize)]
struct DebugArtifacts {
    sourcemap_digest: String,
    artifact_digest: String,
    code_revision: String,
}

fn read(path: &Path, limit: u64) -> Result<String> {
    let meta = path
        .symlink_metadata()
        .with_context(|| format!("Cannot open {}", path.display()))?;
    ensure!(
        meta.is_file() && (1..=limit).contains(&meta.len()),
        "Expected a nonempty regular file no larger than {limit} bytes at {}",
        path.display()
    );
    let mut text = String::new();
    File::open(path)?
        .take(limit + 1)
        .read_to_string(&mut text)
        .with_context(|| format!("Cannot read {}", path.display()))?;
    ensure!(
        (1..=limit).contains(&(text.len() as u64)),
        "Unexpected file length"
    );
    Ok(text)
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

pub(super) fn is_project(path: &Path) -> bool {
    matches!(
        path.file_name().and_then(|s| s.to_str()),
        Some("app.debug.js" | "app.js")
    ) && path
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|s| s == "dist")
}

/// Load a local SDK application from `<project>/dist/app[.debug].js`.
///
/// # Errors
/// Rejects missing, oversized or redirected assets, mismatched identities,
/// undeclared permissions, a stale digest or an invalid source map.
pub fn load(path: &Path, profile: &str) -> Result<ProjectBuild> {
    ensure!(
        is_project(path),
        "Expected an SDK bundle in the project's dist directory"
    );
    let dist = path.parent().context("Missing dist directory")?;
    let project = dist.parent().context("Missing project directory")?;
    let root = if project.as_os_str().is_empty() {
        Path::new(".")
    } else {
        project
    }
    .canonicalize()?;
    let directory = root.join("dist");
    ensure!(
        directory.symlink_metadata()?.is_dir() && directory.canonicalize()? == directory,
        "Expected a regular project dist directory"
    );
    let file = match profile {
        "release" => "app.js",
        "debug" => "app.debug.js",
        _ => anyhow::bail!("Expected a debug or release build"),
    };
    ensure!(
        path.file_name().is_some_and(|s| s == file),
        "The SDK filename does not match the build profile"
    );
    let path = directory.join(file);
    let config: Config = serde_json::from_str(&read(&root.join("cavetto.json"), 65536)?)
        .context("Invalid cavetto.json")?;
    let source = read(&path, SOURCE_LIMIT)?;
    let manifest = read(&sidecar(&path, ".manifest.json"), SIDECAR_LIMIT)?;
    let info = inspect_build(&manifest, &source, profile)?;
    ensure!(
        info.id == config.id
            && info.name == config.name
            && info.version == config.version
            && info.capabilities == config.permissions,
        "SDK output disagrees with cavetto.json. Rebuild the project"
    );
    let source_map = if profile == "debug" {
        let metadata: DebugArtifacts = serde_json::from_str(&manifest)?;
        let raw = read(&sidecar(&path, ".map"), MAP_LIMIT)?;
        ensure!(
            cavetto_install::sha256(raw.as_bytes()) == metadata.sourcemap_digest,
            "Debug source map digest mismatch. Rebuild the project"
        );
        Some(
            ParsedSourceMap::parse_json(
                &raw,
                metadata.code_revision,
                Some(metadata.artifact_digest),
            )
            .map_err(anyhow::Error::msg)
            .context("Invalid SDK source map")?,
        )
    } else {
        None
    };
    Ok(ProjectBuild {
        source,
        manifest,
        info,
        source_map,
    })
}

/// Existing workspace examples have no permission declarations or private
/// installation identity. They cannot opt into the SDK path through a sidecar.
pub(super) fn example(path: &Path) -> Result<(String, String)> {
    let source = read(path, SOURCE_LIMIT)?;
    let manifest = read(&sidecar(path, ".manifest.json"), SIDECAR_LIMIT)?;
    let metadata: serde_json::Value = serde_json::from_str(&manifest)?;
    ensure!(metadata.get("installation").is_none() && metadata.get("capabilities").is_none(),
            "Standalone examples cannot choose an installation or permissions. Use a checked SDK project");
    Ok((manifest, source))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::fs;

    fn with_project(f: impl FnOnce(&Path, &Path, Value) -> Result<()>) -> Result<()> {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&root)?;
        fs::create_dir(root.join("dist"))?;
        let path = root.join("dist/app.debug.js");
        let config = json!({
            "id": "org.example.journal", "name": "日记", "version": 1,
            "permissions": ["storage.app"]
        });
        fs::write(root.join("cavetto.json"), config.to_string())?;
        let source = "globalThis.boot = true;";
        let digest = cavetto_install::sha256(source.as_bytes());
        let map =
            json!({"version": 3, "sources": ["src/main.tsx"], "mappings": "AAAA"}).to_string();
        let manifest = json!({
            "artifact_id": config["id"], "name": config["name"], "version": 1,
            "capabilities": config["permissions"], "artifact_digest": digest,
            "code_revision": format!("rev-{}", &digest[..12]), "framework": "solid",
            "build_profile": "debug", "artifact_format": "source_js", "modules": [],
            "sourcemap_file": "app.debug.js.map", "sourcemap_digest": cavetto_install::sha256(map.as_bytes())
        });
        fs::write(&path, source)?;
        fs::write(sidecar(&path, ".map"), map)?;
        fs::write(sidecar(&path, ".manifest.json"), manifest.to_string())?;
        let result = f(&root, &path, manifest);
        fs::remove_dir_all(root)?;
        result
    }

    #[test]
    fn project_data_and_source_coordinates_require_the_complete_debug_build() -> Result<()> {
        with_project(|root, path, mut manifest| {
            let build = load(path, "debug")?;
            assert_eq!(build.info.id, "org.example.journal");
            assert_eq!(build.info.capabilities, ["storage.app"]);
            let map = build.source_map.context("missing debug map")?;
            assert_eq!(
                map.resolve(1, 0).context("missing location")?.source_file,
                "src/main.tsx"
            );
            assert!(load(path, "release").is_err());
            assert!(example(path).is_err());
            let invalid = "{}";
            fs::write(sidecar(path, ".map"), invalid)?;
            assert!(load(path, "debug").is_err());
            manifest["sourcemap_digest"] = json!(cavetto_install::sha256(invalid.as_bytes()));
            fs::write(sidecar(path, ".manifest.json"), manifest.to_string())?;
            assert!(load(path, "debug").is_err());
            let release = root.join("dist/app.js");
            fs::write(&release, build.source)?;
            manifest["build_profile"] = json!("release");
            manifest["sourcemap_digest"] = Value::Null;
            manifest["sourcemap_file"] = Value::Null;
            fs::write(sidecar(&release, ".manifest.json"), manifest.to_string())?;
            assert!(load(&release, "release")?.source_map.is_none());
            fs::write(&release, "modified")?;
            assert!(load(&release, "release").is_err());
            Ok(())
        })
    }

    #[test]
    fn a_rebuild_cannot_silently_change_identity_or_permissions() -> Result<()> {
        with_project(|_, path, original| {
            for (key, value) in [
                ("artifact_id", json!("org.example.other")),
                ("capabilities", json!([])),
                ("capabilities", json!(["credentials.secure"])),
                ("name", json!("Different")),
                ("version", json!(2)),
                ("installation", json!("other")),
                ("sourcemap_file", json!("../main.map")),
            ] {
                let mut candidate = original.clone();
                candidate[key] = value;
                fs::write(sidecar(path, ".manifest.json"), candidate.to_string())?;
                assert!(load(path, "debug").is_err(), "{key}");
            }
            Ok(())
        })
    }

    #[cfg(unix)]
    #[test]
    fn redirected_dist_assets_are_never_project_inputs() -> Result<()> {
        use std::os::unix::fs::symlink;
        with_project(|root, path, _| {
            for file in [
                root.join("cavetto.json"),
                path.to_owned(),
                sidecar(path, ".map"),
                sidecar(path, ".manifest.json"),
                root.join("dist"),
            ] {
                let other = root.join("other");
                fs::rename(&file, &other)?;
                symlink(&other, &file)?;
                assert!(load(path, "debug").is_err(), "{}", file.display());
                fs::remove_file(&file)?;
                fs::rename(other, file)?;
            }
            Ok(())
        })
    }
}
