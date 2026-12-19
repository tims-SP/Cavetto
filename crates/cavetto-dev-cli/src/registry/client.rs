//! Untrusted discovery is kept separate from local publisher verification.
//! Even a valid signature does not authorize a different requested version.
use super::{
    token, Endpoint, Release, Selection, BINARY, CATALOG, CATALOG_LIMIT, JSON, REQUEST_TIMEOUT,
};
use anyhow::{ensure, Context, Result};
use cavetto_core::app;
use reqwest::{blocking::Client, redirect::Policy, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeSet, io::Read, net::SocketAddr, path::Path, time::Duration};

impl Endpoint {
    fn request(
        &self,
        path: &str,
        body: Option<Vec<u8>>,
        mime: &str,
        limit: usize,
    ) -> Result<Vec<u8>> {
        // Parse into a socket address before constructing the HTTP URL. No
        // credentials in URLs, DNS, proxy, redirect or path interpretation.
        let address = self
            .url
            .strip_suffix('/')
            .unwrap_or(&self.url)
            .strip_prefix("http://")
            .and_then(|raw| raw.parse::<SocketAddr>().ok())
            .filter(|addr| addr.ip().is_loopback() && addr.port() != 0)
            .context("expected http://<numeric loopback>:<port>")?;
        let credential = token(&self.token_file)?;
        let client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .http1_only()
            .connect_timeout(Duration::from_secs(3))
            .timeout(REQUEST_TIMEOUT)
            .build()?;
        let url = format!("http://{address}{path}");
        let publishing = body.is_some();
        let request = match body {
            Some(bytes) => client
                .post(url)
                .header(reqwest::header::CONTENT_TYPE, BINARY)
                .body(bytes),
            None => client.get(url),
        };
        let response = request
            .bearer_auth(credential)
            .send()
            .map_err(|_| anyhow::anyhow!("registry request failed or timed out"))?;
        let status = response.status();
        ensure!(
            status == StatusCode::OK || (publishing && status == StatusCode::CREATED),
            "registry request rejected (HTTP {})",
            status.as_u16()
        );
        ensure!(
            response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .is_some_and(|value| value == mime),
            "unexpected registry content type"
        );
        let length = response
            .content_length()
            .context("missing registry response length")?;
        ensure!(length <= limit as u64, "registry response too large");
        let mut bytes = Vec::new();
        response
            .take(length + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| anyhow::anyhow!("registry download interrupted"))?;
        ensure!(bytes.len() as u64 == length, "incomplete registry response");
        Ok(bytes)
    }
}

pub(super) fn publish(endpoint: &Endpoint, package: &Path, public: &Path) -> Result<Value> {
    let bytes = app::read_package(package)?;
    let info = app::verify(&bytes, &app::read_public_key(public)?)?;
    let release = Release::new(&info.id, info.version)?;
    let response = endpoint.request(&release.route(), Some(bytes), JSON, 256)?;
    let receipt: Value = serde_json::from_slice(&response)?;
    ensure!(
        receipt == json!({"digest":info.digest}),
        "registry upload receipt mismatch"
    );
    Ok(serde_json::to_value(info)?)
}

pub(super) struct Download {
    pub(super) bytes: Vec<u8>,
    pub(super) public: Vec<u8>,
    pub(super) info: app::AppInfo,
}

pub(super) fn download(selection: &Selection) -> Result<Download> {
    let release = Release::new(&selection.id, selection.version)?;
    let public = app::read_public_key(&selection.public)?;
    let bytes =
        selection
            .endpoint
            .request(&release.route(), None, BINARY, app::MAX_PACKAGE_BYTES)?;
    let info = release.verify(&bytes, &public)?;
    Ok(Download {
        bytes,
        public,
        info,
    })
}

// Untrusted listing entries must not be accepted as verified AppInfo.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    version: u64,
    name: String,
    publisher: String,
    capabilities: Vec<String>,
    digest: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    applications: Vec<Entry>,
}

pub(super) fn list(endpoint: &Endpoint) -> Result<Value> {
    let response = endpoint.request(CATALOG, None, JSON, CATALOG_LIMIT)?;
    let catalog: Catalog = serde_json::from_slice(&response)
        .map_err(|_| anyhow::anyhow!("malformed registry catalog"))?;
    let mut seen = BTreeSet::new();
    for entry in &catalog.applications {
        let release = Release::new(&entry.id, entry.version)?;
        let digest = |s: &str| {
            s.len() == 64
                && s.bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        };
        ensure!(
            seen.insert(release)
                && !entry.name.trim().is_empty()
                && !entry.name.chars().any(char::is_control)
                && entry.name.chars().count() <= 80
                && (entry.capabilities.is_empty() || entry.capabilities == ["storage.app"])
                && digest(&entry.publisher)
                && digest(&entry.digest),
            "invalid registry catalog entry"
        );
    }
    Ok(json!({ "applications": catalog.applications, "verified": false }))
}
