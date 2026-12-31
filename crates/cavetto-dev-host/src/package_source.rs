//! Package sources for the cross-platform manager UI.
//!
//! A source is either a local Cavetto package or an external distribution
//! platform (GitHub, Gitee, npm). The platform is transport only: the Core
//! signature check still decides whether a package can be trusted.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    Local,
    GitHub,
    Gitee,
    Npm,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageSource {
    pub kind: SourceKind,
    /// Owner/repository for GitHub/Gitee, package name for npm, path for local.
    pub location: String,
}

impl PackageSource {
    /// Parse a user-supplied source. GitHub/Gitee accept repository URLs and
    /// npm accepts a package name or an npmjs.com package URL.
    pub fn parse(input: &str) -> Result<Self, String> {
        let text = input.trim();
        if text.is_empty() {
            return Err("Package source is empty".into());
        }
        if let Ok(path) = std::fs::canonicalize(text) {
            if path.is_file() {
                return Ok(Self { kind: SourceKind::Local, location: path.to_string_lossy().into_owned() });
            }
            return Err("Local source must be one package file".into());
        }
        let trimmed = text
            .trim_start_matches("https://")
            .trim_start_matches("http://");
        if let Some(rest) = trimmed.strip_prefix("github.com/") {
            return repo(source_parts(rest)?, SourceKind::GitHub);
        }
        if let Some(rest) = trimmed.strip_prefix("gitee.com/") {
            return repo(source_parts(rest)?, SourceKind::Gitee);
        }
        if let Some(rest) = trimmed.strip_prefix("npm:") {
            return npm(rest);
        }
        if let Some(rest) = trimmed.strip_prefix("www.npmjs.com/package/") {
            return npm(rest);
        }
        if let Some(rest) = trimmed.strip_prefix("registry.npmjs.org/") {
            return npm(rest);
        }
        if !text.contains('/') && !text.contains(':') && !text.contains('\\') {
            return npm(text);
        }
        Err("Unsupported package source; use a local .cavetto file, a GitHub/Gitee repository URL, or an npm package name".into())
    }

    /// Assets expected in a release of this source.
    pub fn release_assets(id: &str, version: &str) -> Vec<String> {
        vec![format!("{id}-{version}.cavetto"), format!("{id}-{version}.pub")]
    }
}

fn source_parts(rest: &str) -> Result<&str, String> {
    let parts: Vec<&str> = rest.split('/').filter(|part| !part.is_empty()).collect();
    if parts.len() < 2 {
        return Err("GitHub/Gitee source must name an owner and repository".into());
    }
    Ok(rest)
}

fn repo(location: &str, kind: SourceKind) -> Result<PackageSource, String> {
    let segments: Vec<&str> = location.split('/').filter(|part| !part.is_empty()).collect();
    if segments.len() < 2 || segments[0].is_empty() || segments[1].is_empty() {
        return Err("Source must contain owner and repository".into());
    }
    let location = format!("{}/{}", segments[0], segments[1].trim_end_matches(".git"));
    Ok(PackageSource { kind, location })
}

fn npm(rest: &str) -> Result<PackageSource, String> {
    let name = rest.trim().trim_end_matches('/');
    if name.is_empty() || name.contains(' ') || name.contains("://") {
        return Err("npm package name is empty or invalid".into());
    }
    let segments: Vec<&str> = name.split('/').collect();
    if segments.len() > 2 || (segments.len() == 2 && !segments[0].starts_with('@')) {
        return Err("npm package name is invalid".into());
    }
    Ok(PackageSource { kind: SourceKind::Npm, location: name.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_external_and_local_sources() {
        assert_eq!(PackageSource::parse("https://github.com/owner/repo").unwrap().location, "owner/repo");
        assert_eq!(PackageSource::parse("https://gitee.com/owner/repo/releases").unwrap().kind, SourceKind::Gitee);
        assert_eq!(PackageSource::parse("npm:@scope/app").unwrap().location, "@scope/app");
        assert_eq!(PackageSource::parse("https://www.npmjs.com/package/notes").unwrap().kind, SourceKind::Npm);
        assert!(PackageSource::parse("").is_err());
        assert!(PackageSource::parse("https://example.com/app").is_err());
    }

    #[test]
    fn local_source_requires_an_existing_file() {
        let dir = std::env::temp_dir().join(format!("cavetto-source-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("app.cavetto");
        std::fs::write(&file, b"x").unwrap();
        let source = PackageSource::parse(file.to_str().unwrap()).unwrap();
        assert_eq!(source.kind, SourceKind::Local);
        assert!(PackageSource::parse(dir.to_str().unwrap()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
