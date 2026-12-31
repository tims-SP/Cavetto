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
            assets: vec![ReleaseAsset { name: format!("{tag}.tgz"), url: tarball.to_string() }],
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

/// Extract the first `.cavetto` and `.pub` entries from an npm-style gzipped tar.
pub fn extract_tarball_pair(bytes: &[u8]) -> Result<(String, Vec<u8>, String, Vec<u8>)> {
    use flate2::read::GzDecoder;
    use std::io::Read;

    let mut tar = Vec::new();
    GzDecoder::new(bytes)
        .take(MAX_DOWNLOAD_BYTES as u64 + 1)
        .read_to_end(&mut tar)
        .map_err(|e| anyhow::anyhow!("npm tarball: {e}"))?;
    ensure!(tar.len() <= MAX_DOWNLOAD_BYTES, "npm tarball is too large.");
    let mut offset = 0usize;
    let mut package: Option<(String, Vec<u8>)> = None;
    let mut key: Option<(String, Vec<u8>)> = None;
    while offset + 512 <= tar.len() {
        let header = &tar[offset..offset + 512];
        if header.iter().all(|b| *b == 0) {
            break;
        }
        let raw_name = &header[0..100];
        let name_end = raw_name.iter().position(|b| *b == 0).unwrap_or(100);
        let name = String::from_utf8_lossy(&raw_name[..name_end]).into_owned();
        let size_text = String::from_utf8_lossy(&header[124..136]).into_owned();
        let size = usize::from_str_radix(size_text.trim_matches(|c: char| c == '\0' || c == ' '), 8)
            .unwrap_or(0);
        offset += 512;
        if offset + size > tar.len() {
            return Err(anyhow::anyhow!("truncated npm tarball entry"));
        }
        let data = &tar[offset..offset + size];
        let base = name.rsplit('/').next().unwrap_or("");
        if base.ends_with(".cavetto") && package.is_none() && !base.starts_with('.') {
            package = Some((base.to_string(), data.to_vec()));
        } else if base.ends_with(".pub") && key.is_none() && !base.starts_with('.') {
            key = Some((base.to_string(), data.to_vec()));
        }
        offset += (size + 511) / 512 * 512;
    }
    let (package_name, package_bytes) = package.ok_or_else(|| anyhow::anyhow!("npm tarball has no .cavetto package."))?;
    let (key_name, key_bytes) = key.ok_or_else(|| anyhow::anyhow!("npm tarball has no .pub publisher key."))?;
    Ok((package_name, package_bytes, key_name, key_bytes))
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

    #[test]
    fn extracts_package_pair_from_npm_tarball() -> Result<()> {
        use flate2::write::GzEncoder;
        use flate2::Compression;
        use std::io::Write;
        fn entry(name: &str, data: &[u8]) -> Vec<u8> {
            let mut header = [0u8; 512];
            let n = name.as_bytes();
            header[..n.len()].copy_from_slice(n);
            let size = format!("{:011o}\0", data.len());
            header[124..136].copy_from_slice(size.as_bytes());
            header[156] = b'0';
            for b in &mut header[148..156] { *b = b' '; }
            let sum: u32 = header.iter().map(|b| u32::from(*b)).sum();
            let check = format!("{:06o}\0 ", sum);
            header[148..156].copy_from_slice(check.as_bytes());
            let mut out = header.to_vec();
            out.extend_from_slice(data);
            out.resize((512 + data.len() + 511) / 512 * 512, 0);
            out
        }
        let mut raw = entry("package/app.cavetto", b"PKG");
        raw.extend_from_slice(&entry("package/app.pub", b"KEY"));
        raw.resize(raw.len() + 1024, 0);
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&raw).unwrap();
        let bytes = gz.finish().unwrap();
        let (pname, pb, kname, kb) = extract_tarball_pair(&bytes)?;
        assert_eq!(pname, "app.cavetto");
        assert_eq!(pb, b"PKG");
        assert_eq!(kname, "app.pub");
        assert_eq!(kb, b"KEY");
        Ok(())
    }
}
