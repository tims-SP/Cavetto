//! Spec: docs/specs/runtime-and-core.md (CON-INSTALL-TRUST)
//! Local, operator-controlled distribution. No Runtime RPC, private signing
//! key, production service or application code participates in this protocol.
mod publication;
mod server;
mod store;

use anyhow::Result;
use cavetto_core::app;
use cavetto_registry_client::{
    token, Client, Download, Interrupted, PublishRejection, Release, BINARY, CATALOG, CATALOG_LIMIT,
    JSON, REQUEST_TIMEOUT,
};
use clap::{Args, Subcommand};
use serde_json::{json, Value};
use std::{
    fs::File,
    future::Future,
    io::Write,
    net::SocketAddr,
    path::{Path, PathBuf},
};

use uuid::Uuid;

const STAGING: &str = ".cavetto-staging-";

#[derive(Args)]
pub(super) struct Serve {
    /// Private registry data directory, separate from user profiles and keys.
    #[arg(long)]
    root: PathBuf,
    /// Numeric loopback address. Use port 0 and --ready-file for discovery.
    #[arg(long, default_value = "127.0.0.1:4100")]
    listen: SocketAddr,
    /// One independent publisher pin per allowed application. Repeat as needed.
    #[arg(long, value_name = "APP_ID=PUBLIC_KEY_FILE", required = true)]
    trust: Vec<String>,
    /// Generate separate credentials with 'registry token'.
    #[arg(long)]
    publish_token_file: PathBuf,
    #[arg(long)]
    read_token_file: PathBuf,
    /// Write a new JSON descriptor containing the URL, never a token.
    #[arg(long)]
    ready_file: Option<PathBuf>,
    /// Create a private, session-only read invitation for the installed desktop.
    #[arg(long)]
    desktop_access: Option<PathBuf>,
}

#[derive(Args)]
pub(super) struct Endpoint {
    /// Numeric loopback URL, such as http://127.0.0.1:4100.
    #[arg(long)]
    url: String,
    /// Use the publisher token only for publish. Other operations need the reader token.
    #[arg(long)]
    token_file: PathBuf,
}

#[derive(Args)]
pub(super) struct Selection {
    #[command(flatten)]
    endpoint: Endpoint,
    #[arg(long)]
    id: String,
    #[arg(long)]
    version: u64,
    /// Trusted Ed25519 key obtained independently of the registry.
    #[arg(long)]
    public: PathBuf,
}

#[derive(Subcommand)]
pub(super) enum Command {
    /// Generate a private local registry credential. Never reuse a publisher key.
    Token {
        #[arg(long)]
        out: PathBuf,
    },
    /// Serve verified immutable releases on loopback until Ctrl+C.
    Serve(Serve),
    /// Verify, upload and publish a signed package atomically.
    Publish {
        #[command(flatten)]
        endpoint: Endpoint,
        #[arg(long)]
        package: PathBuf,
        /// A local publisher public key for checking the package before upload.
        #[arg(long)]
        public: PathBuf,
    },
    /// Discover available releases. Listing metadata alone cannot authorize installation.
    List(Endpoint),
    /// Download and independently verify one exact version without replacing a file.
    Download {
        #[command(flatten)]
        selection: Selection,
        #[arg(long)]
        out: PathBuf,
    },
    /// Download, verify and install or update using the local installation store.
    Install {
        #[command(flatten)]
        selection: Selection,
        #[arg(long)]
        data_dir: Option<PathBuf>,
    },
}

/// Distinguish an explicit refusal from an interrupted request on stderr
/// without changing the exit code or exposing remote messages.
pub(super) fn diagnostic(error: anyhow::Error) -> String {
    if let Some(rejection) = error.downcast_ref::<PublishRejection>() {
        let code = match rejection {
            PublishRejection::Conflict => "REGISTRY_PUBLISH_CONFLICT",
            PublishRejection::Unauthorized | PublishRejection::Forbidden => {
                "REGISTRY_PUBLISH_DENIED"
            }
            PublishRejection::Other(_) => "REGISTRY_PUBLISH_REJECTED",
        };
        return format!("{code}: {rejection}");
    }
    let code = match error.downcast_ref::<Interrupted>() {
        Some(Interrupted::Catalog) => "REGISTRY_CATALOG_INTERRUPTED",
        Some(Interrupted::Download) => "REGISTRY_DOWNLOAD_INTERRUPTED",
        Some(Interrupted::Publish) => "REGISTRY_PUBLISH_UNCONFIRMED",
        None => return format!("{error:#}"),
    };
    format!("{code}: {error:#}")
}

fn run_request<T>(request: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(request)
}

impl Endpoint {
    fn client(&self) -> Result<Client> {
        Client::for_cli(&self.url, &self.token_file)
    }
}

impl Selection {
    fn download(&self) -> Result<(Download, Vec<u8>)> {
        let release = Release::new(&self.id, self.version)?;
        let public = app::read_public_key(&self.public)?;
        let candidate = run_request(self.endpoint.client()?.download(release))?;
        Ok((candidate.verify(&public)?, public))
    }
}

pub(super) fn run(command: &Command) -> Result<Value> {
    let data = match command {
        Command::Token { out } => {
            let random = || Uuid::new_v4().simple();
            write_new(out, format!("cvreg1_{}{}\n", random(), random()).as_bytes())?;
            json!({ "created": true })
        }
        Command::Serve(options) => server::serve(options)?,
        Command::Publish {
            endpoint,
            package,
            public,
        } => {
            let bytes = app::read_package(package)?;
            let key = app::read_public_key(public)?;
            serde_json::to_value(run_request(endpoint.client()?.publish(bytes, &key))?)?
        }
        Command::List(endpoint) => {
            let applications = run_request(endpoint.client()?.list())?;
            json!({ "applications": applications, "verified": false })
        }
        Command::Download { selection, out } => {
            let (download, _) = selection.download()?;
            write_new(out, &download.bytes)?;
            serde_json::to_value(download.info)?
        }
        Command::Install {
            selection,
            data_dir,
        } => {
            // Do not open or recover any user state before a successful download
            // under the caller's independent pin and exact requested identity.
            let (download, public) = selection.download()?;
            let mut core = super::package::profile(data_dir.as_deref())?;
            let installed = super::package::install(&mut core, &download.bytes, &public)?;
            serde_json::to_value(installed)?
        }
    };
    Ok(json!({ "ok": true, "data": data }))
}

fn directory(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<File> {
    let dir = directory(path);
    let mut temp = tempfile::Builder::new()
        .prefix(STAGING)
        .rand_bytes(16)
        .tempfile_in(dir)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    let published = temp.persist_noclobber(path).map_err(|e| e.error)?;
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    Ok(published)
}
