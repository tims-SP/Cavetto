//! Numeric loopback only. Never follow configuration, links, headers or
//! capabilities from a catalog to construct an address or select a key.
use super::{
    catalog, credential, Candidate, Entry, Release, BINARY, CATALOG, CATALOG_LIMIT, JSON,
    REQUEST_TIMEOUT,
};
use anyhow::{ensure, Context, Result};
use cavetto_core::app;
use reqwest::{header, redirect::Policy, StatusCode};
use std::{fs::File, net::SocketAddr, path::Path, time::Duration};

/// A registry response was interrupted. Never carry raw transport errors,
/// request headers or remote content across the client boundary.
#[derive(Clone, Copy, Debug, thiserror::Error)]
pub enum Interrupted {
    /// No complete catalog was received.
    #[error("Registry catalog interrupted. Request the catalog again.")]
    Catalog,
    /// No candidate was handed to verification or installation.
    #[error("Registry download interrupted. Retry the same release.")]
    Download,
    /// The registry may already have committed this exact signed release.
    #[error(
        "Publication unconfirmed. Retry with the identical signed package and verify the digest."
    )]
    Publish,
}

/// A non-success HTTP status for publication, without remote text or headers.
#[cfg(feature = "publisher")]
#[derive(Clone, Copy, Debug, thiserror::Error)]
pub enum PublishRejection {
    #[error(
        "Version conflict (HTTP 409). This version already has different content. \
         Sign the changed package with a higher version."
    )]
    Conflict,
    #[error("Publication denied (HTTP 401). Check the publish token file.")]
    Unauthorized,
    #[error(
        "Publication denied (HTTP 403). Ask the operator to check the allowed application ID."
    )]
    Forbidden,
    #[error("Registry rejected publication (HTTP {0}).")]
    Other(u16),
}

/// An immutable endpoint and its own private credential. Never include it
/// in Debug, serialized state, command arguments or application data.
pub struct Client {
    address: SocketAddr,
    credential: String,
}

impl Client {
    /// Read a CLI token once and bind it to the requested loopback address.
    ///
    /// # Errors
    /// Rejects other hosts, invalid addresses and unsafe token files.
    pub fn for_cli(url: &str, token_file: &Path) -> Result<Self> {
        Ok(Self {
            address: credential::address(url)?,
            credential: credential::token(token_file)?,
        })
    }

    /// Read a private, one-session, read-only invitation. The caller passes
    /// a file opened by the trusted no-link system file chooser.
    ///
    /// # Errors
    /// Rejects malformed, oversized, unowned or non-private access files.
    pub fn for_desktop(file: File) -> Result<Self> {
        let (address, credential) = credential::invitation(file)?;
        Ok(Self {
            address,
            credential,
        })
    }

    /// Display this exact destination and obtain approval before requesting.
    #[must_use]
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    async fn request(
        &self,
        path: &str,
        body: Option<Vec<u8>>,
        mime: &str,
        limit: usize,
    ) -> Result<Vec<u8>> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .http1_only()
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .no_zstd()
            .connect_timeout(Duration::from_secs(3))
            .timeout(REQUEST_TIMEOUT)
            .build()
            .context("Cannot start the registry client.")?;
        let url = format!("http://{}{path}", self.address);
        let publishing = body.is_some();
        let interrupted = if publishing {
            Interrupted::Publish
        } else if path == CATALOG {
            Interrupted::Catalog
        } else {
            Interrupted::Download
        };
        let request = match body {
            Some(bytes) => {
                ensure!(
                    !self.credential.starts_with(credential::DESKTOP_PREFIX),
                    "Desktop registry access is read-only."
                );
                client
                    .post(url)
                    .header(header::CONTENT_TYPE, BINARY)
                    .body(bytes)
            }
            None => client.get(url),
        };
        // Never propagate remote body text, header values or a raw URL.
        let mut response = request
            .bearer_auth(&self.credential)
            .send()
            .await
            .map_err(|error| {
                if error.is_connect() {
                    anyhow::anyhow!(
                        "Registry unavailable or timed out. Check the service and try again."
                    )
                } else {
                    interrupted.into()
                }
            })?;
        let status = response.status();
        if status != StatusCode::OK && !(publishing && status == StatusCode::CREATED) {
            #[cfg(feature = "publisher")]
            if publishing {
                let rejection = match status {
                    StatusCode::CONFLICT => PublishRejection::Conflict,
                    StatusCode::UNAUTHORIZED => PublishRejection::Unauthorized,
                    StatusCode::FORBIDDEN => PublishRejection::Forbidden,
                    _ => PublishRejection::Other(status.as_u16()),
                };
                return Err(rejection.into());
            }
            anyhow::bail!(
                "Registry request rejected (HTTP {}). Check access and try again.",
                status.as_u16()
            );
        }
        ensure!(
            response
                .headers()
                .get(header::CONTENT_TYPE)
                .is_some_and(|value| value == mime)
                && !response.headers().contains_key(header::CONTENT_ENCODING),
            "Unexpected registry content type."
        );
        let length = response
            .content_length()
            .context("Missing registry response length.")?;
        ensure!(length <= limit as u64, "Registry response too large.");
        let mut bytes = Vec::with_capacity(length as usize);
        while let Some(chunk) = response.chunk().await.map_err(|_| interrupted)? {
            ensure!(
                chunk.len() <= length as usize - bytes.len(),
                "Registry response too large."
            );
            bytes.extend_from_slice(&chunk);
        }
        ensure!(bytes.len() == length as usize, interrupted);
        Ok(bytes)
    }

    /// Fetch metadata without trusting it or touching any user profile.
    ///
    /// # Errors
    /// Rejects unavailable services, malformed catalogs and duplicate versions.
    pub async fn list(&self) -> Result<Vec<Entry>> {
        catalog(&self.request(CATALOG, None, JSON, CATALOG_LIMIT).await?)
    }

    /// Fetch exactly one requested version. No signature key is sent.
    ///
    /// # Errors
    /// Fails on rejected, malformed, oversized or interrupted responses.
    pub async fn download(&self, release: Release) -> Result<Candidate> {
        let bytes = self
            .request(&release.route(), None, BINARY, app::MAX_PACKAGE_BYTES)
            .await?;
        Ok(Candidate { release, bytes })
    }

    /// Verify an operator's signed release before uploading it.
    ///
    /// # Errors
    /// Rejects invalid packages, requests without publisher access and receipts
    /// that do not name the exact digest of the uploaded package.
    #[cfg(feature = "publisher")]
    pub async fn publish(&self, bytes: Vec<u8>, public: &[u8]) -> Result<app::AppInfo> {
        let info = app::verify(&bytes, public)?;
        let release = Release::new(&info.id, info.version)?;
        let response = self
            .request(&release.route(), Some(bytes), JSON, 256)
            .await?;
        let receipt: serde_json::Value = serde_json::from_slice(&response)
            .map_err(|_| anyhow::anyhow!("Malformed registry upload receipt."))?;
        ensure!(
            receipt == serde_json::json!({"digest":info.digest}),
            "Registry upload receipt mismatch."
        );
        Ok(info)
    }
}
