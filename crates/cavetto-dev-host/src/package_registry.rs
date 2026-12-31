//! Metadata adapters for external package sources.
//!
//! External platforms are distribution transport only. Every downloaded
//! package still has to pass Core signature verification before install.
use crate::package_source::{PackageSource, SourceKind};
use anyhow::{ensure, Result};
use serde::Serialize;
use std::time::Duration;

const MAX_DOWNLOAD_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReleaseAsset {
    pub name: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Release {
    pub tag: String,
    pub name: String,
    pub assets: Vec<ReleaseAsset>,
}

fn client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .user_agent("Cavetto-PackageManager/0.1")
        .build()
        .map_err(|e| anyhow::anyhow!("HTTP client: {e}"))
}

fn releases_url(source: &PackageSource) -> Result<String> {
    match source.kind {
        SourceKind::GitHub => Ok(format!("https://api.github.com/repos/{}/releases", source.location)),
        SourceKind::Gitee => Ok(format!("https://gitee.com/api/v5/repos/{}/releases", source.location)),
        SourceKind::Npm => Ok(format!("https://registry.npmjs.org/{}", source.location)),
        SourceKind::Local => anyhow::bail!("A local package has no remote releases."),
    }
}

fn asset_from(value: &serde_json::Value) -> Option<ReleaseAsset> {
    let name = value.get("name")?.as_str()?;
    if !(name.ends_with(".cavetto") || name.ends_with(".pub")) {
        return None;
    }
    let url = value
        .get("browser_download_url")
        .and_then(serde_json::Value::as_str)
        .or_else(|| value.get("download_url").and_then(serde_json::Value::as_str))?;
    Some(ReleaseAsset { name: name.to_string(), url: url.to_string() })
}

fn parse_release_array(value: &serde_json::Value) -> Result<Vec<Release>> {
    let array = value.as_array().ok_or_else(|| anyhow::anyhow!("Release listing is not an array."))?;
    let mut releases = Vec::new();
    for item in array.iter().take(64) {
        let Some(tag) = item.get("tag_name").and_then(serde_json::Value::as_str) else { continue };
        let name = item
            .get("name")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(tag)
            .to_string();
        let assets: Vec<ReleaseAsset> = item
            .get("assets")
            .and_then(serde_json::Value::as_array)
            .map(|items| items.iter().filter_map(asset_from).take(32).collect())
            .unwrap_or_default();
        if !assets.is_empty() {
            releases.push(Release { tag: tag.to_string(), name, assets });
        }
    }
    Ok(releases)
}

fn parse_npm(value: &serde_json::Value) -> Result<Vec<Release>> {
    let versions = value
        .get("versions")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| anyhow::anyhow!("npm package has no versions."))?;
    let mut releases = Vec::new();
    for (tag, item) in versions.iter().rev().take(32) {
        let Some(tarball) = item
            .get("dist")
            .and_then(|dist| dist.get("tarball"))
            .and_then(serde_json::Value::as_str)
        else { continue };
        releases.push(Release {
            tag: tag.clone(),
            name: item.get("name").and_then(serde_json::Value::as_str).unwrap_or(tag).to_string(),
            assets: vec![ReleaseAsset { name: format!("{}-{}.tgz", tag, tag), url: tarball.to_string() }],
        });
    }
    Ok(releases)
}

fn parse_releases(source: &PackageSource, body: &str) -> Result<Vec<Release>> {
    let value: serde_json::Value = serde_json::from_str(body)?;
    match source.kind {
        SourceKind::GitHub | SourceKind::Gitee => parse_release_array(&value),
        SourceKind::Npm => parse_npm(&value),
        SourceKind::Local => anyhow::bail!("A local package has no remote releases."),
    }
}

pub fn list_releases(source: &PackageSource) -> Result<Vec<Release>> {
    let url = releases_url(source)?;
    let response = client()?.get(url).send().map_err(|e| anyhow::anyhow!("Release request: {e}"))?;
    ensure!(response.status().is_success(), "Release request was rejected.");
    let body = response.text().map_err(|e| anyhow::anyhow!("Release response: {e}"))?;
    parse_releases(source, &body)
}

pub fn download(url: &str) -> Result<Vec<u8>> {
    ensure!(url.starts_with("https://"), "Package downloads must use HTTPS.");
    let response = client()?.get(url).send().map_err(|e| anyhow::anyhow!("Download: {e}"))?;
    ensure!(response.status().is_success(), "Package download was rejected.");
    let bytes = response.bytes().map_err(|e| anyhow::anyhow!("Download: {e}"))?;
    ensure!(bytes.len() <= MAX_DOWNLOAD_BYTES, "Package download exceeds the size limit.");
    Ok(bytes.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_release_assets() {
        let source = PackageSource::parse("https://github.com/owner/repo").unwrap();
        let body = r#"[{"tag_name":"v1","name":"First","assets":[
            {"name":"app.cavetto","browser_download_url":"https://example.test/app.cavetto"},
            {"name":"app.pub","browser_download_url":"https://example.test/app.pub"},
            {"name":"notes.txt","browser_download_url":"https://example.test/notes.txt"}]}]"#;
        let releases = parse_releases(&source, body).unwrap();
        assert_eq!(releases.len(), 1);
        assert_eq!(releases[0].tag, "v1");
        assert_eq!(releases[0].assets.len(), 2);
        assert_eq!(releases[0].assets[0].name, "app.cavetto");
    }

    #[test]
    fn parses_gitee_and_npm_listings() {
        let gitee = PackageSource::parse("https://gitee.com/owner/repo").unwrap();
        let body = r#"[{"tag_name":"1.0","assets":[{"name":"a.cavetto","download_url":"https://example.test/a.cavetto"}]}]"#;
        assert_eq!(parse_releases(&gitee, body).unwrap()[0].assets[0].url, "https://example.test/a.cavetto");
        let npm = PackageSource::parse("npm:@scope/app").unwrap();
        let body = r#"{"versions":{"0.1.0":{"name":"@scope/app","dist":{"tarball":"https://registry.npmjs.org/app.tgz"}}}}"#;
        let releases = parse_releases(&npm, body).unwrap();
        assert_eq!(releases[0].tag, "0.1.0");
        assert!(releases[0].assets[0].url.ends_with("app.tgz"));
    }
}
